//! `GET /api/admin/authors` and `GET /api/admin/authors/{id}` (parity
//! AUT-01, SHR-02 to SHR-04; ADR 0007 §4, ADR 0015 §3, ADR 0020 §3 and §4).
//!
//! Who may read: `edit authors`, or `edit posts` for the post form's picker;
//! nobody else (`403`), and nobody without a session (`401`). What the list
//! answers: live authors only, by name in the Hungarian alphabet, as
//! `{data, total}`, searched by name and description, with the image as a
//! root-relative `/storage` address. The record route answers a live author,
//! and `404` for anything else. Every account and author is invented.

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
const LIST: &str = "/api/admin/authors";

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

/// Runs `sql`, which writes the test's authors.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// An account with `edit authors` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "szerzok@example.test",
        &[],
        &[Permission::EditAuthors],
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
async fn edit_authors_or_edit_posts_may_read_authors_and_nobody_else() {
    // ADR 0007 §4. The access map offers the screens to `edit authors` only:
    // the picker of `edit posts` is no screen (research: DECISIONS R35
    // (D153)).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO authors (id, name) VALUES (1, 'Alma szakkör')",
        )
        .await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads, screens) in [
            ("iro@example.test", &[Role::Writer][..], &[][..], true, true),
            (
                "szerzo@example.test",
                &[],
                &[Permission::EditAuthors],
                true,
                true,
            ),
            (
                "bejegyzes@example.test",
                &[],
                &[Permission::EditPosts],
                true,
                false,
            ),
            (
                "cimke@example.test",
                &[Role::Secretary],
                &[Permission::EditLabels],
                false,
                false,
            ),
            ("senki@example.test", &[], &[], false, false),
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
            let offered = if screens {
                json!(["list", "show"])
            } else {
                Value::Null
            };
            assert_eq!(me.json::<Value>()["access"]["authors"], offered, "{email}");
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
async fn the_list_answers_live_authors_in_hungarian_order_with_their_fields() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO authors (id, name, description, image, deleted_at) VALUES \
             (1, 'Zsák', NULL, NULL, NULL), \
             (2, 'Zúgó', 'Diákok', '0123456789abcdef0123456789abcdef.JPG', NULL), \
             (3, 'Ábra', NULL, '../uploads/kép.png', NULL), \
             (4, 'Lomtár', NULL, NULL, TIMESTAMPTZ '2026-12-07 08:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_page(&response, &[3, 2, 1], 3, "the default order");
        // Exactly the author DTO. A stored image that names no file below
        // the media root is no image.
        assert_eq!(
            response.json::<Value>()["data"],
            json!([
                {"id": 3, "name": "Ábra", "description": null, "image": null},
                {
                    "id": 2,
                    "name": "Zúgó",
                    "description": "Diákok",
                    "image": "/storage/authors_images/0123456789abcdef0123456789abcdef.JPG",
                },
                {"id": 1, "name": "Zsák", "description": null, "image": null},
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_pages_sorts_filters_and_searches_as_the_contract_says() {
    with_server(|server, ctx| async move {
        // 30 authors whose name order is their id order; every third has a
        // description, and 10, 20 and 30 an image.
        write(
            &ctx,
            "INSERT INTO authors (id, name, description, image) \
             SELECT id, 'Próba ' || lpad(id::text, 2, '0'), \
                    CASE WHEN id % 3 = 0 THEN 'Öregdiákok' END, \
                    CASE WHEN id % 10 = 0 THEN id || '.png' END \
             FROM generate_series(1, 30) AS id",
        )
        .await;
        let user = editor(&ctx).await;
        let all: Vec<i64> = (1..=30).collect();
        let reversed: Vec<i64> = (1..=30).rev().collect();
        let threes: Vec<i64> = (1..=30).filter(|id| id % 3 == 0).collect();
        // Ties go to the higher id, and NULL comes last.
        let by_description: Vec<i64> = reversed
            .iter()
            .filter(|&id| id % 3 == 0)
            .chain(reversed.iter().filter(|&id| id % 3 != 0))
            .copied()
            .collect();
        // By the stored file name, then the authors without an image.
        let by_image: Vec<i64> = [10, 20, 30]
            .into_iter()
            .chain(reversed.iter().filter(|&id| id % 10 != 0).copied())
            .collect();
        for (query, ids, total) in [
            // The requests the admin's screen writes.
            ("page=1&perPage=25&sort=name&order=ASC", &all[..25], 30),
            ("page=2&perPage=25&sort=name&order=ASC", &all[25..], 30),
            (
                "page=1&perPage=100&sort=description&order=ASC",
                &by_description,
                30,
            ),
            ("page=1&perPage=100&sort=image&order=ASC", &by_image, 30),
            ("perPage=50&sort=name&order=DESC", &reversed, 30),
            // The post form's getMany and its search.
            ("perPage=100&id=12&id=3&id=999", &[3, 12], 2),
            ("q=proba+07", &[7], 1),
            ("q=OREGDIAK", &threes, 10),
            ("q=%25", &[], 0),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_page(&response, ids, total, query);
        }
        for (query, code, field) in [
            ("page=0", "invalid_page", "page"),
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=created_at", "invalid_sort", "sort"),
            ("order=asc", "invalid_order", "order"),
            ("description=x", "unknown_filter", "description"),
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
async fn the_record_route_answers_a_live_author_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO authors (id, name, description, deleted_at) VALUES \
             (5, 'Alma szakkör', 'Diákok', NULL), \
             (6, 'Lomtár', NULL, TIMESTAMPTZ '2026-12-07 08:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/5"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            response.json::<Value>(),
            json!({"id": 5, "name": "Alma szakkör", "description": "Diákok", "image": null})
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
async fn authors_have_no_write_route_yet() {
    with_server(|server, ctx| async move {
        let token = session_token(&ctx, &editor(&ctx).await, SessionScope::Admin);
        for (method, path) in [
            (Method::POST, LIST.to_owned()),
            (Method::PUT, format!("{LIST}/1")),
            (Method::DELETE, format!("{LIST}/1")),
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
