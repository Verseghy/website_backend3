//! `POST /api/admin/users/{id}/reset-link` (parity AUTH-05, AUTH-09; ADR 0006
//! §2, §5, §7, ADR 0007 §4-§6, ADR 0011 §4, §5).
//!
//! Who may issue a link: `edit users`, for any live account but one's own
//! (`403 user.own_credential`), and for an account with the `admin` role only
//! with that role (`403 user.admin_account`). A refusal writes nothing.
//!
//! What an issue does: the answer shows the link once, with its expiry from
//! the app clock, and the database keeps the token's SHA-256 only. The
//! account's earlier unused link is gone, its sessions end, and a
//! `reset_link_issued` entry names the issuer. The password, the revisions and
//! `updated_at` stay. Every account is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        credentials::reset_token_sha256,
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{
        activity_log, password_reset_tokens, revisions,
        users::{Entity, Model as User},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, EntityTrait, PaginatorTrait, QueryOrder, TransactionTrait};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, write};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    concurrent::{commit_once_one_waits, with_second_pool},
    with_server, with_server_at,
};

/// The address of the issuer's client, as the router appends it.
const CLIENT: &str = "198.51.100.7";

/// Issues a link for the account `id` as `user`, or without a session, as the
/// admin does: without a body.
async fn issue(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    id: impl std::fmt::Display,
) -> TestResponse {
    let mut request = server
        .method(Method::POST, &format!("/api/admin/users/{id}/reset-link"))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    request.await
}

/// The status of `GET /api/admin/auth/me` with the session `token`.
async fn session_status(server: &TestServer, token: &str) -> StatusCode {
    server
        .get("/api/admin/auth/me")
        .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
        .await
        .status_code()
}

/// The stored account `id`.
async fn stored(ctx: &AppContext, id: i64) -> User {
    let user = Entity::find_by_id(id).one(&ctx.db).await;
    user.expect("read the account").expect("the account exists")
}

/// The stored links, oldest first.
async fn links(ctx: &AppContext) -> Vec<password_reset_tokens::Model> {
    password_reset_tokens::Entity::find()
        .order_by_asc(password_reset_tokens::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the links")
}

/// The token of the link that `response` answers.
fn token_of(response: &TestResponse) -> String {
    assert_eq!(response.status_code(), StatusCode::OK);
    let body = response.json::<Value>();
    let link = body["link"].as_str().expect("a link");
    let token = link.strip_prefix(&format!("{ADMIN_ORIGIN}/admin/jelszo-visszaallitas#token="));
    token.expect(link).to_owned()
}

#[tokio::test]
async fn a_link_is_shown_once_stored_as_a_hash_and_logged() {
    let now: DateTime<Utc> = "2030-01-10T10:00:00Z".parse().expect("RFC 3339");
    with_server_at(now, |server, ctx, _clock| async move {
        let editor = granted(&ctx, "szerkeszto@example.test", &[Permission::EditUsers]).await;
        let target = account_with(&ctx, "anna@example.test", &[Role::Writer], &[], |user| {
            user.password_hash = sea_orm::ActiveValue::Set(Some("a stored hash".to_owned()));
        })
        .await;

        let response = issue(&server, &ctx, Some(&editor), target.id).await;

        let token = token_of(&response);
        assert_eq!(response.header("cache-control"), "no-store");
        // `reset_link_ttl_secs` of the test configuration is 24 hours.
        let expires_at = now + TimeDelta::days(1);
        let body = response.json::<Value>();
        assert_eq!(body["expires_at"], json!(expires_at));
        assert_eq!(body.as_object().expect("an object").len(), 2, "{body}");

        let links = links(&ctx).await;
        let [link] = links.as_slice() else {
            panic!("one link: {links:?}");
        };
        assert_eq!(link.user_id, target.id);
        assert_eq!(link.token_sha256, reset_token_sha256(&token));
        assert_eq!(link.expires_at, expires_at);
        assert_eq!((link.issued_by, link.used_at), (Some(editor.id), None));

        // Only the version changes: the password stays until the link is used.
        let expected = User {
            token_version: target.token_version + 1,
            ..target.clone()
        };
        assert_eq!(stored(&ctx, target.id).await, expected);
        let revisions = revisions::Entity::find().count(&ctx.db).await;
        assert_eq!(revisions.expect("count the revisions"), 0);

        let entries = activity_log::Entity::find().all(&ctx.db).await;
        let entries = entries.expect("read the entries");
        let [entry] = entries.as_slice() else {
            panic!("one entry: {entries:?}");
        };
        assert_eq!(entry.action, "reset_link_issued");
        assert_eq!(entry.actor_id, Some(editor.id));
        assert_eq!(entry.entity_type.as_deref(), Some("users"));
        assert_eq!(entry.entity_id, Some(target.id));
        assert_eq!((&entry.label, &entry.details), (&None, &None));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        let ip = entry.ip.expect("the issuer's address").ip();
        assert_eq!(ip.to_string(), CLIENT);
    })
    .await;
}

#[tokio::test]
async fn the_accounts_sessions_end_and_the_issuers_holds() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerkeszto@example.test", &[Permission::EditUsers]).await;
        let target = granted(&ctx, "anna@example.test", &[]).await;
        let sessions =
            [&editor, &target].map(|user| session_token(&ctx, user, SessionScope::Admin));
        for session in &sessions {
            assert_eq!(session_status(&server, session).await, StatusCode::OK);
        }
        token_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let [issuer, target] = &sessions;
        assert_eq!(session_status(&server, issuer).await, StatusCode::OK);
        assert_eq!(
            session_status(&server, target).await,
            StatusCode::UNAUTHORIZED
        );
    })
    .await;
}

#[tokio::test]
async fn a_newer_link_voids_the_unused_one_of_the_same_account_only() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerkeszto@example.test", &[Permission::EditUsers]).await;
        let anna = granted(&ctx, "anna@example.test", &[]).await;
        let bela = granted(&ctx, "bela@example.test", &[]).await;
        let used = token_of(&issue(&server, &ctx, Some(&editor), anna.id).await);
        write(
            &ctx,
            "UPDATE password_reset_tokens SET used_at = CURRENT_TIMESTAMP",
        )
        .await;
        let others = token_of(&issue(&server, &ctx, Some(&editor), bela.id).await);
        let voided = token_of(&issue(&server, &ctx, Some(&editor), anna.id).await);
        let newest = token_of(&issue(&server, &ctx, Some(&editor), anna.id).await);
        assert_ne!(voided, newest);

        let stored: Vec<_> = links(&ctx).await;
        let stored: Vec<_> = stored.iter().map(|link| &link.token_sha256[..]).collect();
        let expected = [&used, &others, &newest].map(|token| reset_token_sha256(token));
        assert_eq!(stored, expected.each_ref().map(|hash| &hash[..]));
    })
    .await;
}

#[tokio::test]
async fn every_refusal_writes_nothing() {
    with_server(|server, ctx| async move {
        // Every permission at once is still not the `admin` role.
        let editor = granted(&ctx, "szerkeszto@example.test", &Permission::ALL).await;
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        let other = granted(&ctx, "mas@example.test", &everything_else).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let trashed = granted(&ctx, "torolt@example.test", &[]).await;
        write(
            &ctx,
            &format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ),
        )
        .await;

        let cases = [
            (None, other.id.to_string(), 401, "unauthorized"),
            (Some(&other), editor.id.to_string(), 403, "forbidden"),
            (Some(&other), other.id.to_string(), 403, "forbidden"),
            (
                Some(&editor),
                admin.id.to_string(),
                403,
                "user.admin_account",
            ),
            (
                Some(&editor),
                editor.id.to_string(),
                403,
                "user.own_credential",
            ),
            (
                Some(&admin),
                admin.id.to_string(),
                403,
                "user.own_credential",
            ),
            (Some(&editor), trashed.id.to_string(), 404, "not_found"),
            (Some(&editor), i64::MAX.to_string(), 404, "not_found"),
            (Some(&editor), "0".to_owned(), 404, "not_found"),
            (Some(&editor), "anna".to_owned(), 404, "not_found"),
            (Some(&editor), "%FF".to_owned(), 404, "not_found"),
        ];
        for (user, id, status, code) in cases {
            assert_envelope(
                &issue(&server, &ctx, user, &id).await,
                StatusCode::from_u16(status).expect("a status"),
                code,
                &Value::Null,
                &json!({}),
                &format!("{:?} for {id}", user.map(|user| &user.email)),
            );
        }
        assert_eq!(links(&ctx).await, []);
        let entries = activity_log::Entity::find().count(&ctx.db).await;
        assert_eq!(entries.expect("count the entries"), 0);
        for user in [&editor, &other, &admin, &trashed] {
            assert_eq!(
                stored(&ctx, user.id).await.token_version,
                user.token_version
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_account_that_becomes_an_admin_meanwhile_gets_no_link() {
    // The issue waits for the role edit that holds the account's row, and is
    // then checked against the new roles.
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerkeszto@example.test", &[Permission::EditUsers]).await;
        let target = granted(&ctx, "anna@example.test", &[]).await;
        with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| {
            let (server, ctx, editor, target) = (&server, &ctx, &editor, &target);
            async move {
                let edit = pool.begin().await.expect("begin the role edit");
                let sql = format!(
                    "SELECT id FROM users WHERE id = {id} FOR NO KEY UPDATE; \
                     INSERT INTO user_roles (user_id, role_id) VALUES ({id}, {role})",
                    id = target.id,
                    role = Role::Admin.id()
                );
                edit.execute_unprepared(&sql).await.expect(&sql);
                let (response, ()) = tokio::join!(
                    issue(server, ctx, Some(editor), target.id),
                    commit_once_one_waits(&ctx.db, edit)
                );
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    "user.admin_account",
                    &Value::Null,
                    &json!({}),
                    "after the role edit",
                );
                assert_eq!(links(ctx).await, []);
                let version = stored(ctx, target.id).await.token_version;
                assert_eq!(version, target.token_version);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_admin_issues_one_for_an_admin_and_a_deactivated_account_stays_so() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let second = account_with(&ctx, "masodik@example.test", &[Role::Admin], &[], |user| {
            user.active = sea_orm::ActiveValue::Set(false);
        })
        .await;
        token_of(&issue(&server, &ctx, Some(&admin), second.id).await);
        assert!(!stored(&ctx, second.id).await.active);
        assert_eq!(links(&ctx).await.len(), 1);
    })
    .await;
}
