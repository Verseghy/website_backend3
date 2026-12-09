//! Two-factor sign-in on „Fiókom”: `POST /api/admin/account/totp/start`,
//! `/confirm` and `/disable` (ADR 0006 §2, §6; ADR 0011 §4, §5; ADR 0023 §3;
//! ADR 0065; parity AUTH-07, NEW-09).
//!
//! A start answers a new secret once and turns nothing on. One valid code
//! turns two-factor on; the password and a current code turn it off. Each of
//! the two ends every other session, gives this browser a new cookie and
//! writes `totp_enabled` or `totp_disabled`, without a revision or a change
//! of `updated_at`. The password and the code of a turn-off go through the
//! sign-in throttle as in the own password change, and a started step of
//! theirs runs to its end after a disconnect (ADR 0065). The codes come from
//! the stored secret, decrypted with the test configuration's key, at the
//! app clock's instant. Every account and password is invented
//! (`super::auth_change_password`).

use std::num::NonZeroUsize;

use axum::{
    Router,
    body::Body,
    http::{
        Request, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    controllers::admin::{routes::routes, two_factor::TwoFactorSettings},
    domain::{
        activity::Actor,
        session::SessionScope,
        session_cookie::cleared_session_cookie,
        totp::{SKEW_STEPS, STEP_SECS, TotpSecret, code_for_step, step_at},
        totp_enrolment::{base32, otpauth_uri},
        totp_secret::{PUBLISHED_LOCAL_KEY, TotpEncryptionKey, decrypt},
    },
    models::{activity_log, revisions, sign_in_connections::SignInConnections, users::Model},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::AppContext, controller::AppRoutes};
use sea_orm::{ConnectionTrait, EntityTrait, IntoActiveModel, PaginatorTrait, TransactionTrait};
use serde_json::{Value, json};

use super::{
    account::{counters, disconnect_once, lock_account, until},
    auth_change_password::{
        CLIENT, EMAIL, ME, PASSWORD, WRONG, account, assert_refused, earlier_failures, entries,
        instant, stored, token, token_with, while_no_connection_is_free,
        while_nothing_can_be_hashed,
    },
    auth_password_hashing::{HANG, fail, held_hash, one_permit, until_idle_after},
};
use crate::support::{
    ADMIN_ORIGIN,
    concurrent::{commit_once_one_waits, until_one_waits, with_second_pool},
    session_refresh::{cookie_header, jwt_secret, renewed_cookie, set_cookies, token_times},
    test_server, with_app_at, with_server_at,
};

const START: &str = "/api/admin/account/totp/start";
const CONFIRM: &str = "/api/admin/account/totp/confirm";
const DISABLE: &str = "/api/admin/account/totp/disable";

/// Posts `body`, or no body, to `path` with `token` in the session cookie,
/// as the admin UI does.
async fn post(server: &TestServer, path: &str, token: &str, body: Option<&Value>) -> TestResponse {
    let request = server
        .post(path)
        .add_header(COOKIE, cookie_header(token))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT);
    match body {
        Some(body) => request.json(body).await,
        None => request.await,
    }
}

/// The body of a confirmation with `code`.
fn confirming(code: &str) -> Value {
    json!({ "code": code })
}

/// The body of a turn-off with `password` and `code`.
fn turning_off(password: &str, code: &str) -> Value {
    json!({ "current_password": password, "code": code })
}

/// The key that the application encrypts the secrets with, as
/// `App::after_context` derived it from the test configuration.
fn key(ctx: &AppContext) -> TotpEncryptionKey {
    ctx.shared_store
        .get::<TwoFactorSettings>()
        .expect("the two-factor handle")
        .key
}

/// The secret stored for `user` now.
async fn stored_secret(ctx: &AppContext, user: &Model) -> TotpSecret {
    stored(ctx, user)
        .await
        .totp_secret(&key(ctx))
        .expect("it decrypts")
        .expect("a stored secret")
}

/// The code of `secret` for the step `offset` steps after the one of `now`.
fn code_at(secret: &TotpSecret, now: DateTime<Utc>, offset: i64) -> String {
    let step = step_at(now.timestamp()) + offset;
    code_for_step(secret, u64::try_from(step).expect("a step after the epoch"))
}

/// A code that no step around `now` has, so it is wrong whatever was used.
fn wrong_code(secret: &TotpSecret, now: DateTime<Utc>) -> String {
    let window: Vec<String> = (-SKEW_STEPS..=SKEW_STEPS)
        .map(|offset| code_at(secret, now, offset))
        .collect();
    (SKEW_STEPS + 2..SKEW_STEPS + 100)
        .map(|offset| code_at(secret, now, offset))
        .find(|code| !window.contains(code))
        .expect("another code")
}

/// Starts and confirms two-factor for `user` with the session `session`, at
/// the app clock's `now`, and returns the token of the new cookie and the
/// stored row.
async fn enrol(
    server: &TestServer,
    ctx: &AppContext,
    user: &Model,
    session: &str,
    now: DateTime<Utc>,
) -> (String, Model) {
    let started = post(server, START, session, None).await;
    assert_eq!(started.status_code(), StatusCode::OK);
    let secret = stored_secret(ctx, user).await;
    let body = confirming(&code_at(&secret, now, 0));
    let confirmed = post(server, CONFIRM, session, Some(&body)).await;
    assert_eq!(confirmed.status_code(), StatusCode::NO_CONTENT);
    let cookie = renewed_cookie(&confirmed).expect("a new session cookie");
    (cookie.token, stored(ctx, user).await)
}

/// The `/auth/me` answer for `token`.
async fn me_body(server: &TestServer, token: &str) -> TestResponse {
    server
        .get(ME)
        .add_header(COOKIE, cookie_header(token))
        .await
}

/// How many revisions the database holds.
async fn revision_count(ctx: &AppContext) -> u64 {
    revisions::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count")
}

/// A turn-off of `user`, who is enrolled, with `body`, for a router whose
/// client the test can disconnect ([`disconnect_once`]).
fn disable_request(ctx: &AppContext, user: &Model, body: &Value) -> Request<Body> {
    Request::post(DISABLE)
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, cookie_header(&token(ctx, user)))
        .header(ORIGIN, ADMIN_ORIGIN)
        .body(Body::from(body.to_string()))
        .expect("a request")
}

#[tokio::test]
async fn a_start_answers_the_secret_once_and_turns_nothing_on() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let response = post(&server, START, &session, None).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // No cache may keep the secret, and no session ended.
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(set_cookies(&response), Vec::<String>::new());
        let answer = response.json::<Value>();
        let secret = stored_secret(&ctx, &user).await;
        assert_eq!(
            answer,
            json!({
                "otpauth_uri": otpauth_uri("localhost", EMAIL, &secret),
                "secret": base32(secret.as_bytes()),
            })
        );
        assert_eq!(answer["secret"].as_str().map(str::len), Some(32));
        // Encrypted with the configured key, the published local one, and
        // tied to the account.
        let configured = TotpEncryptionKey::from_base64(PUBLISHED_LOCAL_KEY).expect("a key");
        assert_eq!(key(&ctx), configured);
        let stored_bytes = stored(&ctx, &user).await.totp_secret_encrypted;
        let stored_bytes = stored_bytes.expect("a stored secret");
        let decrypted = decrypt(&configured, user.id, &stored_bytes).expect("it decrypts");
        assert_eq!(decrypted.as_bytes(), secret.as_bytes());
        assert!(decrypt(&configured, user.id + 1, &stored_bytes).is_err());

        // Only the secret is stored: two-factor is off, every session holds,
        // and nothing is logged.
        let after = stored(&ctx, &user).await;
        assert_eq!(after.totp_secret_encrypted.as_ref().map(Vec::len), Some(48));
        assert_eq!(
            after,
            Model {
                totp_secret_encrypted: after.totp_secret_encrypted.clone(),
                ..user.clone()
            }
        );
        let me = me_body(&server, &session).await;
        assert_eq!(me.status_code(), StatusCode::OK);
        assert_eq!(me.json::<Value>()["totp_enabled"], json!(false));
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(revision_count(&ctx).await, 0);

        // A second start replaces the secret, with a fresh nonce.
        let again = post(&server, START, &session, None).await;
        assert_eq!(again.status_code(), StatusCode::OK);
        let replaced = stored(&ctx, &user).await;
        assert_ne!(replaced.totp_secret_encrypted, after.totp_secret_encrypted);
        let new_secret = stored_secret(&ctx, &user).await;
        assert_ne!(new_secret.as_bytes(), secret.as_bytes());
        assert_eq!(
            again.json::<Value>()["secret"],
            json!(base32(new_secret.as_bytes()))
        );
        // The first secret's code no longer confirms anything.
        let old = confirming(&code_at(&secret, instant(), 0));
        let refused = post(&server, CONFIRM, &session, Some(&old)).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(&refused, status, "totp.code_wrong", Some("code"));
    })
    .await;
}

#[tokio::test]
async fn a_confirmed_code_turns_two_factor_on_and_keeps_this_session_only() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let user = account(&ctx).await;
        let browser = token(&ctx, &user);
        let elsewhere = user
            .generate_session_token(
                SessionScope::Admin,
                &jwt_secret(&ctx),
                7200,
                instant() - TimeDelta::hours(1),
            )
            .expect("signed");
        let started = post(&server, START, &browser, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        // Within the step, and the next step's code too (ADR 0006 §6, "Clock
        // skew"), typed as the apps show it.
        let now = clock.advance(TimeDelta::seconds(STEP_SECS - 1));
        let code = code_at(&secret, now, 1);
        let spaced = format!("{} {}", &code[..3], &code[3..]);

        let response = post(&server, CONFIRM, &browser, Some(&confirming(&spaced))).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        assert!(response.as_bytes().is_empty());
        assert_eq!(response.header("cache-control"), "no-store");
        let cookie = renewed_cookie(&response).expect("a new session cookie");
        assert_eq!(cookie.max_age, 7200);
        // The absolute limit still counts from the sign-in.
        assert_eq!(
            token_times(&ctx, &cookie.token).auth_time,
            instant().timestamp()
        );
        let me = me_body(&server, &cookie.token).await;
        assert_eq!(me.status_code(), StatusCode::OK);
        assert_eq!(me.json::<Value>()["totp_enabled"], json!(true));
        for old in [&browser, &elsewhere] {
            let ended = me_body(&server, old).await;
            assert_eq!(ended.status_code(), StatusCode::UNAUTHORIZED);
        }

        // An account event (ADR 0011 §4): the two-factor columns and the
        // version changed, and nothing else; the code's step is used.
        let after = stored(&ctx, &user).await;
        let step = step_at(now.timestamp()) + 1;
        assert_eq!(
            after,
            Model {
                token_version: user.token_version + 1,
                totp_enabled_at: after.totp_enabled_at,
                totp_last_step: Some(step),
                ..pending
            }
        );
        let log = activity_log::Entity::find().all(&ctx.db).await;
        let log = log.expect("read the log");
        let [entry] = &log[..] else {
            panic!("one entry expected: {log:?}");
        };
        assert_eq!(
            (entry.action.as_str(), entry.entity_type.as_deref()),
            ("totp_enabled", Some("users"))
        );
        assert_eq!(
            (entry.entity_id, entry.actor_id),
            (Some(user.id), Some(user.id))
        );
        assert_eq!(entry.label, None);
        assert_eq!(entry.ip.map(|ip| ip.ip().to_string()), Some(CLIENT.into()));
        assert_eq!(
            entry.request_id.as_deref(),
            response.header("x-request-id").to_str().ok()
        );
        // Both instants are PostgreSQL's, of the one transaction.
        assert_eq!(after.totp_enabled_at, Some(entry.occurred_at));
        assert_eq!(revision_count(&ctx).await, 0);
        // Nothing was counted: no password was asked.
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_wrong_or_malformed_code_turns_nothing_on() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        let wrong = confirming(&wrong_code(&secret, instant()));
        let refused = post(&server, CONFIRM, &session, Some(&wrong)).await;
        assert_refused(&refused, status, "totp.code_wrong", Some("code"));
        for (typed, error) in [
            ("", "field_required"),
            (" \t", "field_required"),
            ("12345", "totp.code_malformed"),
            ("1234567", "totp.code_malformed"),
            ("12a456", "totp.code_malformed"),
            ("123-456", "totp.code_malformed"),
        ] {
            let refused = post(&server, CONFIRM, &session, Some(&confirming(typed))).await;
            assert_refused(&refused, status, error, Some("code"));
        }
        for body in [
            json!({}),
            json!({ "code": 123_456 }),
            json!({ "code": "123456", "secret": "X" }),
        ] {
            let refused = post(&server, CONFIRM, &session, Some(&body)).await;
            assert_refused(&refused, status, "invalid_body", None);
        }
        // A wrong code of a set-up is no failed sign-in.
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(stored(&ctx, &user).await, pending);
        let me = me_body(&server, &session).await;
        assert_eq!(me.status_code(), StatusCode::OK);

        let nobody = post(&server, START, "nem.jwt.token", None).await;
        assert_refused(&nobody, StatusCode::UNAUTHORIZED, "unauthorized", None);
    })
    .await;
}

#[tokio::test]
async fn each_step_refuses_the_state_it_does_not_change() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let conflict = StatusCode::CONFLICT;
        // Nothing to confirm before a start, nothing to turn off before a
        // confirmation, and nothing is hashed for that.
        let any_code = confirming("123456");
        let refused = post(&server, CONFIRM, &session, Some(&any_code)).await;
        assert_refused(&refused, conflict, "totp.not_started", None);
        while_nothing_can_be_hashed(&ctx, async {
            let body = turning_off(PASSWORD, "123456");
            let refused = post(&server, DISABLE, &session, Some(&body)).await;
            assert_refused(&refused, conflict, "totp.not_enabled", None);
        })
        .await;
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let refused = post(
            &server,
            DISABLE,
            &session,
            Some(&turning_off(PASSWORD, "123456")),
        )
        .await;
        assert_refused(&refused, conflict, "totp.not_enabled", None);

        // Once it is on, neither a start nor a confirmation changes the
        // secret.
        let (session, enrolled) = enrol(&server, &ctx, &user, &session, instant()).await;
        for (path, body) in [(START, None), (CONFIRM, Some(&any_code))] {
            let refused = post(&server, path, &session, body).await;
            assert_refused(&refused, conflict, "totp.already_enabled", None);
        }
        assert_eq!(stored(&ctx, &user).await, enrolled);
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_password_and_a_current_code_turn_it_off() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let user = account(&ctx).await;
        let (browser, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let elsewhere = token(&ctx, &enrolled);
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 4).await;
        // The next step's code: the confirmation used this one's.
        let now = clock.advance(TimeDelta::seconds(STEP_SECS));
        let body = turning_off(PASSWORD, &code_at(&secret, now, 0));

        let response = post(&server, DISABLE, &browser, Some(&body)).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        let cookie = renewed_cookie(&response).expect("a new session cookie");
        assert_eq!(
            token_times(&ctx, &cookie.token).auth_time,
            instant().timestamp()
        );
        let me = me_body(&server, &cookie.token).await;
        assert_eq!(me.status_code(), StatusCode::OK);
        assert_eq!(me.json::<Value>()["totp_enabled"], json!(false));
        for old in [&browser, &elsewhere] {
            let ended = me_body(&server, old).await;
            assert_eq!(ended.status_code(), StatusCode::UNAUTHORIZED);
        }

        // The secret is gone with the rest, and nothing else changed.
        let after = stored(&ctx, &user).await;
        assert_eq!(
            after,
            Model {
                token_version: enrolled.token_version + 1,
                totp_secret_encrypted: None,
                totp_enabled_at: None,
                totp_last_step: None,
                ..enrolled
            }
        );
        assert_eq!(after.updated_at, user.updated_at);
        assert_eq!(
            entries(&ctx).await,
            [
                (
                    "totp_enabled".to_owned(),
                    Some(user.id),
                    Actor::User(user.id)
                ),
                (
                    "totp_disabled".to_owned(),
                    Some(user.id),
                    Actor::User(user.id)
                ),
            ]
        );
        let log = activity_log::Entity::find().all(&ctx.db).await;
        let disabled = log
            .expect("read the log")
            .into_iter()
            .last()
            .expect("an entry");
        assert_eq!(
            disabled.ip.map(|ip| ip.ip().to_string()),
            Some(CLIENT.into())
        );
        assert_eq!(revision_count(&ctx).await, 0);
        // The right password cleared the sign-in's counter.
        assert_eq!(counters(&ctx).await, 0);

        // It can be turned on again, with a new secret.
        let (_, again) = enrol(&server, &ctx, &user, &cookie.token, now).await;
        assert!(again.totp_enabled_at.is_some());
        assert_ne!(
            stored_secret(&ctx, &user).await.as_bytes(),
            secret.as_bytes()
        );
    })
    .await;
}

#[tokio::test]
async fn a_wrong_password_or_code_counts_as_a_failed_sign_in() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 2).await;
        let unauthorized = StatusCode::UNAUTHORIZED;

        let wrong_password = turning_off(WRONG, &code_at(&secret, instant(), 1));
        let refused = post(&server, DISABLE, &session, Some(&wrong_password)).await;
        let field = Some("current_password");
        assert_refused(&refused, unauthorized, "invalid_credentials", field);
        // A wrong code, and the confirmation's code again, which its step
        // has used (ADR 0006 §6, "Replay").
        for code in [
            wrong_code(&secret, instant()),
            code_at(&secret, instant(), 0),
        ] {
            let body = turning_off(PASSWORD, &code);
            let refused = post(&server, DISABLE, &session, Some(&body)).await;
            assert_refused(&refused, unauthorized, "invalid_credentials", Some("code"));
            assert_eq!(
                refused.json::<Value>()["description"],
                json!("The code is wrong or was used already")
            );
        }

        // The sixth attempt is refused unchecked, with the right password
        // and code too: the sign-in's counter is locked.
        while_nothing_can_be_hashed(&ctx, async {
            let right = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
            let locked = post(&server, DISABLE, &session, Some(&right)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_eq!(locked.header("retry-after"), "60");
        })
        .await;

        // Two-factor is still on, the session holds, and the entries are a
        // failed sign-in's, with the system as the actor (research:
        // DECISIONS R43 (D192)).
        assert_eq!(stored(&ctx, &user).await, enrolled);
        assert_eq!(
            me_body(&server, &session).await.status_code(),
            StatusCode::OK
        );
        let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
        assert_eq!(
            entries(&ctx).await,
            [
                (
                    "totp_enabled".to_owned(),
                    Some(user.id),
                    Actor::User(user.id)
                ),
                of_the_system("login_failed"),
                of_the_system("login_failed"),
                of_the_system("login_failed"),
                of_the_system("account_locked"),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_fields_and_the_body_are_checked_before_anything_is_counted() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        while_nothing_can_be_hashed(&ctx, async {
            for (password, code, error, field) in [
                ("", "123456", "field_required", "current_password"),
                (PASSWORD, "", "field_required", "code"),
                (PASSWORD, "  ", "field_required", "code"),
                (PASSWORD, "12345", "totp.code_malformed", "code"),
                (PASSWORD, "12a456", "totp.code_malformed", "code"),
                (WRONG, "1234567", "totp.code_malformed", "code"),
            ] {
                let body = turning_off(password, code);
                let refused = post(&server, DISABLE, &session, Some(&body)).await;
                assert_refused(&refused, status, error, Some(field));
            }
            for body in [
                json!({ "code": "123456" }),
                json!({ "current_password": PASSWORD, "code": 123_456 }),
                json!({ "current_password": PASSWORD, "code": "123456", "secret": "X" }),
            ] {
                let refused = post(&server, DISABLE, &session, Some(&body)).await;
                assert_refused(&refused, status, "invalid_body", None);
            }
        })
        .await;
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(entries(&ctx).await.len(), 1);
        assert_eq!(stored(&ctx, &user).await, enrolled);
    })
    .await;
}

#[tokio::test]
async fn a_busy_server_changes_and_counts_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let code = code_at(&secret, instant(), 1);
        let both_are_busy = async || {
            for password in [PASSWORD, WRONG] {
                let body = turning_off(password, &code);
                let busy = post(&server, DISABLE, &session, Some(&body)).await;
                let status = StatusCode::SERVICE_UNAVAILABLE;
                assert_refused(&busy, status, "server_busy", None);
                assert_eq!(busy.header("retry-after"), "1");
            }
        };
        while_nothing_can_be_hashed(&ctx, both_are_busy()).await;
        while_no_connection_is_free(&ctx, both_are_busy()).await;
        assert_eq!(entries(&ctx).await.len(), 1);
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(stored(&ctx, &user).await, enrolled);
    })
    .await;
}

#[tokio::test]
async fn a_session_that_ended_meanwhile_changes_nothing() {
    // The account's sessions end while the request is on its way: it waits
    // for that commit, and then finds its session ended.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (server, ctx) = (&server, &ctx);
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(
            &ctx.config.database.uri.clone(),
            1,
            |pool| async move {
                // A start stores no secret then, and shows none.
                let session = token(ctx, &user);
                let ending = pool.begin().await.expect("begin");
                let account = user.clone().into_active_model();
                let ended = account.revoke_sessions(&ending).await.expect("revoked");
                let (response, ()) = tokio::join!(
                    post(server, START, &session, None),
                    commit_once_one_waits(&ctx.db, ending)
                );
                assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
                assert_eq!(stored(ctx, &user).await, ended);
                assert_eq!(ended.totp_secret_encrypted, None);

                // The same for a confirmation, after a start in a new session.
                let started = post(server, START, &token(ctx, &ended), None).await;
                assert_eq!(started.status_code(), StatusCode::OK);
                let pending = stored(ctx, &ended).await;
                let secret = stored_secret(ctx, &ended).await;
                let session = token(ctx, &pending);
                let ending = pool.begin().await.expect("begin");
                let account = pending.clone().into_active_model();
                let ended = account.revoke_sessions(&ending).await.expect("revoked");
                let body = confirming(&code_at(&secret, instant(), 0));
                let (response, ()) = tokio::join!(
                    post(server, CONFIRM, &session, Some(&body)),
                    commit_once_one_waits(&ctx.db, ending)
                );
                assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
                assert_eq!(stored(ctx, &pending).await, ended);
                assert_eq!(entries(ctx).await, []);

                // And the same for a turn-off, after its right password.
                let (session, enrolled) =
                    enrol(server, ctx, &ended, &token(ctx, &ended), instant()).await;
                let ending = pool.begin().await.expect("begin");
                let account = enrolled.clone().into_active_model();
                let ended = account.revoke_sessions(&ending).await.expect("revoked");
                let secret = stored_secret(ctx, &enrolled).await;
                let body = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
                let (response, ()) = tokio::join!(
                    post(server, DISABLE, &session, Some(&body)),
                    commit_once_one_waits(&ctx.db, ending)
                );
                assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
                assert_eq!(stored(ctx, &enrolled).await, ended);
                assert_eq!(entries(ctx).await.len(), 1);
            },
        ))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_bearer_token_ends_with_the_change_and_the_cookie_is_cleared() {
    // A script's token is never refreshed (ADR 0006 §3), so there is no
    // cookie to give, as for a password change.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let bearer = token(&ctx, &user);
        let started = server
            .post(START)
            .add_header(AUTHORIZATION, format!("Bearer {bearer}"))
            .await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let secret = stored_secret(&ctx, &user).await;
        let confirmed = server
            .post(CONFIRM)
            .add_header(AUTHORIZATION, format!("Bearer {bearer}"))
            .json(&confirming(&code_at(&secret, instant(), 0)))
            .await;
        assert_eq!(confirmed.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(set_cookies(&confirmed), [cleared_session_cookie()]);
        let ended = server
            .get(ME)
            .add_header(AUTHORIZATION, format!("Bearer {bearer}"))
            .await;
        assert_eq!(ended.status_code(), StatusCode::UNAUTHORIZED);
        assert!(stored(&ctx, &user).await.totp_enabled_at.is_some());
    })
    .await;
}

#[tokio::test]
async fn only_a_full_session_reaches_two_factor() {
    // A `password_change` session sets its password first (ADR 0006 §4).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let due = token_with(&ctx, &user, SessionScope::PasswordChange);
        for (path, body) in [
            (START, None),
            (CONFIRM, Some(confirming("123456"))),
            (DISABLE, Some(turning_off(PASSWORD, "123456"))),
        ] {
            let refused = post(&server, path, &due, body.as_ref()).await;
            assert_refused(&refused, StatusCode::UNAUTHORIZED, "unauthorized", None);
        }
        assert_eq!(stored(&ctx, &user).await, user);
    })
    .await;
}

#[tokio::test]
async fn a_refused_entry_keeps_the_account_as_it_was() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        refuse_entries(&ctx).await;
        let body = confirming(&code_at(&secret, instant(), 0));
        let failed = post(&server, CONFIRM, &session, Some(&body)).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(set_cookies(&failed), Vec::<String>::new());
        assert_eq!(stored(&ctx, &user).await, pending);
        assert_eq!(
            me_body(&server, &session).await.status_code(),
            StatusCode::OK
        );
    })
    .await;
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        refuse_entries(&ctx).await;
        let body = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
        let failed = post(&server, DISABLE, &session, Some(&body)).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(stored(&ctx, &user).await, enrolled);
    })
    .await;
}

/// Makes every insert into `activity_log` fail, as a broken database would.
async fn refuse_entries(ctx: &AppContext) {
    ctx.db
        .execute_unprepared(
            "CREATE FUNCTION refuse_insert() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'test: activity_log is read-only'; END $$; \
             CREATE TRIGGER refuse_insert BEFORE INSERT ON activity_log \
             FOR EACH ROW EXECUTE FUNCTION refuse_insert();",
        )
        .await
        .expect("create the refusing trigger");
}

#[tokio::test]
async fn a_client_that_disconnects_stops_a_confirmation() {
    // It checks no password, so ADR 0065 does not cover it (ADR 0016 §3).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let started = post(&server, START, &token(&ctx, &user), None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        let body = confirming(&code_at(&secret, instant(), 0));
        let request = Request::post(CONFIRM)
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, cookie_header(&token(&ctx, &pending)))
            .header(ORIGIN, ADMIN_ORIGIN)
            .body(Body::from(body.to_string()))
            .expect("a request");
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &pending).await;
            disconnect_once(router, request, until_one_waits(&ctx.db)).await;
            holding.commit().await.expect("commit");
            // The stopped confirmation's session gives the lock back once it
            // has rolled back; until then this waits.
            let after = lock_account(&pool, &pending).await;
            after.rollback().await.expect("rollback");
            assert_eq!(stored(&ctx, &pending).await, pending);
            assert_eq!(entries(&ctx).await, []);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn two_factor_is_turned_off_when_the_client_disconnects_during_the_change() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (_, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 4).await;
        let body = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
        let request = disable_request(&ctx, &enrolled, &body);
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &enrolled).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(stored(&ctx, &enrolled).await, enrolled);
            holding.commit().await.expect("commit");
            until("two-factor was turned off", async || {
                stored(&ctx, &enrolled).await.totp_enabled_at.is_none()
            })
            .await;

            // Everything that an answered turn-off writes, and nothing else:
            // the counter is cleared, the secret gone, the sessions ended.
            assert_eq!(counters(&ctx).await, 0);
            let after = stored(&ctx, &enrolled).await;
            assert_eq!(
                (after.totp_secret_encrypted, after.totp_last_step),
                (None, None)
            );
            assert_eq!(after.token_version, enrolled.token_version + 1);
            assert_eq!(
                entries(&ctx).await,
                [
                    (
                        "totp_enabled".to_owned(),
                        Some(user.id),
                        Actor::User(user.id)
                    ),
                    (
                        "totp_disabled".to_owned(),
                        Some(user.id),
                        Actor::User(user.id)
                    ),
                ]
            );
            let server = test_server(router);
            let old = me_body(&server, &token(&ctx, &enrolled)).await;
            assert_eq!(old.status_code(), StatusCode::UNAUTHORIZED);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_password_is_counted_when_the_client_disconnects_during_the_count() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (_, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let body = turning_off(WRONG, &code_at(&secret, instant(), 1));
        let request = disable_request(&ctx, &enrolled, &body);
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded.
            let four = fail(&ctx, &pool, 4).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(entries(&ctx).await.len(), 1);
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                entries(&ctx).await.len() > 1
            })
            .await;

            // It was the fifth, so it locked the address.
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await[1..],
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
            let server = test_server(router);
            let right = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
            let locked = post(&server, DISABLE, &token(&ctx, &enrolled), Some(&right)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_eq!(stored(&ctx, &enrolled).await, enrolled);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_code_is_counted_when_the_client_disconnects_during_the_count() {
    // The password was right, so the step that checks the code has started.
    // A wrong code counts as a failed sign-in (ADR 0023 §3), in that same
    // step, which runs to its end (ADR 0065 §1).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (_, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let body = turning_off(PASSWORD, &wrong_code(&secret, instant()));
        let request = disable_request(&ctx, &enrolled, &body);
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded. The
            // right password's reset does not wait for them, as they are not
            // committed; the code's count does.
            let four = fail(&ctx, &pool, 4).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(entries(&ctx).await.len(), 1);
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                entries(&ctx).await.len() > 1
            })
            .await;

            // It was the fifth, so it locked the address, and two-factor is
            // still on.
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await[1..],
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
            assert_eq!(stored(&ctx, &enrolled).await, enrolled);
            let server = test_server(router);
            let right = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
            let locked = post(&server, DISABLE, &token(&ctx, &enrolled), Some(&right)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_eq!(stored(&ctx, &enrolled).await, enrolled);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_client_that_disconnects_during_the_password_check_changes_and_counts_nothing() {
    // The step that records the outcome has not started (ADR 0065 §1), as in
    // a sign-in.
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router);
        let (_, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let code = code_at(&secret, instant(), 1);
        let hashing = one_permit(&ctx, HANG);
        let connections = SignInConnections::new(NonZeroUsize::MIN, HANG);
        ctx.shared_store.insert(connections.clone());
        let mut attended = vec![(
            "totp_enabled".to_owned(),
            Some(user.id),
            Actor::User(user.id),
        )];
        for (case, password) in [("right", PASSWORD), ("wrong", WRONG)] {
            let uri = format!("{}?application_name={case}", ctx.config.database.uri);
            let request = disable_request(&ctx, &enrolled, &turning_off(password, &code));
            let (ctx, enrolled, code) = (&ctx, &enrolled, &code);
            let (hashing, connections) = (&hashing, &connections);
            // Boxed, as above.
            Box::pin(with_second_pool(&uri, 1, |pool| async move {
                let mut turning = ctx.clone();
                turning.db = pool;
                let router = AppRoutes::empty()
                    .add_route(routes())
                    .to_router::<App>(turning, Router::new())
                    .expect("build the router");
                let (hash, checking, release) = held_hash();
                let (held, ()) = tokio::join!(hashing.run(hash), async {
                    checking.await.expect("the hash started");
                    let checked = async {
                        until_idle_after(&ctx.db, case, "SELECT account.failures%").await;
                        // The session is idle a moment before the throttle
                        // check gives its place back. After that, the request
                        // waits for the password's turn.
                        let place = connections.step(async { Ok(()) }).await;
                        assert_eq!(place.expect("no error"), Ok(()));
                    };
                    disconnect_once(router.clone(), request, checked).await;
                    release.send(()).expect("the hash still runs");
                });
                assert_eq!(held.expect("no panic"), Ok(true));
                // The permit and the only connection are handed out in order.
                // If the dropped request ran on, its outcome would be recorded
                // before the one of this attempt, on a pool that is still open.
                let turns = test_server(router);
                let next = turning_off(WRONG, code);
                let next = post(&turns, DISABLE, &token(ctx, enrolled), Some(&next)).await;
                assert_eq!(next.status_code(), StatusCode::UNAUTHORIZED, "{case}");
            }))
            .await;
            // Only the attempts whose client stayed are counted.
            attended.push(("login_failed".to_owned(), Some(user.id), Actor::System));
            assert_eq!(entries(ctx).await, attended, "{case}");
            assert_eq!(stored(ctx, enrolled).await, *enrolled);
        }
        // The permit and the place are free again.
        let body = turning_off(PASSWORD, &code);
        let turned_off = post(&server, DISABLE, &token(&ctx, &enrolled), Some(&body)).await;
        assert_eq!(turned_off.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}
