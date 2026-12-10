//! `POST /api/admin/users/{id}/temporary-password` (parity AUTH-05, AUTH-09;
//! ADR 0006 §2, §4, §5, ADR 0007 §4-§6, ADR 0011 §4, §5, ADR 0061, ADR 0062).
//!
//! Who may issue a temporary password: the same as for a reset link
//! (`admin_reset_link.rs`): `edit users`, never for one's own account
//! (`403 user.own_credential`), for an account with the `admin` role only
//! with that role (`403 user.admin_account`), and only for an account none of
//! whose permissions the issuer lacks (`403 user.more_rights`). A refusal
//! writes nothing, and costs no hash.
//!
//! What an issue does: the answer shows the password once, with its expiry
//! from the app clock, and the database keeps its Argon2id hash with
//! `must_change_password` and the expiry. The old password stops working, the
//! account's unused reset links are gone, its sessions end, and a
//! `temporary_password_issued` entry names the issuer. No revision is written
//! and `updated_at` stays, so the account's version does not move and the
//! issue states none (ADR 0064 §1). The password then opens only the forced
//! password change, which refuses it as the new one (ADR 0061 §1), and nothing
//! from its expiry on, while a session opened in time still finishes (§2). An
//! account with two-factor sign-in on takes its code between the password and
//! the change (ADR 0067). Every account and password is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        credentials::{TEMPORARY_PASSWORD_ALPHABET, TEMPORARY_PASSWORD_LENGTH},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{
        activity_log,
        password_hashing::PasswordHashing,
        revisions,
        users::{self, Model as User},
    },
};
use std::{num::NonZeroUsize, sync::mpsc, time::Duration};

use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue, ConnectionTrait, EntityTrait, PaginatorTrait, TransactionTrait};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, write},
    admin_reset_link::{issue as issue_reset_link, links, stored, token_of},
    auth_change_password::{
        EMAIL, LOGIN, ME, NEW, assert_refused, change, earlier_failures, instant,
        while_nothing_can_be_hashed,
    },
    auth_totp::{
        code_at, code_step, me_scope, mfa_cookie_header, mfa_token,
        session_token as code_step_session, two_factor_account,
    },
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    concurrent::{commit_once_one_waits, with_second_pool},
    session_refresh::{cookie_header, renewed_cookie},
    with_server, with_server_at,
};

/// The address of the issuer's client, as the router appends it.
const CLIENT: &str = "198.51.100.7";
/// The scripts' sign-in.
const TOKEN: &str = "/api/admin/auth/token";
/// An invented password that the account had before the issue.
const OLD: &str = "régi jelszó 2025";

/// Issues a temporary password for the account `id` as `user`, or without a
/// session, as the admin does: without a body.
async fn issue(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    id: impl std::fmt::Display,
) -> TestResponse {
    let mut request = server
        .method(
            Method::POST,
            &format!("/api/admin/users/{id}/temporary-password"),
        )
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    request.await
}

/// The password that `response` answers, checked for its form.
fn password_of(response: &TestResponse) -> String {
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{}",
        response.text()
    );
    let body = response.json::<Value>();
    let password = body["password"].as_str().expect("a password").to_owned();
    assert_eq!(password.len(), TEMPORARY_PASSWORD_LENGTH, "{password}");
    assert!(
        password
            .bytes()
            .all(|byte| TEMPORARY_PASSWORD_ALPHABET.contains(&byte)),
        "{password}"
    );
    password
}

/// An editor who may issue a credential for [`target`]'s account.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "kezelo@example.test", &[Permission::EditUsers]).await
}

/// The live, active account [`EMAIL`] with no grants and the password
/// [`OLD`].
async fn target(ctx: &AppContext) -> User {
    account_with(ctx, EMAIL, &[], &[], |user| {
        let hash = users::hash_password(OLD).expect("hash");
        user.password_hash = ActiveValue::Set(Some(hash));
        user.updated_at = ActiveValue::Set(instant().fixed_offset());
    })
    .await
}

/// Signs [`EMAIL`] in with `password` at `path` (the browser's or the
/// scripts' sign-in).
async fn sign_in(server: &TestServer, path: &str, password: &str) -> TestResponse {
    server
        .post(path)
        .add_header("x-forwarded-for", "203.0.113.20")
        .json(&json!({ "email": EMAIL, "password": password }))
        .await
}

/// Awaits `during` while another hash holds the only hashing permit, which a
/// request waits for until `during` is over, then lets the request hash.
async fn while_the_hash_waits(ctx: &AppContext, during: impl Future<Output = ()>) {
    // Long enough for any machine: the permit is let go as soon as `during`
    // is over.
    let hashing = PasswordHashing::new(NonZeroUsize::MIN, Duration::from_secs(60));
    ctx.shared_store.insert(hashing.clone());
    let (started, has_started) = oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let held = hashing.run(move || {
        let _ = started.send(());
        released.recv_timeout(Duration::from_secs(120)).is_ok()
    });
    let (held, ()) = tokio::join!(held, async {
        has_started.await.expect("the hash started");
        during.await;
        release.send(()).expect("the hash still runs");
    });
    assert_eq!(held.expect("no panic"), Ok(true));
}

/// How many activity entries and revisions there are.
async fn history(ctx: &AppContext) -> (u64, u64) {
    let entries = activity_log::Entity::find().count(&ctx.db).await;
    let revisions = revisions::Entity::find().count(&ctx.db).await;
    (
        entries.expect("count the entries"),
        revisions.expect("count the revisions"),
    )
}

#[tokio::test]
async fn a_password_is_shown_once_stored_as_a_hash_and_logged() {
    let now: DateTime<Utc> = instant();
    with_server_at(now, |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;

        let response = issue(&server, &ctx, Some(&editor), target.id).await;

        let password = password_of(&response);
        assert_eq!(response.header("cache-control"), "no-store");
        // `temp_password_ttl_secs` of the test configuration is 72 hours.
        let expires_at = now + TimeDelta::hours(72);
        let body = response.json::<Value>();
        assert_eq!(body["expires_at"], json!(expires_at));
        assert_eq!(body.as_object().expect("an object").len(), 2, "{body}");

        // The new hash, the flag, the expiry and the version change; nothing
        // else, `updated_at` included (ADR 0011 §4).
        let account = stored(&ctx, target.id).await;
        let hash = account.password_hash.clone().expect("a hash");
        assert!(hash.starts_with("$argon2id$"), "an Argon2id hash");
        assert!(account.verify_password(&password));
        assert!(!account.verify_password(OLD));
        let expected = User {
            password_hash: Some(hash),
            must_change_password: true,
            temp_password_expires_at: Some(expires_at.fixed_offset()),
            token_version: target.token_version + 1,
            ..target.clone()
        };
        assert_eq!(account, expected);
        assert_eq!(history(&ctx).await.1, 0, "no revision");

        let entries = activity_log::Entity::find().all(&ctx.db).await;
        let entries = entries.expect("read the entries");
        let [entry] = entries.as_slice() else {
            panic!("one entry: {entries:?}");
        };
        assert_eq!(entry.action, "temporary_password_issued");
        assert_eq!(entry.actor_id, Some(editor.id));
        assert_eq!(entry.entity_type.as_deref(), Some("users"));
        assert_eq!(entry.entity_id, Some(target.id));
        assert_eq!((&entry.label, &entry.details), (&None, &None));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        let ip = entry.ip.expect("the issuer's address").ip();
        assert_eq!(ip.to_string(), CLIENT);

        // A second issue makes another password, and only that one works.
        let second = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        assert_ne!(second, password);
        let account = stored(&ctx, target.id).await;
        assert!(account.verify_password(&second));
        assert!(!account.verify_password(&password));
    })
    .await;
}

#[tokio::test]
async fn the_password_opens_only_the_forced_change_which_refuses_it() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);

        // The old password is gone.
        let old = sign_in(&server, LOGIN, OLD).await;
        assert_refused(&old, StatusCode::UNAUTHORIZED, "invalid_credentials", None);

        // A script gets no token with it.
        let script = sign_in(&server, TOKEN, &password).await;
        let status = StatusCode::FORBIDDEN;
        assert_refused(&script, status, "password_change_required", None);

        // The browser gets a `password_change` session.
        let browser = sign_in(&server, LOGIN, &password).await;
        assert_eq!(browser.status_code(), StatusCode::OK);
        assert_eq!(browser.text(), r#"{"step":"change_password"}"#);
        let session = renewed_cookie(&browser).expect("a session cookie").token;
        let me = server.get(ME).add_header(COOKIE, cookie_header(&session));
        assert_eq!(me.await.json::<Value>()["scope"], json!("password_change"));

        // The temporary password itself is no new password (ADR 0061 §1).
        let same = change(&server, &session, &password, &password).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(&same, status, "password.unchanged", Some("new_password"));

        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let account = stored(&ctx, target.id).await;
        assert!(!account.must_change_password);
        assert_eq!(account.temp_password_expires_at, None);
        assert!(account.verify_password(NEW));
        let full = sign_in(&server, LOGIN, NEW).await;
        assert_eq!(full.text(), r#"{"step":"done"}"#);
        let temporary = sign_in(&server, LOGIN, &password).await;
        let status = StatusCode::UNAUTHORIZED;
        assert_refused(&temporary, status, "invalid_credentials", None);
    })
    .await;
}

#[tokio::test]
async fn a_two_factor_account_signs_in_with_it_and_its_code_to_the_forced_change() {
    // The temporary password replaces the password step only: two-factor
    // sign-in stays on, so the code step comes between the password and the
    // forced change (ADR 0006 §4, §6, ADR 0067), and a script, which takes no
    // code, gets nothing with it.
    let now = instant();
    with_server_at(now, |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);

        let script = sign_in(&server, TOKEN, &password).await;
        let status = StatusCode::UNAUTHORIZED;
        assert_refused(&script, status, "invalid_credentials", None);

        let step = sign_in(&server, LOGIN, &password).await;
        let mfa = mfa_token(&step);
        assert_eq!(step.text(), r#"{"step":"totp"}"#);
        let cookie = mfa_cookie_header(&mfa);
        let code = code_step(&server, Some(&cookie), &code_at(now, 0)).await;
        assert_eq!(code.status_code(), StatusCode::OK, "{}", code.text());
        assert_eq!(code.text(), r#"{"step":"change_password"}"#);
        let session = code_step_session(&code);
        let scope = me_scope(&server, &session).await;
        assert_eq!(scope, Ok("password_change".to_owned()));

        // The temporary password itself is no new password (ADR 0061 §1).
        let same = change(&server, &session, &password, &password).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(&same, status, "password.unchanged", Some("new_password"));

        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let account = stored(&ctx, target.id).await;
        assert!(!account.must_change_password);
        assert_eq!(account.temp_password_expires_at, None);
        assert!(account.verify_password(NEW));
        // Two-factor sign-in is still on: the new password leads to the code
        // step again.
        assert_eq!(account.totp_enabled_at, target.totp_enabled_at);
        let next = sign_in(&server, LOGIN, NEW).await;
        assert_eq!(next.text(), r#"{"step":"totp"}"#);
    })
    .await;
}

#[tokio::test]
async fn an_expired_password_opens_nothing_but_a_session_opened_in_time_finishes() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        let response = issue(&server, &ctx, Some(&editor), target.id).await;
        let password = password_of(&response);
        let body = response.json::<Value>();
        let until: DateTime<Utc> = body["expires_at"]
            .as_str()
            .expect("an instant")
            .parse()
            .expect("RFC 3339");

        // In time, a moment before the end.
        clock.set(until - TimeDelta::seconds(1));
        let in_time = sign_in(&server, LOGIN, &password).await;
        assert_eq!(in_time.text(), r#"{"step":"change_password"}"#);
        let session = renewed_cookie(&in_time).expect("a session cookie").token;

        // From its expiry on, both sign-ins refuse it like a wrong password.
        clock.set(until);
        for path in [LOGIN, TOKEN] {
            let late = sign_in(&server, path, &password).await;
            let status = StatusCode::UNAUTHORIZED;
            assert_refused(&late, status, "invalid_credentials", None);
        }

        // The session opened in time still finishes the change (ADR 0061 §2).
        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let account = stored(&ctx, target.id).await;
        assert_eq!(
            (
                account.must_change_password,
                account.temp_password_expires_at
            ),
            (false, None)
        );
    })
    .await;
}

#[tokio::test]
async fn the_accounts_sessions_and_unused_links_end_and_the_issuers_session_holds() {
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        let other = granted(&ctx, "mas@example.test", &[]).await;
        // A used link stays, as the record of its use; an unused one goes,
        // and so does nothing of another account.
        token_of(&issue_reset_link(&server, &ctx, Some(&editor), target.id).await);
        write(
            &ctx,
            "UPDATE password_reset_tokens SET used_at = CURRENT_TIMESTAMP",
        )
        .await;
        let others = token_of(&issue_reset_link(&server, &ctx, Some(&editor), other.id).await);
        token_of(&issue_reset_link(&server, &ctx, Some(&editor), target.id).await);
        let before = links(&ctx).await;
        assert_eq!(before.len(), 3);

        let target = stored(&ctx, target.id).await;
        let sessions =
            [&editor, &target].map(|user| session_token(&ctx, user, SessionScope::Admin));
        let status = |token: &str| {
            let request = server.get(ME).add_header(COOKIE, cookie_header(token));
            async move { request.await.status_code() }
        };
        for session in &sessions {
            assert_eq!(status(session).await, StatusCode::OK);
        }

        password_of(&issue(&server, &ctx, Some(&editor), target.id).await);

        let [issuer, account] = &sessions;
        assert_eq!(status(issuer).await, StatusCode::OK);
        assert_eq!(status(account).await, StatusCode::UNAUTHORIZED);
        let after = links(&ctx).await;
        let kept: Vec<_> = after.iter().map(|link| link.id).collect();
        assert_eq!(kept, [before[0].id, before[1].id]);
        assert!(after[0].used_at.is_some());
        assert_eq!(
            after[1].token_sha256,
            backend3::domain::credentials::reset_token_sha256(&others)
        );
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
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let trashed = granted(&ctx, "torolt@example.test", &[]).await;
        write(
            &ctx,
            &format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ),
        )
        .await;
        let trashed = stored(&ctx, trashed.id).await;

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
                Some(&manager),
                other.id.to_string(),
                403,
                "user.more_rights",
            ),
            // `publish posts` and the rest come with the writer's role.
            (
                Some(&manager),
                writer.id.to_string(),
                403,
                "user.more_rights",
            ),
            (
                Some(&manager),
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
        // Nothing can be hashed: a refusal answers before it would hash, so
        // none of them is the `503` of a busy server.
        while_nothing_can_be_hashed(&ctx, async {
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
        })
        .await;
        assert_eq!(history(&ctx).await, (0, 0));
        for user in [&editor, &other, &admin, &manager, &writer, &trashed] {
            assert_eq!(stored(&ctx, user.id).await, *user, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn a_busy_server_answers_503_and_changes_nothing() {
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        while_nothing_can_be_hashed(&ctx, async {
            let response = issue(&server, &ctx, Some(&editor), target.id).await;
            assert_envelope(
                &response,
                StatusCode::SERVICE_UNAVAILABLE,
                "server_busy",
                &Value::Null,
                &json!({}),
                "no hashing permit",
            );
            assert_eq!(response.header("retry-after"), "1");
        })
        .await;
        assert_eq!(stored(&ctx, target.id).await, target);
        assert_eq!(history(&ctx).await, (0, 0));
    })
    .await;
}

#[tokio::test]
async fn an_account_that_becomes_an_admin_before_the_check_gets_none() {
    // The first check waits for the role edit that holds the account's row,
    // and is then made against the new roles.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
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
                assert_eq!(stored(ctx, target.id).await, *target);
                assert_eq!(history(ctx).await, (0, 0));
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_account_that_gets_a_permission_while_the_password_is_hashed_gets_none() {
    // The first check passes; the grant is committed while the request waits
    // for its hash, so the check on the transaction that would store the
    // password refuses it. The request cannot hash before the grant is
    // committed, because the only hashing permit is held until then.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, editor, target) = (&server, &ctx, &editor, &target);
            async move {
                // The first check waits for this lock, so the test knows when
                // it runs.
                let hold = pool.begin().await.expect("begin the hold");
                let lock = format!(
                    "SELECT id FROM users WHERE id = {} FOR NO KEY UPDATE",
                    target.id
                );
                hold.execute_unprepared(&lock).await.expect(&lock);
                let grant = async {
                    commit_once_one_waits(&ctx.db, hold).await;
                    // The first check queued for the row before this
                    // statement was sent, so the row is granted here once its
                    // transaction has ended. Should this statement still come
                    // first, the first check refuses instead, with the same
                    // answer.
                    let edit = pool.begin().await.expect("begin the grant edit");
                    let sql = format!(
                        "SELECT id FROM users WHERE id = {id} FOR UPDATE; \
                         INSERT INTO user_permissions (user_id, permission) \
                         VALUES ({id}, '{grant}')",
                        id = target.id,
                        grant = Permission::ViewLogs.name()
                    );
                    edit.execute_unprepared(&sql).await.expect(&sql);
                    edit.commit().await.expect("commit the grant edit");
                };
                let (response, ()) = tokio::join!(
                    issue(server, ctx, Some(editor), target.id),
                    while_the_hash_waits(ctx, grant)
                );
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    "user.more_rights",
                    &Value::Null,
                    &json!({}),
                    "after the grant edit",
                );
                assert_eq!(stored(ctx, target.id).await, *target);
                assert_eq!(history(ctx).await, (0, 0));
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
            user.active = ActiveValue::Set(false);
        })
        .await;
        password_of(&issue(&server, &ctx, Some(&admin), second.id).await);
        let account = stored(&ctx, second.id).await;
        assert!(!account.active);
        assert!(account.must_change_password);
    })
    .await;
}

#[tokio::test]
async fn a_lock_on_the_accounts_address_stays() {
    // Only a used reset link ends the lock that failed sign-ins put on an
    // address (ADR 0066 §3); a temporary password leaves it.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        earlier_failures(&ctx, 5).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let locked = sign_in(&server, LOGIN, &password).await;
        assert_eq!(locked.status_code(), StatusCode::TOO_MANY_REQUESTS);
        let body = locked.json::<Value>();
        assert_eq!(body["error"], json!("too_many_attempts"));
    })
    .await;
}
