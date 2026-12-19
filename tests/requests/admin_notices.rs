//! `GET /api/admin/notices` and `GET /api/admin/notices/{id}` (parity NEW-01,
//! SHR-02 to SHR-04; ADR 0005 §3, ADR 0007 §4, ADR 0010, ADR 0019 §5, ADR
//! 0020 §3 and §4).
//!
//! Who may read: `edit notices`, which in release 1 only the `admin` role
//! holds, and an account it is granted to; nobody else (`403`), and nobody
//! without a session (`401`). What the list answers: live notices only,
//! newest first, as `{data, total}`, searched by message and link, with the
//! priority's code and the end of the visibility as the Europe/Budapest
//! wall time of the stored instant, as an event's times, whatever offset
//! wrote it, sorted by the instant; a stored end that has no wall time of
//! that form is a server error, never rounded. The record route answers a
//! live notice, and `404` for anything else; each answer carries the
//! notice's version (ADR 0064). The writes are `admin_notices_write.rs`'s,
//! and the trash is `admin_notices_trash.rs`'s; every other method of the
//! two paths is `405`. Every account and notice is invented.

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
const LIST: &str = "/api/admin/notices";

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

/// Runs `sql`, which writes the test's notices.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// An account with `edit notices` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "ertesitesek@example.test",
        &[],
        &[Permission::EditNotices],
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
async fn edit_notices_may_read_notices_and_nobody_else() {
    // ADR 0007 §2, §4: in release 1 only the admin holds `edit notices`; the
    // other roles do not. The permanent delete is the `admin` role's alone
    // (ADR 0011 §6).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO notices (id, message, priority) VALUES (1, 'Zárva', 'low')",
        )
        .await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("admin@example.test", &[Role::Admin][..], &[][..], true),
            (
                "ertesites@example.test",
                &[],
                &[Permission::EditNotices],
                true,
            ),
            (
                "titkar-ertesites@example.test",
                &[Role::Secretary],
                &[Permission::EditNotices],
                true,
            ),
            ("titkar@example.test", &[Role::Secretary], &[], false),
            ("iro@example.test", &[Role::Writer], &[], false),
            ("felugyelo@example.test", &[Role::Supervisor], &[], false),
            (
                "esemenyek@example.test",
                &[],
                &[Permission::EditEvents, Permission::EditSiteSettings],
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
            assert_eq!(me.json::<Value>()["access"]["notices"], offered, "{email}");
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
async fn the_list_answers_live_notices_newest_first_with_budapest_wall_times() {
    // ADR 0010, as ADR 0097 §3 amends its "Wire formats": the end goes out
    // as the Budapest wall time of the stored instant, as an event's start
    // and end, whatever offset wrote it (research: DECISIONS R62 (D279)).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO notices \
             (id, message, link, priority, visible_until, deleted_at) VALUES \
             (1, 'Nyári szünet', '/pages/szunet', 'medium', \
              '2026-07-01 08:00:00+02', NULL), \
             (2, 'Holnap zárva', NULL, 'high', NULL, NULL), \
             (3, 'Felvételi', 'https://example.org/felveteli', 'low', \
              '2026-12-24 12:00:00+01', NULL), \
             (4, 'Lomtár próba', NULL, 'low', NULL, \
              TIMESTAMPTZ '2026-12-18 08:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_page(&response, &[3, 2, 1], 3, "the default order");
        // Exactly the notice DTO.
        assert_eq!(
            unversioned(response.json::<Value>())["data"],
            json!([
                {
                    "id": 3,
                    "message": "Felvételi",
                    "link": "https://example.org/felveteli",
                    "priority": "low",
                    "visible_until": "2026-12-24 12:00:00",
                },
                {
                    "id": 2,
                    "message": "Holnap zárva",
                    "link": null,
                    "priority": "high",
                    "visible_until": null,
                },
                {
                    "id": 1,
                    "message": "Nyári szünet",
                    "link": "/pages/szunet",
                    "priority": "medium",
                    "visible_until": "2026-07-01 08:00:00",
                },
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_pages_sorts_filters_and_searches_as_the_contract_says() {
    with_server(|server, ctx| async move {
        // 30 notices whose message, link and end orders are their id order;
        // every third has a link with „kirandulas”, every fifth a message
        // with „Őszi”, and the others have no link and no end.
        write(
            &ctx,
            "INSERT INTO notices (id, message, link, priority, visible_until) \
             SELECT id, \
                    CASE WHEN id % 5 = 0 THEN 'Őszi ' ELSE '' END \
                        || 'Próba ' || lpad(id::text, 2, '0'), \
                    CASE WHEN id % 3 = 0 THEN '/kirandulas-' || lpad(id::text, 2, '0') END, \
                    'low', \
                    CASE WHEN id % 3 = 0 \
                        THEN TIMESTAMPTZ '2026-09-01 06:00+00' + id * interval '1 day' END \
             FROM generate_series(1, 30) AS id",
        )
        .await;
        let user = editor(&ctx).await;
        let ids: Vec<i64> = (1..=30).collect();
        let newest_first: Vec<i64> = (1..=30).rev().collect();
        let threes: Vec<i64> = newest_first
            .iter()
            .copied()
            .filter(|id| id % 3 == 0)
            .collect();
        let fives: Vec<i64> = newest_first
            .iter()
            .copied()
            .filter(|id| id % 5 == 0)
            .collect();
        // „Őszi …” comes before „Próba …”: „Ő” is a letter of its own
        // between „O” and „P” in the Hungarian alphabet (ADR 0020 §4).
        let by_message: Vec<i64> = ids
            .iter()
            .filter(|&id| id % 5 == 0)
            .chain(ids.iter().filter(|&id| id % 5 != 0))
            .copied()
            .collect();
        // By the link, or the end, then the notices without one.
        let by_link: Vec<i64> = ids
            .iter()
            .filter(|&id| id % 3 == 0)
            .chain(newest_first.iter().filter(|&id| id % 3 != 0))
            .copied()
            .collect();
        let at_limit = format!("q={}", "x".repeat(200));
        let too_long = format!("q={}", "x".repeat(201));
        for (query, rows, total) in [
            // The requests the admin's screen writes.
            (
                "page=1&perPage=25&sort=id&order=DESC",
                &newest_first[..25],
                30,
            ),
            (
                "page=2&perPage=25&sort=id&order=DESC",
                &newest_first[25..],
                30,
            ),
            ("page=1&perPage=100&sort=message&order=ASC", &by_message, 30),
            ("page=1&perPage=100&sort=link&order=ASC", &by_link, 30),
            (
                "page=1&perPage=100&sort=visible_until&order=ASC",
                &by_link,
                30,
            ),
            ("perPage=10&page=3", &newest_first[20..], 30),
            // getMany, and the search box over the message and the link.
            ("perPage=100&id=12&id=3&id=999", &[12, 3], 2),
            ("q=proba+07", &[7], 1),
            ("q=KIRANDULAS", &threes, 10),
            ("q=oszi", &fives, 6),
            ("q=%25", &[], 0),
            (at_limit.as_str(), &[], 0),
            ("perPage=50&q=", &newest_first, 30),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_page(&response, rows, total, query);
        }
        for (query, code, field) in [
            ("page=0", "invalid_page", "page"),
            ("perPage=20", "invalid_per_page", "perPage"),
            // The priority's codes would sort as words, so it is no sort.
            ("sort=priority", "invalid_sort", "sort"),
            ("sort=visibleUntil", "invalid_sort", "sort"),
            ("order=desc", "invalid_order", "order"),
            ("priority=high", "unknown_filter", "priority"),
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
async fn an_end_in_the_repeated_autumn_hour_goes_out_as_its_wall_time_and_sorts_by_instant() {
    // 02:00 to 02:59:59 shows twice on 2026-10-25: first in summer time,
    // +02:00, then in winter time, +01:00. The wire sends the wall time of
    // each stored instant, and the sort goes by the instant, which differs
    // from the order of the wall times, as the events' list does.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO notices (id, message, link, priority, visible_until) VALUES \
             (1, 'Téli időszámítás', NULL, 'low', '2026-10-25 01:15:00+00'), \
             (2, 'Nyári időszámítás', NULL, 'low', '2026-10-25 00:30:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(
            &server,
            &ctx,
            &format!("{LIST}?page=1&perPage=25&sort=visible_until&order=ASC"),
            Some(&user),
        )
        .await;
        assert_page(&response, &[2, 1], 2, "by the instant");
        let ends: Vec<Value> = response.json::<Value>()["data"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["visible_until"].clone())
            .collect();
        assert_eq!(
            ends,
            [json!("2026-10-25 02:30:00"), json!("2026-10-25 02:15:00")]
        );
    })
    .await;
}

#[tokio::test]
async fn a_stored_end_without_a_wall_time_is_a_server_error_never_rounded() {
    // A fraction of a second, and an instant whose Budapest year is 10000:
    // no write path stores either, so each is a defect in the stored data,
    // reported and never rounded (dtos::shared::EventWallTime), on every
    // route that sends a notice's end: the list, the trash's list, the
    // record and a revision's fields. Notice 1 is sound, but its revision 1
    // holds such an end in its snapshot.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO notices (id, message, priority, visible_until, deleted_at) VALUES \
             (1, 'Rendben', 'low', '2026-12-24 11:00:00+00', NULL), \
             (2, 'Törtmásodperc', 'high', '2026-12-24 11:00:00.5+00', NULL), \
             (3, 'Tízezredik év', 'medium', '9999-12-31 23:30:00+00', NULL), \
             (4, 'Lomtár', 'low', '2026-12-24 11:00:00.5+00', \
              TIMESTAMPTZ '2026-12-18 08:00:00+00'); \
             INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
              schema_version, snapshot) VALUES ('notices', 1, 1, 'update', 1, \
              '{\"message\": \"Rendben\", \"link\": null, \"priority\": \"low\", \
              \"visible_until\": \"2026-12-24T11:00:00.5Z\"}')",
        )
        .await;
        let user = editor(&ctx).await;
        let paths = [
            format!("{LIST}?id=2"),
            format!("{LIST}?id=3"),
            format!("{LIST}/2"),
            format!("{LIST}/3"),
            format!("{LIST}?trashed=true"),
            format!("{LIST}/1/revisions/1"),
        ];
        for path in &paths {
            let response = get(&server, &ctx, path, Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{path}"
            );
            // Why it failed goes to the log, never to the client: the
            // handler's message names the notice and the column, so only
            // Loco's generic body may reach the client.
            assert_eq!(
                response.json::<Value>(),
                json!({"error": "internal_server_error", "description": "Internal Server Error"}),
                "{path}"
            );
            let body = response.text();
            assert!(
                !body.contains("visible_until") && !body.contains("notice "),
                "{path}: {body}"
            );
        }
        // The sound notice still answers, with its whole-second end.
        let response = get(&server, &ctx, &format!("{LIST}/1"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>()["visible_until"],
            json!("2026-12-24 12:00:00")
        );
        let response = get(&server, &ctx, &format!("{LIST}?id=1"), Some(&user)).await;
        assert_page(&response, &[1], 1, "the sound notice alone");
    })
    .await;
}

#[tokio::test]
async fn the_record_route_answers_a_live_notice_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO notices \
             (id, message, link, priority, visible_until, deleted_at) VALUES \
             (5, 'Nyílt nap', '/pages/nyilt-nap', 'high', '2026-11-20 17:00:00+01', NULL), \
             (6, 'Lomtár próba', NULL, 'low', NULL, TIMESTAMPTZ '2026-12-18 08:00:00+00')",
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
                "message": "Nyílt nap",
                "link": "/pages/nyilt-nap",
                "priority": "high",
                "visible_until": "2026-11-20 17:00:00",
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
            "INSERT INTO notices (id, message, priority) VALUES (1, 'Zárva', 'low')",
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
