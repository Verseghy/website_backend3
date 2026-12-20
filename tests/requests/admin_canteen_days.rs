//! `GET /api/admin/canteen-days` and `GET /api/admin/canteen-days/{id}`
//! (parity CAN-01, SHR-02, SHR-03; ADR 0005 §3, ADR 0007 §4, ADR 0010, ADR
//! 0018 §4.6).
//!
//! Who may read: `edit canteens`, the secretary's permission; nobody else
//! (`403`), and nobody without a session (`401`). What the list answers: live
//! days only, by date, the latest first, as `{data, total}`, each with its
//! date as the calendar day `YYYY-MM-DD` of the stored Budapest midnight, in
//! summer time and in winter time, the day of the week of that date, its
//! dishes by course, the ids of its dishes in slot order, which the
//! single-day form loads, and its version. The list has no search. The record
//! route answers a live day, and `404` for anything else; the two paths
//! answer `405` to every other method. The create and the edit of the
//! single-day form are `admin_canteen_days_write.rs`'s, and the trash
//! `admin_canteen_days_trash.rs`'s. Every account, day and dish is invented.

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
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/canteen-days";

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

/// Runs `sql`, which writes the test's days and dishes.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The SQL value of the Budapest midnight that starts `date`, a
/// `YYYY-MM-DD` day.
fn midnight(date: &str) -> String {
    format!("TIMESTAMP '{date} 00:00' AT TIME ZONE 'Europe/Budapest'")
}

/// An account with `edit canteens` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "menza@example.test",
        &[],
        &[Permission::EditCanteens],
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
async fn edit_canteens_may_read_canteen_days_and_nobody_else() {
    // ADR 0007 §2, §4: the secretary and the admin hold `edit canteens`;
    // the content roles do not.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO canteen_days (id, date) VALUES (1, {})",
                midnight("2026-09-01")
            ),
        )
        .await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("titkar@example.test", &[Role::Secretary][..], &[][..], true),
            ("admin@example.test", &[Role::Admin], &[], true),
            (
                "menzanap@example.test",
                &[],
                &[Permission::EditCanteens],
                true,
            ),
            ("iro@example.test", &[Role::Writer], &[], false),
            ("felugyelo@example.test", &[Role::Supervisor], &[], false),
            (
                "esemenyek@example.test",
                &[],
                &[Permission::EditEvents, Permission::EditColleagues],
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
            // The permanent delete needs the `admin` role (ADR 0007 §2,
            // ADR 0011 §6).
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
            let access = &me.json::<Value>()["access"];
            assert_eq!(access["canteen_days"], offered, "{email}");
            // The access map names the table, never the route's hyphen.
            assert_eq!(access["canteen-days"], Value::Null, "{email}");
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
async fn the_list_answers_live_days_by_date_with_their_weekday_and_dishes_by_course() {
    // ADR 0010: a stored Budapest midnight goes out as its calendar day, in
    // summer time (22:00 UTC the day before) and in winter time (23:00 UTC);
    // ADR 0018 §4.6: the date, the weekday and the dishes labelled by
    // course, soups first and two of one course in their slot order. Day 2's
    // main dishes stand in slots 0 and 2 with the higher id first, so an
    // answer that ordered them by id would put them the other way round.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO dishes (id, name, course) VALUES \
             (10, 'Rakott krumpli', 1), (11, 'Zöldborsóleves', 0), \
             (12, 'Lencsefőzelék', 1), (13, 'Palacsinta', 2), (14, 'Húsleves', 0), \
             (15, 'Túrós csusza', 1); \
             INSERT INTO canteen_days (id, date, deleted_at, updated_at) VALUES \
             (1, '2026-08-31 22:00:00+00', NULL, '2026-12-01 08:00:00+00'), \
             (2, '2026-12-13 23:00:00+00', NULL, '2026-12-02 08:00:00.123456+00'), \
             (3, '2026-10-23 22:00:00+00', NULL, '2026-12-03 08:00:00+00'), \
             (4, '2027-01-03 23:00:00+00', TIMESTAMPTZ '2026-12-11 08:00:00+00', \
             '2026-12-04 08:00:00+00'); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 13, 0), (1, 15, 1), (1, 14, 2), \
             (2, 12, 0), (2, 11, 1), (2, 10, 2), \
             (3, 14, 0), (3, 15, 1), \
             (4, 11, 0), (4, 10, 1)",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_page(&response, &[2, 3, 1], 3, "the default order");
        // Exactly the canteen day DTO.
        assert_eq!(
            response.json::<Value>()["data"],
            json!([
                {
                    "id": 2,
                    "date": "2026-12-14",
                    "weekday": "monday",
                    "dishes": [
                        {"id": 11, "name": "Zöldborsóleves", "course": "soup"},
                        {"id": 12, "name": "Lencsefőzelék", "course": "main_dish"},
                        {"id": 10, "name": "Rakott krumpli", "course": "main_dish"},
                    ],
                    // The slots, as the form loads them.
                    "dish_ids": [12, 11, 10],
                    "version": "2026-12-02T08:00:00.123456Z",
                },
                {
                    "id": 3,
                    "date": "2026-10-24",
                    "weekday": "saturday",
                    "dishes": [
                        {"id": 14, "name": "Húsleves", "course": "soup"},
                        {"id": 15, "name": "Túrós csusza", "course": "main_dish"},
                    ],
                    "dish_ids": [14, 15],
                    "version": "2026-12-03T08:00:00Z",
                },
                {
                    "id": 1,
                    "date": "2026-09-01",
                    "weekday": "tuesday",
                    "dishes": [
                        {"id": 14, "name": "Húsleves", "course": "soup"},
                        {"id": 15, "name": "Túrós csusza", "course": "main_dish"},
                        {"id": 13, "name": "Palacsinta", "course": "dessert"},
                    ],
                    "dish_ids": [13, 15, 14],
                    "version": "2026-12-01T08:00:00Z",
                },
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn a_stored_day_that_cannot_be_sent_is_a_server_error() {
    // A date that is no Budapest midnight and a course outside the three,
    // which the tables' checks refuse, are defects in the stored data:
    // reported, never guessed at. The test lifts the checks in its own
    // database to store them.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "ALTER TABLE canteen_days DROP CONSTRAINT canteen_days_date_budapest_midnight; \
             ALTER TABLE dishes DROP CONSTRAINT dishes_course_known; \
             INSERT INTO dishes (id, name, course) VALUES (10, 'Gulyásleves', 0), (11, 'Rejtély', 7); \
             INSERT INTO canteen_days (id, date) VALUES \
             (1, '2026-08-31 22:00:00+00'), (2, '2026-09-02 12:00:00+00'), \
             (3, '2026-09-02 22:00:00+00'); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 10, 0), (3, 10, 0), (3, 11, 1)",
        )
        .await;
        let user = editor(&ctx).await;
        for path in [LIST.to_owned(), format!("{LIST}/2"), format!("{LIST}/3")] {
            let response = get(&server, &ctx, &path, Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{path}"
            );
            // Why it failed goes to the log, never to the client.
            assert_eq!(
                response.json::<Value>(),
                json!({"error": "internal_server_error", "description": "Internal Server Error"}),
                "{path}"
            );
            let body = response.text();
            assert!(
                !body.contains("canteen day") && !body.contains("course"),
                "{path}: {body}"
            );
        }
        let response = get(&server, &ctx, &format!("{LIST}/1"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn the_list_pages_sorts_and_filters_as_the_contract_says() {
    with_server(|server, ctx| async move {
        // 30 days, one a day, whose date order is the reverse of their id
        // order, so that only the date sort orders them by date.
        write(
            &ctx,
            "INSERT INTO canteen_days (id, date) \
             SELECT id, (DATE '2026-10-31' - id)::timestamp AT TIME ZONE 'Europe/Budapest' \
             FROM generate_series(1, 30) AS id",
        )
        .await;
        let user = editor(&ctx).await;
        let ids: Vec<i64> = (1..=30).collect();
        let earliest_first: Vec<i64> = (1..=30).rev().collect();
        for (query, rows, total) in [
            // The requests the admin's screen writes: the latest date first.
            ("page=1&perPage=25&sort=date&order=DESC", &ids[..25], 30),
            ("page=2&perPage=25&sort=date&order=DESC", &ids[25..], 30),
            (
                "page=1&perPage=100&sort=date&order=ASC",
                &earliest_first,
                30,
            ),
            ("page=1&perPage=100&sort=id&order=DESC", &earliest_first, 30),
            ("page=1&perPage=100&sort=id&order=ASC", &ids, 30),
            ("perPage=10&page=3", &ids[20..], 30),
            ("perPage=10&page=4", &[], 30),
            // getMany.
            ("perPage=100&id=12&id=3&id=999", &[3, 12], 2),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_page(&response, rows, total, query);
        }
        for (query, code, field) in [
            ("page=0", "invalid_page", "page"),
            ("perPage=20", "invalid_per_page", "perPage"),
            // The weekday and the dishes are not columns of the table.
            ("sort=weekday", "invalid_sort", "sort"),
            ("sort=dishes", "invalid_sort", "sort"),
            ("sort=created_at", "invalid_sort", "sort"),
            ("order=desc", "invalid_order", "order"),
            // No search: a day has no text column (recipe 11 step 1).
            ("q=leves", "unknown_filter", "q"),
            ("date=2026-10-01", "unknown_filter", "date"),
            ("week=2026-W40", "unknown_filter", "week"),
            // Only `trashed=true` is the trash filter.
            ("trashed=false", "invalid_filter", "trashed"),
            ("id=abc", "invalid_filter", "id"),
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
async fn the_record_route_answers_a_live_day_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO dishes (id, name, course) VALUES \
                 (10, 'Gulyásleves', 0), (11, 'Palacsinta', 2); \
                 INSERT INTO canteen_days (id, date, deleted_at, updated_at) VALUES \
                 (5, {}, NULL, TIMESTAMPTZ '2026-12-05 09:30:00+00'), \
                 (6, {}, TIMESTAMPTZ '2026-12-11 08:00:00+00', DEFAULT); \
                 INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
                 (5, 11, 0), (5, 10, 1), (6, 10, 0)",
                midnight("2027-01-04"),
                midnight("2027-01-05"),
            ),
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/5"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            response.json::<Value>(),
            json!({
                "id": 5,
                "date": "2027-01-04",
                "weekday": "monday",
                "dishes": [
                    {"id": 10, "name": "Gulyásleves", "course": "soup"},
                    {"id": 11, "name": "Palacsinta", "course": "dessert"},
                ],
                "dish_ids": [11, 10],
                "version": "2026-12-05T09:30:00Z",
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
    // and trash; axum answers 405 to every other. The trash routes are
    // `admin_canteen_days_trash.rs`'s.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO canteen_days (id, date) VALUES (1, {})",
                midnight("2026-09-01")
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
