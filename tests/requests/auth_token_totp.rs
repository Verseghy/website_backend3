//! `POST /api/admin/auth/token` for an account with two-factor sign-in on
//! (ADR 0006 §3, §6; ADR 0023 §3; ADR 0057 §1, §2; ADR 0072; parity AUTH-01,
//! NEW-09): a script sends the code of its authenticator app beside the
//! password, in the body's `code`.
//!
//! - A right code answers the token of a full `admin` session, as for an
//!   account without two-factor, and completes the sign-in as the browser's
//!   code step does: the code's step is stored, the throttle counter
//!   removed, `last_login_at` and `login` written. The same code, or one of
//!   an earlier step, never signs in again, at either sign-in: both check
//!   the account's one last used step.
//! - A missing, blank, wrong or used code is a failed sign-in, counted with
//!   its `login_failed` entry, and answers the one `401` of a wrong password,
//!   byte for byte, so nothing tells that two-factor is on. Five failures
//!   lock the e-mail address, whichever sign-in made them (both count on its
//!   one counter), and a locked address answers `429` before any code is
//!   checked.
//! - A code that is not six digits answers `422 totp.code_malformed` on
//!   `code` before any lookup, the same for every address, and counts
//!   nothing. An account without two-factor needs no code, and one that is
//!   sent for it is not checked. These, the blank code above and the
//!   changed password rules below are readings that the maintainer kept as
//!   built (research: DECISIONS R54 (D240)).
//! - When the password must change first, only a right code gets the
//!   `403 password_change_required`, never a token: the code is used, and
//!   the due change stored, a short legacy password's rehash included. When
//!   the password rules change outside backend3 between the password check
//!   and the record, so that the code would open another session than the
//!   answer was built for, the sign-in is refused as one whose account
//!   changed, and the code stays unused.
//! - A stored secret that cannot be used is a defect: `500`, with nothing
//!   counted or written, a rehash included.
//! - The code is checked in the step that records the sign-in, which runs
//!   to its end after a disconnect (ADR 0072 §1, which names this check in
//!   ADR 0057 §1): a right code still signs in, a wrong one that was checked
//!   is still counted. Without a place in time for that step the answer is
//!   `503 server_busy`, for a right code and a wrong one, and the code stays
//!   unused (ADR 0057 §2, ADR 0072 §2).
//!
//! The codes come from the invented secret of `auth_totp.rs`, whose helpers
//! these tests share, encrypted with the published local key. Every account
//! and password is invented.

use std::{num::NonZeroUsize, time::Duration};

use axum::{
    body::Body,
    http::{HeaderMap, Request, StatusCode, header::CONTENT_TYPE},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{activity::Actor, hashing_limits::retry_after_secs, totp::step_at},
    models::{
        sign_in_connections::SignInConnections,
        users::{self, ActiveModel, Model},
    },
};
use bcrypt::Version;
use chrono::TimeDelta;
use loco_rs::app::AppContext;
use sea_orm::{ActiveModelTrait, ActiveValue, ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};

use super::{
    account::{counters, disconnect_once, lock_account, until},
    auth_change_password::{
        CLIENT, EMAIL, PASSWORD, WRONG, assert_refused, earlier_failures, entries, instant, stored,
    },
    auth_totp::{
        LOOKUP, actions, answer_after_a_held_step, claims, code_at, code_step, counted, failing,
        mfa_cookie_header, mfa_token, password_step, two_factor_account, wrong_code,
    },
};
use crate::support::{
    concurrent::{commit_once_one_waits, until_one_waits, with_second_pool},
    session_refresh::{at, set_cookies},
    test_server, time_limit, with_app_at, with_server_at,
};

const LOGIN: &str = "/api/admin/auth/login";
const TOKEN: &str = "/api/admin/auth/token";
const ME: &str = "/api/admin/auth/me";
/// An address that no account has, whose wrong password gives the answer
/// that every failed sign-in must equal.
const UNKNOWN: &str = "nincs@example.test";

/// The body of a script's sign-in, with `code` when it is `Some`.
fn token_body(email: &str, password: &str, code: Option<&str>) -> Value {
    match code {
        Some(code) => json!({ "email": email, "password": password, "code": code }),
        None => json!({ "email": email, "password": password }),
    }
}

/// `POST /auth/token` with `body`, as a script sends it: no cookie and no
/// `Origin`, from [`CLIENT`].
async fn post_token(server: &TestServer, body: &Value) -> TestResponse {
    server
        .post(TOKEN)
        .add_header("x-forwarded-for", CLIENT)
        .json(body)
        .await
}

/// `POST /auth/token` for `email` with `password` and `code`.
async fn token_request(
    server: &TestServer,
    email: &str,
    password: &str,
    code: Option<&str>,
) -> TestResponse {
    post_token(server, &token_body(email, password, code)).await
}

/// The same sign-in as a request for a router whose client the test can
/// disconnect ([`disconnect_once`]).
fn token_http_request(code: &str) -> Request<Body> {
    Request::post(TOKEN)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            token_body(EMAIL, PASSWORD, Some(code)).to_string(),
        ))
        .expect("a request")
}

/// Everything a client can see of a response, except the two headers that
/// differ on every response: the `x-request-id` and the `date`.
fn observable(response: &TestResponse) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut headers = response.headers().clone();
    headers.remove("x-request-id");
    headers.remove("date");
    (
        response.status_code(),
        headers,
        response.as_bytes().to_vec(),
    )
}

/// What a wrong password answers at both sign-ins, for an address without
/// an account: the one `401` of every credential failure. It counts a
/// failure of [`UNKNOWN`] and writes no entry, so a test asks for it after
/// it has checked its own counters.
async fn wrong_password_answer(server: &TestServer) -> (StatusCode, HeaderMap, Vec<u8>) {
    let login = server
        .post(LOGIN)
        .json(&json!({ "email": UNKNOWN, "password": WRONG }))
        .await;
    let token = token_request(server, UNKNOWN, WRONG, None).await;
    assert_eq!(observable(&token), observable(&login));
    assert_refused(
        &token,
        StatusCode::UNAUTHORIZED,
        "invalid_credentials",
        None,
    );
    observable(&token)
}

/// Inserts the live, active account `email` with [`PASSWORD`] and
/// two-factor off.
async fn one_factor_account(ctx: &AppContext, email: &str) -> Model {
    ActiveModel {
        email: ActiveValue::Set(Some(email.to_owned())),
        name: ActiveValue::Set("Próba Szkript".to_owned()),
        password_hash: ActiveValue::Set(Some(users::hash_password(PASSWORD).expect("hash"))),
        updated_at: ActiveValue::Set(instant().fixed_offset()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert the account")
}

/// A `login_failed` entry about `user`, whose actor is the system.
fn failed(user: &Model) -> (String, Option<i64>, Actor) {
    ("login_failed".to_owned(), Some(user.id), Actor::System)
}

#[tokio::test]
async fn a_right_code_answers_a_full_token_and_signs_in_once() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        earlier_failures(&ctx, 2).await;
        // White space in the code is dropped, as the apps show it.
        let code = code_at(instant(), 0);
        let spaced = format!(" {} {} ", &code[..3], &code[3..]);
        let response = token_request(&server, EMAIL, PASSWORD, Some(&spaced)).await;

        assert_eq!(
            response.status_code(),
            StatusCode::OK,
            "{}",
            response.text()
        );
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(set_cookies(&response), Vec::<String>::new());
        let body = response.json::<Value>();
        let token = body["token"].as_str().expect("a token");
        // A full `admin` token, never an `mfa` one (ADR 0006 §3), signed in
        // at the attempt's instant.
        let claims = claims(&ctx, token);
        assert_eq!(
            (
                &claims["pid"],
                &claims["tv"],
                &claims["scope"],
                &claims["auth_time"]
            ),
            (
                &json!(user.pid.to_string()),
                &json!(0),
                &json!("admin"),
                &json!(instant().timestamp())
            )
        );
        let exp = claims["exp"].as_i64().expect("an exp");
        assert_eq!(body["expires_at"], json!(at(exp)));
        let me = server.get(ME).authorization_bearer(token).await;
        assert_eq!(me.status_code(), StatusCode::OK);
        assert_eq!(me.json::<Value>()["scope"], json!("admin"));

        // Recorded as the browser's code step records it.
        let signed_in = stored(&ctx, &user).await;
        assert!(signed_in.last_login_at.is_some());
        assert_eq!(
            signed_in.totp_last_step,
            Some(step_at(instant().timestamp()))
        );
        assert_eq!(
            entries(&ctx).await,
            [("login".to_owned(), Some(user.id), Actor::User(user.id))]
        );
        assert_eq!(counters(&ctx).await, 0);

        // The same code, and the code of the step before, which the clock
        // skew would otherwise accept: used, and counted like a wrong
        // password, with its answer.
        let replays = [code_at(instant(), 0), code_at(instant(), -1)];
        let mut answers = Vec::new();
        for code in &replays {
            let again = token_request(&server, EMAIL, PASSWORD, Some(code)).await;
            answers.push(observable(&again));
        }
        assert_eq!(entries(&ctx).await[1..], [failed(&user), failed(&user)]);
        assert_eq!(counted(&ctx).await, [2]);
        assert_eq!(stored(&ctx, &user).await, signed_in);
        let reference = wrong_password_answer(&server).await;
        for answer in answers {
            assert_eq!(answer, reference);
        }
    })
    .await;
}

#[tokio::test]
async fn the_two_sign_ins_share_the_last_used_step() {
    // ADR 0006 §6, "Replay": one stored step per account, whichever sign-in
    // used the code.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let code = code_at(instant(), 0);
        // The browser signs in with the code ...
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let browser = code_step(&server, Some(&mfa_cookie_header(&token)), &code).await;
        assert_eq!(browser.text(), r#"{"step":"done"}"#);
        // ... so a script cannot use it, nor the browser the next one, once a
        // script has used it.
        let script = token_request(&server, EMAIL, PASSWORD, Some(&code)).await;
        assert_eq!(script.status_code(), StatusCode::UNAUTHORIZED);
        let next = code_at(instant(), 1);
        let script = token_request(&server, EMAIL, PASSWORD, Some(&next)).await;
        assert_eq!(script.status_code(), StatusCode::OK);
        assert_eq!(
            stored(&ctx, &user).await.totp_last_step,
            Some(step_at(instant().timestamp()) + 1)
        );
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let browser = code_step(&server, Some(&mfa_cookie_header(&token)), &next).await;
        assert_refused(
            &browser,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            Some("code"),
        );
        assert_eq!(
            actions(&ctx).await,
            ["login", "login_failed", "login", "login_failed"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_missing_blank_or_wrong_code_is_the_401_of_a_wrong_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let mut answers = Vec::new();
        for (case, body) in [
            ("no code", token_body(EMAIL, PASSWORD, None)),
            (
                "null",
                json!({ "email": EMAIL, "password": PASSWORD, "code": null }),
            ),
            ("blank", token_body(EMAIL, PASSWORD, Some(" \t "))),
            (
                "wrong",
                token_body(EMAIL, PASSWORD, Some(&wrong_code(instant()))),
            ),
        ] {
            let response = post_token(&server, &body).await;
            assert!(response.maybe_header("set-cookie").is_none(), "{case}");
            answers.push((case, observable(&response)));
        }
        // Each is a failed sign-in of the account, by the system, and none
        // changed the account or used a code.
        assert_eq!(entries(&ctx).await, vec![failed(&user); 4]);
        assert_eq!(counted(&ctx).await, [4]);
        assert_eq!(stored(&ctx, &user).await, user);
        // The answer of a wrong password, byte for byte, which tells nothing
        // about two-factor.
        let reference = wrong_password_answer(&server).await;
        for (case, answer) in answers {
            assert_eq!(answer, reference, "{case}");
        }
        // The fifth failure has not happened: the right code signs in.
        let response = token_request(&server, EMAIL, PASSWORD, Some(&code_at(instant(), 0))).await;
        assert_eq!(response.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn wrong_codes_lock_the_address_and_a_locked_one_checks_no_code() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        for _ in 0..3 {
            let response =
                token_request(&server, EMAIL, PASSWORD, Some(&wrong_code(instant()))).await;
            assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED);
        }
        // The right code beside a wrong password: the password fails first,
        // so no code is tested, and the code stays unused (below).
        let fourth = token_request(&server, EMAIL, WRONG, Some(&code_at(instant(), 0))).await;
        assert_eq!(fourth.status_code(), StatusCode::UNAUTHORIZED);
        // The fifth failure at the browser's sign-in: both sign-ins count on
        // the one counter of the e-mail address, so it locks the address for
        // the scripts' sign-in too. (The client address's window holds 20
        // failures in the test configuration, so the lock below is the
        // e-mail address's.)
        let fifth = password_step(&server, EMAIL, WRONG).await;
        assert_refused(
            &fifth,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            None,
        );
        assert_eq!(counted(&ctx).await, [5]);
        let mut expected = vec![failed(&user); 5];
        expected.push(("account_locked".to_owned(), Some(user.id), Actor::System));
        assert_eq!(entries(&ctx).await, expected);

        // Locked: the right password and code are refused before the code
        // is checked, and nothing is used, counted or written.
        let locked = token_request(&server, EMAIL, PASSWORD, Some(&code_at(instant(), 0))).await;
        assert_refused(
            &locked,
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            None,
        );
        assert_eq!(locked.header("retry-after"), "60");
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(entries(&ctx).await, expected);

        // Once the minute is over, a right code signs in.
        let later = instant() + TimeDelta::minutes(1);
        clock.set(later);
        let response = token_request(&server, EMAIL, PASSWORD, Some(&code_at(later, 0))).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_malformed_code_is_refused_before_any_lookup() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let other = one_factor_account(&ctx, "egylepcsos@example.test").await;
        for code in ["12345", "1234567", "12a456", "123-456"] {
            let mut answers = Vec::new();
            // The same answer whatever the address, with or without an
            // account or two-factor, and whatever the password.
            for (email, password) in [
                (EMAIL, PASSWORD),
                (EMAIL, WRONG),
                ("egylepcsos@example.test", PASSWORD),
                (UNKNOWN, PASSWORD),
            ] {
                let response = token_request(&server, email, password, Some(code)).await;
                assert_refused(
                    &response,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "totp.code_malformed",
                    Some("code"),
                );
                answers.push(observable(&response));
            }
            assert!(answers.iter().all(|answer| *answer == answers[0]), "{code}");
        }
        // A code that is no string is a body that the endpoint cannot read.
        let body = json!({ "email": EMAIL, "password": PASSWORD, "code": 123_456 });
        let response = post_token(&server, &body).await;
        assert_refused(
            &response,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            None,
        );
        // Nothing was looked up, counted or written.
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(stored(&ctx, &other).await, other);
    })
    .await;
}

#[tokio::test]
async fn a_code_for_an_account_without_two_factor_is_not_checked() {
    // ADR 0006 §3 asks for the code only "when the account has two-factor
    // enabled", so a script may send one every time.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = one_factor_account(&ctx, EMAIL).await;
        for code in [None, Some("000000"), Some(code_at(instant(), 0).as_str())] {
            let response = token_request(&server, EMAIL, PASSWORD, code).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{code:?}");
            let token = response.json::<Value>()["token"]
                .as_str()
                .expect("a token")
                .to_owned();
            assert_eq!(claims(&ctx, &token)["scope"], json!("admin"));
        }
        let after = stored(&ctx, &user).await;
        assert_eq!(after.totp_last_step, None);
        assert_eq!(actions(&ctx).await, ["login", "login", "login"]);
    })
    .await;
}

#[tokio::test]
async fn only_a_right_code_answers_the_due_password_change() {
    // ADR 0006 §3: "When the password and, if enabled, the TOTP code are
    // correct but a browser sign-in would yield a password_change session",
    // the answer is the 403, never a token. A legacy password shorter than
    // 12 characters is such a sign-in too (ADR 0006 §6).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let short = "rovid 2026";
        let legacy_hash = bcrypt::hash_with_result(short, 4)
            .expect("bcrypt hash")
            .format_for_version(Version::TwoY);
        let must_change = two_factor_account(&ctx, EMAIL, |row| {
            row.must_change_password = ActiveValue::Set(true);
        })
        .await;
        let legacy = two_factor_account(&ctx, "regi@example.test", |row| {
            row.password_hash = ActiveValue::Set(Some(legacy_hash.clone()));
        })
        .await;
        let mut refusals = Vec::new();
        for (user, email, password) in [
            (&must_change, EMAIL, PASSWORD),
            (&legacy, "regi@example.test", short),
        ] {
            // Without a code, or with a wrong one: the `401`, which tells
            // neither that two-factor is on nor that the password must
            // change.
            for code in [None, Some(wrong_code(instant()))] {
                let response = token_request(&server, email, password, code.as_deref()).await;
                refusals.push(observable(&response));
            }
            assert_eq!(stored(&ctx, user).await, *user, "{email}");

            let response =
                token_request(&server, email, password, Some(&code_at(instant(), 0))).await;
            assert_refused(
                &response,
                StatusCode::FORBIDDEN,
                "password_change_required",
                None,
            );
            assert!(response.json::<Value>().get("token").is_none());
            // The code is used and the change is due; the sign-in is not
            // complete, so no `last_login_at` and no `login` (ADR 0006 §4).
            let after = stored(&ctx, user).await;
            assert_eq!(after.totp_last_step, Some(step_at(instant().timestamp())));
            assert!(after.must_change_password, "{email}");
            assert_eq!(after.last_login_at, None, "{email}");
            let again = token_request(&server, email, password, Some(&code_at(instant(), 0))).await;
            refusals.push(observable(&again));
        }
        // The legacy password is rehashed with the sign-in, as without
        // two-factor (ADR 0006 §4).
        let rehashed = stored(&ctx, &legacy).await.password_hash.expect("a hash");
        assert!(rehashed.starts_with("$argon2id$"), "{rehashed}");
        // Only failures were recorded: two before the right code, and the
        // used code after it, of each account.
        let expected = [vec![failed(&must_change); 3], vec![failed(&legacy); 3]].concat();
        assert_eq!(entries(&ctx).await, expected);
        let reference = wrong_password_answer(&server).await;
        for refusal in refusals {
            assert_eq!(refusal, reference);
        }
    })
    .await;
}

#[tokio::test]
async fn a_right_code_signs_in_when_the_client_disconnects_during_the_record() {
    // ADR 0072 §1 (ADR 0057 §1): the step that records a script's sign-in,
    // and checks its code, runs to its end.
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        earlier_failures(&ctx, 2).await;
        let request = token_http_request(&code_at(instant(), 0));
        let uri = ctx.config.database.uri.clone();
        // Boxed, so that the future stays below clippy's `large_futures`.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // The record waits for the account's row, then its client goes.
            let holding = lock_account(&pool, &user).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(stored(&ctx, &user).await, user);
            holding.commit().await.expect("commit");
            until("the sign-in was recorded", async || {
                stored(&ctx, &user).await.last_login_at.is_some()
            })
            .await;

            // Everything that an answered sign-in writes.
            let after = stored(&ctx, &user).await;
            assert_eq!(after.totp_last_step, Some(step_at(instant().timestamp())));
            assert_eq!(
                entries(&ctx).await,
                [("login".to_owned(), Some(user.id), Actor::User(user.id))]
            );
            assert_eq!(counters(&ctx).await, 0);
            // So the code was used.
            let server = test_server(router);
            let again = token_request(&server, EMAIL, PASSWORD, Some(&code_at(instant(), 0))).await;
            assert_eq!(again.status_code(), StatusCode::UNAUTHORIZED);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_code_is_counted_when_the_client_disconnects_during_the_count() {
    // ADR 0072 §1 (ADR 0057 §1): a wrong code is counted in the step that
    // checked it, which runs to its end.
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let request = token_http_request(&wrong_code(instant()));
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded. The
            // lookup and the reset do not wait for them, as they are not
            // committed; the wrong code's count does.
            let four = failing(&ctx, &pool, 4).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(entries(&ctx).await, []);
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                !entries(&ctx).await.is_empty()
            })
            .await;

            // It was the fifth, so it locked the address.
            assert_eq!(
                entries(&ctx).await,
                [
                    failed(&user),
                    ("account_locked".to_owned(), Some(user.id), Actor::System)
                ]
            );
            let server = test_server(router);
            let locked =
                token_request(&server, EMAIL, PASSWORD, Some(&code_at(instant(), 0))).await;
            assert_refused(
                &locked,
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                None,
            );
            assert_eq!(stored(&ctx, &user).await, user);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_record_without_a_free_place_answers_503_and_leaves_the_code_unused() {
    // ADR 0072 §2 (ADR 0057 §2): the step that would check the code gets no
    // place in time, so nothing is checked, counted or used, for a right code
    // and a wrong one alike.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        // Long enough for the other step to wait for the end of the step
        // that holds the place, on a loaded machine.
        let wait = time_limit(Duration::from_secs(2));
        let connections = SignInConnections::new(NonZeroUsize::MIN, wait);
        ctx.shared_store.insert(connections.clone());
        let retry_after = retry_after_secs(wait).to_string();
        let uri = ctx.config.database.uri.clone();
        let (server, ctx, connections) = (&server, &ctx, &connections);
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            for code in [code_at(instant(), 0), wrong_code(instant())] {
                // The lookup before the password check holds the only place
                // while it waits for the account's table (`LOOKUP` matches
                // its `SELECT` too); another step queues for the place
                // meanwhile and keeps it until the answer, so the record
                // finds none.
                let request = token_request(server, EMAIL, PASSWORD, Some(&code));
                let held = ("users", LOOKUP);
                let answer = answer_after_a_held_step(ctx, connections, &pool, held, request);
                let response = Box::pin(answer).await;
                assert_refused(
                    &response,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server_busy",
                    None,
                );
                assert_eq!(
                    response.header("retry-after"),
                    retry_after.as_str(),
                    "{code}"
                );
            }
        }))
        .await;
        assert_eq!(stored(ctx, &user).await, user);
        assert_eq!(entries(ctx).await, []);
        assert_eq!(counters(ctx).await, 0);
        // A place is free again, and the same code signs in.
        let response = token_request(server, EMAIL, PASSWORD, Some(&code_at(instant(), 0))).await;
        assert_eq!(response.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_stored_secret_that_cannot_be_used_answers_500_and_writes_nothing() {
    // Two-factor on without a stored secret is a defect, never a wrong code
    // (ADR 0006 §6): the record's transaction is dropped, the rehash of a
    // legacy password and the removed counter included, and no failure is
    // counted.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let legacy_hash = bcrypt::hash_with_result(PASSWORD, 4)
            .expect("bcrypt hash")
            .format_for_version(Version::TwoY);
        let user = two_factor_account(&ctx, EMAIL, |row| {
            row.password_hash = ActiveValue::Set(Some(legacy_hash));
            row.totp_secret_encrypted = ActiveValue::Set(None);
        })
        .await;
        earlier_failures(&ctx, 2).await;
        let response = token_request(&server, EMAIL, PASSWORD, Some(&code_at(instant(), 0))).await;
        assert_eq!(
            response.status_code(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "{}",
            response.text()
        );
        assert_eq!(set_cookies(&response), Vec::<String>::new());
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(counted(&ctx).await, [2]);
    })
    .await;
}

#[tokio::test]
async fn a_sign_in_whose_password_rules_changed_meanwhile_is_refused() {
    // The answer is built from the password check, and the code's check
    // decides the session again from the locked row. A temporary password's
    // expiry set outside backend3 in between, without ending the sessions,
    // makes them differ: the sign-in is refused as one whose account
    // changed, so the script gets no `admin` token for a row that records a
    // due password change, and the code stays unused.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let code = code_at(instant(), 0);
        let uri = ctx.config.database.uri.clone();
        let (server, ctx, user, code) = (&server, &ctx, &user, &code);
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // The change waits, uncommitted, on the locked row: the password
            // check reads the row without it, and the record's `UPDATE`
            // waits for it and then finds the session state unchanged.
            let holding = lock_account(&pool, user).await;
            let temporary = ActiveModel {
                temp_password_expires_at: ActiveValue::Set(Some(
                    (instant() + TimeDelta::hours(1)).fixed_offset(),
                )),
                ..Default::default()
            };
            users::Entity::update_many()
                .set(temporary)
                .filter(users::Column::Id.eq(user.id))
                .exec(&holding)
                .await
                .expect("set a temporary password's expiry");
            let (response, ()) = tokio::join!(
                token_request(server, EMAIL, PASSWORD, Some(code)),
                commit_once_one_waits(&ctx.db, holding)
            );
            assert_refused(
                &response,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                None,
            );
        }))
        .await;
        // Only the change outside backend3 is stored, and the failure is
        // counted like any other.
        let changed = stored(ctx, user).await;
        assert_eq!(
            changed,
            Model {
                temp_password_expires_at: Some((instant() + TimeDelta::hours(1)).fixed_offset()),
                ..user.clone()
            }
        );
        assert_eq!(entries(ctx).await, [failed(user)]);
        assert_eq!(counted(ctx).await, [1]);

        // The next attempt sees the temporary password, and the same code,
        // still unused, opens the forced change.
        let again = token_request(server, EMAIL, PASSWORD, Some(code)).await;
        assert_refused(
            &again,
            StatusCode::FORBIDDEN,
            "password_change_required",
            None,
        );
        let after = stored(ctx, user).await;
        assert_eq!(after.totp_last_step, Some(step_at(instant().timestamp())));
        assert!(after.must_change_password);
        assert_eq!(after.last_login_at, None);
    })
    .await;
}
