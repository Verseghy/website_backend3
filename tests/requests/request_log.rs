//! The request log (`backend3::controllers::request_log`; ADR 0023 §2, §9),
//! through the whole middleware stack and Loco's own JSON log format at the
//! `info` level, as production writes it.
//!
//! One line per request names the client address that the router appended to
//! `X-Forwarded-For`, also after values of the client's own, and nothing that
//! the client chose. An error inside a request carries the address too. The
//! kubelet's successful probes leave no line. The client addresses come from
//! the documentation ranges of RFC 5737 and RFC 3849.

use std::{
    io,
    sync::{Arc, Mutex},
};

use axum::http::{Method, StatusCode};
use backend3::{app::App, controllers::request_log::RequestLog};
use loco_rs::{
    boot::list_middlewares,
    logger::{Format, LogLevel, init_env_filter, init_layer},
};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};
use tracing::subscriber::{DefaultGuard, set_default};
use tracing_subscriber::{layer::SubscriberExt, registry};

use crate::support::{header_text, with_app, with_server};

/// A chain as the router passes it on: two values that the client sent, then
/// the address that the router saw.
const CHAIN: &str = "198.51.100.1, 192.0.2.99, 203.0.113.9";
/// The last value of [`CHAIN`].
const CLIENT: &str = "203.0.113.9";

/// The log output of this thread, for the tests that read what a request
/// or a model logged.
#[derive(Clone, Default)]
pub(crate) struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log").write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Log {
    /// Captures what Loco's subscriber writes in production, until the guard
    /// drops. The test server answers on the test's own thread.
    pub(crate) fn capture() -> (Self, DefaultGuard) {
        Self::capture_at(&LogLevel::Info)
    }

    /// [`Log::capture`] at `level`, another than production's.
    pub(crate) fn capture_at(level: &LogLevel) -> (Self, DefaultGuard) {
        let log = Self::default();
        let writer = log.clone();
        let subscriber = registry()
            .with(init_layer(move || writer.clone(), &Format::Json, false))
            .with(init_env_filter::<App>(None, level));
        (log, set_default(subscriber))
    }

    /// Takes the lines written so far, each with its parsed form.
    pub(crate) fn take(&self) -> Vec<(String, Value)> {
        let bytes = std::mem::take(&mut *self.0.lock().expect("the log"));
        let text = String::from_utf8(bytes).expect("UTF-8");
        text.lines()
            .map(|line| (line.to_owned(), serde_json::from_str(line).expect(line)))
            .collect()
    }
}

#[tokio::test]
async fn a_request_through_the_router_logs_the_address_the_router_saw() {
    with_server(|server, _ctx| async move {
        let (log, _guard) = Log::capture();
        for (method, path, route, status) in [
            (Method::HEAD, "/_ping", "/_ping", 200),
            (
                Method::GET,
                "/api/v1/openapi.json",
                "/api/v1/openapi.json",
                200,
            ),
            (
                Method::GET,
                "/api/v1/openapi.json?token=titkos-token",
                "/api/v1/openapi.json",
                200,
            ),
            (Method::GET, "/titkos-token?titkos-token", "unmatched", 404),
        ] {
            let response = server
                .method(method.clone(), path)
                .add_header("x-forwarded-for", CHAIN)
                .add_header("user-agent", "titkos-token")
                .await;
            assert_eq!(response.status_code().as_u16(), status, "{path}");
            let lines = log.take();
            let [(text, line)] = &lines[..] else {
                panic!("{path}: one line expected, got {lines:?}");
            };
            assert_eq!(line["level"], "INFO", "{text}");
            assert_eq!(
                line["fields"],
                json!({
                    "message": "request answered",
                    "method": method.as_str(),
                    "route": route,
                    "status": status,
                    "remote_ip": CLIENT,
                    "request_id": header_text(&response, &"x-request-id".parse().expect("a name")),
                }),
                "{text}"
            );
            // No span either: Loco's holds the query and the user agent.
            assert!(!text.contains("titkos-token"), "{text}");
            assert!(!text.contains("198.51.100.1"), "{text}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_rightmost_value_counts_across_header_lines_and_in_either_family() {
    with_server(|server, _ctx| async move {
        let (log, _guard) = Log::capture();
        for (last, logged) in [
            ("203.0.113.9", "203.0.113.9"),
            // The address in full, not its /64; IPv4 in its own form.
            ("2001:db8:0:7::9", "2001:db8:0:7::9"),
            ("::ffff:203.0.113.9", "203.0.113.9"),
        ] {
            server
                .get("/_ping")
                .add_header("x-forwarded-for", "198.51.100.1")
                .add_header("x-forwarded-for", last)
                .await
                .assert_status_ok();
            let lines = log.take();
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert_eq!(lines[0].1["fields"]["remote_ip"], logged, "{lines:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_probe_leaves_no_line_and_any_other_direct_request_does() {
    with_server(|server, _ctx| async move {
        let (log, _guard) = Log::capture();
        for path in ["/_ping", "/_health", "/_readiness"] {
            server.get(path).await.assert_status_ok();
            assert_eq!(log.take(), [], "{path}");
        }
        server.get("/api/v1/openapi.json").await.assert_status_ok();
        let lines = log.take();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].1["fields"]["route"], "/api/v1/openapi.json");
    })
    .await;
}

#[tokio::test]
async fn an_error_inside_a_request_carries_the_client_address() {
    with_server(|server, ctx| async move {
        let sql = "DROP TABLE login_throttle_accounts";
        ctx.db.execute_unprepared(sql).await.expect(sql);
        let (log, _guard) = Log::capture();
        let response = server
            .post("/api/admin/auth/login")
            .add_header("x-forwarded-for", CHAIN)
            .json(&json!({ "email": "nincs@example.test", "password": "rossz" }))
            .await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);

        let lines = log.take();
        let errors: Vec<_> = lines
            .iter()
            .filter(|(_, line)| line["level"] == "ERROR")
            .collect();
        assert!(!errors.is_empty(), "{lines:?}");
        for (text, line) in errors {
            let client = json!({ "name": "client", "remote_ip": CLIENT });
            assert_eq!(line["spans"][0], client, "{text}");
            assert_eq!(line["spans"][1]["name"], "http-request", "{text}");
        }
        let (text, answered) = lines.last().expect("a line");
        assert_eq!(answered["fields"]["status"], 500, "{text}");
        assert_eq!(answered["fields"]["remote_ip"], CLIENT, "{text}");
    })
    .await;
}

#[tokio::test]
async fn the_request_log_sits_between_loco_s_logger_and_the_values_it_reads() {
    with_app(|_router, ctx| async move {
        // Innermost first, as in tests/requests/public_caching.rs.
        let stack = list_middlewares::<App>(&ctx);
        let names: Vec<&str> = stack.iter().map(|layer| layer.id.as_str()).collect();
        let logger = names.iter().position(|name| *name == "logger");
        let logger = logger.expect("Loco's logger middleware");
        assert_eq!(
            names.get(logger..logger + 4),
            Some(&["logger", RequestLog::NAME, "request_id", "remote_ip"][..]),
            "{names:?}"
        );
        for layer in &stack[logger..logger + 4] {
            assert!(layer.enabled, "{}", layer.id);
        }
        assert_eq!(
            names.iter().filter(|name| **name == "remote_ip").count(),
            1,
            "moved, not added: {names:?}"
        );
        // ADR 0023 §2: the configured source, which no code replaces.
        let remote_ip = &stack[logger + 3].detail;
        let detail: Value = serde_json::from_str(remote_ip).expect("the settings");
        assert_eq!(detail["source"], "RightmostXForwardedFor", "{detail}");
    })
    .await;
}
