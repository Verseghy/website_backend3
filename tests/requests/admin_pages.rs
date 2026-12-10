//! `GET /api/admin/pages` and `GET /api/admin/pages/{id}` (parity PAGE-01,
//! SHR-02 to SHR-04; ADR 0007 §4, ADR 0018 §2.5).
//!
//! Who may read: `edit pages`, or `edit menu` for the menu form's picker;
//! nobody else (`403`), and nobody without a session (`401`). What the list
//! answers: the live pages, hidden ones included, as `{data, total}`, the
//! newest first, without their bodies, with their public addresses. The
//! record route answers a live page, and `404` for anything else.
//! `tests/models/pages.rs` covers every sort, and `admin_pages_write.rs` the
//! writes and the history. Every account and page is invented.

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
const LIST: &str = "/api/admin/pages";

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

/// Writes three pages: the published 1 with every column set, the hidden 2
/// and the trashed 3.
async fn insert_pages(ctx: &AppContext) {
    ctx.db
        .execute_unprepared(
            "INSERT INTO pages (id, title, slug, internal_note, content, seo_description, \
             published, updated_at, deleted_at) VALUES \
             (1, 'Őszi menza', 'menza', 'nyitva', '<p>Törzs</p>', 'Leírás', true, \
              '2026-10-24 12:05+00', NULL), \
             (2, 'Terv', 'terv', NULL, '', NULL, false, '2026-12-01 08:00:00.25+00', NULL), \
             (3, 'Lomtár', 'lomtar', NULL, '', NULL, true, '2026-12-01 08:00+00', \
              '2026-12-07 08:00+00')",
        )
        .await
        .expect("the pages");
}

/// The page 1 of [`insert_pages`] as the API answers it.
fn canteen() -> Value {
    json!({
        "id": 1,
        "title": "Őszi menza",
        "slug": "menza",
        "internal_note": "nyitva",
        "seo_description": "Leírás",
        "published": true,
        "public_url": "http://localhost/information/menza",
        "version": "2026-10-24T12:05:00Z",
        "updated_at": "2026-10-24T12:05:00Z",
    })
}

/// An account with `edit pages` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "oldalak@example.test",
        &[],
        &[Permission::EditPages],
        |_| {},
    )
    .await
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
async fn edit_pages_or_edit_menu_may_read_pages_and_nobody_else() {
    // ADR 0007 §4. The access map offers the screens to `edit pages` only:
    // the picker of `edit menu` is no screen (research: DECISIONS R35
    // (D153)).
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads, screens) in [
            (
                "admin@example.test",
                &[Role::Admin][..],
                &[][..],
                true,
                true,
            ),
            (
                "oldal@example.test",
                &[],
                &[Permission::EditPages],
                true,
                true,
            ),
            (
                "menu@example.test",
                &[],
                &[Permission::EditMenu],
                true,
                false,
            ),
            (
                "iro@example.test",
                &[Role::Writer, Role::Supervisor],
                &[],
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
                json!(["list", "show", "create", "edit", "history"])
            } else {
                Value::Null
            };
            assert_eq!(me.json::<Value>()["access"]["pages"], offered, "{email}");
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
async fn the_list_answers_the_live_pages_the_newest_first_without_their_bodies() {
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        // Exactly the page DTO.
        assert_eq!(
            response.json::<Value>(),
            json!({
                "data": [
                    {
                        "id": 2,
                        "title": "Terv",
                        "slug": "terv",
                        "internal_note": null,
                        "seo_description": null,
                        "published": false,
                        // A hidden page has its address too; the admin
                        // offers it only for a published one.
                        "public_url": "http://localhost/information/terv",
                        "version": "2026-12-01T08:00:00.250Z",
                        "updated_at": "2026-12-01T08:00:00.250Z",
                    },
                    canteen(),
                ],
                "total": 2,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_searches_filters_and_refuses_as_the_contract_says() {
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        for (query, ids) in [
            // The requests the admin's screen writes.
            ("page=1&perPage=25&sort=id&order=DESC", json!([2, 1])),
            (
                "page=1&perPage=25&sort=id&order=DESC&published=false",
                json!([2]),
            ),
            ("page=1&perPage=25&sort=title&order=ASC", json!([1, 2])),
            ("published=true&q=OSZI", json!([1])),
            ("q=nyitva", json!([1])),
            ("q=lomtar", json!([])),
            ("perPage=100&id=3&id=2", json!([2])),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            let body = response.json::<Value>();
            let rows = body["data"].as_array().expect("data is a list");
            let answered: Vec<&Value> = rows.iter().map(|row| &row["id"]).collect();
            assert_eq!(json!(answered), ids, "{query}");
            assert_eq!(body["total"], json!(rows.len()), "{query}");
        }
        for (query, code, field) in [
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=content", "invalid_sort", "sort"),
            ("hidden=true", "unknown_filter", "hidden"),
            ("published=", "invalid_filter", "published"),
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
async fn the_record_route_answers_a_live_page_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/1"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(response.json::<Value>(), canteen());
        for id in ["3", "4", "0", "-1", "menza", "9007199254740992", "%FF"] {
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
async fn pages_have_no_delete_route_yet() {
    // The trash comes with its own slice, which refuses the delete of a page
    // that a live menu item links (ADR 0018 §2.5).
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let token = session_token(&ctx, &editor(&ctx).await, SessionScope::Admin);
        for (method, path) in [
            (Method::DELETE, format!("{LIST}/1")),
            (Method::PATCH, format!("{LIST}/1")),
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
        for path in [
            format!("{LIST}/1/restore"),
            format!("{LIST}/1/purge"),
            format!("{LIST}/1/clone"),
        ] {
            let response = server
                .post(&path)
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .add_header("origin", ADMIN_ORIGIN)
                .await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{path}");
        }
    })
    .await;
}
