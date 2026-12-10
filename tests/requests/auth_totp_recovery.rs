//! A recovery code at the sign-in's TOTP step, „Helyreállító kódok”
//! (ADR 0006 §4, §6; ADR 0023 §3; ADR 0067; parity NEW-09):
//! `POST /api/admin/auth/totp` with `{"recovery_code": ...}` in place of
//! `{"code": ...}`.
//!
//! A right code opens the session that the password rules decided, once: it
//! is marked used, `recovery_code_used` comes before `login`, the counter is
//! reset and the app's code step stays as it was. The same code again, and
//! a code of no set, count as a failed sign-in on `recovery_code`; five lock
//! the address, and a locked address answers `429` before any code is
//! compared. A malformed one, and a body with both members, count nothing.
//! The comparison hashes, so a server that can hash nothing answers `503`
//! and counts nothing. The step's database steps follow ADR 0067 as the
//! code's do: without a place the throttle check, which also reads the open
//! codes, and the code's step answer `503` and count nothing (§2); a request
//! dropped while it waits for a place runs nothing, and one dropped during a
//! write still signs in, or is still counted (§1). The rest of the step, its
//! cookie and its other failures, is the code's (`super::auth_totp`). Every
//! account, password and code is invented.

use std::{num::NonZeroUsize, pin::pin, time::Duration};

use axum::{Router, http::StatusCode};
use axum_test::TestResponse;
use backend3::{
    domain::{
        activity::Actor,
        hashing_limits::retry_after_secs,
        recovery_codes::{RECOVERY_CODE_COUNT, RECOVERY_CODE_LEN, RecoveryCode},
    },
    models::{
        login_throttle_accounts,
        sign_in_connections::SignInConnections,
        user_recovery_codes,
        users::{self, Model},
    },
};
use futures_util::future::{Either, poll_immediate, select};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait,
    QueryFilter, TransactionTrait,
};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::timeout};
use tower::ServiceExt as _;

use super::{
    account::{counters, disconnect_once, lock_account, until},
    auth_change_password::{
        EMAIL, PASSWORD, assert_refused, earlier_failures, entries, instant, stored,
        while_nothing_can_be_hashed,
    },
    auth_totp::{
        HANG, LOOKUP, THROTTLE_CHECK, actions, answer_after_a_held_step, code_at, code_request,
        code_step_body, counted, failing, me_scope, mfa_cookie_header, mfa_token, password_step,
        session_token, two_factor_account, until_a_statement_waits,
    },
};
use crate::support::{
    concurrent::{until_one_waits, with_second_pool},
    test_server, time_limit, with_app_at, with_server_at,
};

/// The invented recovery codes of [`with_codes`]: ten, from invented bytes.
fn invented_codes() -> Vec<RecoveryCode> {
    (0..RECOVERY_CODE_COUNT)
        .map(|index| {
            let byte = u8::try_from(index * 3 + 1).expect("a small index");
            RecoveryCode::from_random([byte; RECOVERY_CODE_LEN])
        })
        .collect()
}

/// Stores [`invented_codes`] as the recovery codes of `user`, as a
/// confirmation stores its set, and returns them as the admin shows them.
pub(super) async fn with_codes(ctx: &AppContext, user: &Model) -> Vec<String> {
    let codes = invented_codes();
    // Hashes of invented codes that protect nothing.
    let hashes: Vec<String> = codes
        .iter()
        .map(|code| users::hash_password(code.as_str()).expect("hash an invented code"))
        .collect();
    let txn = ctx.db.begin().await.expect("begin");
    user_recovery_codes::Model::replace_set(&txn, user.id, &hashes)
        .await
        .expect("store the codes");
    txn.commit().await.expect("commit");
    codes.iter().map(|code| code.as_str().to_owned()).collect()
}

/// Posts the recovery code `code` to the code step with the `Cookie` header
/// `cookie`.
pub(super) async fn recovery_step(
    server: &axum_test::TestServer,
    cookie: &str,
    code: &str,
) -> axum_test::TestResponse {
    code_step_body(server, Some(cookie), &json!({ "recovery_code": code })).await
}

/// How many of the stored recovery codes are used.
pub(super) async fn used_codes(ctx: &AppContext) -> u64 {
    user_recovery_codes::Entity::find()
        .filter(user_recovery_codes::Column::UsedAt.is_not_null())
        .count(&ctx.db)
        .await
        .expect("count the used codes")
}

#[tokio::test]
async fn a_recovery_code_opens_the_session_once() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        earlier_failures(&ctx, 2).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);

        // As typed from paper: upper case, in two groups.
        let typed = format!("{}-{}", codes[4][..5].to_uppercase(), &codes[4][5..]);
        let response = recovery_step(&server, &cookie, &typed).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.text(), r#"{"step":"done"}"#);
        assert_eq!(response.header("cache-control"), "no-store");
        let session = session_token(&response);
        assert_eq!(me_scope(&server, &session).await, Ok("admin".to_owned()));
        let signed_in = stored(&ctx, &user).await;
        assert!(signed_in.last_login_at.is_some());
        // The app's codes are untouched: no step is used.
        assert_eq!(signed_in.totp_last_step, None);
        assert_eq!(
            entries(&ctx).await,
            [
                (
                    "recovery_code_used".to_owned(),
                    Some(user.id),
                    Actor::User(user.id)
                ),
                ("login".to_owned(), Some(user.id), Actor::User(user.id)),
            ]
        );
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(used_codes(&ctx).await, 1);

        // The same code with the same cookie: used, and counted at its field.
        let again = recovery_step(&server, &cookie, &codes[4]).await;
        let field = Some("recovery_code");
        assert_refused(
            &again,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            field,
        );
        assert_eq!(
            again.json::<Value>()["description"],
            json!("The recovery code is wrong or was used already")
        );
        assert_eq!(
            actions(&ctx).await,
            ["recovery_code_used", "login", "login_failed"]
        );
        assert_eq!(counted(&ctx).await, [1]);
        assert_eq!(stored(&ctx, &user).await, signed_in);
        // Another code of the set still signs in.
        let next = recovery_step(&server, &cookie, &codes[0]).await;
        assert_eq!(next.status_code(), StatusCode::OK);
        assert_eq!(used_codes(&ctx).await, 2);
    })
    .await;
}

#[tokio::test]
async fn wrong_recovery_codes_count_and_lock_the_address() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);
        for _ in 0..5 {
            // Well-formed, and of no set.
            let response = recovery_step(&server, &cookie, "zzzzzzzzzz").await;
            let field = Some("recovery_code");
            assert_refused(
                &response,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                field,
            );
        }
        let failures = actions(&ctx).await;
        let failed = failures.iter().filter(|action| *action == "login_failed");
        assert_eq!(failed.count(), 5);
        assert!(
            failures.contains(&"account_locked".to_owned()),
            "{failures:?}"
        );
        // Locked: neither a right recovery code nor a right app code is
        // compared, and nothing is spent.
        for body in [
            json!({ "recovery_code": codes[0] }),
            json!({ "code": code_at(instant(), 0) }),
        ] {
            let locked = code_step_body(&server, Some(&cookie), &body).await;
            assert_refused(
                &locked,
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                None,
            );
        }
        assert_eq!(used_codes(&ctx).await, 0);
        let after = stored(&ctx, &user).await;
        assert_eq!((after.totp_last_step, after.last_login_at), (None, None));
    })
    .await;
}

#[tokio::test]
async fn a_malformed_recovery_code_counts_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        // Refused before anything is hashed.
        while_nothing_can_be_hashed(&ctx, async {
            for (code, error) in [
                ("", "field_required"),
                (" - ", "field_required"),
                ("zzzzzzzzz", "totp.recovery_code_malformed"),
                ("zzzzzzzzzzz", "totp.recovery_code_malformed"),
                ("zzzzzzzzzu", "totp.recovery_code_malformed"),
            ] {
                let response = recovery_step(&server, &cookie, code).await;
                assert_refused(&response, status, error, Some("recovery_code"));
            }
            for body in [
                json!({ "code": "123456", "recovery_code": codes[0] }),
                json!({ "recovery_code": null }),
                json!({ "recovery_code": 1 }),
                json!({}),
            ] {
                let response = code_step_body(&server, Some(&cookie), &body).await;
                assert_refused(&response, status, "invalid_body", None);
            }
        })
        .await;
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(used_codes(&ctx).await, 0);
        assert_eq!(stored(&ctx, &user).await.last_login_at, None);
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_opens_only_a_due_password_change() {
    // As a code does (ADR 0006 §4): the forced change completes the sign-in,
    // so `login` waits, but the code is spent.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |row| {
            row.must_change_password = ActiveValue::Set(true);
        })
        .await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let response = recovery_step(&server, &mfa_cookie_header(&token), &codes[1]).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.text(), r#"{"step":"change_password"}"#);
        let session = session_token(&response);
        assert_eq!(
            me_scope(&server, &session).await,
            Ok("password_change".to_owned())
        );
        assert_eq!(stored(&ctx, &user).await.last_login_at, None);
        assert_eq!(actions(&ctx).await, ["recovery_code_used"]);
        assert_eq!(used_codes(&ctx).await, 1);
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_server_that_can_hash_nothing_answers_503_and_counts_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);
        while_nothing_can_be_hashed(&ctx, async {
            for code in [codes[0].as_str(), "zzzzzzzzzz"] {
                let response = recovery_step(&server, &cookie, code).await;
                assert_refused(
                    &response,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server_busy",
                    None,
                );
                assert_eq!(response.header("retry-after"), "1", "{code}");
            }
            // An app code needs no hashing.
            let body = json!({ "code": code_at(instant(), 0) });
            let signed_in = code_step_body(&server, Some(&cookie), &body).await;
            assert_eq!(signed_in.status_code(), StatusCode::OK);
        })
        .await;
        assert_eq!(actions(&ctx).await, ["login"]);
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(used_codes(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_signs_in_when_the_client_disconnects_during_its_write() {
    // A started step runs to its end (ADR 0067 §1).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let request = code_request(&token, &json!({ "recovery_code": codes[2] }));
        let uri = ctx.config.database.uri.clone();
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &user).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(stored(&ctx, &user).await, user);
            holding.commit().await.expect("commit");
            until("the sign-in was recorded", async || {
                stored(&ctx, &user).await.last_login_at.is_some()
            })
            .await;
            assert_eq!(actions(&ctx).await, ["recovery_code_used", "login"]);
            assert_eq!(used_codes(&ctx).await, 1);
            // So the code was spent.
            let server = test_server(router);
            let again = recovery_step(&server, &mfa_cookie_header(&token), &codes[2]).await;
            let field = Some("recovery_code");
            assert_refused(
                &again,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                field,
            );
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_recovery_code_is_counted_when_the_client_disconnects_during_the_count() {
    // A recovery code that matches none counts as a failed sign-in
    // (ADR 0023 §3), in the step that checked it, which runs to its end
    // (ADR 0067 §1), as for a wrong code (`super::auth_totp`).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        // Well-formed, and of no set.
        let request = code_request(&token, &json!({ "recovery_code": "zzzzzzzzzz" }));
        let uri = ctx.config.database.uri.clone();
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded: the
            // step's reset does not wait for them, as they are not
            // committed; the recovery code's count does.
            let four = failing(&ctx, &pool, 4).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(entries(&ctx).await, []);
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                !entries(&ctx).await.is_empty()
            })
            .await;

            // It was the fifth, so it locked the address.
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await,
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
            // A right recovery code is now refused before it is compared,
            // and nothing is spent.
            let server = test_server(router);
            let locked = recovery_step(&server, &mfa_cookie_header(&token), &codes[0]).await;
            assert_refused(
                &locked,
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                None,
            );
            assert_eq!(used_codes(&ctx).await, 0);
            assert_eq!(stored(&ctx, &user).await, user);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_step_without_a_place_answers_503_and_counts_nothing() {
    // ADR 0067 §2: the throttle check, which also reads the open codes for a
    // recovery code, and the step that checks the code and records it each
    // take a place of their own, so each can find none. A right recovery
    // code and a wrong one get the same answer; none is spent or counted.
    // The cookie's lookup comes before the body is read, so it is the
    // code's (`super::auth_totp`).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let before = stored(&ctx, &user).await;
        // Long enough for the other step to wait for the end of the step
        // that holds the place, on a loaded machine.
        let wait = time_limit(Duration::from_secs(2));
        let connections = SignInConnections::new(NonZeroUsize::MIN, wait);
        ctx.shared_store.insert(connections.clone());
        let retry_after = retry_after_secs(wait).to_string();
        let uri = ctx.config.database.uri.clone();
        let cookie = mfa_cookie_header(&token);
        let (server, ctx, connections, cookie, codes) =
            (&server, &ctx, &connections, &cookie, &codes);
        let assert_busy = |response: &TestResponse, code: &str| {
            assert_refused(
                response,
                StatusCode::SERVICE_UNAVAILABLE,
                "server_busy",
                None,
            );
            assert_eq!(
                response.header("retry-after"),
                retry_after.as_str(),
                "{code}"
            );
        };
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // The throttle check finds no place. Other attempts have locked
            // the address, so a throttle check that ran without a place
            // would answer `429` instead.
            earlier_failures(ctx, 5).await;
            for code in [codes[0].as_str(), "zzzzzzzzzz"] {
                let request = recovery_step(server, cookie, code);
                let held = ("users", LOOKUP);
                let answer = answer_after_a_held_step(ctx, connections, &pool, held, request);
                assert_busy(&Box::pin(answer).await, code);
            }
            assert_eq!(counted(ctx).await, [5]);
            let unlocked = login_throttle_accounts::Entity::delete_many()
                .exec(&ctx.db)
                .await;
            unlocked.expect("end the lock");

            // The code's step finds no place, after the comparison. One that
            // ran without a place would spend the right recovery code and
            // count the wrong one.
            for code in [codes[0].as_str(), "zzzzzzzzzz"] {
                let request = recovery_step(server, cookie, code);
                let held = ("login_throttle_accounts", THROTTLE_CHECK);
                let answer = answer_after_a_held_step(ctx, connections, &pool, held, request);
                assert_busy(&Box::pin(answer).await, code);
            }
        }))
        .await;
        assert_eq!(stored(ctx, &user).await, before);
        assert_eq!(actions(ctx).await, Vec::<String>::new());
        assert_eq!(counters(ctx).await, 0);
        assert_eq!(used_codes(ctx).await, 0);
        // The place is free again, and the same cookie and recovery code
        // sign in.
        let response = recovery_step(server, cookie, &codes[0]).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(actions(ctx).await, ["recovery_code_used", "login"]);
    })
    .await;
}

/// Sends `code` as a recovery code to the code step with the `mfa` token
/// `token`, and drops the request, as a disconnect does, while it waits for
/// the place of its throttle check: after the cookie's lookup, with its body
/// read.
///
/// - `router`: the app's router.
/// - `ctx`: the test's context; the poll uses its pool.
/// - `connections`: the sign-ins' places, one in all, which the handler uses
///   too.
/// - `pool`: a second pool, whose transaction holds the lookup.
/// - `token`: the `mfa` token of the password step.
/// - `code`: the recovery code as typed.
///
/// The lookup waits for a lock on `users` with the only place; another step
/// queues for the place behind it and holds it once the lookup is done, so
/// the request then waits in the queue until it is dropped.
async fn drop_while_the_throttle_check_waits(
    router: &Router,
    ctx: &AppContext,
    connections: &SignInConnections,
    pool: &DatabaseConnection,
    token: &str,
    code: &str,
) {
    let request = code_request(token, &json!({ "recovery_code": code }));
    // Boxed, so that it can be dropped before the place is given back.
    let mut waiting = Box::pin(router.clone().oneshot(request));
    let holding = pool.begin().await.expect("begin");
    let lock = "LOCK TABLE users IN ACCESS EXCLUSIVE MODE";
    holding.execute_unprepared(lock).await.expect("lock");
    let lookup_waits = pin!(until_a_statement_waits(&ctx.db, LOOKUP));
    if let Either::Left(_) = select(waiting.as_mut(), lookup_waits).await {
        panic!("{code}: answered while its lookup waits");
    }
    let (started, has_started) = oneshot::channel();
    let (release, released) = oneshot::channel::<()>();
    let mut other = pin!(connections.step(async move {
        started.send(()).expect("the test waits for the place");
        Ok(timeout(HANG, released).await.is_ok())
    }));
    assert!(poll_immediate(other.as_mut()).await.is_none(), "{code}");
    holding.commit().await.expect("commit");
    if let Either::Left(_) = select(other.as_mut(), has_started).await {
        panic!("{code}: the other step ended while it held the place");
    }
    // The request reads its body and queues for its throttle check's place,
    // which the other step holds, so it cannot get further. A short wait
    // that only shows it pending, so not stretched for a slow machine.
    let queued = timeout(Duration::from_millis(200), waiting.as_mut()).await;
    assert!(queued.is_err(), "{code}: answered while the place is held");
    drop(waiting);
    release.send(()).expect("the place is still held");
    assert_eq!(other.await.expect("no error"), Ok(true), "{code}");
}

#[tokio::test]
async fn a_recovery_code_step_dropped_while_it_waits_for_a_place_runs_nothing() {
    // ADR 0067 §1, "Before the start": a request that disconnects while it
    // waits for a place leaves the queue, and nothing runs. Here it waits
    // for its throttle check, which would also read the open codes; the
    // request dropped before the cookie's lookup is the code's
    // (`super::auth_totp`).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let codes = with_codes(&ctx, &user).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let connections = SignInConnections::new(NonZeroUsize::MIN, HANG);
        ctx.shared_store.insert(connections.clone());
        let uri = ctx.config.database.uri.clone();
        let (router, ctx, connections, codes, token) =
            (&router, &ctx, &connections, &codes, &token);
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            for code in [codes[0].as_str(), "zzzzzzzzzz"] {
                drop_while_the_throttle_check_waits(router, ctx, connections, &pool, token, code)
                    .await;
            }
        }))
        .await;
        assert_eq!(stored(ctx, &user).await, user);
        assert_eq!(actions(ctx).await, Vec::<String>::new());
        assert_eq!(counters(ctx).await, 0);
        assert_eq!(used_codes(ctx).await, 0);

        // The places are handed out in order: a dropped request still in the
        // queue would run before this one, and spend the right recovery code
        // or count the wrong one.
        let response = recovery_step(&server, &mfa_cookie_header(token), &codes[0]).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(actions(ctx).await, ["recovery_code_used", "login"]);
        assert_eq!(counters(ctx).await, 0);
        assert_eq!(used_codes(ctx).await, 1);
    })
    .await;
}
