//! Two-factor sign-in on „Fiókom”: `POST /api/admin/account/totp/start`,
//! `/confirm` and `/disable` (ADR 0006 §2, §6; ADR 0011 §4, §5; ADR 0023 §3;
//! ADR 0065; ADR 0069; parity AUTH-07, NEW-09).
//!
//! A start answers a new secret once and turns nothing on. The password and
//! one valid code turn two-factor on (ADR 0069); the password and a current
//! code turn it off. Each of the two ends every other session, gives this
//! browser a new cookie and writes `totp_enabled` or `totp_disabled`, without
//! a revision or a change of `updated_at`. The password of both, and the code
//! of a turn-off, go through the sign-in throttle as in the own password
//! change, a right password whose address other attempts lock while it is
//! being checked changes nothing and tells nothing, whatever the code, and a
//! started step of theirs runs to its end after a disconnect (ADR 0065,
//! ADR 0069); the code of a set-up is not counted (research:
//! DECISIONS R51 (D227)). The codes come from the stored secret, decrypted
//! with the test configuration's key, at the app clock's instant. Every
//! account and password is invented (`super::auth_change_password`).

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
    controllers::admin::{auth::sign_in_rules, routes::routes, two_factor::TwoFactorSettings},
    domain::{
        activity::Actor,
        recovery_codes::{ALPHABET, RECOVERY_CODE_COUNT, RECOVERY_CODE_LEN},
        session::SessionScope,
        session_cookie::cleared_session_cookie,
        throttle::ThrottleKey,
        totp::{SKEW_STEPS, STEP_SECS, TotpSecret, code_for_step, step_at},
        totp_enrolment::{base32, otpauth_uri},
        totp_secret::{PUBLISHED_LOCAL_KEY, TotpEncryptionKey, decrypt},
    },
    models::{
        activity_log, login_throttle, revisions,
        sign_in_connections::SignInConnections,
        user_recovery_codes,
        users::{self, Model},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::AppContext, controller::AppRoutes};
use sea_orm::{
    ConnectionTrait, EntityTrait, IntoActiveModel, PaginatorTrait, QueryOrder, TransactionTrait,
};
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

pub(super) const START: &str = "/api/admin/account/totp/start";
pub(super) const CONFIRM: &str = "/api/admin/account/totp/confirm";
pub(super) const DISABLE: &str = "/api/admin/account/totp/disable";

/// Posts `body`, or no body, to `path` with `token` in the session cookie,
/// as the admin UI does.
pub(super) async fn post(
    server: &TestServer,
    path: &str,
    token: &str,
    body: Option<&Value>,
) -> TestResponse {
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

/// The body of a confirmation with `password` and `code`: the members of a
/// turn-off's (ADR 0069).
fn confirming(password: &str, code: &str) -> Value {
    json!({ "current_password": password, "code": code })
}

/// The body of a turn-off with `password` and `code`.
pub(super) fn turning_off(password: &str, code: &str) -> Value {
    json!({ "current_password": password, "code": code })
}

/// The key that the application encrypts the secrets with, as
/// `App::after_context` derived it from the test configuration.
pub(super) fn key(ctx: &AppContext) -> TotpEncryptionKey {
    ctx.shared_store
        .get::<TwoFactorSettings>()
        .expect("the two-factor handle")
        .key
}

/// The secret stored for `user` now.
pub(super) async fn stored_secret(ctx: &AppContext, user: &Model) -> TotpSecret {
    stored(ctx, user)
        .await
        .totp_secret(&key(ctx))
        .expect("it decrypts")
        .expect("a stored secret")
}

/// The code of `secret` for the step `offset` steps after the one of `now`.
pub(super) fn code_at(secret: &TotpSecret, now: DateTime<Utc>, offset: i64) -> String {
    let step = step_at(now.timestamp()) + offset;
    code_for_step(secret, u64::try_from(step).expect("a step after the epoch"))
}

/// A code that no step around `now` has, so it is wrong whatever was used.
pub(super) fn wrong_code(secret: &TotpSecret, now: DateTime<Utc>) -> String {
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
pub(super) async fn enrol(
    server: &TestServer,
    ctx: &AppContext,
    user: &Model,
    session: &str,
    now: DateTime<Utc>,
) -> (String, Model) {
    let (session, enrolled, _codes) = enrol_with_codes(server, ctx, user, session, now).await;
    (session, enrolled)
}

/// [`enrol`], which also returns the recovery codes that the confirmation
/// answered.
pub(super) async fn enrol_with_codes(
    server: &TestServer,
    ctx: &AppContext,
    user: &Model,
    session: &str,
    now: DateTime<Utc>,
) -> (String, Model, Vec<String>) {
    let started = post(server, START, session, None).await;
    assert_eq!(started.status_code(), StatusCode::OK);
    let secret = stored_secret(ctx, user).await;
    let body = confirming(PASSWORD, &code_at(&secret, now, 0));
    let confirmed = post(server, CONFIRM, session, Some(&body)).await;
    assert_eq!(confirmed.status_code(), StatusCode::OK);
    let codes = recovery_codes(&confirmed);
    let cookie = renewed_cookie(&confirmed).expect("a new session cookie");
    (cookie.token, stored(ctx, user).await, codes)
}

/// The recovery codes of a `200` answer that shows a new set, checked for
/// their form: ten distinct codes of ten characters of the alphabet.
pub(super) fn recovery_codes(response: &TestResponse) -> Vec<String> {
    let body = response.json::<Value>();
    let Value::Object(members) = &body else {
        panic!("an object: {body}");
    };
    assert_eq!(members.len(), 1, "the codes only: {body}");
    let codes: Vec<String> = serde_json::from_value(body["recovery_codes"].clone())
        .unwrap_or_else(|error| panic!("a list of strings ({error}): {body}"));
    assert_eq!(codes.len(), RECOVERY_CODE_COUNT, "{body}");
    for code in &codes {
        assert_eq!(code.len(), RECOVERY_CODE_LEN, "{code}");
        assert!(code.bytes().all(|byte| ALPHABET.contains(&byte)), "{code}");
    }
    let mut distinct = codes.clone();
    distinct.sort_unstable();
    distinct.dedup();
    // Two equal codes would need 50 random bits to repeat.
    assert_eq!(distinct.len(), codes.len(), "{body}");
    codes
}

/// The `/auth/me` answer for `token`.
pub(super) async fn me_body(server: &TestServer, token: &str) -> TestResponse {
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

/// A change at `path`, [`CONFIRM`] or [`DISABLE`], of `user` with `body`, for
/// a router whose client the test can disconnect ([`disconnect_once`]).
///
/// - `user`: the account as stored now, which signs the session token: one
///   with a started set-up for a confirmation, an enrolled one for a
///   turn-off.
pub(super) fn change_request(
    path: &str,
    ctx: &AppContext,
    user: &Model,
    body: &Value,
) -> Request<Body> {
    Request::post(path)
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
        let old = confirming(PASSWORD, &code_at(&secret, instant(), 0));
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
        earlier_failures(&ctx, 4).await;
        // Within the step, and the next step's code too (ADR 0006 §6, "Clock
        // skew"), typed as the apps show it.
        let now = clock.advance(TimeDelta::seconds(STEP_SECS - 1));
        let code = code_at(&secret, now, 1);
        let spaced = format!("{} {}", &code[..3], &code[3..]);

        let body = confirming(PASSWORD, &spaced);
        let response = post(&server, CONFIRM, &browser, Some(&body)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // The first recovery codes, once (ADR 0006 §6), stored as Argon2id
        // hashes only.
        let codes = recovery_codes(&response);
        assert_eq!(response.header("cache-control"), "no-store");
        let stored_codes = user_recovery_codes::Entity::find()
            .order_by_asc(user_recovery_codes::Column::Id)
            .all(&ctx.db)
            .await
            .expect("read the codes");
        assert_eq!(stored_codes.len(), codes.len());
        for (code, row) in codes.iter().zip(&stored_codes) {
            assert_eq!(row.user_id, user.id);
            assert_eq!(row.used_at, None);
            assert!(row.code_hash.starts_with("$argon2id$"), "{}", row.code_hash);
            assert!(users::verify_stored_password(Some(&row.code_hash), code));
        }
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
        // The right password cleared the sign-in's counter (ADR 0069) and
        // wrote no entry of its own: `totp_enabled` above is the only one.
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_wrong_password_counts_as_a_failed_sign_in_and_keeps_the_set_up() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        let code = code_at(&secret, instant(), 0);
        earlier_failures(&ctx, 3).await;

        // Never `unauthorized`, which would open the in-place sign-in.
        let wrong = post(&server, CONFIRM, &session, Some(&confirming(WRONG, &code))).await;
        let field = Some("current_password");
        assert_refused(
            &wrong,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            field,
        );
        // The set-up stays as it was and the session holds, so the secret
        // that the app has scanned confirms with the right password, with
        // the same code.
        assert_eq!(stored(&ctx, &user).await, pending);
        assert_eq!(
            me_body(&server, &session).await.status_code(),
            StatusCode::OK
        );
        let right = post(
            &server,
            CONFIRM,
            &session,
            Some(&confirming(PASSWORD, &code)),
        )
        .await;
        assert_eq!(right.status_code(), StatusCode::OK);

        // The failure's entry is a failed sign-in's, with the system as its
        // actor (research: DECISIONS R43 (D192)); the right password cleared
        // the counter.
        assert_eq!(
            entries(&ctx).await,
            [
                ("login_failed".to_owned(), Some(user.id), Actor::System),
                (
                    "totp_enabled".to_owned(),
                    Some(user.id),
                    Actor::User(user.id)
                ),
            ]
        );
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_wrong_code_is_not_counted_and_keeps_the_counter() {
    // As built (research: DECISIONS R51 (D227)): a wrong first code is no
    // failed attempt, also after the right password, and the right password
    // clears nothing while the set-up is refused (ADR 0069).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 4).await;
        for _ in 0..3 {
            let wrong = confirming(PASSWORD, &wrong_code(&secret, instant()));
            let refused = post(&server, CONFIRM, &session, Some(&wrong)).await;
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            assert_refused(&refused, status, "totp.code_wrong", Some("code"));
        }
        assert_eq!(stored(&ctx, &user).await, pending);
        assert_eq!(entries(&ctx).await, []);

        // So a wrong password now is the fifth failure, which locks the
        // address.
        let code = code_at(&secret, instant(), 0);
        let wrong = post(&server, CONFIRM, &session, Some(&confirming(WRONG, &code))).await;
        let field = Some("current_password");
        assert_refused(
            &wrong,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            field,
        );
        let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
        assert_eq!(
            entries(&ctx).await,
            [
                of_the_system("login_failed"),
                of_the_system("account_locked")
            ]
        );
        // Refused before anything is hashed, the right password and code too.
        while_nothing_can_be_hashed(&ctx, async {
            let right = confirming(PASSWORD, &code);
            let locked = post(&server, CONFIRM, &session, Some(&right)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_eq!(locked.header("retry-after"), "60");
        })
        .await;
        assert_eq!(stored(&ctx, &user).await, pending);
    })
    .await;
}

#[tokio::test]
async fn the_fields_of_a_set_up_are_checked_before_anything_is_counted() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        while_nothing_can_be_hashed(&ctx, async {
            for (password, typed, error, field) in [
                // A missing password; the password is never trimmed, so only
                // an empty one is missing.
                ("", "123456", "field_required", "current_password"),
                ("", "", "field_required", "current_password"),
                (PASSWORD, "", "field_required", "code"),
                (PASSWORD, " \t", "field_required", "code"),
                (PASSWORD, "12345", "totp.code_malformed", "code"),
                (PASSWORD, "1234567", "totp.code_malformed", "code"),
                (PASSWORD, "12a456", "totp.code_malformed", "code"),
                (WRONG, "123-456", "totp.code_malformed", "code"),
            ] {
                let body = confirming(password, typed);
                let refused = post(&server, CONFIRM, &session, Some(&body)).await;
                assert_refused(&refused, status, error, Some(field));
            }
            for body in [
                json!({}),
                json!({ "code": "123456" }),
                json!({ "current_password": PASSWORD }),
                json!({ "current_password": null, "code": "123456" }),
                json!({ "current_password": PASSWORD, "code": 123_456 }),
                json!({ "current_password": PASSWORD, "code": "123456", "secret": "X" }),
            ] {
                let refused = post(&server, CONFIRM, &session, Some(&body)).await;
                assert_refused(&refused, status, "invalid_body", None);
            }
        })
        .await;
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
        let any_code = confirming(PASSWORD, "123456");
        while_nothing_can_be_hashed(&ctx, async {
            let refused = post(&server, CONFIRM, &session, Some(&any_code)).await;
            assert_refused(&refused, conflict, "totp.not_started", None);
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
        // secret, and nothing is hashed for the confirmation.
        let (session, enrolled) = enrol(&server, &ctx, &user, &session, instant()).await;
        while_nothing_can_be_hashed(&ctx, async {
            for (path, body) in [(START, None), (CONFIRM, Some(&any_code))] {
                let refused = post(&server, path, &session, body).await;
                assert_refused(&refused, conflict, "totp.already_enabled", None);
            }
        })
        .await;
        assert_eq!(stored(&ctx, &user).await, enrolled);
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_set_up_that_another_tab_changed_meanwhile_keeps_the_counter() {
    // The session saw a started set-up; once the right password has been
    // checked, the locked row says otherwise. The right password changes
    // nothing then, so the counter stays as it was (ADR 0069).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 1).await;
        let (server, ctx) = (&server, &ctx);
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(
            &ctx.config.database.uri.clone(),
            1,
            |pool| async move {
                // Another tab cleared the secret, as a turn-off would; the
                // sessions hold, so only the state refuses.
                let clearing = pool.begin().await.expect("begin");
                clearing
                    .execute_unprepared(&format!(
                        "UPDATE users SET totp_secret_encrypted = NULL WHERE id = {}",
                        pending.id
                    ))
                    .await
                    .expect("clear the secret");
                let body = confirming(PASSWORD, &code_at(&secret, instant(), 0));
                let (response, ()) = tokio::join!(
                    post(server, CONFIRM, &session, Some(&body)),
                    commit_once_one_waits(&ctx.db, clearing)
                );
                assert_refused(&response, StatusCode::CONFLICT, "totp.not_started", None);
                assert_eq!(counters(ctx).await, 1);
                assert_eq!(entries(ctx).await, []);
                let after = stored(ctx, &pending).await;
                assert_eq!(
                    (after.totp_secret_encrypted, after.totp_enabled_at),
                    (None, None)
                );
            },
        ))
        .await;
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

/// Asserts that `body`, posted to `path` with `session`, answers
/// `429 too_many_attempts` when the fifth failure of [`EMAIL`] commits while
/// the change waits for the throttle counter after its password was hashed,
/// and that nothing is changed, counted or logged.
///
/// The throttle check before the hash reads four committed failures, so the
/// password is checked; the step that would reset the counter and write the
/// change then waits for the fifth one's row lock. Its right password must
/// not answer what an unlocked address gets: the change, or a wrong code's
/// refusal, which would tell one of many guesses sent at once that its
/// password was right (ADR 0069 §1, as for a turn-off; the own password
/// change's `assert_locked_meanwhile` in `super::auth_change_password`).
///
/// - `server`: the test's server.
/// - `ctx`: its context, for the throttle rules, the database and the stored
///   account.
/// - `user`: the account, whose row and entries must stay as they were.
/// - `path`: [`CONFIRM`] or [`DISABLE`].
/// - `session`: the session token that posts.
/// - `body`: the right password, with a valid or a wrong code.
async fn assert_locked_meanwhile(
    server: &TestServer,
    ctx: &AppContext,
    user: &Model,
    path: &str,
    session: &str,
    body: &Value,
) {
    let before = stored(ctx, user).await;
    let logged = entries(ctx).await;
    earlier_failures(ctx, 4).await;
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let uri = ctx.config.database.uri.clone();
    // Boxed: the future is larger than clippy's `large_futures` allows.
    Box::pin(with_second_pool(&uri, 1, |pool| async move {
        let fifth = pool.begin().await.expect("begin");
        let key = ThrottleKey::email(EMAIL);
        login_throttle::record_failure(&fifth, throttle, instant(), &key, None)
            .await
            .expect("write")
            .expect("the fifth failure");
        let (response, ()) = tokio::join!(
            post(server, path, session, Some(body)),
            commit_once_one_waits(&ctx.db, fifth)
        );
        let status = StatusCode::TOO_MANY_REQUESTS;
        assert_refused(&response, status, "too_many_attempts", None);
    }))
    .await;
    assert_eq!(stored(ctx, user).await, before);
    assert_eq!(entries(ctx).await, logged);
}

/// Starts a set-up and runs [`assert_locked_meanwhile`] for its confirmation
/// with the right password and the code that `code` gives for the stored
/// secret: the set-up stays started, with its secret, and two-factor off.
async fn assert_confirmation_locked_meanwhile(code: fn(&TotpSecret) -> String) {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let started = post(&server, START, &session, None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let secret = stored_secret(&ctx, &user).await;
        let body = confirming(PASSWORD, &code(&secret));
        assert_locked_meanwhile(&server, &ctx, &user, CONFIRM, &session, &body).await;
    })
    .await;
}

/// Turns two-factor on and runs [`assert_locked_meanwhile`] for a turn-off
/// with the right password and the code that `code` gives for the stored
/// secret: two-factor stays on.
async fn assert_turn_off_locked_meanwhile(code: fn(&TotpSecret) -> String) {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, _) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let body = turning_off(PASSWORD, &code(&secret));
        assert_locked_meanwhile(&server, &ctx, &user, DISABLE, &session, &body).await;
    })
    .await;
}

#[tokio::test]
async fn a_right_password_turns_nothing_on_when_the_address_was_locked_meanwhile() {
    assert_confirmation_locked_meanwhile(|secret| code_at(secret, instant(), 0)).await;
}

#[tokio::test]
async fn a_wrong_set_up_code_tells_nothing_when_the_address_was_locked_meanwhile() {
    // `totp.code_wrong` comes only after a right password.
    assert_confirmation_locked_meanwhile(|secret| wrong_code(secret, instant())).await;
}

#[tokio::test]
async fn a_right_password_turns_nothing_off_when_the_address_was_locked_meanwhile() {
    // The next step's code: the confirmation used this one's.
    assert_turn_off_locked_meanwhile(|secret| code_at(secret, instant(), 1)).await;
}

#[tokio::test]
async fn a_wrong_turn_off_code_tells_nothing_when_the_address_was_locked_meanwhile() {
    // `invalid_credentials` on `code`, not on `current_password`, comes only
    // after a right password.
    assert_turn_off_locked_meanwhile(|secret| wrong_code(secret, instant())).await;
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
    // The same `503` for turning it on (ADR 0069) and off (ADR 0065 §2),
    // whatever the password.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let started = post(&server, START, &token(&ctx, &user), None).await;
        assert_eq!(started.status_code(), StatusCode::OK);
        let pending = stored(&ctx, &user).await;
        let session = token(&ctx, &pending);
        let secret = stored_secret(&ctx, &user).await;
        let both_are_busy = async |path: &str, session: &str, code: &str| {
            for password in [PASSWORD, WRONG] {
                // A confirmation's body has a turn-off's members.
                let body = turning_off(password, code);
                let busy = post(&server, path, session, Some(&body)).await;
                let status = StatusCode::SERVICE_UNAVAILABLE;
                assert_refused(&busy, status, "server_busy", None);
                assert_eq!(busy.header("retry-after"), "1", "{path}");
            }
        };
        let code = code_at(&secret, instant(), 0);
        while_nothing_can_be_hashed(&ctx, both_are_busy(CONFIRM, &session, &code)).await;
        while_no_connection_is_free(&ctx, both_are_busy(CONFIRM, &session, &code)).await;
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(stored(&ctx, &user).await, pending);

        // A new start, as `enrol` makes it, replaces the secret.
        let (session, enrolled) = enrol(&server, &ctx, &user, &session, instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let code = code_at(&secret, instant(), 1);
        while_nothing_can_be_hashed(&ctx, both_are_busy(DISABLE, &session, &code)).await;
        while_no_connection_is_free(&ctx, both_are_busy(DISABLE, &session, &code)).await;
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

                // The same for a confirmation, after a start in a new session
                // and the right password.
                let started = post(server, START, &token(ctx, &ended), None).await;
                assert_eq!(started.status_code(), StatusCode::OK);
                let pending = stored(ctx, &ended).await;
                let secret = stored_secret(ctx, &ended).await;
                let session = token(ctx, &pending);
                let ending = pool.begin().await.expect("begin");
                let account = pending.clone().into_active_model();
                let ended = account.revoke_sessions(&ending).await.expect("revoked");
                let body = confirming(PASSWORD, &code_at(&secret, instant(), 0));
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
            .json(&confirming(PASSWORD, &code_at(&secret, instant(), 0)))
            .await;
        assert_eq!(confirmed.status_code(), StatusCode::OK);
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
            (CONFIRM, Some(confirming(PASSWORD, "123456"))),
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
        let body = confirming(PASSWORD, &code_at(&secret, instant(), 0));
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
pub(super) async fn refuse_entries(ctx: &AppContext) {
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

/// Starts a set-up for `user` and returns the account as stored then and its
/// secret.
async fn started_set_up(
    server: &TestServer,
    ctx: &AppContext,
    user: &Model,
) -> (Model, TotpSecret) {
    let started = post(server, START, &token(ctx, user), None).await;
    assert_eq!(started.status_code(), StatusCode::OK);
    (stored(ctx, user).await, stored_secret(ctx, user).await)
}

#[tokio::test]
async fn two_factor_is_turned_on_when_the_client_disconnects_during_the_change() {
    // The password was right, so the step that writes has started: it runs to
    // its end (ADR 0065 §1, as ADR 0069 names the confirmation).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (pending, secret) = started_set_up(&server, &ctx, &user).await;
        earlier_failures(&ctx, 4).await;
        let body = confirming(PASSWORD, &code_at(&secret, instant(), 0));
        let request = change_request(CONFIRM, &ctx, &pending, &body);
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &pending).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(stored(&ctx, &pending).await, pending);
            holding.commit().await.expect("commit");
            until("two-factor was turned on", async || {
                stored(&ctx, &pending).await.totp_enabled_at.is_some()
            })
            .await;

            // Everything that an answered confirmation writes, and nothing
            // else: the counter is cleared, the code's step used, the
            // sessions ended.
            assert_eq!(counters(&ctx).await, 0);
            let after = stored(&ctx, &pending).await;
            assert_eq!(
                (after.totp_secret_encrypted, after.totp_last_step),
                (
                    pending.totp_secret_encrypted.clone(),
                    Some(step_at(instant().timestamp()))
                )
            );
            assert_eq!(after.token_version, pending.token_version + 1);
            assert_eq!(
                entries(&ctx).await,
                [(
                    "totp_enabled".to_owned(),
                    Some(user.id),
                    Actor::User(user.id)
                )]
            );
            let server = test_server(router);
            let old = me_body(&server, &token(&ctx, &pending)).await;
            assert_eq!(old.status_code(), StatusCode::UNAUTHORIZED);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_password_of_a_set_up_is_counted_when_the_client_disconnects_during_the_count() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (pending, secret) = started_set_up(&server, &ctx, &user).await;
        let code = code_at(&secret, instant(), 0);
        let request = change_request(CONFIRM, &ctx, &pending, &confirming(WRONG, &code));
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded.
            let four = fail(&ctx, &pool, 4).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(entries(&ctx).await, []);
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                !entries(&ctx).await.is_empty()
            })
            .await;

            // It was the fifth, so it locked the address, and the set-up is
            // as it was.
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await,
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
            let server = test_server(router);
            let right = confirming(PASSWORD, &code);
            let locked = post(&server, CONFIRM, &token(&ctx, &pending), Some(&right)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_eq!(stored(&ctx, &pending).await, pending);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_set_up_with_a_wrong_code_counts_nothing_when_the_client_disconnects() {
    // The password was right, so the step has started; it runs to its end
    // and rolls back, because a wrong code of a set-up is not counted
    // (research: DECISIONS R51 (D227)) and the right password changes
    // nothing then (ADR 0069).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (pending, secret) = started_set_up(&server, &ctx, &user).await;
        earlier_failures(&ctx, 4).await;
        let body = confirming(PASSWORD, &wrong_code(&secret, instant()));
        let request = change_request(CONFIRM, &ctx, &pending, &body);
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &pending).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            holding.commit().await.expect("commit");
            // The step gives the row back once it has rolled back; until then
            // this waits.
            let after = lock_account(&pool, &pending).await;
            after.rollback().await.expect("rollback");
            assert_eq!(stored(&ctx, &pending).await, pending);
            assert_eq!(entries(&ctx).await, []);
            assert_eq!(counters(&ctx).await, 1);
            // The four failures are still there: a wrong password now is the
            // fifth, which locks the address.
            let server = test_server(router);
            let code = code_at(&secret, instant(), 0);
            let wrong = confirming(WRONG, &code);
            let refused = post(&server, CONFIRM, &token(&ctx, &pending), Some(&wrong)).await;
            assert_eq!(refused.status_code(), StatusCode::UNAUTHORIZED);
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await,
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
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
        let request = change_request(DISABLE, &ctx, &enrolled, &body);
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
        let request = change_request(DISABLE, &ctx, &enrolled, &body);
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
        let request = change_request(DISABLE, &ctx, &enrolled, &body);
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
    // a sign-in: for a turn-off, and for a confirmation since it asks for the
    // password (ADR 0069).
    for path in [CONFIRM, DISABLE] {
        with_app_at(instant(), |router, ctx, _clock| async move {
            let user = account(&ctx).await;
            let server = test_server(router);
            // A started set-up to confirm, or an enrolled account to turn
            // off with a later code than the confirmation's.
            let (changed, code, mut attended) = if path == CONFIRM {
                let (pending, secret) = started_set_up(&server, &ctx, &user).await;
                (pending, code_at(&secret, instant(), 0), vec![])
            } else {
                let (_, enrolled) =
                    enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
                let secret = stored_secret(&ctx, &user).await;
                let enabled = (
                    "totp_enabled".to_owned(),
                    Some(user.id),
                    Actor::User(user.id),
                );
                (enrolled, code_at(&secret, instant(), 1), vec![enabled])
            };
            let hashing = one_permit(&ctx, HANG);
            let connections = SignInConnections::new(NonZeroUsize::MIN, HANG);
            ctx.shared_store.insert(connections.clone());
            // A confirmation's body has a turn-off's members.
            for (case, password) in [("right", PASSWORD), ("wrong", WRONG)] {
                let uri = format!("{}?application_name={case}", ctx.config.database.uri);
                let request = change_request(path, &ctx, &changed, &turning_off(password, &code));
                let (ctx, changed, code) = (&ctx, &changed, &code);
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
                            // check gives its place back. After that, the
                            // request waits for the password's turn.
                            let place = connections.step(async { Ok(()) }).await;
                            assert_eq!(place.expect("no error"), Ok(()));
                        };
                        disconnect_once(router.clone(), request, checked).await;
                        release.send(()).expect("the hash still runs");
                    });
                    assert_eq!(held.expect("no panic"), Ok(true));
                    // The permit and the only connection are handed out in
                    // order. If the dropped request ran on, its outcome would
                    // be recorded before the one of this attempt, on a pool
                    // that is still open.
                    let turns = test_server(router);
                    let next = turning_off(WRONG, code);
                    let next = post(&turns, path, &token(ctx, changed), Some(&next)).await;
                    assert_eq!(
                        next.status_code(),
                        StatusCode::UNAUTHORIZED,
                        "{path} {case}"
                    );
                }))
                .await;
                // Only the attempts whose client stayed are counted.
                attended.push(("login_failed".to_owned(), Some(user.id), Actor::System));
                assert_eq!(entries(ctx).await, attended, "{path} {case}");
                assert_eq!(stored(ctx, changed).await, *changed, "{path} {case}");
            }
            // The permit and the place are free again.
            let body = turning_off(PASSWORD, &code);
            let done = post(&server, path, &token(&ctx, &changed), Some(&body)).await;
            let changed = if path == CONFIRM {
                StatusCode::OK
            } else {
                StatusCode::NO_CONTENT
            };
            assert_eq!(done.status_code(), changed, "{path}");
        })
        .await;
    }
}
