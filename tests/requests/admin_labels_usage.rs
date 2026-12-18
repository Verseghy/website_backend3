//! `GET /api/admin/labels/{id}/usage`: how many live posts carry a label, the
//! number with which the question of the label's delete warns (parity LBL-04;
//! ADR 0007 §4, ADR 0011 §3, §6, ADR 0021 §4); `GET /api/admin/labels/usage`,
//! the same for several selected labels, each live post that carries at least
//! one of the live labels counted once (ADR 0056 §3), with the list contract's
//! `422` for a query that is not 1 to 100 ids; and the label's links across
//! its trash, as the admin API answers them.
//!
//! Who may call it: an account with `edit labels`, as for the delete, and
//! nobody else (`403 forbidden`, the post form's `edit posts` included) or
//! without a session (`401`), before the handler runs. What it answers,
//! `no-store`: `{"live_posts": N}`, drafts and published posts counted and a
//! post in the trash not; `404 not_found` for a label in the trash and for an
//! id that names no label. It writes nothing. A label's delete and restore
//! leave its links on the posts, which the posts' record route still answers,
//! and its purge removes them. Every account, label and post is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::authz::{Permission, Role},
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::admin_posts_write::{granted, totals, write};
use crate::support::{admin_probe::account_with, trash::call, with_server};

/// The labels' list route.
const LABELS: &str = "/api/admin/labels";

/// The live labels 1 (on the draft 1, the published post 2 and the trashed
/// post 3) and 2 (on no post), the label 3 in the trash (on the draft 1), and
/// the author 7 of the published post.
const ROWS: &str = "INSERT INTO labels (id, name, color, deleted_at) VALUES \
     (1, 'Hírek', '#123456', NULL), (2, 'Üres', '#123456', NULL), \
     (3, 'Törölt', '#123456', '2026-11-02 08:00+00'); \
     INSERT INTO authors (id, name) VALUES (7, 'Próba szakkör'); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token, deleted_at) VALUES \
     (1, 'Vázlat', NULL, '#123456', false, NULL, NULL, 'token1', NULL), \
     (2, 'Megjelent', '2026-10-23 22:00+00', '#123456', true, 7, 'index/a.jpg', 'token2', \
      NULL), \
     (3, 'Lomtárban', NULL, '#123456', false, NULL, NULL, 'token3', '2026-11-02 08:00+00'); \
     INSERT INTO post_labels (post_id, label_id) VALUES (1, 1), (2, 1), (3, 1), (1, 3); \
     SELECT setval(pg_get_serial_sequence('labels', 'id'), 3); \
     SELECT setval(pg_get_serial_sequence('posts', 'id'), 3)";

/// The usage route of label `id`, as text so that a bad id can be sent.
fn usage(id: &str) -> String {
    format!("{LABELS}/{id}/usage")
}

/// A writer, who holds `edit labels` through the role (ADR 0007 §2).
async fn writer(ctx: &AppContext) -> User {
    account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await
}

/// Reads the usage of label `id` as `user`.
async fn read_usage(server: &TestServer, ctx: &AppContext, id: &str, user: &User) -> TestResponse {
    call(server, ctx, Method::GET, &usage(id), Some(user)).await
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

/// The error envelope of `code`, without a field or params (ADR 0021 §4).
fn envelope(response: &TestResponse, code: &str) -> Value {
    let body = response.json::<Value>();
    json!({
        "error": code,
        "description": body["description"],
        "field": null,
        "params": {},
    })
}

/// The label ids that the post's record route answers.
async fn label_ids_of(server: &TestServer, ctx: &AppContext, post: i64, user: &User) -> Value {
    let path = format!("/api/admin/posts/{post}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    response.json::<Value>()["label_ids"].clone()
}

#[tokio::test]
async fn edit_labels_reads_the_count_and_nobody_else_gets_past_the_guard() {
    // ADR 0007 §4, §5: what the delete asks; the picker's `edit posts` reads
    // labels but never deletes one.
    with_server(|server, ctx| async move {
        write(&ctx, ROWS).await;
        let allowed = [
            writer(&ctx).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(&ctx, "cimkek@example.test", &[Permission::EditLabels]).await,
        ];
        for user in &allowed {
            let response = read_usage(&server, &ctx, "1", user).await;
            let case = format!("{:?}", user.email);
            assert_answer(&response, StatusCode::OK, &json!({"live_posts": 2}), &case);
        }

        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditLabels)
            .collect();
        let refused = [
            granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await,
            granted(&ctx, "minden-mas@example.test", &others).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            let response = call(&server, &ctx, Method::GET, &usage("1"), user).await;
            let case = format!("{:?}", user.map(|user| &user.email));
            assert_answer(&response, status, &envelope(&response, code), &case);
        }
    })
    .await;
}

#[tokio::test]
async fn the_count_is_of_the_live_posts_and_a_label_that_is_not_live_is_404() {
    with_server(|server, ctx| async move {
        write(&ctx, ROWS).await;
        let editor = writer(&ctx).await;
        let before = totals(&ctx).await;
        // The draft and the published post count; the trashed post does not.
        for (id, live_posts) in [("1", 2), ("2", 0)] {
            let response = read_usage(&server, &ctx, id, &editor).await;
            assert_answer(
                &response,
                StatusCode::OK,
                &json!({ "live_posts": live_posts }),
                id,
            );
        }
        // A label in the trash, a missing one, and what is no id, as for the
        // label's record.
        for id in ["3", "4", "0", "-1", "abc", "9007199254740992", "%FF"] {
            let response = read_usage(&server, &ctx, id, &editor).await;
            assert_answer(
                &response,
                StatusCode::NOT_FOUND,
                &envelope(&response, "not_found"),
                id,
            );
        }
        assert_eq!(totals(&ctx).await, before, "a read writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_label_in_the_trash_keeps_its_links_until_its_purge_removes_them() {
    // ADR 0011 §3, §6 (LBL-04): the trash keeps the links, a restore brings
    // them back with their count, and only the purge removes them.
    with_server(|server, ctx| async move {
        write(&ctx, ROWS).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let step = async |method: Method, path: String, status: StatusCode| {
            let response = call(&server, &ctx, method.clone(), &path, Some(&admin)).await;
            assert_eq!(response.status_code(), status, "{method} {path}");
        };
        let record = format!("{LABELS}/1");

        step(Method::DELETE, record.clone(), StatusCode::OK).await;
        let response = read_usage(&server, &ctx, "1", &admin).await;
        assert_eq!(response.status_code(), StatusCode::NOT_FOUND);
        assert_eq!(label_ids_of(&server, &ctx, 1, &admin).await, json!([1, 3]));
        assert_eq!(label_ids_of(&server, &ctx, 2, &admin).await, json!([1]));

        step(Method::POST, format!("{record}/restore"), StatusCode::OK).await;
        let response = read_usage(&server, &ctx, "1", &admin).await;
        assert_answer(
            &response,
            StatusCode::OK,
            &json!({"live_posts": 2}),
            "restored",
        );
        assert_eq!(label_ids_of(&server, &ctx, 1, &admin).await, json!([1, 3]));

        step(Method::DELETE, record.clone(), StatusCode::OK).await;
        step(
            Method::POST,
            format!("{record}/purge"),
            StatusCode::NO_CONTENT,
        )
        .await;
        assert_eq!(label_ids_of(&server, &ctx, 1, &admin).await, json!([3]));
        assert_eq!(label_ids_of(&server, &ctx, 2, &admin).await, json!([]));
        let response = read_usage(&server, &ctx, "1", &admin).await;
        assert_eq!(response.status_code(), StatusCode::NOT_FOUND);
    })
    .await;
}

/// Beside [`ROWS`]: the live label 4 on the published post 2 and the trashed
/// post 3, and the live draft 4, which carries only the trashed label 3.
const MORE_ROWS: &str = "INSERT INTO labels (id, name, color, deleted_at) VALUES \
     (4, 'Sport', '#123456', NULL); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token, deleted_at) VALUES \
     (4, 'Csak törölt címkével', NULL, '#123456', false, NULL, NULL, 'token4', NULL); \
     INSERT INTO post_labels (post_id, label_id) VALUES (2, 4), (3, 4), (4, 3); \
     SELECT setval(pg_get_serial_sequence('labels', 'id'), 4); \
     SELECT setval(pg_get_serial_sequence('posts', 'id'), 4)";

/// The usage route of the selected labels, with `query` as it is sent.
fn usage_of_many(query: &str) -> String {
    format!("{LABELS}/usage?{query}")
}

/// The list contract's `422` envelope of `code` for the parameter `field`.
fn query_envelope(response: &TestResponse, code: &str, field: &str) -> Value {
    let body = response.json::<Value>();
    json!({
        "error": code,
        "description": body["description"],
        "field": field,
        "params": {},
    })
}

#[tokio::test]
async fn edit_labels_reads_the_count_of_several_and_nobody_else_gets_past_the_guard() {
    // What the bulk delete asks (ADR 0056 §2, ADR 0007 §4, §5).
    with_server(|server, ctx| async move {
        write(&ctx, ROWS).await;
        let path = usage_of_many("id=1&id=2");
        let allowed = [
            writer(&ctx).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(&ctx, "cimkek@example.test", &[Permission::EditLabels]).await,
        ];
        for user in &allowed {
            let response = call(&server, &ctx, Method::GET, &path, Some(user)).await;
            let case = format!("{:?}", user.email);
            assert_answer(&response, StatusCode::OK, &json!({"live_posts": 2}), &case);
        }
        let refused = [
            granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            // A bad query is not looked at for an account that may not call
            // the route.
            for query in ["id=1", "id=abc"] {
                let response = call(&server, &ctx, Method::GET, &usage_of_many(query), user).await;
                let case = format!("{:?} {query}", user.map(|user| &user.email));
                assert_answer(&response, status, &envelope(&response, code), &case);
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_count_of_several_takes_each_live_post_once_and_only_of_live_labels() {
    with_server(|server, ctx| async move {
        write(&ctx, ROWS).await;
        write(&ctx, MORE_ROWS).await;
        let editor = writer(&ctx).await;
        let before = totals(&ctx).await;
        for (query, live_posts) in [
            // The published post 2 carries both: it counts once.
            ("id=1&id=4", 2),
            ("id=4", 1),
            ("id=1", 2),
            ("id=2", 0),
            // The label 3 is in the trash: the live drafts 1 and 4 that
            // carry it do not count for it.
            ("id=3", 0),
            ("id=1&id=2&id=3&id=4&id=404", 2),
            ("id=4&id=4&id=0004", 1),
        ] {
            let response = call(
                &server,
                &ctx,
                Method::GET,
                &usage_of_many(query),
                Some(&editor),
            )
            .await;
            assert_answer(
                &response,
                StatusCode::OK,
                &json!({ "live_posts": live_posts }),
                query,
            );
        }
        assert_eq!(totals(&ctx).await, before, "a read writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_query_of_several_that_is_not_one_to_a_hundred_ids_is_422_naming_its_parameter() {
    with_server(|server, ctx| async move {
        write(&ctx, ROWS).await;
        let editor = writer(&ctx).await;
        let hundred: Vec<String> = (1..=100).map(|id| format!("id={id}")).collect();
        let response = call(
            &server,
            &ctx,
            Method::GET,
            &usage_of_many(&hundred.join("&")),
            Some(&editor),
        )
        .await;
        assert_answer(
            &response,
            StatusCode::OK,
            &json!({"live_posts": 2}),
            "100 ids",
        );

        let too_many = format!("{}&id=101", hundred.join("&"));
        for (query, code, field) in [
            ("", "invalid_filter", "id"),
            ("id=", "invalid_filter", "id"),
            ("id=1&id=abc", "invalid_filter", "id"),
            ("id=0", "invalid_filter", "id"),
            ("id=9007199254740992", "invalid_filter", "id"),
            (too_many.as_str(), "invalid_filter", "id"),
            ("id=1&page=2", "unknown_filter", "page"),
            ("ids=1", "unknown_filter", "ids"),
            ("trashed=true&id=1", "unknown_filter", "trashed"),
        ] {
            let response = call(
                &server,
                &ctx,
                Method::GET,
                &usage_of_many(query),
                Some(&editor),
            )
            .await;
            assert_answer(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                &query_envelope(&response, code, field),
                query,
            );
        }
        // Without a query string at all.
        let response = call(
            &server,
            &ctx,
            Method::GET,
            &format!("{LABELS}/usage"),
            Some(&editor),
        )
        .await;
        assert_answer(
            &response,
            StatusCode::UNPROCESSABLE_ENTITY,
            &query_envelope(&response, "invalid_filter", "id"),
            "no query",
        );
    })
    .await;
}
