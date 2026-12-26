//! The pace of the suite's client: the pause before each request, and the
//! wait before a busy server is asked again (cutover.md §5.2, ADR 0023 §7).
//!
//! The other tests run the suite without a pause and without a wait, so they
//! pass whether or not the client keeps them; on production nobody would see
//! it either, until the router or a visitor did. These tests give both a
//! length and measure. They assert lower bounds only, which hold on a loaded
//! machine too.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    http::{StatusCode, header::RETRY_AFTER},
    response::{IntoResponse as _, Response},
    routing::get,
};
use backend3::{
    domain::smoke::{
        options::ServerAddress,
        route::{Endpoint, Target},
    },
    tasks::smoke_public_api::{
        client::{ApiClient, Limits},
        tls::public_roots,
    },
};
use serde_json::json;

use super::site::{limits, while_serving};

/// A server that gives its first requests `answers`, in their order, and
/// every later one a plain `200`.
fn server(answers: Vec<fn() -> Response>) -> Router {
    let asked = Arc::new(AtomicUsize::new(0));
    let answer = move || {
        let place = asked.fetch_add(1, Ordering::Relaxed);
        let answer = answers.get(place).copied();
        async move { answer.map_or_else(|| StatusCode::OK.into_response(), |answer| answer()) }
    };
    Router::new().route(Endpoint::Readiness.template(), get(answer))
}

/// A `503 server_busy`, as backend3 sends it, with this `Retry-After`.
fn busy(seconds: Option<&'static str>) -> Response {
    let body = Json(json!({ "error": "server_busy", "description": "x" }));
    let mut answer = (StatusCode::SERVICE_UNAVAILABLE, body).into_response();
    if let Some(seconds) = seconds {
        let value = seconds.parse().expect("a header value");
        answer.headers_mut().insert(RETRY_AFTER, value);
    }
    answer
}

/// Asks a server that gives `answers` first for `times` answers, one after
/// another. Gives how long that took, how many requests were sent, and how
/// many of them were tries after a `503`.
async fn ask(answers: Vec<fn() -> Response>, times: usize, limits: Limits) -> (Duration, u64, u64) {
    while_serving(server(answers), |address| async move {
        let server = ServerAddress::parse(&address).expect("a server address");
        let mut client = ApiClient::new(server, public_roots(), limits).expect("a client");
        let target = Target::plain(Endpoint::Readiness);
        let started = Instant::now();
        for _ in 0..times {
            let answer = client.get(&target, None).await.expect("an answer");
            assert_eq!(answer.status, 200);
        }
        (started.elapsed(), client.requests(), client.busy_retries())
    })
    .await
}

#[tokio::test]
async fn the_client_pauses_before_every_request_but_the_first() {
    let pause = Duration::from_millis(50);
    let limits = Limits { pause, ..limits() };
    let (took, requests, _) = ask(Vec::new(), 5, limits).await;
    assert_eq!(requests, 5);
    assert!(took >= 4 * pause, "{took:?}");
}

#[tokio::test]
async fn a_busy_server_gets_the_time_that_it_asks_for_and_otherwise_the_usual_one() {
    let limits = Limits {
        busy_wait: Duration::from_millis(400),
        busy_wait_most: Duration::from_secs(10),
        ..limits()
    };
    // `Retry-After` has whole seconds, so one is the shortest to ask for.
    let (took, requests, retries) = ask(vec![|| busy(Some("1"))], 1, limits).await;
    assert_eq!((requests, retries), (2, 1));
    assert!(took >= Duration::from_secs(1), "{took:?}");

    let (took, requests, retries) = ask(vec![|| busy(None)], 1, limits).await;
    assert_eq!((requests, retries), (2, 1));
    assert!(took >= limits.busy_wait, "{took:?}");
}

/// The pause holds for a repeated request too, whatever the server asks for.
#[tokio::test]
async fn a_repeated_request_keeps_the_pause() {
    let pause = Duration::from_millis(100);
    let limits = Limits { pause, ..limits() };
    let (took, requests, retries) = ask(vec![|| busy(Some("0")); 3], 1, limits).await;
    assert_eq!((requests, retries), (4, 3));
    assert!(took >= 3 * pause, "{took:?}");
}
