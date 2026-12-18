//! `POST /api/admin/users/{id}/totp-reset` (parity NEW-09; ADR 0006 §2, §5,
//! §6, ADR 0007 §4-§6, ADR 0011 §4, §5), and the `totp_enabled` member of
//! the account that the admin's page reads for it.
//!
//! Who may reset another account's two-factor sign-in: `edit users`, for any
//! live account but one's own (`403 user.own_totp_reset`), for an account
//! with the `admin` role only with that role (`403 user.admin_account`), and
//! only for an account none of whose permissions, from its roles and its
//! extra grants, the manager lacks (`403 user.more_rights`, ADR 0062 §2's
//! comparison), as ADR 0078 §1 has it
//! (`domain::authz::check_two_factor_reset`). A reset of two-factor that is
//! off, a set-up that no code confirmed included, is `409 totp.not_enabled`
//! (ADR 0078 §3). A refusal writes nothing.
//!
//! What a reset does: the secret, `totp_enabled_at`, `totp_last_step` and
//! the account's recovery codes are gone, its sessions end (an open code step
//! included), and a `totp_reset` entry names the manager. The password, the
//! roles, whether it is active, the revisions and `updated_at` stay, the
//! person signs in with the password alone, and can turn two-factor on again
//! (ADR 0006 §6: "The user can enrol again"). Every account and password is
//! invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{
        activity_log, revisions, user_recovery_codes,
        users::{ActiveModel, Entity, Model as User},
    },
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, ConnectionTrait, EntityTrait, PaginatorTrait, QueryOrder, TransactionTrait,
};
use serde_json::{Value, json};

use super::{
    account_totp::{self, enrol, refuse_entries},
    admin_authors_write::{assert_envelope, granted, request_id, write},
    auth_change_password::{EMAIL, PASSWORD, instant},
    auth_totp::{
        code_at, code_step, mfa_cookie_header, mfa_token, password_step, two_factor_account,
    },
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    concurrent::{commit_once_one_waits, with_second_pool},
    session_refresh::renewed_cookie,
    with_server, with_server_at,
};

/// The address of the manager's client, as the router appends it.
const CLIENT: &str = "198.51.100.9";
/// The last used step of every account below with two-factor on.
const LAST_STEP: i64 = 59_000_000;
/// A stored recovery code: no hash of anything, only text that the table's
/// CHECK takes and the test can look for.
const STORED_CODE: &str = "$argon2id$invented-not-a-hash";

/// Resets the two-factor sign-in of the account `id` as `user`, or without a
/// session, as the admin does: without a body.
async fn reset(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    id: impl std::fmt::Display,
) -> TestResponse {
    let mut request = server
        .method(Method::POST, &format!("/api/admin/users/{id}/totp-reset"))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    request.await
}

/// Turns two-factor on in the new row `row`, with a stored secret that
/// nothing decrypts: neither the reset nor the record reads it.
fn turned_on(row: &mut ActiveModel) {
    row.totp_secret_encrypted = ActiveValue::Set(Some(b"invented secret".to_vec()));
    row.totp_enabled_at = ActiveValue::Set(Some(instant().fixed_offset()));
    row.totp_last_step = ActiveValue::Set(Some(LAST_STEP));
}

/// Inserts a live, active account with `email`, `roles` and the extra grants
/// `extra`, with two-factor on and two recovery codes.
async fn with_two_factor(
    ctx: &AppContext,
    email: &str,
    roles: &[Role],
    extra: &[Permission],
) -> User {
    let user = account_with(ctx, email, roles, extra, turned_on).await;
    store_codes(ctx, &user).await;
    user
}

/// Stores two recovery codes for `user`.
async fn store_codes(ctx: &AppContext, user: &User) {
    write(
        ctx,
        &format!(
            "INSERT INTO user_recovery_codes (user_id, code_hash) \
             VALUES ({id}, '{STORED_CODE}'), ({id}, '{STORED_CODE}')",
            id = user.id
        ),
    )
    .await;
}

/// The accounts that the stored recovery codes belong to, one entry per
/// code, in the order they were stored.
async fn code_owners(ctx: &AppContext) -> Vec<i64> {
    let codes = user_recovery_codes::Entity::find()
        .order_by_asc(user_recovery_codes::Column::Id)
        .all(&ctx.db)
        .await;
    codes
        .expect("read the codes")
        .into_iter()
        .map(|code| code.user_id)
        .collect()
}

/// The stored account `id`.
async fn stored(ctx: &AppContext, id: i64) -> User {
    let user = Entity::find_by_id(id).one(&ctx.db).await;
    user.expect("read the account").expect("the account exists")
}

/// The status of `GET /api/admin/auth/me` with the session `token`.
async fn session_status(server: &TestServer, token: &str) -> StatusCode {
    server
        .get("/api/admin/auth/me")
        .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
        .await
        .status_code()
}

/// How many activity entries are stored.
async fn entry_count(ctx: &AppContext) -> u64 {
    let entries = activity_log::Entity::find().count(&ctx.db).await;
    entries.expect("count the entries")
}

#[tokio::test]
async fn a_reset_clears_the_second_factor_ends_the_sessions_and_is_logged() {
    let now: DateTime<Utc> = "2030-01-10T10:00:00Z".parse().expect("RFC 3339");
    with_server_at(now, |server, ctx, _clock| async move {
        // A writer who manages accounts holds every permission of the writer
        // whose two-factor sign-in it resets (ADR 0062 §2's comparison).
        let manager = account_with(
            &ctx,
            "kezelo@example.test",
            &[Role::Writer],
            &[Permission::EditUsers],
            |_| {},
        )
        .await;
        let target = account_with(&ctx, "anna@example.test", &[Role::Writer], &[], |row| {
            turned_on(row);
            row.password_hash = ActiveValue::Set(Some("a stored hash".to_owned()));
        })
        .await;
        store_codes(&ctx, &target).await;
        // Another account's codes stay.
        let other = with_two_factor(&ctx, "bela@example.test", &[], &[]).await;
        let sessions =
            [&manager, &target].map(|user| session_token(&ctx, user, SessionScope::Admin));
        for session in &sessions {
            assert_eq!(session_status(&server, session).await, StatusCode::OK);
        }

        let response = reset(&server, &ctx, Some(&manager), target.id).await;

        assert_eq!(
            response.status_code(),
            StatusCode::OK,
            "{}",
            response.text()
        );
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            response.json::<Value>(),
            json!({
                "id": target.id,
                "name": "Próba Szerkesztő",
                "email": "anna@example.test",
                "roles": ["writer"],
                "extra_permissions": [],
                "active": true,
                "totp_enabled": false,
                "last_login_at": null,
                "deleted_at": null,
                // An account event leaves the version as it was (ADR 0011 §4).
                "version": target.updated_at.with_timezone(&Utc),
            })
        );
        // Only the second factor and the version change.
        let expected = User {
            totp_secret_encrypted: None,
            totp_enabled_at: None,
            totp_last_step: None,
            token_version: target.token_version + 1,
            ..target.clone()
        };
        assert_eq!(stored(&ctx, target.id).await, expected);
        assert_eq!(code_owners(&ctx).await, [other.id, other.id]);
        let revisions = revisions::Entity::find().count(&ctx.db).await;
        assert_eq!(revisions.expect("count the revisions"), 0);

        let entries = activity_log::Entity::find().all(&ctx.db).await;
        let entries = entries.expect("read the entries");
        let [entry] = entries.as_slice() else {
            panic!("one entry: {entries:?}");
        };
        assert_eq!(entry.action, "totp_reset");
        assert_eq!(entry.actor_id, Some(manager.id));
        assert_eq!(entry.entity_type.as_deref(), Some("users"));
        assert_eq!(entry.entity_id, Some(target.id));
        assert_eq!((&entry.label, &entry.details), (&None, &None));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        let ip = entry.ip.expect("the manager's address").ip();
        assert_eq!(ip.to_string(), CLIENT);

        let [manager_session, target_session] = &sessions;
        assert_eq!(
            session_status(&server, manager_session).await,
            StatusCode::OK
        );
        assert_eq!(
            session_status(&server, target_session).await,
            StatusCode::UNAUTHORIZED
        );
    })
    .await;
}

#[tokio::test]
async fn the_password_alone_signs_in_an_open_code_step_ends_and_the_person_enrols_again() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let target = two_factor_account(&ctx, EMAIL, |_| {}).await;
        // The person had typed the password before the reset.
        let open = password_step(&server, EMAIL, PASSWORD).await;
        assert_eq!(open.text(), r#"{"step":"totp"}"#);
        let cookie = mfa_cookie_header(&mfa_token(&open));

        let response = reset(&server, &ctx, Some(&manager), target.id).await;
        assert_eq!(
            response.status_code(),
            StatusCode::OK,
            "{}",
            response.text()
        );

        // A right code no longer finishes that sign-in: its token carries
        // the old version.
        let code = code_step(&server, Some(&cookie), &code_at(instant(), 0)).await;
        assert_eq!(code.status_code(), StatusCode::UNAUTHORIZED);
        assert_eq!(code.json::<Value>()["error"], json!("unauthorized"));
        let signed_in = password_step(&server, EMAIL, PASSWORD).await;
        assert_eq!(signed_in.text(), r#"{"step":"done"}"#);

        // "The user can enrol again" (ADR 0006 §6): with that session, a new
        // set-up and its first code turn two-factor on with a new secret, and
        // the next sign-in asks for a code of it again.
        let session = renewed_cookie(&signed_in).expect("the session cookie");
        let (_session, enrolled) = enrol(&server, &ctx, &target, &session.token, instant()).await;
        assert!(enrolled.totp_enabled_at.is_some());
        assert_ne!(enrolled.totp_secret_encrypted, target.totp_secret_encrypted);
        // The old secret's code no longer signs in, the new one's does; the
        // set-up used the current step, so the next one is the first left.
        // Two secrets share a code once in a million steps; the old code is
        // tried only when it differs.
        let secret = account_totp::stored_secret(&ctx, &target).await;
        let new = account_totp::code_at(&secret, instant(), 1);
        let old = code_at(instant(), 1);
        if old != new {
            let open = password_step(&server, EMAIL, PASSWORD).await;
            let cookie = mfa_cookie_header(&mfa_token(&open));
            let refused = code_step(&server, Some(&cookie), &old).await;
            assert_eq!(refused.status_code(), StatusCode::UNAUTHORIZED);
        }
        let open = password_step(&server, EMAIL, PASSWORD).await;
        assert_eq!(open.text(), r#"{"step":"totp"}"#);
        let cookie = mfa_cookie_header(&mfa_token(&open));
        let done = code_step(&server, Some(&cookie), &new).await;
        assert_eq!(done.status_code(), StatusCode::OK, "{}", done.text());
        assert_eq!(done.text(), r#"{"step":"done"}"#);
    })
    .await;
}

#[tokio::test]
async fn every_refusal_writes_nothing() {
    with_server(|server, ctx| async move {
        // Every permission at once is still not the `admin` role.
        let everything = with_two_factor(&ctx, "minden@example.test", &[], &Permission::ALL).await;
        let admin = with_two_factor(&ctx, "admin@example.test", &[Role::Admin], &[]).await;
        let manager =
            with_two_factor(&ctx, "kezelo@example.test", &[], &[Permission::EditUsers]).await;
        let without = with_two_factor(&ctx, "iro@example.test", &[Role::Writer], &[]).await;
        let off = account_with(&ctx, "ki@example.test", &[], &[], |_| {}).await;
        // A set-up that no code has confirmed: not on, so nothing to reset.
        let started = account_with(&ctx, "elkezdett@example.test", &[], &[], |row| {
            row.totp_secret_encrypted = ActiveValue::Set(Some(b"invented secret".to_vec()));
        })
        .await;
        let trashed = with_two_factor(&ctx, "torolt@example.test", &[], &[]).await;
        write(
            &ctx,
            &format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ),
        )
        .await;
        let accounts = [
            &everything,
            &admin,
            &manager,
            &without,
            &off,
            &started,
            &trashed,
        ];
        let mut before = Vec::new();
        for user in accounts {
            before.push(stored(&ctx, user.id).await);
        }
        let codes = code_owners(&ctx).await;

        let cases = [
            (None, manager.id.to_string(), 401, "unauthorized"),
            (Some(&without), manager.id.to_string(), 403, "forbidden"),
            (Some(&without), without.id.to_string(), 403, "forbidden"),
            (
                Some(&manager),
                manager.id.to_string(),
                403,
                "user.own_totp_reset",
            ),
            (
                Some(&admin),
                admin.id.to_string(),
                403,
                "user.own_totp_reset",
            ),
            (
                Some(&manager),
                admin.id.to_string(),
                403,
                "user.admin_account",
            ),
            (
                Some(&everything),
                admin.id.to_string(),
                403,
                "user.admin_account",
            ),
            // The writer role gives permissions that `edit users` alone
            // lacks (ADR 0062 §2's comparison).
            (
                Some(&manager),
                without.id.to_string(),
                403,
                "user.more_rights",
            ),
            (Some(&manager), off.id.to_string(), 409, "totp.not_enabled"),
            (
                Some(&manager),
                started.id.to_string(),
                409,
                "totp.not_enabled",
            ),
            (Some(&manager), trashed.id.to_string(), 404, "not_found"),
            (Some(&manager), i64::MAX.to_string(), 404, "not_found"),
            (Some(&manager), "0".to_owned(), 404, "not_found"),
            (Some(&manager), "anna".to_owned(), 404, "not_found"),
            (Some(&manager), "%FF".to_owned(), 404, "not_found"),
        ];
        for (user, id, status, code) in cases {
            assert_envelope(
                &reset(&server, &ctx, user, &id).await,
                StatusCode::from_u16(status).expect("a status"),
                code,
                &Value::Null,
                &json!({}),
                &format!("{:?} for {id}", user.map(|user| &user.email)),
            );
        }
        assert_eq!(entry_count(&ctx).await, 0);
        for (user, before) in accounts.into_iter().zip(&before) {
            assert_eq!(&stored(&ctx, user.id).await, before, "{:?}", user.email);
        }
        assert_eq!(code_owners(&ctx).await, codes);
    })
    .await;
}

#[tokio::test]
async fn a_reset_needs_every_permission_of_the_account_and_the_second_finds_it_off() {
    with_server(|server, ctx| async move {
        let supervisor = with_two_factor(
            &ctx,
            "felugyelo@example.test",
            &[Role::Supervisor],
            &[Permission::ViewLogs],
        )
        .await;
        // `edit users` alone lacks what the supervisor role and the extra
        // grant give (ADR 0062 §2's comparison): refused, and nothing changes.
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        assert_envelope(
            &reset(&server, &ctx, Some(&manager), supervisor.id).await,
            StatusCode::FORBIDDEN,
            "user.more_rights",
            &Value::Null,
            &json!({}),
            "edit users alone",
        );
        assert_eq!(stored(&ctx, supervisor.id).await, supervisor);
        assert_eq!(entry_count(&ctx).await, 0);

        // A manager who holds them all, from a role and extra grants, resets
        // it.
        let peer = account_with(
            &ctx,
            "tars@example.test",
            &[Role::Supervisor],
            &[Permission::EditUsers, Permission::ViewLogs],
            |_| {},
        )
        .await;
        let first = reset(&server, &ctx, Some(&peer), supervisor.id).await;
        assert_eq!(first.status_code(), StatusCode::OK, "{}", first.text());
        assert_eq!(first.json::<Value>()["totp_enabled"], json!(false));

        // Another tab's reset, or the person's own turn-off, came first.
        assert_envelope(
            &reset(&server, &ctx, Some(&peer), supervisor.id).await,
            StatusCode::CONFLICT,
            "totp.not_enabled",
            &Value::Null,
            &json!({}),
            "the second reset",
        );
        assert_eq!(entry_count(&ctx).await, 1);
        let version = stored(&ctx, supervisor.id).await.token_version;
        assert_eq!(version, supervisor.token_version + 1);
    })
    .await;
}

#[tokio::test]
async fn an_admin_resets_an_admins_and_a_deactivated_account_stays_so() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let second = account_with(&ctx, "masodik@example.test", &[Role::Admin], &[], |row| {
            turned_on(row);
            row.active = ActiveValue::Set(false);
        })
        .await;
        let response = reset(&server, &ctx, Some(&admin), second.id).await;
        assert_eq!(
            response.status_code(),
            StatusCode::OK,
            "{}",
            response.text()
        );
        let body = response.json::<Value>();
        assert_eq!(
            (&body["active"], &body["totp_enabled"], &body["roles"]),
            (&json!(false), &json!(false), &json!(["admin"]))
        );
        let stored = stored(&ctx, second.id).await;
        assert!(!stored.active);
        assert_eq!(stored.totp_enabled_at, None);
    })
    .await;
}

/// Resets the two-factor sign-in of an account while another transaction
/// holds its row for a grant edit, `insert` (given the account's id, the
/// statement that gives it a role or an extra grant), and checks that the
/// reset waited for it and was refused with `code` against the new grants,
/// changing nothing.
async fn refused_after_a_grant_edit(insert: fn(i64) -> String, code: &'static str) {
    with_server(|server, ctx| async move {
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let target = with_two_factor(&ctx, "anna@example.test", &[], &[]).await;
        with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| {
            let (server, ctx, manager, target) = (&server, &ctx, &manager, &target);
            async move {
                let edit = pool.begin().await.expect("begin the grant edit");
                // The row lock that an edit of the account's roles and extra
                // grants takes (`users::Model::lock_live_by_id`).
                let sql = format!(
                    "SELECT id FROM users WHERE id = {id} FOR NO KEY UPDATE; {insert}",
                    id = target.id,
                    insert = insert(target.id)
                );
                edit.execute_unprepared(&sql).await.expect(&sql);
                let (response, ()) = tokio::join!(
                    reset(server, ctx, Some(manager), target.id),
                    commit_once_one_waits(&ctx.db, edit)
                );
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    code,
                    &Value::Null,
                    &json!({}),
                    "after the grant edit",
                );
                assert_eq!(stored(ctx, target.id).await, *target);
                assert_eq!(code_owners(ctx).await, [target.id, target.id]);
                assert_eq!(entry_count(ctx).await, 0);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_account_that_becomes_an_admin_meanwhile_keeps_its_second_factor() {
    refused_after_a_grant_edit(
        |id| {
            format!(
                "INSERT INTO user_roles (user_id, role_id) VALUES ({id}, {role})",
                role = Role::Admin.id()
            )
        },
        "user.admin_account",
    )
    .await;
}

#[tokio::test]
async fn an_account_that_gets_a_permission_meanwhile_keeps_its_second_factor() {
    refused_after_a_grant_edit(
        |id| {
            format!(
                "INSERT INTO user_permissions (user_id, permission) VALUES ({id}, '{grant}')",
                grant = Permission::ViewLogs.name()
            )
        },
        "user.more_rights",
    )
    .await;
}

#[tokio::test]
async fn the_account_says_whether_two_factor_is_on_and_nothing_else_of_it() {
    with_server(|server, ctx| async move {
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let on = with_two_factor(&ctx, "be@example.test", &[], &[]).await;
        let started = account_with(&ctx, "elkezdett@example.test", &[], &[], |row| {
            row.totp_secret_encrypted = ActiveValue::Set(Some(b"invented secret".to_vec()));
        })
        .await;
        let token = session_token(&ctx, &manager, SessionScope::Admin);
        for (user, expected) in [(&on, true), (&started, false), (&manager, false)] {
            let record = server
                .get(&format!("/api/admin/users/{}", user.id))
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .await;
            assert_eq!(record.status_code(), StatusCode::OK);
            let body = record.json::<Value>();
            assert_eq!(body["totp_enabled"], json!(expected), "{body}");
            let text = record.text();
            for secret in ["invented", &LAST_STEP.to_string(), STORED_CODE] {
                assert!(!text.contains(secret), "{secret} in {text}");
            }
        }
        let list = server
            .get("/api/admin/users?sort=id&order=ASC")
            .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
            .await;
        let body = list.json::<Value>();
        let flags: Vec<_> = body["data"]
            .as_array()
            .expect("a page")
            .iter()
            .map(|account| account["totp_enabled"].clone())
            .collect();
        assert_eq!(flags, [json!(false), json!(true), json!(false)], "{body}");
    })
    .await;
}

#[tokio::test]
async fn the_reset_and_the_entry_are_one_transaction() {
    // A failure after the reset's writes rolls them back: the entry is
    // refused, so the secret, the codes and the sessions stay.
    with_server(|server, ctx| async move {
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let target = with_two_factor(&ctx, "anna@example.test", &[], &[]).await;
        refuse_entries(&ctx).await;

        let response = reset(&server, &ctx, Some(&manager), target.id).await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(stored(&ctx, target.id).await, target);
        assert_eq!(code_owners(&ctx).await, [target.id, target.id]);
    })
    .await;
}
