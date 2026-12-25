//! What the log holds of a public search (`backend3::controllers::logger`;
//! ADR 0023 §9, ADR 0130 §5, public-api.md §7.2), through the whole
//! middleware stack and Loco's own JSON log format.
//!
//! A visitor's term is on no line, in no encoding and at no log level: not
//! when the search is answered, not when it is refused with a `503` and not
//! when it fails with a `500`, the two answers that the framework logs inside
//! its request span. The span shows the path with `redacted` in the place of
//! the query, however the address is spelled. The database driver, whose lines
//! `DB_LOGGING` turns on in development, writes the statement with
//! placeholders. The address of another public list stays in the span as it
//! was sent. `super::public_post_preview` has the same tests for a preview
//! token, and `super::admin_search_log` for the admin's searches, with the
//! helpers of this module. Every value is invented.

use std::{num::NonZeroUsize, time::Duration};

use axum::http::StatusCode;
use axum_test::TestServer;
use backend3::{
    controllers::{
        metrics::Metrics,
        v1::posts::{LIST_ROUTE, SEARCH_ROUTE},
    },
    models::search_connections::SearchConnections,
};
use loco_rs::{app::AppContext, logger::LogLevel, model::ModelError};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sea_orm::{ConnectOptions, Database};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    auth_password_hashing::HANG,
    public_search::search_path,
    public_search_share::{POOL, app_on},
    request_log::Log,
};
use crate::support::{public_get, test_server, with_app, with_server};

/// What the visitor searches for: accents, spaces, `&` and `%`, each of which
/// an address writes in another way.
pub(super) const TERM: &str = "Titkos őszi vásár & 50% zsákbamacska";

/// Parts of [`TERM`] in lower case, none of which a line has otherwise. Two
/// are ASCII, so they also show in an encoding that [`holds_the_term`] does
/// not undo.
const PARTS: [&str; 5] = ["titkos", "bamacska", "őszi", "vásár", "50%"];

/// Whether `text` holds a part of [`TERM`], as it is or as an address writes
/// it: percent-encoded, with `+` or `%20` for a space.
pub(super) fn holds_the_term(text: &str) -> bool {
    let spaced = text.replace('+', " ");
    let decoded = percent_decode_str(&spaced).decode_utf8_lossy();
    [text, &*decoded].into_iter().any(|text| {
        let text = text.to_lowercase();
        PARTS.iter().any(|part| text.contains(part))
    })
}

/// The addresses of a search for [`TERM`] that the search answers, each in
/// another spelling.
fn searches() -> Vec<String> {
    // As `encodeURIComponent` does it, but for the few signs that it leaves.
    let percent = utf8_percent_encode(TERM, NON_ALPHANUMERIC).to_string();
    let form = search_path(TERM, "");
    assert!(form.contains('+') && percent.contains("%20"), "{form}");
    let addresses = vec![
        form,
        format!("{SEARCH_ROUTE}?q={percent}"),
        format!("{SEARCH_ROUTE}?q={}", percent.to_lowercase()),
        // The name encoded, and the term behind another parameter, repeated
        // and beside a token.
        format!("{SEARCH_ROUTE}?%71={percent}"),
        format!("{SEARCH_ROUTE}?limit=5&q={percent}&q={percent}&token={percent}"),
        // A trailing slash is trimmed before the routing (DEC-10).
        format!("{SEARCH_ROUTE}/?q={percent}"),
    ];
    for address in &addresses {
        assert!(holds_the_term(address), "{address}");
    }
    addresses
}

/// The lines that `log` captured, each checked to hold nothing of [`TERM`],
/// and to show `path` with `redacted` as its query in every span of Loco's
/// logger.
///
/// - `path`: the path that the request was sent to, without a trailing slash.
/// - `context`: the request, for the failure message.
pub(super) fn lines_without_the_term(log: &Log, path: &str, context: &str) -> Vec<Value> {
    let lines = log.take();
    for (text, line) in &lines {
        assert!(!holds_the_term(text), "{context}: {text}");
        if let Some(uri) = logged_uri(line) {
            assert_eq!(uri, &json!(format!("{path}?redacted")), "{context}: {text}");
        }
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

/// Asserts what the lines of one request say besides: the last is the request
/// log's, with `route`, and an answer of 500 and above, and no other, has one
/// line of the framework, in its span, with the status and the time.
///
/// - `lines`: the lines, from [`lines_without_the_term`].
/// - `route`: the template of the route that answered.
/// - `status`: the status of the answer.
/// - `context`: the request, for the failure message.
pub(super) fn assert_request_lines(
    lines: &[Value],
    route: &str,
    status: StatusCode,
    context: &str,
) {
    let answered = lines.last().expect("the line of the request log");
    assert_eq!(answered["fields"]["message"], "request answered");
    assert_eq!(answered["fields"]["route"], route, "{context}");
    let failures: Vec<&Value> = lines
        .iter()
        .filter(|line| line["target"] == "tower_http::trace::on_failure")
        .collect();
    if status.is_server_error() {
        let [failure] = failures[..] else {
            panic!("{context}: one line of the framework expected: {lines:?}");
        };
        let fields = &failure["fields"];
        assert_eq!(fields["message"], "response failed", "{context}");
        assert_eq!(
            fields["classification"],
            json!(format!("Status code: {status}")),
            "{context}"
        );
        assert!(fields["latency"].is_string(), "{context}: {fields}");
        assert!(logged_uri(failure).is_some(), "{context}: {failure}");
    } else {
        assert!(failures.is_empty(), "{context}: {failures:?}");
    }
}

/// The address in the span of Loco's logger, on a line that has the span.
pub(super) fn logged_uri(line: &Value) -> Option<&Value> {
    line["spans"]
        .as_array()?
        .iter()
        .find(|span| span["name"] == "http-request")
        .map(|span| &span["http.uri"])
}

/// Asserts that `lines` have the database driver's line about a search, whose
/// statement has a placeholder for the term.
///
/// - `lines`: the lines, from [`lines_without_the_term`], which found no term.
/// - `context`: the request, for the failure message.
pub(super) fn assert_search_statement(lines: &[Value], context: &str) {
    let statements: Vec<&Value> = lines
        .iter()
        .filter(|line| line["target"] == "sqlx::query")
        .map(|line| &line["fields"]["db.statement"])
        .collect();
    assert!(
        statements.iter().any(|sql| sql
            .as_str()
            .is_some_and(|sql| sql.contains("unaccent") && sql.contains("$1"))),
        "{context}: {lines:?}"
    );
}

/// Sends every one of [`searches`] at the level of production and at `trace`,
/// and asserts that each is answered with `status` and that no line, no answer
/// and no metric holds the term. Answers of 500 and above must have the
/// framework's line, with the path, the status and the time.
async fn assert_no_term(server: &TestServer, ctx: &AppContext, status: StatusCode) {
    for address in searches() {
        for level in [LogLevel::Info, LogLevel::Trace] {
            let context = format!("{status} at {level}: {address}");
            let (log, guard) = Log::capture_at(&level);
            let response = public_get(server, &address).await;
            drop(guard);
            assert_eq!(response.status_code(), status, "{context}");
            assert!(!holds_the_term(&response.text()), "{context}");

            let lines = lines_without_the_term(&log, SEARCH_ROUTE, &context);
            assert_request_lines(&lines, SEARCH_ROUTE, status, &context);
            if matches!(level, LogLevel::Trace) {
                // The framework's lines about every request, in the span.
                assert!(lines.iter().any(|line| logged_uri(line).is_some()));
            }
        }
    }
    let metrics = ctx.shared_store.get::<Metrics>().expect("the metrics");
    let exposition = metrics.render().expect("render the registry");
    assert!(!holds_the_term(&exposition), "{exposition}");
    assert!(exposition.contains(SEARCH_ROUTE), "the route's template");
}

#[tokio::test]
async fn no_line_of_an_answered_a_refused_or_a_failed_search_holds_its_term() {
    with_server(|server, ctx| async move {
        assert_no_term(&server, &ctx, StatusCode::OK).await;

        // Another search has the only place, so each is refused at once.
        let connections = SearchConnections::new(NonZeroUsize::MIN, Duration::from_millis(5));
        ctx.shared_store.insert(connections.clone());
        let (started, has_started) = oneshot::channel();
        let (release, released) = oneshot::channel::<()>();
        let held = connections.read(async move {
            started.send(()).expect("the test waits");
            released.await.map_err(ModelError::wrap)
        });
        let (held, ()) = tokio::join!(held, async {
            has_started.await.expect("the other search started");
            assert_no_term(&server, &ctx, StatusCode::SERVICE_UNAVAILABLE).await;
            release.send(()).expect("the other search still runs");
        });
        assert_eq!(held.expect("no error"), Ok(()));

        // The database is gone.
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_no_term(&server, &ctx, StatusCode::INTERNAL_SERVER_ERROR).await;
    })
    .await;
}

#[tokio::test]
async fn a_search_that_is_refused_for_a_parameter_logs_no_term_either() {
    with_server(|server, _ctx| async move {
        let percent = utf8_percent_encode(TERM, NON_ALPHANUMERIC).to_string();
        for query in [
            // `;` separates nothing, and names are compared exactly (§2.1).
            format!("limit=5;q={percent}"),
            format!("Q={percent}"),
            format!("before={percent}&q=x"),
            format!("q={}", percent.repeat(6)),
            percent.clone(),
        ] {
            let (log, guard) = Log::capture_at(&LogLevel::Trace);
            let response = public_get(&server, &format!("{SEARCH_ROUTE}?{query}")).await;
            drop(guard);
            assert_eq!(response.status_code(), StatusCode::BAD_REQUEST, "{query}");
            let lines = lines_without_the_term(&log, SEARCH_ROUTE, &query);
            assert!(lines.iter().any(|line| logged_uri(line).is_some()));
        }
    })
    .await;
}

#[tokio::test]
async fn the_address_of_another_list_stays_in_the_span() {
    with_server(|server, _ctx| async move {
        let address = format!("{LIST_ROUTE}?limit=5&featured=true");
        let (log, guard) = Log::capture_at(&LogLevel::Trace);
        let response = public_get(&server, &address).await;
        drop(guard);
        assert_eq!(response.status_code(), StatusCode::OK);
        let lines = log.take();
        let logged: Vec<&Value> = lines
            .iter()
            .filter_map(|(_, line)| logged_uri(line))
            .collect();
        assert!(!logged.is_empty(), "{lines:?}");
        assert!(
            logged.iter().all(|uri| **uri == json!(address)),
            "{logged:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn the_database_driver_logs_a_search_with_a_placeholder_for_its_term() {
    with_app(|_router, ctx| async move {
        // As `database.enable_logging` opens the pool (loco-rs 1.4.0
        // `src/db/connect.rs`), which only development can turn on.
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(POOL).sqlx_logging(true);
        let pool = Database::connect(options).await.expect("a second pool");
        let (router, _) = app_on(&ctx, &pool, POOL, HANG);
        let server = test_server(router);
        let mut searched = Vec::new();
        for level in [LogLevel::Info, LogLevel::Trace] {
            let (log, guard) = Log::capture_at(&level);
            let response = public_get(&server, &search_path(TERM, "")).await;
            drop(guard);
            searched.push((response.status_code(), log));
        }
        // Before anything can fail: the test's database is dropped only when
        // no pool uses it.
        pool.close().await.expect("close the second pool");
        for (status, log) in searched {
            assert_eq!(status, StatusCode::OK);
            let context = "a search with a logged statement";
            let lines = lines_without_the_term(&log, SEARCH_ROUTE, context);
            assert_search_statement(&lines, context);
        }
    })
    .await;
}
