//! The recovery codes on „Fiókom”, „Helyreállító kódok” (ADR 0006 §6;
//! ADR 0011 §5; ADR 0023 §3; ADR 0065; parity NEW-09):
//! `POST /api/admin/account/totp/recovery-codes`, and a recovery code in
//! place of the code at `POST /api/admin/account/totp/disable`.
//!
//! The password and a current code give a new set, once, in place of the
//! old one: the old codes stop working, the code's step is used up,
//! `recovery_codes_regenerated` is written and the sessions hold. A recovery
//! code turns two-factor off once, with `recovery_code_used` before
//! `totp_disabled`, and every code goes with the secret. A wrong password, a
//! wrong code and a recovery code that is none of the open ones each count
//! as a failed sign-in; a malformed one counts nothing; a started step runs
//! to its end after a disconnect (ADR 0065: "new recovery codes"). The
//! confirmation's first set is tested with the confirmation
//! (`super::account_totp`). Every account, password and code is invented.

use axum::http::StatusCode;
use backend3::{
    domain::{activity::Actor, totp::step_at},
    models::user_recovery_codes,
};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{Value, json};

use super::{
    account::{counters, disconnect_once, lock_account, until},
    account_totp::{
        DISABLE, change_request, code_at, enrol, enrol_with_codes, me_body, post, recovery_codes,
        stored_secret, turning_off, wrong_code,
    },
    auth_change_password::{
        PASSWORD, WRONG, account, assert_refused, earlier_failures, entries, instant, stored,
        token, while_no_connection_is_free, while_nothing_can_be_hashed,
    },
};
use crate::support::{
    concurrent::{until_one_waits, with_second_pool},
    session_refresh::{renewed_cookie, set_cookies},
    test_server, with_app_at, with_server_at,
};

const RECOVERY_CODES: &str = "/api/admin/account/totp/recovery-codes";

/// The body of new codes with `password` and `code`.
fn new_codes(password: &str, code: &str) -> Value {
    json!({ "current_password": password, "code": code })
}

/// The body of a turn-off with `password` and the recovery code `code`.
fn turning_off_with(password: &str, code: &str) -> Value {
    json!({ "current_password": password, "recovery_code": code })
}

/// `code` as a person may type it back from paper: in upper case, in two
/// groups.
fn as_typed(code: &str) -> String {
    let upper = code.to_uppercase();
    format!("{}-{}", &upper[..5], &upper[5..])
}

/// How many recovery codes the database holds, used or not.
async fn code_rows(ctx: &loco_rs::app::AppContext) -> u64 {
    user_recovery_codes::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count the codes")
}

/// How many of the stored recovery codes are used.
async fn used_codes(ctx: &loco_rs::app::AppContext) -> u64 {
    user_recovery_codes::Entity::find()
        .filter(user_recovery_codes::Column::UsedAt.is_not_null())
        .count(&ctx.db)
        .await
        .expect("count the used codes")
}

/// The entry of an action of `user`'s own, as the account events write it.
fn own(action: &str, user_id: i64) -> (String, Option<i64>, Actor) {
    (action.to_owned(), Some(user_id), Actor::User(user_id))
}

/// The entry of a failed attempt of `user`, as a failed sign-in writes it.
fn failed(user_id: i64) -> (String, Option<i64>, Actor) {
    ("login_failed".to_owned(), Some(user_id), Actor::System)
}

#[tokio::test]
async fn new_codes_replace_the_old_set_and_keep_the_sessions() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled, old) =
            enrol_with_codes(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 4).await;

        // The confirmation used the step of `instant()`; the next one is new.
        let body = new_codes(PASSWORD, &code_at(&secret, instant(), 1));
        let response = post(&server, RECOVERY_CODES, &session, Some(&body)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        // No cookie: the sessions hold (ADR 0006 §2).
        assert_eq!(set_cookies(&response), Vec::<String>::new());
        let new = recovery_codes(&response);
        assert!(new.iter().all(|code| !old.contains(code)));
        assert_eq!(
            me_body(&server, &session).await.status_code(),
            StatusCode::OK
        );

        // An account event: only the code's step changed on the row.
        let after = stored(&ctx, &user).await;
        assert_eq!(
            after,
            backend3::models::users::Model {
                totp_last_step: Some(step_at(instant().timestamp()) + 1),
                ..enrolled.clone()
            }
        );
        assert_eq!(code_rows(&ctx).await, 10, "the old set is gone");
        assert_eq!(
            entries(&ctx).await,
            [
                own("totp_enabled", user.id),
                own("recovery_codes_regenerated", user.id)
            ]
        );
        // The right password cleared the counter.
        assert_eq!(counters(&ctx).await, 0);

        // An old code no longer turns two-factor off; a new one does.
        let refused = post(
            &server,
            DISABLE,
            &session,
            Some(&turning_off_with(PASSWORD, &old[0])),
        )
        .await;
        let field = Some("recovery_code");
        assert_refused(
            &refused,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            field,
        );
        let done = post(
            &server,
            DISABLE,
            &session,
            Some(&turning_off_with(PASSWORD, &new[3])),
        )
        .await;
        assert_eq!(done.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn new_codes_need_the_password_and_an_unused_code() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled, _) =
            enrol_with_codes(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let unauthorized = StatusCode::UNAUTHORIZED;
        let mut expected = vec![own("totp_enabled", user.id)];

        // A wrong password, whatever the code; never `unauthorized`.
        let body = new_codes(WRONG, &code_at(&secret, instant(), 1));
        let wrong = post(&server, RECOVERY_CODES, &session, Some(&body)).await;
        let field = Some("current_password");
        assert_refused(&wrong, unauthorized, "invalid_credentials", field);
        expected.push(failed(user.id));
        // A wrong code, and the code of the confirmation's step, used already.
        for code in [
            wrong_code(&secret, instant()),
            code_at(&secret, instant(), 0),
        ] {
            let body = new_codes(PASSWORD, &code);
            let refused = post(&server, RECOVERY_CODES, &session, Some(&body)).await;
            assert_refused(&refused, unauthorized, "invalid_credentials", Some("code"));
            expected.push(failed(user.id));
        }
        assert_eq!(entries(&ctx).await, expected);
        assert_eq!(counters(&ctx).await, 1);
        assert_eq!(stored(&ctx, &user).await, enrolled);
        assert_eq!(code_rows(&ctx).await, 10);

        // The fields and the body, before anything is hashed or counted.
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        while_nothing_can_be_hashed(&ctx, async {
            for (password, code, error, field) in [
                ("", "123456", "field_required", "current_password"),
                (PASSWORD, " ", "field_required", "code"),
                (PASSWORD, "12345", "totp.code_malformed", "code"),
            ] {
                let body = new_codes(password, code);
                let refused = post(&server, RECOVERY_CODES, &session, Some(&body)).await;
                assert_refused(&refused, status, error, Some(field));
            }
            for body in [
                // A recovery code does not stand in for the code here.
                turning_off_with(PASSWORD, "abcdefghjk"),
                json!({ "current_password": PASSWORD, "code": "123456", "recovery_code": "a" }),
                json!({ "current_password": PASSWORD }),
            ] {
                let refused = post(&server, RECOVERY_CODES, &session, Some(&body)).await;
                assert_refused(&refused, status, "invalid_body", None);
            }
        })
        .await;
        assert_eq!(entries(&ctx).await, expected);
    })
    .await;
}

#[tokio::test]
async fn new_codes_need_two_factor_on() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        // Refused before anything is hashed or counted.
        while_nothing_can_be_hashed(&ctx, async {
            let body = new_codes(PASSWORD, "123456");
            let refused = post(&server, RECOVERY_CODES, &token(&ctx, &user), Some(&body)).await;
            assert_refused(&refused, StatusCode::CONFLICT, "totp.not_enabled", None);
        })
        .await;
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(code_rows(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_busy_server_gives_no_new_codes_and_counts_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let code = code_at(&secret, instant(), 1);
        let busy = async || {
            for password in [PASSWORD, WRONG] {
                let body = new_codes(password, &code);
                let refused = post(&server, RECOVERY_CODES, &session, Some(&body)).await;
                assert_refused(
                    &refused,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server_busy",
                    None,
                );
                assert_eq!(refused.header("retry-after"), "1");
                // A recovery code of a turn-off, the same.
                let body = turning_off_with(password, "abcdefghjk");
                let refused = post(&server, DISABLE, &session, Some(&body)).await;
                assert_refused(
                    &refused,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server_busy",
                    None,
                );
            }
        };
        while_nothing_can_be_hashed(&ctx, busy()).await;
        while_no_connection_is_free(&ctx, busy()).await;
        assert_eq!(entries(&ctx).await, [own("totp_enabled", user.id)]);
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(stored(&ctx, &user).await, enrolled);
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_turns_two_factor_off_once() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled, codes) =
            enrol_with_codes(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        earlier_failures(&ctx, 4).await;

        let body = turning_off_with(PASSWORD, &as_typed(&codes[9]));
        let response = post(&server, DISABLE, &session, Some(&body)).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        let cookie = renewed_cookie(&response).expect("a new session cookie");
        let me = me_body(&server, &cookie.token).await;
        assert_eq!(me.json::<Value>()["totp_enabled"], json!(false));
        assert_eq!(
            me_body(&server, &session).await.status_code(),
            StatusCode::UNAUTHORIZED,
            "the other sessions end"
        );
        let after = stored(&ctx, &user).await;
        assert_eq!(
            (after.totp_enabled_at, after.totp_secret_encrypted),
            (None, None)
        );
        assert_eq!(after.token_version, enrolled.token_version + 1);
        // The code is logged before the turn-off, and every code goes.
        assert_eq!(
            entries(&ctx).await,
            [
                own("totp_enabled", user.id),
                own("recovery_code_used", user.id),
                own("totp_disabled", user.id)
            ]
        );
        assert_eq!(code_rows(&ctx).await, 0);
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_wrong_recovery_code_counts_as_a_failed_sign_in() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, enrolled, codes) =
            enrol_with_codes(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let unauthorized = StatusCode::UNAUTHORIZED;

        // A wrong password first: the code is not even compared.
        let body = turning_off_with(WRONG, &codes[0]);
        let refused = post(&server, DISABLE, &session, Some(&body)).await;
        let field = Some("current_password");
        assert_refused(&refused, unauthorized, "invalid_credentials", field);
        // A code of no set, with the right password.
        let body = turning_off_with(PASSWORD, "zzzzz-zzzzz");
        let refused = post(&server, DISABLE, &session, Some(&body)).await;
        let field = Some("recovery_code");
        assert_refused(&refused, unauthorized, "invalid_credentials", field);
        assert_eq!(
            entries(&ctx).await,
            [own("totp_enabled", user.id), failed(user.id), failed(user.id)]
        );
        assert_eq!(stored(&ctx, &user).await, enrolled);
        assert_eq!(used_codes(&ctx).await, 0);

        // A malformed one is refused at its field and counts nothing.
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        while_nothing_can_be_hashed(&ctx, async {
            for (code, error) in [
                (" - ", "field_required"),
                ("abcde-fghj", "totp.recovery_code_malformed"),
                ("abcde-fghjku", "totp.recovery_code_malformed"),
                ("abcde-fghju", "totp.recovery_code_malformed"),
            ] {
                let body = turning_off_with(PASSWORD, code);
                let refused = post(&server, DISABLE, &session, Some(&body)).await;
                assert_refused(&refused, status, error, Some("recovery_code"));
            }
            for body in [
                json!({ "current_password": PASSWORD, "code": "123456", "recovery_code": codes[0] }),
                json!({ "current_password": PASSWORD, "recovery_code": null }),
                json!({ "current_password": PASSWORD, "recovery_code": 1 }),
            ] {
                let refused = post(&server, DISABLE, &session, Some(&body)).await;
                assert_refused(&refused, status, "invalid_body", None);
            }
        })
        .await;
        assert_eq!(entries(&ctx).await.len(), 3);
        assert_eq!(counters(&ctx).await, 1);

        // The fifth failure locks the address, a right code too then.
        earlier_failures(&ctx, 2).await;
        let body = turning_off_with(PASSWORD, "zzzzz-zzzzz");
        let refused = post(&server, DISABLE, &session, Some(&body)).await;
        assert_refused(&refused, unauthorized, "invalid_credentials", Some("recovery_code"));
        let body = turning_off_with(PASSWORD, &codes[0]);
        let locked = post(&server, DISABLE, &session, Some(&body)).await;
        assert_refused(&locked, StatusCode::TOO_MANY_REQUESTS, "too_many_attempts", None);
        assert_eq!(stored(&ctx, &user).await, enrolled);
        assert_eq!(used_codes(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn new_codes_are_stored_when_the_client_disconnects_during_the_change() {
    // The password was right, so the step that writes has started: it runs to
    // its end (ADR 0065 §1, "new recovery codes").
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (_, enrolled) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        earlier_failures(&ctx, 4).await;
        let body = new_codes(PASSWORD, &code_at(&secret, instant(), 1));
        let request = change_request(RECOVERY_CODES, &ctx, &enrolled, &body);
        let old: Vec<i64> = user_recovery_codes::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the codes")
            .into_iter()
            .map(|row| row.id)
            .collect();
        let uri = ctx.config.database.uri.clone();
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &enrolled).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(stored(&ctx, &enrolled).await, enrolled);
            holding.commit().await.expect("commit");
            until("the new codes were stored", async || {
                entries(&ctx).await.len() == 2
            })
            .await;
            assert_eq!(
                entries(&ctx).await,
                [
                    own("totp_enabled", user.id),
                    own("recovery_codes_regenerated", user.id)
                ]
            );
            let new = user_recovery_codes::Entity::find().all(&ctx.db).await;
            let new = new.expect("read the codes");
            assert_eq!(new.len(), 10);
            assert!(new.iter().all(|row| !old.contains(&row.id)));
            assert_eq!(counters(&ctx).await, 0);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_turns_two_factor_off_when_the_client_disconnects_during_the_change() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let server = test_server(router.clone());
        let (_, enrolled, codes) =
            enrol_with_codes(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let body = turning_off_with(PASSWORD, &codes[0]);
        let request = change_request(DISABLE, &ctx, &enrolled, &body);
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &enrolled).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            holding.commit().await.expect("commit");
            until("two-factor was turned off", async || {
                stored(&ctx, &enrolled).await.totp_enabled_at.is_none()
            })
            .await;
            assert_eq!(
                entries(&ctx).await,
                [
                    own("totp_enabled", user.id),
                    own("recovery_code_used", user.id),
                    own("totp_disabled", user.id)
                ]
            );
            assert_eq!(code_rows(&ctx).await, 0);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_code_of_a_turn_off_still_turns_it_off_and_takes_the_codes_with_it() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (session, _) = enrol(&server, &ctx, &user, &token(&ctx, &user), instant()).await;
        let secret = stored_secret(&ctx, &user).await;
        let body = turning_off(PASSWORD, &code_at(&secret, instant(), 1));
        let response = post(&server, DISABLE, &session, Some(&body)).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(code_rows(&ctx).await, 0);
        assert_eq!(
            entries(&ctx).await,
            [own("totp_enabled", user.id), own("totp_disabled", user.id)]
        );
    })
    .await;
}
