//! `POST /api/admin/users/{id}/temporary-password` (parity AUTH-05, AUTH-09;
//! ADR 0006 §2, §4, §5, ADR 0007 §4-§6, ADR 0011 §4, §5, ADR 0061, ADR 0062,
//! ADR 0070).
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
//! `must_change_password`, the expiry and the issuer. The old password stops
//! working, the account's unused reset links are gone, its sessions end, the
//! lock that failed sign-ins put on its e-mail address ends while the window
//! of a client address stays (ADR 0070 §3), and a
//! `temporary_password_issued` entry names the issuer. No revision is written
//! and `updated_at` stays, so the account's version does not move and the
//! issue states none (ADR 0064 §1). The password then opens only the forced
//! password change, which refuses it as the new one (ADR 0061 §1) and clears
//! the issuer with the expiry, and nothing from its expiry on, while a
//! session opened in time still finishes (§2). An account with two-factor
//! sign-in on takes its code between the password and the change (ADR 0067),
//! or one of its recovery codes in the code's place (ADR 0074), and a
//! script sends the code beside the password (ADR 0006 §3, ADR 0072).
//!
//! Every sign-in with it asks the issue's rule again (ADR 0070 §2): one
//! whose issuer lost `edit users`, was deactivated or moved to the trash, or
//! whose account got the `admin` role or a permission that the issuer lacks,
//! is a wrong password, byte for byte, counted and locking like one, while
//! one that the system issued stands. The rule belongs to the password step:
//! a script's code is checked only after it, so a refusal leaves a right
//! code unused, and the code step that follows a passed check, with the
//! app's code or a recovery code, asks it no more. Every account and
//! password is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::Actor,
        authz::{Permission, Role},
        credentials::{TEMPORARY_PASSWORD_ALPHABET, TEMPORARY_PASSWORD_LENGTH},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
        totp::step_at,
    },
    models::{
        activity_log::{self, RequestContext},
        login_throttle_accounts,
        password_hashing::PasswordHashing,
        revisions,
        users::{self, Model as User},
    },
};
use std::{num::NonZeroUsize, sync::mpsc, time::Duration};

use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, ConnectionTrait, EntityTrait, IntoActiveModel, PaginatorTrait, TransactionTrait,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, write},
    admin_reset_link::{issue as issue_reset_link, links, stored, token_of},
    auth_change_password::{
        EMAIL, LOGIN, ME, NEW, WRONG, assert_refused, change, entries, instant,
        while_nothing_can_be_hashed,
    },
    auth_password_hashing::observable,
    auth_reset_password::reset,
    auth_throttle::login_samples,
    auth_totp::{
        code_at, code_step, me_scope, mfa_cookie_header, mfa_token,
        session_token as code_step_session, two_factor_account,
    },
    auth_totp_recovery::{recovery_step, used_codes, with_codes},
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
/// The address of the client that signs in, as the router appends it.
const SIGN_IN_CLIENT: &str = "203.0.113.20";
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
/// scripts' sign-in) from [`SIGN_IN_CLIENT`].
async fn sign_in(server: &TestServer, path: &str, password: &str) -> TestResponse {
    sign_in_from(server, path, SIGN_IN_CLIENT, EMAIL, password).await
}

/// Signs `email` in with `password` at `path` from the client address
/// `client`.
async fn sign_in_from(
    server: &TestServer,
    path: &str,
    client: &str,
    email: &str,
    password: &str,
) -> TestResponse {
    server
        .post(path)
        .add_header("x-forwarded-for", client)
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// Signs [`EMAIL`] in at the scripts' sign-in with `password` and the code
/// of the authenticator app beside it (ADR 0006 §3, ADR 0072), from
/// [`SIGN_IN_CLIENT`].
async fn script_sign_in(server: &TestServer, password: &str, code: &str) -> TestResponse {
    server
        .post(TOKEN)
        .add_header("x-forwarded-for", SIGN_IN_CLIENT)
        .json(&json!({ "email": EMAIL, "password": password, "code": code }))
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
            temp_password_issued_by: Some(editor.id),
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
        assert_eq!(account.temp_password_issued_by, None);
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
    // forced change (ADR 0006 §4, §6, ADR 0067), and a script that sends it
    // without the code gets the `401` of a wrong password (ADR 0006 §3,
    // ADR 0072); one with the code is
    // `a_two_factor_account_is_refused_at_the_password_step_with_no_code_step`'s.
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
        assert_eq!(account.temp_password_issued_by, None);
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
        // Until then the expired password kept its columns, its issuer
        // included; the change clears them all.
        assert_eq!(
            stored(&ctx, target.id).await.temp_password_issued_by,
            Some(editor.id)
        );
        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let account = stored(&ctx, target.id).await;
        assert_eq!(
            (
                account.must_change_password,
                account.temp_password_expires_at,
                account.temp_password_issued_by
            ),
            (false, None, None)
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

/// Asserts the throttle's answer.
fn assert_locked(response: &TestResponse) {
    assert_refused(
        response,
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_attempts",
        None,
    );
}

/// The temporary password's issuer as stored for the account `id`.
async fn issuer_of(ctx: &AppContext, id: i64) -> Option<i64> {
    stored(ctx, id).await.temp_password_issued_by
}

#[tokio::test]
async fn issuing_ends_the_lock_on_the_accounts_address_in_any_spelling() {
    // ADR 0066 §3, ADR 0070 §3 (research: DECISIONS R53 (D232)).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        // Five failures lock the address, typed in another spelling.
        let spelt = EMAIL.to_uppercase();
        for _ in 0..5 {
            let failed = sign_in_from(&server, LOGIN, SIGN_IN_CLIENT, &spelt, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        }
        assert_locked(&sign_in(&server, LOGIN, OLD).await);

        // A refused issue, and an issue that fails and rolls back, end
        // nothing.
        let writer = granted(&ctx, "iro@example.test", &[]).await;
        let refused = issue(&server, &ctx, Some(&writer), target.id).await;
        assert_eq!(refused.status_code(), StatusCode::FORBIDDEN);
        let refuse = "ALTER TABLE activity_log ADD CONSTRAINT refuse CHECK \
                      (action <> 'temporary_password_issued')";
        write(&ctx, refuse).await;
        let failed = issue(&server, &ctx, Some(&editor), target.id).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        write(&ctx, "ALTER TABLE activity_log DROP CONSTRAINT refuse").await;
        assert_locked(&sign_in(&server, LOGIN, OLD).await);

        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        // The new password works at once, from the client that failed, in
        // either spelling.
        let signed_in = sign_in_from(&server, LOGIN, SIGN_IN_CLIENT, &spelt, &password).await;
        assert_eq!(signed_in.text(), r#"{"step":"change_password"}"#);
        // `temporary_password_issued` records it; the unlock of the
        // account's page is another action.
        let log = entries(&ctx).await;
        let actions: Vec<_> = log.iter().map(|(action, ..)| action.as_str()).collect();
        assert!(actions.contains(&"temporary_password_issued"), "{log:?}");
        assert!(!actions.contains(&"account_unlocked"), "{log:?}");
    })
    .await;
}

#[tokio::test]
async fn issuing_leaves_the_lock_on_a_client_address() {
    // ADR 0070 §3: the windows of client addresses stay.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        // Twenty failures from the client fill its window: nineteen for other
        // addresses, so that none of them is locked, and the account's.
        for number in 0..19 {
            let email = format!("nincs{number}@example.test");
            let failed = sign_in_from(&server, LOGIN, SIGN_IN_CLIENT, &email, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        }
        let failed = sign_in(&server, LOGIN, WRONG).await;
        assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        assert_locked(&sign_in(&server, LOGIN, OLD).await);

        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        // The counters of the nineteen other addresses stay; only the
        // account's went.
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
        assert_eq!(counters.expect("count"), 19);
        // The client still waits for its window; another one signs in.
        assert_locked(&sign_in(&server, LOGIN, &password).await);
        let other = sign_in_from(&server, LOGIN, "203.0.113.30", EMAIL, &password).await;
        assert_eq!(other.text(), r#"{"step":"change_password"}"#);
    })
    .await;
}

/// Why an issuer could no longer issue the temporary password that it
/// issued (ADR 0062 §2, ADR 0070 §2): the case, whether the issuer and the
/// account have the `admin` role, and the SQL that runs between the issue
/// and the sign-in. `{user}` and `{issuer}` are the ids, `{admin}` the role's
/// and `{logs}` the name of `view logs`. Every issuer has `edit users` as an
/// extra grant, also with the role, and no account has an extra grant.
const REFUSED_SIGN_INS: [(&str, bool, bool, &str); 6] = [
    (
        "the issuer edits no users any more",
        false,
        false,
        "DELETE FROM user_permissions WHERE user_id = {issuer}",
    ),
    (
        "the issuer is deactivated",
        false,
        false,
        "UPDATE users SET active = false WHERE id = {issuer}",
    ),
    (
        "the issuer is trashed",
        false,
        false,
        "UPDATE users SET deleted_at = now() WHERE id = {issuer}",
    ),
    // Only `edit users` is left, which issues nothing for an admin.
    (
        "the issuer is no admin any more",
        true,
        true,
        "DELETE FROM user_roles WHERE user_id = {issuer}",
    ),
    (
        "the account became an admin",
        false,
        false,
        "INSERT INTO user_roles (user_id, role_id) VALUES ({user}, {admin})",
    ),
    // ADR 0062 §2: a permission that the issuer does not hold.
    (
        "the account gained a permission that the issuer lacks",
        false,
        false,
        "INSERT INTO user_permissions (user_id, permission) VALUES ({user}, '{logs}')",
    ),
];

#[tokio::test]
async fn a_password_whose_issuer_could_not_issue_it_now_is_a_wrong_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        for (number, (case, admin_issuer, admin_user, sql)) in
            REFUSED_SIGN_INS.into_iter().enumerate()
        {
            let roles = |admin| if admin { &[Role::Admin][..] } else { &[] };
            let issuer_email = format!("kiado{number}@example.test");
            let edit_users = [Permission::EditUsers];
            let issuer = account_with(
                &ctx,
                &issuer_email,
                roles(admin_issuer),
                &edit_users,
                |_| {},
            )
            .await;
            let email = format!("fiok{number}@example.test");
            let user = account_with(&ctx, &email, roles(admin_user), &[], |_| {}).await;
            let password = password_of(&issue(&server, &ctx, Some(&issuer), user.id).await);
            assert_eq!(issuer_of(&ctx, user.id).await, Some(issuer.id), "{case}");
            let sql = sql
                .replace("{user}", &user.id.to_string())
                .replace("{issuer}", &issuer.id.to_string())
                .replace("{admin}", &Role::Admin.id().to_string())
                .replace("{logs}", Permission::ViewLogs.name());
            write(&ctx, &sql).await;
            let before = stored(&ctx, user.id).await;
            let entries_before = entries(&ctx).await.len();

            // A client of its own, whose window never fills; four failures
            // leave the address unlocked.
            let client = format!("203.0.113.{}", 100 + number);
            for path in [LOGIN, TOKEN] {
                let refused = sign_in_from(&server, path, &client, &email, &password).await;
                let wrong = sign_in_from(&server, path, &client, &email, WRONG).await;
                let status = StatusCode::UNAUTHORIZED;
                assert_refused(&refused, status, "invalid_credentials", None);
                assert_eq!(observable(&refused), observable(&wrong), "{case} at {path}");
            }

            // Nothing of the account changed, and each attempt counted as a
            // failed sign-in of the account.
            assert_eq!(stored(&ctx, user.id).await, before, "{case}");
            let log = entries(&ctx).await;
            let failed = (String::from("login_failed"), Some(user.id), Actor::System);
            assert_eq!(log[entries_before..], vec![failed; 4], "{case}");
        }
        let failures = (REFUSED_SIGN_INS.len() * 4).to_string();
        assert_eq!(login_samples(&ctx), [failures.as_str(), "0", "0", "0"]);
    })
    .await;
}

/// An invented password that the system issues for the account.
const SYSTEMS: &str = "a rendszer jelszava 2026";

#[tokio::test]
async fn a_refused_password_works_once_its_reason_is_gone_and_the_systems_always() {
    let now = instant();
    with_server_at(now, |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let grant = format!(
            "INSERT INTO user_permissions (user_id, permission) VALUES ({}, '{}')",
            target.id,
            Permission::ViewLogs.name()
        );
        write(&ctx, &grant).await;
        let refused = sign_in(&server, LOGIN, &password).await;
        assert_refused(
            &refused,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            None,
        );
        let revoke = format!("DELETE FROM user_permissions WHERE user_id = {}", target.id);
        write(&ctx, &revoke).await;
        let signed_in = sign_in(&server, LOGIN, &password).await;
        assert_eq!(signed_in.text(), r#"{"step":"change_password"}"#);

        // The system's temporary password, as the `create_account` task
        // (`backend3::tasks::create_account`, parity AUTH-09) issues it, has
        // no issuer whose rights could limit it: it stands for an admin with
        // every grant.
        let txn = ctx.db.begin().await.expect("begin");
        let account = users::Model::lock_live_by_id(&txn, target.id).await;
        let account = account.expect("the account").into_active_model();
        let hash = users::hash_password(SYSTEMS).expect("hash");
        let request = RequestContext {
            request_id: None,
            ip: None,
        };
        let expires_at = now + TimeDelta::hours(72);
        // Boxed, because the future is larger than clippy's `large_futures`
        // allows.
        let issued = Box::pin(account.issue_temporary_password(
            &txn,
            Actor::System,
            hash,
            expires_at,
            request,
        ));
        let issued = issued.await.expect("the system's issue");
        txn.commit().await.expect("commit");
        assert_eq!(issued.temp_password_issued_by, None);
        let admin = format!(
            "INSERT INTO user_roles (user_id, role_id) VALUES ({}, {}); {grant}",
            target.id,
            Role::Admin.id()
        );
        write(&ctx, &admin).await;
        // The browser goes on to the change, and a script to its refusal.
        let browser = sign_in(&server, LOGIN, SYSTEMS).await;
        assert_eq!(browser.text(), r#"{"step":"change_password"}"#);
        let script = sign_in(&server, TOKEN, SYSTEMS).await;
        let status = StatusCode::FORBIDDEN;
        assert_refused(&script, status, "password_change_required", None);
    })
    .await;
}

#[tokio::test]
async fn a_two_factor_account_is_refused_at_the_password_step_with_no_code_step() {
    // The check belongs to the password step (ADR 0070 §2): a refusal sets no
    // `mfa` cookie, and a passed check goes on to the code and the change.
    // A script sends its code with the password, and the code is checked
    // after the password (ADR 0006 §3, ADR 0072 §1), so a right code that
    // comes with a refused temporary password is not checked: the sign-in
    // fails like a wrong password, counted once, and the code stays unused,
    // so that it opens the forced change once the reason is gone.
    let now = instant();
    with_server_at(now, |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let deactivate = format!("UPDATE users SET active = false WHERE id = {}", editor.id);
        write(&ctx, &deactivate).await;
        let before = stored(&ctx, target.id).await;
        let entries_before = entries(&ctx).await.len();

        let refused = sign_in(&server, LOGIN, &password).await;
        let wrong = sign_in(&server, LOGIN, WRONG).await;
        assert_refused(
            &refused,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            None,
        );
        assert!(refused.maybe_header("set-cookie").is_none());
        assert_eq!(observable(&refused), observable(&wrong));

        let code = code_at(now, 0);
        let script = script_sign_in(&server, &password, &code).await;
        let script_wrong = script_sign_in(&server, WRONG, &code).await;
        assert_refused(
            &script,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            None,
        );
        assert_eq!(observable(&script), observable(&script_wrong));

        // Nothing of the account changed, the code's step included, and each
        // attempt counted as one failed sign-in of the account.
        assert_eq!(stored(&ctx, target.id).await, before);
        let failed = (String::from("login_failed"), Some(target.id), Actor::System);
        assert_eq!(entries(&ctx).await[entries_before..], vec![failed; 4]);

        let activate = format!("UPDATE users SET active = true WHERE id = {}", editor.id);
        write(&ctx, &activate).await;
        // The same code, never checked, now opens the script's forced change,
        // which uses it (ADR 0006 §3, §6).
        let script = script_sign_in(&server, &password, &code).await;
        let status = StatusCode::FORBIDDEN;
        assert_refused(&script, status, "password_change_required", None);
        let after = stored(&ctx, target.id).await;
        assert_eq!(after.totp_last_step, Some(step_at(now.timestamp())));
        assert!(after.must_change_password);

        // The browser's code step, with the next code, as the used one never
        // signs in again.
        let step = sign_in(&server, LOGIN, &password).await;
        assert_eq!(step.text(), r#"{"step":"totp"}"#);
        let cookie = mfa_cookie_header(&mfa_token(&step));
        let code = code_step(&server, Some(&cookie), &code_at(now, 1)).await;
        assert_eq!(code.text(), r#"{"step":"change_password"}"#);
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_after_a_passed_check_opens_only_the_change_and_asks_no_more() {
    // A recovery code stands in for the app's code at the code step
    // (ADR 0006 §6, ADR 0074 §1): after a temporary password it opens only
    // the forced change, as the app's code does, and the issue's rule, which
    // belongs to the password step, is not asked there again (ADR 0070 §2),
    // so an issuer deactivated after a passed check does not stop it.
    let test = with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &target).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);

        let step = sign_in(&server, LOGIN, &password).await;
        assert_eq!(step.text(), r#"{"step":"totp"}"#);
        let cookie = mfa_cookie_header(&mfa_token(&step));
        let deactivate = format!("UPDATE users SET active = false WHERE id = {}", editor.id);
        write(&ctx, &deactivate).await;

        let response = recovery_step(&server, &cookie, &codes[0]).await;
        assert_eq!(
            response.status_code(),
            StatusCode::OK,
            "{}",
            response.text()
        );
        assert_eq!(response.text(), r#"{"step":"change_password"}"#);
        let session = code_step_session(&response);
        let scope = me_scope(&server, &session).await;
        assert_eq!(scope, Ok("password_change".to_owned()));
        assert_eq!(used_codes(&ctx).await, 1);
        let account = stored(&ctx, target.id).await;
        assert_eq!(account.last_login_at, None);
        assert_eq!(account.temp_password_issued_by, Some(editor.id));

        // The change finishes, as after the app's code, and ends the
        // temporary password with its issuer.
        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let account = stored(&ctx, target.id).await;
        assert_eq!(account.temp_password_expires_at, None);
        assert_eq!(account.temp_password_issued_by, None);
        assert!(!account.must_change_password);
    });
    // Boxed: the future is larger than clippy's `large_futures` allows.
    Box::pin(test).await;
}

#[tokio::test]
async fn a_refused_password_counts_and_locks_like_a_wrong_one() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let trash = format!(
            "UPDATE users SET deleted_at = now() WHERE id = {}",
            editor.id
        );
        write(&ctx, &trash).await;

        // Two wrong passwords and three refused temporary ones, from the
        // browser and from a script: the fifth failure locks the address
        // (ADR 0023 §3), which then refuses even this password.
        for (path, password) in [
            (LOGIN, WRONG),
            (TOKEN, WRONG),
            (LOGIN, password.as_str()),
            (TOKEN, password.as_str()),
            (LOGIN, password.as_str()),
        ] {
            let failed = sign_in(&server, path, password).await;
            let status = StatusCode::UNAUTHORIZED;
            assert_refused(&failed, status, "invalid_credentials", None);
        }
        assert_locked(&sign_in(&server, LOGIN, &password).await);

        let log = entries(&ctx).await;
        let entry = |action: &str| (action.to_owned(), Some(target.id), Actor::System);
        let mut expected = vec![(
            "temporary_password_issued".to_owned(),
            Some(target.id),
            Actor::User(editor.id),
        )];
        expected.extend(std::iter::repeat_n(entry("login_failed"), 5));
        expected.push(entry("account_locked"));
        assert_eq!(log, expected);
        assert_eq!(login_samples(&ctx), ["5", "1", "0", "1"]);
    })
    .await;
}

#[tokio::test]
async fn the_issuer_is_stored_replaced_and_cleared_with_the_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let second = granted(&ctx, "masodik@example.test", &[Permission::EditUsers]).await;
        let target = target(&ctx).await;
        assert_eq!(issuer_of(&ctx, target.id).await, None);

        password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        assert_eq!(issuer_of(&ctx, target.id).await, Some(editor.id));
        // A second issue replaces it with its own issuer.
        let password = password_of(&issue(&server, &ctx, Some(&second), target.id).await);
        assert_eq!(issuer_of(&ctx, target.id).await, Some(second.id));

        // The forced change ends the temporary password, and its issuer.
        let browser = sign_in(&server, LOGIN, &password).await;
        let session = renewed_cookie(&browser).expect("a session cookie").token;
        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(issuer_of(&ctx, target.id).await, None);

        // So does the use of a reset link, which the account gets while its
        // temporary password is pending.
        password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let token = token_of(&issue_reset_link(&server, &ctx, Some(&editor), target.id).await);
        assert_eq!(issuer_of(&ctx, target.id).await, Some(editor.id));
        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        let account = stored(&ctx, target.id).await;
        assert_eq!(
            (
                account.must_change_password,
                account.temp_password_expires_at,
                account.temp_password_issued_by
            ),
            (false, None, None)
        );

        // The database keeps no issuer without a temporary password's expiry.
        let sql = format!(
            "UPDATE users SET temp_password_issued_by = {} WHERE id = {}",
            editor.id, target.id
        );
        let refused = ctx.db.execute_unprepared(&sql).await;
        let error = refused
            .expect_err("an issuer without an expiry")
            .to_string();
        assert!(
            error.contains("users_temp_password_issuer_pending"),
            "{error}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_role_given_while_the_sign_in_waits_for_the_account_is_seen() {
    // The password step's record waits for the role edit that holds the
    // account's row, and then asks the rule with the new role (ADR 0070 §2).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let editor = editor(&ctx).await;
        let target = target(&ctx).await;
        let password = password_of(&issue(&server, &ctx, Some(&editor), target.id).await);
        let before = stored(&ctx, target.id).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, 1, |pool| {
            let (server, ctx, password, target) = (&server, &ctx, &password, &target);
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
                    sign_in(server, LOGIN, password),
                    commit_once_one_waits(&ctx.db, edit)
                );
                let status = StatusCode::UNAUTHORIZED;
                assert_refused(&response, status, "invalid_credentials", None);
            }
        }))
        .await;
        assert_eq!(stored(&ctx, target.id).await, before);
    })
    .await;
}
