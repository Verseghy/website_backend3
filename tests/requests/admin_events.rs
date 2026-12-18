//! `GET /api/admin/events` and `GET /api/admin/events/{id}` (parity EVT-01,
//! EVT-03, SHR-02 to SHR-04; ADR 0005 §3, ADR 0007 §4, ADR 0010, ADR 0020
//! §3 and §4).
//!
//! Who may read: `edit events`, the secretary's permission; nobody else
//! (`403`), and nobody without a session (`401`). What the list answers: live
//! events only, by start, the latest first, as `{data, total}`, searched by
//! title and description, with the start and the end as the Europe/Budapest
//! wall times `YYYY-MM-DD HH:MM:SS` of the stored instants, in summer time
//! and in winter time, their seconds kept. The record route answers a live
//! event, and `404` for anything else; each answer carries the event's
//! version (ADR 0064). The writes are `admin_events_write.rs`'s, and the
//! trash is `admin_events_trash.rs`'s; every other method of the two paths is
//! `405`. Every account and event is invented.

use axum::http::{Method, StatusCode, header::COOKIE};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    stale_save::unversioned,
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/events";

/// A start and an end in whole seconds, as SQL values. Never `now()`: its
/// fraction of a second has no wall time on the wire, which the API answers
/// as a defect in the stored data (`a_stored_time_without_a_wall_time_...`).
const SEPTEMBER: &str = "'2026-09-01 06:00:00+00', '2026-09-01 08:00:00+00'";

/// `GET path` with a full session of `user`, or without a session.
async fn get(
    server: &TestServer,
    ctx: &AppContext,
    path: &str,
    user: Option<&User>,
) -> TestResponse {
    let request = server.get(path);
    match user {
        Some(user) => {
            let token = session_token(ctx, user, SessionScope::Admin);
            request
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .await
        }
        None => request.await,
    }
}

/// Runs `sql`, which writes the test's events.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// An account with `edit events` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "esemenyek@example.test",
        &[],
        &[Permission::EditEvents],
        |_| {},
    )
    .await
}

/// Asserts a `200` list answer with `ids` in order and `total`, `no-store`.
fn assert_page(response: &TestResponse, ids: &[i64], total: u64, case: &str) {
    assert_eq!(response.status_code(), StatusCode::OK, "{case}");
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    let body = response.json::<Value>();
    let answered: Vec<i64> = body["data"]
        .as_array()
        .expect("data is a list")
        .iter()
        .map(|row| row["id"].as_i64().expect("an id"))
        .collect();
    assert_eq!(answered, ids, "{case}");
    assert_eq!(body["total"], json!(total), "{case}");
}

/// Asserts the admin error envelope of `code` on `field`, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    assert_eq!(response.status_code(), status, "{code}");
    assert_eq!(response.header("cache-control"), "no-store", "{code}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
}

#[tokio::test]
async fn edit_events_may_read_events_and_nobody_else() {
    // ADR 0007 §2, §4: the secretary and the admin hold `edit events`; the
    // content roles do not. The permanent delete is the `admin` role's alone
    // (ADR 0011 §6).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO events (id, title, color, starts_at, ends_at) \
                 VALUES (1, 'Évnyitó', '#1E88E5', {SEPTEMBER})"
            ),
        )
        .await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("titkar@example.test", &[Role::Secretary][..], &[][..], true),
            ("admin@example.test", &[Role::Admin], &[], true),
            ("esemeny@example.test", &[], &[Permission::EditEvents], true),
            ("iro@example.test", &[Role::Writer], &[], false),
            ("felugyelo@example.test", &[Role::Supervisor], &[], false),
            (
                "munkatarsak@example.test",
                &[],
                &[Permission::EditColleagues, Permission::EditCanteens],
                false,
            ),
            ("senki@example.test", &[], &[], false),
        ] {
            let user = account_with(&ctx, email, roles, extra, |_| {}).await;
            for path in &paths {
                let response = get(&server, &ctx, path, Some(&user)).await;
                if reads {
                    assert_eq!(response.status_code(), StatusCode::OK, "{email} {path}");
                } else {
                    // Never `[]` and never a 404 (ADR 0007 §5).
                    assert_envelope(&response, StatusCode::FORBIDDEN, "forbidden", &Value::Null);
                }
            }
            let me = get(&server, &ctx, "/api/admin/auth/me", Some(&user)).await;
            let offered = if !reads {
                Value::Null
            } else if roles.contains(&Role::Admin) {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "purge", "history"
                ])
            } else {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "history"
                ])
            };
            assert_eq!(me.json::<Value>()["access"]["events"], offered, "{email}");
        }
        for path in &paths {
            assert_envelope(
                &get(&server, &ctx, path, None).await,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                &Value::Null,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_list_answers_live_events_by_start_with_budapest_wall_times() {
    // ADR 0010: the stored instants go out as the wall times of the
    // school's clocks, `+02:00` in summer and `+01:00` in winter, seconds
    // kept (public-api.md §4: 136 legacy events have picker seconds).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO events \
             (id, title, description, color, starts_at, ends_at, deleted_at) VALUES \
             (1, 'Nyári próba', 'Kirándulás', '#FDD835', \
              '2026-07-01 06:00:00+00', '2026-07-01 21:59:00+00', NULL), \
             (2, 'Téli próba', NULL, '#1e88e5', \
              '2026-11-30 23:00:52+00', '2026-12-01 22:59:00+00', NULL), \
             (3, 'Óraátállítás', NULL, '#43A047', \
              '2026-10-25 00:45:00+00', '2026-10-25 01:15:00+00', NULL), \
             (4, 'Lomtár próba', NULL, '#E53935', \
              '2027-01-01 08:00:00+00', '2027-01-01 09:00:00+00', \
              TIMESTAMPTZ '2026-12-11 08:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_page(&response, &[2, 3, 1], 3, "the default order");
        // Exactly the event DTO. In the repeated autumn hour the end, 02:15
        // winter time, reads earlier than the start, 02:45 summer time.
        assert_eq!(
            unversioned(response.json::<Value>())["data"],
            json!([
                {
                    "id": 2,
                    "title": "Téli próba",
                    "description": null,
                    "color": "#1e88e5",
                    "starts_at": "2026-12-01 00:00:52",
                    "ends_at": "2026-12-01 23:59:00",
                },
                {
                    "id": 3,
                    "title": "Óraátállítás",
                    "description": null,
                    "color": "#43A047",
                    "starts_at": "2026-10-25 02:45:00",
                    "ends_at": "2026-10-25 02:15:00",
                },
                {
                    "id": 1,
                    "title": "Nyári próba",
                    "description": "Kirándulás",
                    "color": "#FDD835",
                    "starts_at": "2026-07-01 08:00:00",
                    "ends_at": "2026-07-01 23:59:00",
                },
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn a_stored_time_without_a_wall_time_is_a_server_error() {
    // A fraction of a second, which no write path stores, is a defect in the
    // stored data: reported, never rounded (dtos::shared::EventWallTime).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES \
             (1, 'Rendben', '#1E88E5', '2026-09-01 06:00:00+00', '2026-09-01 07:00:00+00'), \
             (2, 'Törtmásodperc', '#1E88E5', '2026-09-01 06:00:00.5+00', \
              '2026-09-01 07:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        for path in [LIST.to_owned(), format!("{LIST}/2")] {
            let response = get(&server, &ctx, &path, Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{path}"
            );
            // Why it failed goes to the log, never to the client: the
            // handler's message names the event and the column, so only
            // Loco's generic body may reach the client.
            assert_eq!(
                response.json::<Value>(),
                json!({"error": "internal_server_error", "description": "Internal Server Error"}),
                "{path}"
            );
            let body = response.text();
            assert!(
                !body.contains("starts_at") && !body.contains("event 2"),
                "{path}: {body}"
            );
        }
        let response = get(&server, &ctx, &format!("{LIST}/1"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn the_list_pages_sorts_filters_and_searches_as_the_contract_says() {
    with_server(|server, ctx| async move {
        // 30 events, one a day, whose start order is their id order, each
        // ending a day after its start, so the end order is the id order
        // too; every third has a description, every fifth a title with
        // „Őszi”, and the titles of each kind sort in the id order.
        write(
            &ctx,
            "INSERT INTO events (id, title, description, color, starts_at, ends_at) \
             SELECT id, \
                    CASE WHEN id % 5 = 0 THEN 'Őszi ' ELSE '' END \
                        || 'Próba ' || lpad(id::text, 2, '0'), \
                    CASE WHEN id % 3 = 0 THEN 'Kirándulás ' || lpad(id::text, 2, '0') END, \
                    '#1E88E5', \
                    TIMESTAMPTZ '2026-09-01 06:00+00' + id * interval '1 day', \
                    TIMESTAMPTZ '2026-09-02 06:00+00' + id * interval '1 day' \
             FROM generate_series(1, 30) AS id",
        )
        .await;
        let user = editor(&ctx).await;
        let ids: Vec<i64> = (1..=30).collect();
        let latest_first: Vec<i64> = (1..=30).rev().collect();
        let threes: Vec<i64> = latest_first
            .iter()
            .copied()
            .filter(|id| id % 3 == 0)
            .collect();
        let fives: Vec<i64> = latest_first
            .iter()
            .copied()
            .filter(|id| id % 5 == 0)
            .collect();
        // „Őszi …” comes before „Próba …”: „Ő” is a letter of its own
        // between „O” and „P” in the Hungarian alphabet (ADR 0020 §4).
        let by_title: Vec<i64> = ids
            .iter()
            .filter(|&id| id % 5 == 0)
            .chain(ids.iter().filter(|&id| id % 5 != 0))
            .copied()
            .collect();
        // By the description, then the events without one.
        let by_description: Vec<i64> = ids
            .iter()
            .filter(|&id| id % 3 == 0)
            .chain(latest_first.iter().filter(|&id| id % 3 != 0))
            .copied()
            .collect();
        // ADR 0020 §3: a term of 200 characters is searched, one of 201 is
        // refused.
        let at_limit = format!("q={}", "x".repeat(200));
        let too_long = format!("q={}", "x".repeat(201));
        for (query, rows, total) in [
            // The requests the admin's screen writes.
            (
                "page=1&perPage=25&sort=starts_at&order=DESC",
                &latest_first[..25],
                30,
            ),
            (
                "page=2&perPage=25&sort=starts_at&order=DESC",
                &latest_first[25..],
                30,
            ),
            ("page=1&perPage=100&sort=starts_at&order=ASC", &ids, 30),
            (
                "page=1&perPage=100&sort=ends_at&order=DESC",
                &latest_first,
                30,
            ),
            ("page=1&perPage=100&sort=title&order=ASC", &by_title, 30),
            (
                "page=1&perPage=100&sort=description&order=ASC",
                &by_description,
                30,
            ),
            ("perPage=10&page=3", &latest_first[20..], 30),
            // getMany, and the search box over the title and the description.
            ("perPage=100&id=12&id=3&id=999", &[12, 3], 2),
            ("q=proba+07", &[7], 1),
            ("q=KIRANDULAS", &threes, 10),
            ("q=oszi", &fives, 6),
            ("q=%25", &[], 0),
            (at_limit.as_str(), &[], 0),
            // An empty term, or one of white space only, filters nothing.
            ("perPage=50&q=", &latest_first, 30),
            ("perPage=50&q=+%C2%A0", &latest_first, 30),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_page(&response, rows, total, query);
        }
        for (query, code, field) in [
            ("page=0", "invalid_page", "page"),
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=color", "invalid_sort", "sort"),
            ("sort=startsAt", "invalid_sort", "sort"),
            ("order=desc", "invalid_order", "order"),
            ("month=2026-09", "unknown_filter", "month"),
            // The trash filter takes `true` only (its own tests:
            // `admin_events_trash.rs`).
            ("trashed=false", "invalid_filter", "trashed"),
            ("id=abc", "invalid_filter", "id"),
            ("q=a%00b", "search.invalid_term", "q"),
            (too_long.as_str(), "search.term_too_long", "q"),
        ] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_record_route_answers_a_live_event_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO events \
                 (id, title, description, color, starts_at, ends_at, deleted_at) VALUES \
                 (5, 'Tanévnyitó', 'Az aulában', '#8E24AA', \
                  '2026-09-01 06:00:00+00', '2026-09-01 08:30:00+00', NULL), \
                 (6, 'Lomtár próba', NULL, '#1E88E5', {SEPTEMBER}, \
                  TIMESTAMPTZ '2026-12-11 08:00:00+00')"
            ),
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/5"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": 5,
                "title": "Tanévnyitó",
                "description": "Az aulában",
                "color": "#8E24AA",
                "starts_at": "2026-09-01 08:00:00",
                "ends_at": "2026-09-01 10:30:00",
            })
        );
        for id in ["6", "7", "0", "-5", "abc", "9007199254740992", "%FF"] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}/{id}"), Some(&user)).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn every_other_method_of_the_two_paths_is_405() {
    // The list and the record take only the methods of their reads, writes
    // and trash; axum answers 405 to every other.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO events (id, title, color, starts_at, ends_at) \
                 VALUES (1, 'Évnyitó', '#1E88E5', {SEPTEMBER})"
            ),
        )
        .await;
        let token = session_token(&ctx, &editor(&ctx).await, SessionScope::Admin);
        for (method, path) in [
            (Method::PATCH, format!("{LIST}/1")),
            (Method::PUT, LIST.to_owned()),
            (Method::DELETE, LIST.to_owned()),
            (Method::POST, format!("{LIST}/1")),
        ] {
            let response = server
                .method(method.clone(), &path)
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .add_header("origin", ADMIN_ORIGIN)
                .await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}"
            );
        }
    })
    .await;
}
