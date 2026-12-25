//! What the log holds of a search in the admin (`backend3::controllers::logger`;
//! ADR 0141, which amends ADR 0023 §9), through the whole middleware stack
//! and Loco's own JSON log format.
//!
//! What an editor types into the search box of a list, or into the dish
//! picker, is on no line, in no spelling and at no log level: not when the
//! search is answered, with or without a warning about a stored row, not when
//! it is refused and not when it fails. Every route under `/api/admin` shows
//! its path with `redacted` in the place of the query, which a test holds to
//! Loco's route table, so that a new list is covered without being named
//! here. So does the address of an admin screen, in which ra-core keeps the
//! search of a list. The database driver writes a statement with
//! placeholders. `super::public_search_log` has the same tests for the public
//! search. Every value is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    app::App,
    controllers::{admin::routes, metrics::Metrics, row_warnings::RowWarnings},
    domain::{
        api_path::{ApiFamily, api_family},
        authz::Role,
    },
    models::users::Model as User,
};
use loco_rs::{
    app::{AppContext, Hooks},
    logger::LogLevel,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use sea_orm::{ConnectOptions, Database};
use serde_json::json;
use url::form_urlencoded;

use super::{
    admin_authors_write::{LIST, write},
    public_search_log::{
        TERM, assert_request_lines, assert_search_statement, holds_the_term,
        lines_without_the_term, logged_uri,
    },
    public_search_share::POOL,
    request_log::Log,
};
use crate::support::{
    admin_probe::{account_with, probe_server},
    sample_path,
    trash::call,
    with_app, with_server,
};

/// The type-ahead of the dish picker.
const PICKER: &str = "/api/admin/dishes/picker";

/// The listing of a folder of the media library, whose `path` is a name that
/// somebody typed.
const MEDIA: &str = "/api/admin/media";

/// The searches of the tests: a route, and the rest of a query that it
/// answers.
const SEARCHES: [(&str, &str); 2] = [(LIST, "perPage=10&sort=name"), (PICKER, "course=soup")];

/// [`TERM`] as `encodeURIComponent` writes it, but for the few signs that it
/// leaves.
fn percent() -> String {
    utf8_percent_encode(TERM, NON_ALPHANUMERIC).to_string()
}

/// The addresses of a search of `route` for [`TERM`] that it answers, each in
/// another spelling.
///
/// - `route`: a route of [`SEARCHES`].
/// - `rest`: the rest of the query.
fn spellings(route: &str, rest: &str) -> Vec<String> {
    let percent = percent();
    let form: String = form_urlencoded::byte_serialize(TERM.as_bytes()).collect();
    assert!(form.contains('+') && percent.contains("%20"), "{form}");
    let addresses = vec![
        format!("{route}?{rest}&q={form}"),
        format!("{route}?q={percent}&{rest}"),
        format!("{route}?q={}&{rest}", percent.to_lowercase()),
        // The name encoded.
        format!("{route}?%71={percent}&{rest}"),
        // A trailing slash is trimmed before the routing (DEC-10).
        format!("{route}/?q={percent}&{rest}"),
    ];
    for address in &addresses {
        assert!(holds_the_term(address), "{address}");
    }
    addresses
}

/// An account that may use every list.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// Writes the author and the dish that a search for [`TERM`] finds. The
/// author's image names no file, so an answer with it logs a warning.
async fn insert_found(ctx: &AppContext) {
    for sql in [
        format!("INSERT INTO authors (id, name, image) VALUES (1, '{TERM}', '../uploads/kep.png')"),
        format!("INSERT INTO dishes (id, name, course) VALUES (1, '{TERM}', 0)"),
    ] {
        write(ctx, &sql).await;
    }
}

/// Sends every spelling of every one of [`SEARCHES`] at the level of
/// production and at `trace`, and asserts that each is answered with `status`
/// and that no line and no metric holds the term. A search that is answered
/// finds the row of [`insert_found`], and the list logs its warning; one that
/// fails has the framework's line and the error's own.
async fn assert_no_term(server: &TestServer, ctx: &AppContext, user: &User, status: StatusCode) {
    for (route, rest) in SEARCHES {
        for address in spellings(route, rest) {
            for level in [LogLevel::Info, LogLevel::Trace] {
                let context = format!("{status} at {level}: {address}");
                // A warning about a row is logged once per process.
                ctx.shared_store.insert(RowWarnings::new(1));
                let (log, guard) = Log::capture_at(&level);
                let response = call(server, ctx, Method::GET, &address, Some(user)).await;
                drop(guard);
                assert_eq!(response.status_code(), status, "{context}");

                let lines = lines_without_the_term(&log, route, &context);
                assert_request_lines(&lines, route, status, &context);
                let in_span = |text: &str| {
                    lines
                        .iter()
                        .filter(|line| logged_uri(line).is_some())
                        .any(|line| line["level"] == text || line["fields"]["message"] == text)
                };
                if status.is_success() {
                    assert!(holds_the_term(&response.text()), "{context}: found");
                    assert_eq!(in_span("WARN"), route == LIST, "{context}: {lines:?}");
                } else {
                    assert!(in_span("controller_error"), "{context}: {lines:?}");
                }
            }
        }
    }
    let metrics = ctx.shared_store.get::<Metrics>().expect("the metrics");
    let exposition = metrics.render().expect("render the registry");
    assert!(!holds_the_term(&exposition), "{exposition}");
    assert!(exposition.contains(LIST), "the route's template");
}

#[tokio::test]
async fn no_line_of_an_answered_or_a_failed_search_in_the_admin_holds_its_term() {
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        insert_found(&ctx).await;
        assert_no_term(&server, &ctx, &user, StatusCode::OK).await;

        // The searches' own statements fail.
        for table in ["authors", "dishes"] {
            write(&ctx, &format!("DROP TABLE {table} CASCADE")).await;
        }
        assert_no_term(&server, &ctx, &user, StatusCode::INTERNAL_SERVER_ERROR).await;

        // The database is gone, so the guard fails before the handler.
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_no_term(&server, &ctx, &user, StatusCode::INTERNAL_SERVER_ERROR).await;
    })
    .await;
}

#[tokio::test]
async fn a_refused_search_in_the_admin_logs_no_term_either() {
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let percent = percent();
        for (route, rest) in SEARCHES {
            for query in [
                // Names are compared exactly, and `;` separates nothing.
                format!("{rest}&Q={percent}"),
                format!("{rest};q={percent}"),
                // Twice, too long, as another parameter, and without a name.
                format!("{rest}&q={percent}&q={percent}"),
                format!("{rest}&q={}", percent.repeat(6)),
                format!("sort={percent}&q=x"),
                percent.clone(),
            ] {
                let context = format!("{route}?{query}");
                let (log, guard) = Log::capture_at(&LogLevel::Trace);
                let response = call(&server, &ctx, Method::GET, &context, Some(&user)).await;
                drop(guard);
                assert_eq!(
                    response.status_code(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "{context}"
                );
                let lines = lines_without_the_term(&log, route, &context);
                assert!(
                    lines.iter().any(|line| logged_uri(line).is_some()),
                    "{context}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn every_admin_route_of_the_route_table_logs_its_path_without_the_query() {
    // Loco's own table (`cargo loco routes`), so a new list with a search box
    // is covered here on the day it is added, and no route can be left out.
    // The requests have no session: the address is the same with one, and
    // nothing is written.
    with_server(|server, ctx| async move {
        let routes: Vec<_> = App::routes(&ctx)
            .collect()
            .into_iter()
            .filter(|route| api_family(&route.uri) == Some(ApiFamily::Admin))
            .collect();
        for known in [LIST, PICKER, MEDIA] {
            assert!(routes.iter().any(|route| route.uri == known), "{known}");
        }
        let percent = percent();
        for route in routes {
            let path = sample_path(&route.uri);
            assert!(!route.actions.is_empty(), "{path}");
            for method in route.actions {
                let context = format!("{method} {path}");
                let address = format!("{path}?q={percent}&path={percent}");
                let (log, guard) = Log::capture_at(&LogLevel::Trace);
                let response = call(&server, &ctx, method, &address, None).await;
                drop(guard);
                let lines = lines_without_the_term(&log, &path, &context);
                assert_request_lines(&lines, &route.uri, response.status_code(), &context);
                assert!(
                    lines.iter().any(|line| logged_uri(line).is_some()),
                    "{context}: {lines:?}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_address_of_an_admin_screen_is_logged_without_its_search() {
    // ra-core keeps the state of a list in the address of its screen, and a
    // browser asks the server for that address on a reload, from a bookmark
    // or by a link that somebody sent.
    with_server(|server, _ctx| async move {
        let filter = json!({ "q": TERM }).to_string();
        let filter = utf8_percent_encode(&filter, NON_ALPHANUMERIC);
        let query = format!("displayedFilters=%7B%7D&filter={filter}&page=2");
        for (path, route, logged) in [
            ("/admin/authors", "/admin/{*path}", "/admin/authors"),
            ("/admin/authors/", "/admin/{*path}", "/admin/authors"),
            ("/admin", "/admin", "/admin"),
            ("/admin/", "/admin", "/admin"),
        ] {
            let address = format!("{path}?{query}");
            assert!(holds_the_term(&address), "{address}");
            let (log, guard) = Log::capture_at(&LogLevel::Trace);
            let response = server.get(&address).await;
            drop(guard);
            assert_eq!(response.status_code(), StatusCode::OK, "{address}");
            let lines = lines_without_the_term(&log, logged, &address);
            assert_request_lines(&lines, route, StatusCode::OK, &address);
            assert!(
                lines.iter().any(|line| logged_uri(line).is_some()),
                "{address}: {lines:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_admin_address_that_no_list_answers_leaves_no_term_in_production() {
    with_server(|server, ctx| async move {
        let percent = percent();
        for (method, path, route, status) in [
            // The route is the list's, whatever the method.
            (Method::PATCH, LIST, LIST, StatusCode::METHOD_NOT_ALLOWED),
            (
                Method::GET,
                "/api/admin/nincs-ilyen",
                "unmatched",
                StatusCode::NOT_FOUND,
            ),
        ] {
            let address = format!("{path}?q={percent}");
            for level in [LogLevel::Info, LogLevel::Trace] {
                let context = format!("{method} {address} at {level}");
                let (log, guard) = Log::capture_at(&level);
                let response = call(&server, &ctx, method.clone(), &address, None).await;
                drop(guard);
                assert_eq!(response.status_code(), status, "{context}");
                if status == StatusCode::NOT_FOUND && matches!(level, LogLevel::Trace) {
                    // No route, so the address stays as it was sent, on the
                    // framework's lines below the level of production.
                    let lines = log.take();
                    let kept: Vec<_> = lines
                        .iter()
                        .filter(|(_, line)| logged_uri(line) == Some(&json!(address)))
                        .collect();
                    assert!(!kept.is_empty(), "{context}: {lines:?}");
                    for (text, line) in kept {
                        let level = line["level"].as_str().expect("a level");
                        assert!(["DEBUG", "TRACE"].contains(&level), "{context}: {text}");
                    }
                } else {
                    let lines = lines_without_the_term(&log, path, &context);
                    assert_request_lines(&lines, route, status, &context);
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_database_driver_logs_an_admin_search_with_a_placeholder_for_its_term() {
    with_app(|_router, ctx| async move {
        let user = admin(&ctx).await;
        // As `database.enable_logging` opens the pool (loco-rs 1.4.0
        // `src/db/connect.rs`), which only development can turn on.
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(POOL).sqlx_logging(true);
        let pool = Database::connect(options).await.expect("a second pool");
        let mut logging = ctx.clone();
        logging.db = pool.clone();
        let server = probe_server(&logging, routes::routes());
        let mut searched = Vec::new();
        for (route, rest) in SEARCHES {
            let address = format!("{route}?q={}&{rest}", percent());
            let (log, guard) = Log::capture_at(&LogLevel::Trace);
            let response = call(&server, &logging, Method::GET, &address, Some(&user)).await;
            drop(guard);
            searched.push((route, response.status_code(), log));
        }
        // Before anything can fail: the test's database is dropped only when
        // no pool uses it.
        drop(server);
        pool.close().await.expect("close the second pool");
        for (route, status, log) in searched {
            assert_eq!(status, StatusCode::OK, "{route}");
            let lines = lines_without_the_term(&log, route, route);
            assert_search_statement(&lines, route);
        }
    })
    .await;
}
