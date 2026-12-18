//! `POST /api/admin/banners/{id}/move`, „Fel” and „Le” on the partner
//! banners (parity NEW-02; ADR 0007 §4, ADR 0011 §4, §5, ADR 0021 §4, ADR
//! 0080, ADR 0082).
//!
//! Who may move: `edit banners` only, as every banner route; `manage media`
//! gets `403` like any other account without it, and nobody without a
//! session gets past `401`, before the body is read. What a move answers:
//! `200` with the moved banner, as its record route answers it right after,
//! with the same version; the live banners have the positions `0..n-1` in
//! their new order, with the banner at the index, clamped to the list; one
//! `reorder` entry names the banner, its actor and the request, and no
//! revision. `422 invalid_body` for a body that is not `{index}`, a version
//! among its members, and `404` for a banner that is missing, in the trash
//! or unnamable; a refused move writes nothing. The model tests
//! (`tests/models/banners_order.rs`) cover the locks, two moves at the same
//! moment and a create beside a move or a delete. Every request carries the
//! admin origin in `Origin`, as the admin UI's does (ADR 0044). Every
//! account and banner is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::Action,
        authz::{Permission, Role},
    },
    models::{activity_log, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write},
    admin_banners::{LIST, count, create_named, editor, snapshot},
};
use crate::support::{admin_probe::account_with, trash::call, with_server};

/// The test's banners: Első, Második and Harmadik, in that order.
struct Banners {
    elso: i64,
    masodik: i64,
    harmadik: i64,
}

/// Creates [`Banners`] through the API as `user`.
async fn banners(server: &TestServer, ctx: &AppContext, user: &User) -> Banners {
    Banners {
        elso: create_named(server, ctx, user, "Első").await,
        masodik: create_named(server, ctx, user, "Második").await,
        harmadik: create_named(server, ctx, user, "Harmadik").await,
    }
}

/// The move route of banner `id`, which may be any text.
fn move_path(id: impl std::fmt::Display) -> String {
    format!("{LIST}/{id}/move")
}

/// Posts the move `{index}` of banner `id` as `user`.
async fn move_banner(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    id: i64,
    index: i64,
) -> TestResponse {
    let body = json!({ "index": index });
    send(server, ctx, &Method::POST, &move_path(id), user, &body).await
}

/// The `(id, position)` of the live banners, as the list answers them to
/// `user` in its default order.
async fn order(server: &TestServer, ctx: &AppContext, user: &User) -> Vec<(i64, i64)> {
    let response = call(server, ctx, Method::GET, LIST, Some(user)).await;
    assert_eq!(response.status_code(), StatusCode::OK);
    response.json::<Value>()["data"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|banner| {
            (
                banner["id"].as_i64().expect("an id"),
                banner["position"].as_i64().expect("a position"),
            )
        })
        .collect()
}

/// The `reorder` entries, oldest first.
async fn reorder_entries(ctx: &AppContext) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::Action.eq(Action::Reorder.as_str()))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
}

#[tokio::test]
async fn every_account_with_edit_banners_may_move_banners() {
    // ADR 0007 §2: only the admin role holds it among the roles.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let b = banners(&server, &ctx, &user).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for account in [&user, &admin] {
            let response = move_banner(&server, &ctx, account, b.harmadik, 0).await;
            assert_eq!(
                response.status_code(),
                StatusCode::OK,
                "{:?}",
                account.email
            );
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_banners_is_refused_before_the_body_is_read() {
    with_server(|server, ctx| async move {
        let b = banners(&server, &ctx, &editor(&ctx).await).await;
        let before = snapshot(&ctx).await;
        let refused = [
            granted(&ctx, "media@example.test", &[Permission::ManageMedia]).await,
            account_with(
                &ctx,
                "mindenki@example.test",
                &[Role::Writer, Role::Supervisor, Role::Secretary],
                &[],
                |_| {},
            )
            .await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for body in [json!({"index": 0}).to_string(), "not JSON".to_owned()] {
                assert_envelope(
                    &send_raw(
                        &server,
                        &ctx,
                        &Method::POST,
                        &move_path(b.harmadik),
                        user,
                        body,
                    )
                    .await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{:?}", user.map(|user| &user.email)),
                );
            }
        }
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused move writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_answers_the_banner_renumbers_the_list_and_writes_one_reorder_entry() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let b = banners(&server, &ctx, &user).await;
        let revisions = count(&ctx, "SELECT count(*) FROM revisions").await;
        let path = format!("{LIST}/{}", b.harmadik);
        let before = call(&server, &ctx, Method::GET, &path, Some(&user))
            .await
            .json::<Value>();
        // „Fel” on Harmadik.
        let response = move_banner(&server, &ctx, &user, b.harmadik, 1).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let answer = response.json::<Value>();
        // The answer is the banner as its own route answers it now, with
        // the version that it had (ADR 0082).
        let read = call(&server, &ctx, Method::GET, &path, Some(&user))
            .await
            .json::<Value>();
        assert_eq!(answer, read);
        assert_eq!(answer["position"], json!(1));
        assert_eq!(answer["version"], before["version"]);
        assert_eq!(
            order(&server, &ctx, &user).await,
            [(b.elso, 0), (b.harmadik, 1), (b.masodik, 2)]
        );
        // A place is no field: no revision (ADR 0082, as ADR 0080 §2).
        assert_eq!(
            count(&ctx, "SELECT count(*) FROM revisions").await,
            revisions
        );
        let entries = reorder_entries(&ctx).await;
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(
            (
                entry.entity_type.as_deref(),
                entry.entity_id,
                entry.label.as_deref(),
                entry.actor_id,
                entry.revision_id,
                entry.details.as_ref(),
            ),
            (
                Some("banners"),
                Some(b.harmadik),
                Some("Harmadik"),
                Some(user.id),
                None,
                None
            )
        );
        assert_eq!(
            entry.request_id.as_deref(),
            Some(request_id(&response).as_str())
        );

        // „Le” on Első.
        let response = move_banner(&server, &ctx, &user, b.elso, 1).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(
            order(&server, &ctx, &user).await,
            [(b.harmadik, 0), (b.elso, 1), (b.masodik, 2)]
        );
        assert_eq!(reorder_entries(&ctx).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn the_index_is_clamped_to_the_list_at_both_ends() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let b = banners(&server, &ctx, &user).await;
        for (index, expected) in [
            (99, [b.masodik, b.harmadik, b.elso]),
            (-1, [b.elso, b.masodik, b.harmadik]),
            (i64::MAX, [b.masodik, b.harmadik, b.elso]),
            (i64::MIN, [b.elso, b.masodik, b.harmadik]),
        ] {
            let response = move_banner(&server, &ctx, &user, b.elso, index).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{index}");
            let ids: Vec<i64> = order(&server, &ctx, &user)
                .await
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            assert_eq!(ids, expected, "{index}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_move_to_the_banners_own_place_answers_the_banner_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let b = banners(&server, &ctx, &user).await;
        let before = snapshot(&ctx).await;
        for (id, index) in [(b.masodik, 1), (b.elso, -1), (b.harmadik, 5)] {
            let response = move_banner(&server, &ctx, &user, id, index).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{id}");
            assert_eq!(response.json::<Value>()["id"], json!(id));
        }
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_move_request_is_refused_whole() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let b = banners(&server, &ctx, &user).await;
        let before = snapshot(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"index":0"#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        for (body, (status, code)) in [
            // A move states no version (ADR 0082).
            (
                r#"{"index":0,"version":"2026-01-01T00:00:00Z"}"#.to_owned(),
                invalid,
            ),
            (r#"{"index":0,"parentId":null}"#.to_owned(), invalid),
            (r#"{"index":0,"id":4}"#.to_owned(), invalid),
            (r#"{"index":1.5}"#.to_owned(), invalid),
            (r#"{"index":"1"}"#.to_owned(), invalid),
            (r#"{"index":null}"#.to_owned(), invalid),
            (r#"{"index":0,"index":1}"#.to_owned(), invalid),
            ("[0]".to_owned(), invalid),
            ("{}".to_owned(), invalid),
            ("not JSON".to_owned(), invalid),
            (String::new(), invalid),
            (oversized, (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        ] {
            let start: String = body.chars().take(60).collect();
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::POST,
                    &move_path(b.harmadik),
                    Some(&user),
                    body,
                )
                .await,
                status,
                code,
                &Value::Null,
                &json!({}),
                &start,
            );
        }
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused body writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_of_a_banner_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let b = banners(&server, &ctx, &user).await;
        write(
            &ctx,
            &format!(
                "UPDATE banners SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                b.harmadik
            ),
        )
        .await;
        let before = snapshot(&ctx).await;
        let body = json!({"index": 0}).to_string();
        for id in [
            b.harmadik.to_string(),
            "999999".to_owned(),
            "0".to_owned(),
            "elso".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::POST,
                    &move_path(&id),
                    Some(&user),
                    body.clone(),
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}
