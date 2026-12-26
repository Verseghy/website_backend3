//! The HTTP client of the smoke suite: one `GET` at a time, to one server.
//!
//! **Only `GET`, by construction.** [`ApiClient::get`] is the one function
//! that sends anything, and the request is built in one place, by
//! `http::Request::get` from a [`Target`], which only the suite's own routes
//! can make. The request has the headers `Host`, `User-Agent` and `Accept`,
//! and an `If-None-Match` for a revalidation: no cookie, no token. An answer's
//! `Set-Cookie` and `Location` are not read, so a redirect is an answer like
//! any other, which the checks refuse.
//!
//! **It must not disturb a server that people use.** The router lets one
//! client address make 1000 requests to `/api/v1` in ten seconds, 100 new
//! connections in three, and hold 100 at once (ADR 0023 §7). The suite uses
//! one connection, sends one request at a time, and waits
//! [`Limits::pause`] before each: at most 100 requests in ten seconds, a
//! tenth of the limit, and on the server one request beside those of the
//! visitors. Nothing on the server slows a client that forgets this down, so
//! `tests/tasks/smoke_public_api/pace.rs` measures it. A `503 server_busy` is tried again after the time that the
//! server asks for, a few times, because backend3 answers it when others are
//! ahead (public-api.md §8), and every such try is counted.
//!
//! **It ends.** A request has a time limit, an answer a size limit, and the
//! whole run a time limit too. After [`MOST_SILENT`] requests in a row
//! without a usable answer the client gives up, so that a server that hangs
//! does not hold the run for hours.

use std::time::{Duration, Instant};

use axum::{
    body::{Body, Bytes},
    http::{
        HeaderMap, HeaderName, HeaderValue, Request, StatusCode,
        header::{
            ACCEPT, ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
            RETRY_AFTER, USER_AGENT,
        },
    },
};
use futures_util::StreamExt as _;
use hyper_util::{
    client::legacy::Client,
    rt::{TokioExecutor, TokioTimer},
};
use loco_rs::Result;
use rustls::RootCertStore;
use serde_json::Value;

use super::tls::{ConnectFault, Connector};
use crate::domain::smoke::{
    headers::ServedHeaders, options::ServerAddress, report::Fault, route::Target,
};

/// After how many requests in a row without a usable answer the client gives
/// up.
pub const MOST_SILENT: u32 = 5;

/// What the requests say they come from.
const AGENT: &str = "backend3-smoke-suite";

/// The error code of a server that asks for patience (public-api.md §8).
const SERVER_BUSY: &str = "server_busy";

/// How much a run may ask of a server and wait for it.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The wait before each request but the first.
    pub pause: Duration,
    /// The time from sending one request to the last byte of its answer.
    pub request: Duration,
    /// The time for the whole run.
    pub run: Duration,
    /// The largest body, in bytes.
    pub body_bytes: usize,
    /// How often a request that found the server busy is sent again.
    pub busy_retries: u32,
    /// The wait before such a retry when the server does not say how long.
    pub busy_wait: Duration,
    /// The longest wait before a retry, whatever the server says.
    pub busy_wait_most: Duration,
}

impl Limits {
    /// The limits of a run by an operator or a job.
    ///
    /// The time for the run is some seven times what a run takes on
    /// production's data (cutover.md §5.2). The largest answers are the
    /// search's and the lists of the posts, some hundred kilobytes; a body of
    /// a post is at most 2 MiB (editor.md §7.2).
    pub const TASK: Self = Self {
        pause: Duration::from_millis(100),
        request: Duration::from_secs(30),
        run: Duration::from_mins(30),
        body_bytes: 8 * 1024 * 1024,
        busy_retries: 3,
        busy_wait: Duration::from_secs(1),
        busy_wait_most: Duration::from_secs(10),
    };
}

/// One answer of the server.
pub struct Answer {
    /// The status code.
    pub status: u16,
    /// The headers that the checks read.
    pub headers: ServedHeaders,
    /// The whole body.
    pub body: Bytes,
    /// Whether this is a `503 server_busy` that every retry met again.
    pub busy: bool,
}

impl Answer {
    /// The body as JSON, `None` when it is none.
    #[must_use]
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// Whether the server asks for the same request a little later.
    fn asks_for_patience(&self) -> bool {
        self.status == StatusCode::SERVICE_UNAVAILABLE.as_u16()
            && self
                .json()
                .is_some_and(|body| body.get("error").and_then(Value::as_str) == Some(SERVER_BUSY))
    }
}

/// The one client of a run (the module documentation).
pub struct ApiClient {
    client: Client<Connector, Body>,
    server: ServerAddress,
    limits: Limits,
    started: Instant,
    requests: u64,
    busy_retries: u64,
    /// How many of the last requests had no usable answer.
    silent: u32,
}

impl ApiClient {
    /// A client for `server`. Its run starts now.
    ///
    /// - `server`: the only server that it talks to.
    /// - `roots`: the certificate authorities that it trusts,
    ///   [`super::tls::public_roots`] in the task.
    /// - `limits`: what it may ask of the server, [`Limits::TASK`] in the
    ///   task.
    ///
    /// # Errors
    ///
    /// The error of [`Connector::new`].
    pub fn new(server: ServerAddress, roots: RootCertStore, limits: Limits) -> Result<Self> {
        // One idle connection, for longer than any pause. It is dropped
        // before a server or a router would close it under a request. When one
        // closes it all the same before a request went out, hyper-util sends
        // that request on a new connection.
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(1)
            .build(Connector::new(roots)?);
        Ok(Self {
            client,
            server,
            limits,
            started: Instant::now(),
            requests: 0,
            busy_retries: 0,
            silent: 0,
        })
    }

    /// The server that it talks to.
    #[must_use]
    pub const fn server(&self) -> &ServerAddress {
        &self.server
    }

    /// How many requests it sent, every try counted.
    #[must_use]
    pub const fn requests(&self) -> u64 {
        self.requests
    }

    /// How many of them were tries after a `503 server_busy`.
    #[must_use]
    pub const fn busy_retries(&self) -> u64 {
        self.busy_retries
    }

    /// Why the client asks for nothing more, `None` while it does.
    #[must_use]
    pub fn given_up(&self) -> Option<&'static str> {
        if self.started.elapsed() >= self.limits.run {
            Some("the time for the whole run was over")
        } else if self.silent >= MOST_SILENT {
            Some("the server had stopped giving usable answers")
        } else {
            None
        }
    }

    /// Asks for `target` and reads the whole answer.
    ///
    /// - `target`: what to ask for.
    /// - `etag`: the tag of an answer that the client already has, for a
    ///   revalidation.
    ///
    /// # Errors
    ///
    /// A [`Fault`] when no whole answer came. The answer of a busy server is
    /// an [`Answer`], once every retry met it too.
    pub async fn get(
        &mut self,
        target: &Target,
        etag: Option<&str>,
    ) -> std::result::Result<Answer, Fault> {
        let mut retries = 0;
        let outcome = loop {
            if self.requests > 0 {
                tokio::time::sleep(self.limits.pause).await;
            }
            let outcome = self.exchange(target, etag).await;
            match outcome {
                Ok(answer) if answer.asks_for_patience() => {
                    if retries == self.limits.busy_retries {
                        break Ok(Answer {
                            busy: true,
                            ..answer
                        });
                    }
                    retries += 1;
                    self.busy_retries += 1;
                    let wait = answer
                        .headers
                        .wait(self.limits.busy_wait, self.limits.busy_wait_most);
                    tokio::time::sleep(wait).await;
                }
                outcome => break outcome,
            }
        };
        if outcome.as_ref().is_ok_and(|answer| !answer.busy) {
            self.silent = 0;
        } else {
            self.silent += 1;
        }
        outcome
    }

    /// Sends one request and reads its answer, in the time that is left.
    async fn exchange(
        &mut self,
        target: &Target,
        etag: Option<&str>,
    ) -> std::result::Result<Answer, Fault> {
        let left = self.limits.run.saturating_sub(self.started.elapsed());
        if left.is_zero() {
            return Err(Fault::RunTime);
        }
        // The one place that builds a request.
        let mut request = Request::get(format!("{}{}", self.server, target.path()))
            .header(USER_AGENT, AGENT)
            .header(ACCEPT, "application/json");
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        // Neither part can be refused: the server's address and the paths are
        // checked URLs, and `etag` came as a header value.
        let request = request
            .body(Body::empty())
            .map_err(|_| Fault::NoConnection)?;
        self.requests += 1;
        let most = self.limits.body_bytes;
        let answer = async {
            let response = self
                .client
                .request(request)
                .await
                .map_err(|error| request_fault(&error))?;
            let (head, body) = response.into_parts();
            Ok(Answer {
                status: head.status.as_u16(),
                headers: served_headers(&head.headers),
                body: read_body(Body::new(body), most).await?,
                busy: false,
            })
        };
        match tokio::time::timeout(self.limits.request.min(left), answer).await {
            Ok(outcome) => outcome,
            Err(_) if left < self.limits.request => Err(Fault::RunTime),
            Err(_) => Err(Fault::Timeout),
        }
    }
}

/// Reads a body to its end.
///
/// - `body`: the body.
/// - `most`: the most bytes to keep.
///
/// # Errors
///
/// [`Fault::TooLarge`] as soon as more than `most` bytes came, and
/// [`Fault::ConnectionLost`] when the body breaks off.
async fn read_body(body: Body, most: usize) -> std::result::Result<Bytes, Fault> {
    let mut stream = body.into_data_stream();
    let mut read = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Fault::ConnectionLost)?;
        if read.len() + chunk.len() > most {
            return Err(Fault::TooLarge);
        }
        read.extend_from_slice(&chunk);
    }
    Ok(read.into())
}

/// The fault behind an error of the client: the connector's, when the
/// connection was never made, and otherwise a connection that was lost. The
/// error's own text is not used, because it could quote what the server sent.
fn request_fault(error: &hyper_util::client::legacy::Error) -> Fault {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(cause) = source {
        if let Some(ConnectFault(fault)) = cause.downcast_ref() {
            return *fault;
        }
        source = cause.source();
    }
    if error.is_connect() {
        Fault::NoConnection
    } else {
        Fault::ConnectionLost
    }
}

/// The headers that the checks read, every value of each. One that is not
/// visible ASCII reads as an empty text, which no rule accepts.
fn served_headers(headers: &HeaderMap) -> ServedHeaders {
    let values = |name: HeaderName| {
        headers
            .get_all(name)
            .iter()
            .map(|value: &HeaderValue| value.to_str().unwrap_or_default().to_owned())
            .collect()
    };
    ServedHeaders {
        content_type: values(CONTENT_TYPE),
        cors: values(ACCESS_CONTROL_ALLOW_ORIGIN),
        cache_control: values(CACHE_CONTROL),
        etag: values(ETAG),
        retry_after: values(RETRY_AFTER),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR 0023 §7: the router lets one address ask `/api/v1` 1000 times in
    /// ten seconds. Everybody behind one school address shares that, so a run
    /// takes a tenth of it at most. The tests of the suite run without a
    /// pause, so only this one reads the task's own.
    #[test]
    fn the_task_asks_for_at_most_a_tenth_of_what_the_router_allows() {
        let allowed = 1000;
        let requests = Duration::from_secs(10).as_millis() / Limits::TASK.pause.as_millis();
        assert!(requests <= allowed / 10, "{requests}");
        // A busy server gets the time that it asks for, up to ten seconds,
        // and a second when it does not say.
        assert_eq!(Limits::TASK.busy_wait, Duration::from_secs(1));
        assert_eq!(Limits::TASK.busy_wait_most, Duration::from_secs(10));
    }
}
