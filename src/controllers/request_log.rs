//! The client address in the log (ADR 0023 §2, §9): [`RequestLog`] writes
//! one line for each request, and puts the address on every other line that
//! the request logs.
//!
//! The span that Loco's `logger` middleware opens names the method, the URI,
//! the user agent and the request id, but no client address, and at the
//! `info` level of production a request that goes well logs nothing (loco-rs
//! 1.4.0 `src/controller/middleware/logger.rs`). So the layer does both:
//!
//! - **A span**, `client`, with the field `remote_ip`, around Loco's. A
//!   warning or an error inside the request then carries both.
//! - **A line** at `info` when the answer is ready: the method, the route
//!   template, the status, the `remote_ip` and the request id. Operators read
//!   it with `oc logs`, for example to size the router's limits (ADR 0023 §7).
//!
//! `remote_ip` is the address of the activity log and the sign-in throttle
//! ([`client_address`]), in full. It is missing where the configuration
//! leaves Loco's `remote_ip` middleware off.
//!
//! **No text of the client's choice.** The line holds the values of the HTTP
//! metrics (`crate::domain::http_metrics`), not the URI, whose query can hold
//! the preview token of a draft or what a person searched for, neither of
//! which is ever logged (ADR 0023 §9, ADR 0141).
//! Loco's span has the whole URI, and the JSON format adds the open spans to
//! every event, `parent: None` or not. The layer therefore sits outside
//! Loco's `logger`, and writes the line after both spans have ended. The
//! lines inside the span show the URI, but for a preview token, the query of
//! a public search and every query of the admin, which `super::logger` keeps
//! from it.
//!
//! **No line** for a successful health check that did not come through the
//! router: the kubelet sends several a minute. It is logged at `debug`. A
//! request whose connection closes before its answer is ready has none
//! either, and only the HTTP metrics count it (status 499). The fallback
//! `/storage` router runs outside Loco's middlewares and this one.
//!
//! The admin's static files have a line like any other request: the router's
//! limits count them too. Writing the lines holds up no request
//! (`crate::log_writer`).

use axum::{
    Extension, Router as AxumRouter,
    extract::{MatchedPath, Request},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
};
use loco_rs::{
    Result,
    app::AppContext,
    controller::middleware::{MiddlewareLayer, remote_ip::RemoteIP, request_id::LocoRequestId},
};
use tracing::{Instrument as _, field::display};

use super::admin::client_context::client_address;
use crate::domain::http_metrics::{method_label, route_label};

/// The health routes that Loco mounts, which the probes of the pod call.
const HEALTH_ROUTES: [&str; 3] = ["/_ping", "/_health", "/_readiness"];

/// The middleware that logs each request with its client address (the module
/// documentation). `App::middlewares` places it between Loco's `logger` and
/// `request_id`, with `remote_ip` outside all three.
#[derive(Debug, Clone, Copy, Default)]
pub struct RequestLog;

impl RequestLog {
    /// The name `cargo loco middleware` lists it under.
    pub const NAME: &'static str = "request_log";
}

impl MiddlewareLayer for RequestLog {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    /// Always on: the log level decides what is written.
    fn is_enabled(&self) -> bool {
        true
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({}))
    }

    fn apply(&self, app: AxumRouter<AppContext>) -> Result<AxumRouter<AppContext>> {
        Ok(app.layer(middleware::from_fn(log_request)))
    }
}

/// The body of [`RequestLog`].
async fn log_request(
    matched: Option<MatchedPath>,
    remote: RemoteIP,
    request_id: Option<Extension<LocoRequestId>>,
    request: Request,
    next: Next,
) -> Response {
    let method = method_label(request.method().as_str());
    let remote_ip = client_address(remote).map(display);
    // Like Loco's span, at the level that no `LOG_LEVEL` but `off` drops.
    let span = tracing::error_span!("client", remote_ip);
    let response = next.run(request).instrument(span).await;

    let route = route_label(matched.as_ref().map(MatchedPath::as_str));
    let status = response.status();
    let request_id = request_id.as_ref().map(|Extension(id)| id.get());
    if is_probe(remote, route, status) {
        tracing::debug!(
            method,
            route,
            status = status.as_u16(),
            remote_ip,
            request_id,
            "health check answered"
        );
    } else {
        tracing::info!(
            method,
            route,
            status = status.as_u16(),
            remote_ip,
            request_id,
            "request answered"
        );
    }
    response
}

/// Whether the request was a successful health check from inside the
/// cluster, which is what the kubelet sends.
///
/// - `remote`: the resolved client address; the router's requests have a
///   forwarded one.
/// - `route`: the route template.
/// - `status`: the answer's status.
fn is_probe(remote: RemoteIP, route: &str, status: StatusCode) -> bool {
    !matches!(remote, RemoteIP::Forwarded(_))
        && status.is_success()
        && HEALTH_ROUTES.contains(&route)
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;

    #[test]
    fn only_a_successful_health_check_from_inside_is_a_probe() {
        let pod = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let (ok, unready) = (StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE);
        for route in HEALTH_ROUTES {
            assert!(is_probe(RemoteIP::Socket(pod), route, ok), "{route}");
            assert!(is_probe(RemoteIP::None, route, ok), "{route}");
            assert!(!is_probe(RemoteIP::Forwarded(pod), route, ok), "{route}");
            assert!(!is_probe(RemoteIP::Socket(pod), route, unready), "{route}");
        }
        for route in ["/api/v1/openapi.json", "/_ping/{id}", "unmatched"] {
            assert!(!is_probe(RemoteIP::Socket(pod), route, ok), "{route}");
        }
    }

    #[test]
    fn the_middleware_is_named_enabled_and_has_no_settings() {
        assert_eq!(RequestLog.name(), "request_log");
        assert!(RequestLog.is_enabled());
        assert_eq!(
            RequestLog.config().expect("JSON"),
            serde_json::json!({}),
            "no settings"
        );
    }
}
