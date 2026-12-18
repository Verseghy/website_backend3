//! `GET /api/admin/posts` and `GET /api/admin/posts/{id}` (parity POS-L01 to
//! POS-L03, SHR-02 to SHR-04; ADR 0007 §4, ADR 0010, ADR 0015 §3).
//!
//! Who may read: `edit posts` and nobody else (`403`), and nobody without a
//! session (`401`). What the list answers: the live posts, drafts included,
//! as `{data, total}`, the latest first, without their bodies, with the date
//! as a calendar day and the index image as a root-relative `/storage`
//! address. The list's trash filter, `trashed=true`, answers the posts in the
//! trash with the same columns and when and by whom each was deleted (ADR 0011
//! §8). The record route answers a live post, and `404` for anything else.
//! `tests/models/posts.rs` covers every sort, `tests/requests/admin_posts_write.rs`
//! the writes and `tests/requests/admin_posts_trash.rs` the trash. Every account
//! and post is invented.

use axum::http::{StatusCode, header::COOKIE};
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
    admin_probe::{account_with, session_token},
    stale_save::unversioned,
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/posts";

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

/// Writes an author, two labels and four posts: the published 1 with every
/// column set, a PDF in its gallery and both labels, of which 6 is in the
/// trash, the undated draft 2 whose images name no files, the trashed 3 and the
/// dated draft 4.
async fn insert_posts(ctx: &AppContext) {
    ctx.db
        .execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (1, 'Őz szakkör'); \
             INSERT INTO posts (id, title, color, description, content, content_text, \
             preview_token, published, featured, author_id, date, index_image, deleted_at) VALUES \
             (1, 'Őszi hír', '#1E88E5', 'Leírás', '<p>Törzs</p>', 'Törzs', 'titkos', true, true, \
              1, '2026-10-23 22:00+00', 'index/0123456789abcdef0123456789abcdef.JPG', NULL), \
             (2, 'Terv', '#FDD835', NULL, NULL, '', 'b', false, false, NULL, NULL, \
              '../uploads/kép.png', NULL), \
             (3, 'Lomtár', '#FDD835', NULL, NULL, '', 'c', false, false, NULL, NULL, NULL, \
              '2026-12-07 08:00+00'), \
             (4, 'Téli terv', '#FDD835', NULL, NULL, '', 'd', false, false, NULL, \
              '2026-11-30 23:00+00', NULL, NULL); \
             UPDATE posts SET images = '[\"b.JPG\", \"régi.pdf\", \"a.png\"]' WHERE id = 1; \
             UPDATE posts SET images = '[\"../a.png\", null, 7, \"\"]' WHERE id = 2; \
             INSERT INTO labels (id, name, color, deleted_at) VALUES \
             (5, 'Hírek', '#123456', NULL), (6, 'Törölt', '#123456', '2026-12-07 08:00+00'); \
             INSERT INTO post_labels (post_id, label_id) VALUES (1, 6), (1, 5), (3, 5)",
        )
        .await
        .expect("the posts");
}

/// The post 1 of [`insert_posts`] as the API answers it.
fn autumn() -> Value {
    json!({
        "id": 1,
        "title": "Őszi hír",
        "description": "Leírás",
        "color": "#1E88E5",
        "index_image": "/storage/posts_images/index/0123456789abcdef0123456789abcdef.JPG",
        // ADR 0015 §3: root-relative addresses, percent-encoded as in
        // public-api.md §2.3, in the stored order with the case kept. A file
        // that is no image stays (parity POS-F02, data-migration.md §6.1).
        "images": [
            "/storage/posts_images/b.JPG",
            "/storage/posts_images/r%C3%A9gi.pdf",
            "/storage/posts_images/a.png",
        ],
        "label_ids": [5, 6],
        "author_id": 1,
        "author_name": "Őz szakkör",
        "featured": true,
        "date": "2026-10-24",
        "published": true,
    })
}

/// An account with `edit posts` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "bejegyzesek@example.test",
        &[],
        &[Permission::EditPosts],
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
async fn edit_posts_may_read_posts_and_nobody_else() {
    with_server(|server, ctx| async move {
        insert_posts(&ctx).await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("iro@example.test", &[Role::Writer][..], &[][..], true),
            ("jog@example.test", &[], &[Permission::EditPosts], true),
            (
                "titkar@example.test",
                &[Role::Secretary],
                &[Permission::PublishPosts, Permission::EditAuthors],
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
                    assert_envelope(&response, StatusCode::FORBIDDEN, "forbidden", &Value::Null);
                }
            }
            let me = get(&server, &ctx, "/api/admin/auth/me", Some(&user)).await;
            let offered = if reads {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "history"
                ])
            } else {
                Value::Null
            };
            assert_eq!(me.json::<Value>()["access"]["posts"], offered, "{email}");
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
async fn the_list_answers_the_live_posts_the_latest_first_without_their_bodies() {
    with_server(|server, ctx| async move {
        insert_posts(&ctx).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        // Exactly the post DTO: no body and no preview token. A stored image
        // that names no file below the media root is no image.
        let draft = |id: i64, title: &str, date: Value| {
            json!({
                "id": id,
                "title": title,
                "description": null,
                "color": "#FDD835",
                "index_image": null,
                "images": [],
                "label_ids": [],
                "author_id": null,
                "author_name": null,
                "featured": false,
                "date": date,
                "published": false,
            })
        };
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "data": [
                    draft(4, "Téli terv", json!("2026-12-01")),
                    autumn(),
                    draft(2, "Terv", Value::Null),
                ],
                "total": 3,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_searches_filters_and_refuses_as_the_contract_says() {
    with_server(|server, ctx| async move {
        insert_posts(&ctx).await;
        let user = editor(&ctx).await;
        for (query, ids) in [
            // The requests the admin's screen writes.
            ("page=1&perPage=25&sort=date&order=DESC", json!([4, 1, 2])),
            (
                "page=1&perPage=25&sort=date&order=DESC&published=false",
                json!([4, 2]),
            ),
            ("published=false&q=teli", json!([4])),
            ("q=OZ+SZAK", json!([1])),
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
            ("sort=preview_token", "invalid_sort", "sort"),
            ("draft=true", "unknown_filter", "draft"),
            ("published=0", "invalid_filter", "published"),
            (
                "published=true&published=false",
                "invalid_filter",
                "published",
            ),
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
async fn the_record_route_answers_a_live_post_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        insert_posts(&ctx).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/1"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(unversioned(response.json::<Value>()), autumn());
        for id in ["3", "5", "0", "-1", "abc", "9007199254740992", "%FF"] {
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
async fn the_trash_filter_lists_the_trashed_posts_with_the_list_s_columns_and_their_deletion() {
    // ADR 0011 §8: „Lomtár” shows what the list shows, and when and by whom.
    with_server(|server, ctx| async move {
        insert_posts(&ctx).await;
        let user = editor(&ctx).await;
        let trashed = json!({
            "id": 3,
            "title": "Lomtár",
            "description": null,
            "color": "#FDD835",
            "index_image": null,
            "images": [],
            "label_ids": [5],
            "author_id": null,
            "author_name": null,
            "featured": false,
            "date": null,
            "published": false,
            // Deleted by nobody that the row names: the system.
            "deleted": {"at": "2026-12-07T08:00:00Z", "by": {"kind": "system"}},
        });
        for (query, rows, total) in [
            ("trashed=true", json!([trashed]), 1),
            ("trashed=true&published=false&q=lomtar", json!([trashed]), 1),
            ("trashed=true&q=oszi", json!([]), 0),
            ("trashed=true&id=1", json!([]), 0),
            ("trashed=true&page=2", json!([]), 1),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            assert_eq!(
                unversioned(response.json::<Value>()),
                json!({"data": rows, "total": total}),
                "{query}"
            );
        }
        // The live list has no `deleted` member, and no trashed post.
        let live = get(&server, &ctx, LIST, Some(&user)).await.json::<Value>();
        let rows = live["data"].as_array().expect("rows");
        assert_eq!(live["total"], json!(3));
        assert!(
            rows.iter().all(|row| row.get("deleted").is_none()),
            "{live}"
        );
        let refused = get(&server, &ctx, &format!("{LIST}?trashed=yes"), Some(&user)).await;
        assert_envelope(
            &refused,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_filter",
            &json!("trashed"),
        );
    })
    .await;
}
