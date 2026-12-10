//! A post's address outside the admin, `GET /api/admin/posts/{id}/link`, and a
//! draft's new preview token, `POST /api/admin/posts/{id}/preview-token`
//! (parity POS-H06, POS-H07, MEDIA-03; ADR 0007 §4, §5, ADR 0011 §5, ADR 0018
//! §1.2, §1.5, ADR 0021 §4; public-api.md O-6 as answered, research:
//! DECISIONS R9 (D14)).
//!
//! Who may call them: every account with `edit posts`, writers included, and
//! nobody else (`403 forbidden`) or without a session (`401`), before the
//! handler runs. What they answer, `no-store`: a draft with an author its
//! preview link on `settings.public_site_url`, with the stored token
//! percent-encoded; a draft without an author `url: null`; a published post
//! its public address; `404 not_found` for an id that is not a live post's.
//! The new token: a draft's is replaced, a body is not read, the answer is its
//! new link, the old link names the post no more, and one
//! `preview_link_regenerated` entry records the account and the request id; a
//! published post is `409 post.not_draft` for every account, the publisher's
//! included; a refused request writes nothing, and the read writes nothing at
//! all.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and post is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::post_links::PostLinks,
    domain::{
        authz::{Permission, Role},
        base_url::BaseUrl,
    },
    models::{posts, users::Model as User},
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::admin_posts_write::{
    LIST, granted, history, request_id, send_raw, stored, totals, write, writer,
};
use crate::support::{CLI_PUBLIC_SITE_URL, admin_probe::account_with, trash::call, with_server};

/// `settings.public_site_url` of the test configuration.
const SITE: &str = "http://localhost";

/// The drafts 1 (with the author 7) and 2 (without one), the published post 3
/// and the trashed draft 4. Post 1's legacy token has characters that a query
/// string must encode; the others are plain.
const POSTS: &str = "INSERT INTO authors (id, name) VALUES (7, 'Próba szakkör'); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token, deleted_at) VALUES \
     (1, 'Vázlat', '2026-10-23 22:00+00', '#123456', false, 7, 'index/a.jpg', 'a+b/c d&e', \
      NULL), \
     (2, 'Szerző nélkül', NULL, '#123456', false, NULL, NULL, 'regi2', NULL), \
     (3, 'Megjelent', '2026-10-23 22:00+00', '#123456', true, 7, 'index/a.jpg', 'regi3', NULL), \
     (4, 'Lomtárban', NULL, '#123456', false, 7, NULL, 'regi4', '2026-11-02 08:00+00'); \
     SELECT setval(pg_get_serial_sequence('posts', 'id'), 4)";

/// The ids that name no live post: a trashed one, a missing one, and those
/// that are no id, as for the post's record.
const NOT_LIVE: [&str; 7] = ["4", "5", "0", "-1", "abc", "9007199254740992", "%FF"];

/// The link route of post `id`, as text so that a bad id can be sent.
fn link(id: &str) -> String {
    format!("{LIST}/{id}/link")
}

/// The new token route of post `id`.
fn token(id: &str) -> String {
    format!("{LIST}/{id}/preview-token")
}

/// Asserts a `no-store` answer of `status` with the body `body`.
fn assert_answer(response: &TestResponse, status: StatusCode, body: &Value, case: &str) {
    assert_eq!(
        response.status_code(),
        status,
        "{case}: {}",
        response.text()
    );
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    assert_eq!(&response.json::<Value>(), body, "{case}");
}

/// Asserts the error envelope of `code`, without a field or params, with
/// `status`, `no-store` (ADR 0021 §4).
fn assert_refused(response: &TestResponse, status: StatusCode, code: &str, case: &str) {
    assert_eq!(
        response.status_code(),
        status,
        "{case}: {}",
        response.text()
    );
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{case}: {body}");
    assert_eq!(body["field"], Value::Null, "{case}: {body}");
    assert_eq!(body["params"], json!({}), "{case}: {body}");
}

/// The preview link of post `id` with the encoded token `encoded`.
fn preview(id: i64, encoded: &str) -> Value {
    json!({ "kind": "preview", "url": format!("{SITE}/posts/preview/{id}?token={encoded}") })
}

/// Calls the link route of post `id` as `user`.
async fn read_link(server: &TestServer, ctx: &AppContext, id: &str, user: &User) -> TestResponse {
    call(server, ctx, Method::GET, &link(id), Some(user)).await
}

#[tokio::test]
async fn edit_posts_reads_and_replaces_links_and_nobody_else_gets_past_the_guard() {
    // ADR 0007 §4, §5; ADR 0018 §1.2: writers too.
    with_server(|server, ctx| async move {
        write(&ctx, POSTS).await;
        let allowed = [
            writer(&ctx).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await,
        ];
        for user in &allowed {
            let read = read_link(&server, &ctx, "2", user).await;
            assert_eq!(read.status_code(), StatusCode::OK, "{:?}", user.email);
            let replaced = call(&server, &ctx, Method::POST, &token("2"), Some(user)).await;
            assert_eq!(replaced.status_code(), StatusCode::OK, "{:?}", user.email);
        }

        let before = totals(&ctx).await;
        let token_before = stored(&ctx, 1).await.preview_token;
        let others = [Permission::PublishPosts, Permission::EditAuthors];
        let refused = [
            granted(&ctx, "kozzetetel@example.test", &others).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for (method, path) in [(Method::GET, link("1")), (Method::POST, token("1"))] {
                let response = call(&server, &ctx, method.clone(), &path, user).await;
                let case = format!("{:?} {method} {path}", user.map(|user| &user.email));
                assert_refused(&response, status, code, &case);
            }
        }
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused request writes nothing"
        );
        assert_eq!(stored(&ctx, 1).await.preview_token, token_before);
    })
    .await;
}

#[tokio::test]
async fn the_link_is_the_drafts_preview_or_the_published_posts_address_and_writes_nothing() {
    with_server(|server, ctx| async move {
        write(&ctx, POSTS).await;
        let user = writer(&ctx).await;
        let before = totals(&ctx).await;
        for (id, body) in [
            // ADR 0018 §1.5: the token percent-encoded, a `+` too.
            (1, preview(1, "a%2Bb%2Fc%20d%26e")),
            // D14: no link until the draft has an author.
            (2, json!({ "kind": "preview", "url": null })),
            (
                3,
                json!({ "kind": "public", "url": format!("{SITE}/posts/3") }),
            ),
        ] {
            let response = read_link(&server, &ctx, &id.to_string(), &user).await;
            assert_answer(&response, StatusCode::OK, &body, &id.to_string());
        }
        for id in NOT_LIVE {
            let response = read_link(&server, &ctx, id, &user).await;
            assert_refused(&response, StatusCode::NOT_FOUND, "not_found", id);
        }
        assert_eq!(totals(&ctx).await, before, "a read writes nothing");
    })
    .await;
}

#[tokio::test]
async fn the_link_starts_with_the_configured_public_site() {
    with_server(|server, ctx| async move {
        write(&ctx, POSTS).await;
        let user = writer(&ctx).await;
        let site = format!("{CLI_PUBLIC_SITE_URL}/uj");
        ctx.shared_store.insert(PostLinks {
            public_site_url: BaseUrl::parse(&site).expect("a base URL"),
        });
        let response = read_link(&server, &ctx, "3", &user).await;
        let expected = json!({ "kind": "public", "url": format!("{site}/posts/3") });
        assert_answer(&response, StatusCode::OK, &expected, "public");
        let response = read_link(&server, &ctx, "1", &user).await;
        let expected = json!({
            "kind": "preview",
            "url": format!("{site}/posts/preview/1?token=a%2Bb%2Fc%20d%26e"),
        });
        assert_answer(&response, StatusCode::OK, &expected, "preview");
    })
    .await;
}

#[tokio::test]
async fn a_new_token_ends_the_drafts_old_link_and_records_who_replaced_it() {
    with_server(|server, ctx| async move {
        write(&ctx, POSTS).await;
        let user = writer(&ctx).await;
        let before = stored(&ctx, 1).await;
        let old_link = read_link(&server, &ctx, "1", &user).await.json::<Value>();

        // A body, if one comes, is not read: the server makes the token.
        let body = json!({ "token": "sajat" }).to_string();
        let path = token("1");
        let response = send_raw(&server, &ctx, &Method::POST, &path, Some(&user), body).await;
        let after = stored(&ctx, 1).await;
        assert_ne!(after.preview_token, before.preview_token);
        assert_ne!(after.preview_token, "sajat");
        assert_eq!(after.preview_token.len(), 32);
        let replaced = preview(1, &after.preview_token);
        assert_answer(&response, StatusCode::OK, &replaced, "replaced");
        // The link that the form shows now is the new one, and the old one
        // is gone (POS-H06).
        let new_link = read_link(&server, &ctx, "1", &user).await.json::<Value>();
        assert_eq!(new_link, replaced);
        assert_ne!(new_link, old_link);
        // Only the token changed: the post's other columns stay, its
        // `updated_at` and `updated_by` included (ADR 0068).
        let unchanged = posts::Model {
            preview_token: before.preview_token.clone(),
            ..after
        };
        assert_eq!(unchanged, before);

        let (revisions, entries) = history(&ctx, 1).await;
        assert!(revisions.is_empty(), "{revisions:?}");
        let [entry] = &entries[..] else {
            panic!("{entries:?}");
        };
        assert_eq!(entry.action, "preview_link_regenerated");
        assert_eq!(
            (entry.actor_kind.as_str(), entry.actor_id),
            ("user", Some(user.id))
        );
        assert_eq!(entry.label.as_deref(), Some("Vázlat"));
        let id = request_id(&response);
        assert_eq!(entry.request_id.as_deref(), Some(id.as_str()));
        assert_eq!((entry.revision_id, entry.ip), (None, None));

        // A draft without an author gets a new token too; its link still
        // waits for an author.
        let response = call(&server, &ctx, Method::POST, &token("2"), Some(&user)).await;
        let body = json!({ "kind": "preview", "url": null });
        assert_answer(&response, StatusCode::OK, &body, "no author");
        assert_ne!(stored(&ctx, 2).await.preview_token, "regi2");
    })
    .await;
}

#[tokio::test]
async fn a_published_trashed_or_missing_post_gets_no_new_token() {
    with_server(|server, ctx| async move {
        write(&ctx, POSTS).await;
        let accounts = [
            writer(&ctx).await,
            // Publishing posts does not make a published post a draft.
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        let before = totals(&ctx).await;
        for user in &accounts {
            let response = call(&server, &ctx, Method::POST, &token("3"), Some(user)).await;
            let case = format!("{:?} published", user.email);
            assert_refused(&response, StatusCode::CONFLICT, "post.not_draft", &case);
            for id in NOT_LIVE {
                let response = call(&server, &ctx, Method::POST, &token(id), Some(user)).await;
                assert_refused(&response, StatusCode::NOT_FOUND, "not_found", id);
            }
        }
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused request writes nothing"
        );
        assert_eq!(stored(&ctx, 3).await.preview_token, "regi3");
        assert_eq!(stored(&ctx, 4).await.preview_token, "regi4");
    })
    .await;
}
