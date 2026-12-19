//! `GET /api/admin/dishes` and `GET /api/admin/dishes/{id}` (parity DSH-01,
//! DSH-03, SHR-02 to SHR-04; ADR 0007 §4, ADR 0018 §4, ADR 0020).
//!
//! Who may read: `edit canteens`, which the secretary and admin roles hold;
//! nobody else (`403`), not even `edit menu` or a writer, and nobody without
//! a session (`401`). What the list answers: the live dishes as
//! `{data, total}`, by name in the Hungarian alphabet, dishes of one name the
//! newer first; the search box over the name; the list contract's refusals.
//! The record route answers a live dish, and `404` for anything else; the
//! two paths answer `405` to every other method.
//! `tests/models/dishes.rs` covers every sort, `admin_dishes_write.rs`
//! the writes and `admin_dishes_trash.rs` the trash. Every account and dish
//! is invented.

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
const LIST: &str = "/api/admin/dishes";

/// Writes the dishes of the tests, each with its own last change: a name
/// twice in one course (DSH-03), a `c…` and a `cs…` name (ADR 0020), and
/// dish 6 in the trash.
async fn insert_dishes(ctx: &AppContext) {
    ctx.db
        .execute_unprepared(
            "INSERT INTO dishes (id, name, course, created_at, updated_at, deleted_at) VALUES \
             (1, 'Gulyásleves', 0, '2026-12-01 08:00+00', '2026-12-01 08:00+00', NULL), \
             (2, 'Rántott sajt', 1, '2026-12-02 08:00+00', '2026-12-02 08:00+00', NULL), \
             (3, 'Csirkepaprikás', 1, '2026-12-03 08:00+00', '2026-12-03 08:00+00', NULL), \
             (4, 'Palacsinta', 2, '2026-12-04 08:00+00', '2026-12-04 08:00+00', NULL), \
             (5, 'Gulyásleves', 0, '2026-12-05 08:00+00', '2026-12-05 08:00+00', NULL), \
             (6, 'Almaleves', 0, '2026-12-06 08:00+00', '2026-12-06 08:00+00', \
              '2026-12-07 08:00+00'), \
             (7, 'Cukkinifőzelék', 1, '2026-12-07 08:00+00', '2026-12-07 08:00+00', NULL)",
        )
        .await
        .expect("the dishes");
}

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

/// Asserts the admin error envelope of `code` on `field`, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    assert_eq!(response.status_code(), status, "{code}");
    assert_eq!(response.header("cache-control"), "no-store", "{code}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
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

#[tokio::test]
async fn edit_canteens_may_read_the_dishes_and_nobody_else() {
    // ADR 0007 §4: `edit canteens` covers the dishes and the days.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("admin@example.test", &[Role::Admin][..], &[][..], true),
            ("titkar@example.test", &[Role::Secretary], &[], true),
            ("menza@example.test", &[], &[Permission::EditCanteens], true),
            ("menu@example.test", &[], &[Permission::EditMenu], false),
            (
                "esemeny@example.test",
                &[],
                &[Permission::EditEvents],
                false,
            ),
            (
                "iro@example.test",
                &[Role::Writer, Role::Supervisor],
                &[],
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
            assert_eq!(me.json::<Value>()["access"]["dishes"], offered, "{email}");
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
async fn the_list_answers_the_live_dishes_by_name_in_the_hungarian_alphabet() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let body = response.json::<Value>();
        assert_eq!(body["total"], json!(6));
        let rows = body["data"].as_array().expect("data is a list");
        // `cu…` before `cs…`, which the byte order puts the other way round;
        // the two of one name the newer first; the trashed one left out.
        assert_eq!(
            rows.iter().map(|row| row["id"].clone()).collect::<Vec<_>>(),
            [7, 3, 5, 1, 4, 2].map(|id| json!(id))
        );
        // Exactly the dish DTO.
        assert_eq!(
            rows[1],
            json!({
                "id": 3,
                "name": "Csirkepaprikás",
                "course": "main_dish",
                "version": "2026-12-03T08:00:00Z",
            })
        );
        assert_eq!(
            rows.iter()
                .map(|row| row["course"].clone())
                .collect::<Vec<_>>(),
            [
                "main_dish",
                "main_dish",
                "soup",
                "soup",
                "dessert",
                "main_dish"
            ]
            .map(|course| json!(course))
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_searches_sorts_and_refuses_as_the_contract_says() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        for (query, ids) in [
            // The requests the admin's screen writes.
            (
                "page=1&perPage=25&sort=name&order=ASC",
                json!([7, 3, 5, 1, 4, 2]),
            ),
            (
                "page=1&perPage=25&sort=name&order=DESC",
                json!([2, 4, 5, 1, 3, 7]),
            ),
            (
                "page=1&perPage=25&sort=course&order=ASC",
                json!([5, 1, 7, 3, 2, 4]),
            ),
            (
                "page=1&perPage=25&sort=id&order=DESC",
                json!([7, 5, 4, 3, 2, 1]),
            ),
            ("q=GULYAS", json!([5, 1])),
            ("q=leves", json!([5, 1])),
            ("q=f%C5%91zel%C3%A9k", json!([7])),
            ("perPage=10&page=2", json!([])),
            ("perPage=100&id=6&id=2&id=99", json!([2])),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            let body = response.json::<Value>();
            let rows = body["data"].as_array().expect("data is a list");
            let answered: Vec<&Value> = rows.iter().map(|row| &row["id"]).collect();
            assert_eq!(json!(answered), ids, "{query}");
        }
        for (query, code, field) in [
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=updated_at", "invalid_sort", "sort"),
            ("course=0", "unknown_filter", "course"),
            // Only `trashed=true` is the trash filter.
            ("trashed=false", "invalid_filter", "trashed"),
            ("id=abc", "invalid_filter", "id"),
            ("q=a%00b", "search.invalid_term", "q"),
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
async fn the_record_route_answers_a_live_dish_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/4"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            response.json::<Value>(),
            json!({
                "id": 4,
                "name": "Palacsinta",
                "course": "dessert",
                "version": "2026-12-04T08:00:00Z",
            })
        );
        for id in ["6", "8", "0", "-1", "palacsinta", "9007199254740992", "%FF"] {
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
    // `admin_dishes_trash.rs`'s.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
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
