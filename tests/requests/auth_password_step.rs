//! The forced password change (ADR 0006 §3 to §6; parity AUTH-01, AUTH-05,
//! AUTH-09), through both sign-ins and `POST /api/admin/auth/change-password`.
//!
//! The right password of an account whose `must_change_password` is set, a
//! temporary password in its time, and a legacy password under 12 characters
//! open only a `password_change` session, and give a script
//! `403 password_change_required`. Neither completes the sign-in. The
//! password change does: it clears both columns, turns the session into a
//! full one, and writes `last_login_at` and `login`. It takes another password
//! only: the same one again is refused once the current one was right, and
//! nothing is counted or changed (ADR 0061 §1). A temporary password that has
//! expired is refused like a wrong one, but a session that it opened in time
//! still changes it (§2).
//!
//! `admin_routes.rs` walks the route table with a `password_change` session.
//! Every account and password is invented.

use axum::http::{
    StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{activity::Actor, session::SessionScope},
    models::{
        login_throttle_accounts,
        users::{self, ActiveModel, Model},
    },
};
use chrono::TimeDelta;
use loco_rs::app::AppContext;
use sea_orm::{ActiveModelTrait, ActiveValue, EntityTrait, PaginatorTrait};
use serde_json::{Value, json};

use super::auth_change_password::{
    CLIENT, EMAIL, LOGIN, ME, NEW, PASSWORD, WRONG, assert_refused, change, earlier_failures,
    entries, instant, me, stored, token_with,
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::session_token,
    session_refresh::{cookie_header, renewed_cookie, set_cookies, token_times},
    with_server_at,
};

const TOKEN: &str = "/api/admin/auth/token";
const REFRESH: &str = "/api/admin/auth/refresh";
const CHANGE: &str = "/api/admin/auth/change-password";
/// An invented legacy password of eleven characters.
const SHORT: &str = "rovid jelsz";

/// Inserts the live, active account [`EMAIL`] with [`PASSWORD`], after
/// `prepare` has adjusted it.
async fn account(ctx: &AppContext, prepare: impl FnOnce(&mut ActiveModel)) -> Model {
    let mut new = ActiveModel {
        email: ActiveValue::Set(Some(EMAIL.to_owned())),
        name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
        password_hash: ActiveValue::Set(Some(users::hash_password(PASSWORD).expect("hash"))),
        updated_at: ActiveValue::Set(instant().fixed_offset()),
        ..Default::default()
    };
    prepare(&mut new);
    new.insert(&ctx.db).await.expect("insert the account")
}

/// Signs [`EMAIL`] in with `password` at `path`.
async fn sign_in(server: &TestServer, path: &str, password: &str) -> TestResponse {
    server
        .post(path)
        .add_header("x-forwarded-for", CLIENT)
        .json(&json!({ "email": EMAIL, "password": password }))
        .await
}

/// The scope that `GET /auth/me` answers to `token` in the session cookie.
async fn scope(server: &TestServer, token: &str) -> Value {
    let request = server.get(ME).add_header(COOKIE, cookie_header(token));
    request.await.json::<Value>()["scope"].clone()
}

/// The actions of every activity entry, oldest first.
async fn actions(ctx: &AppContext) -> Vec<String> {
    let entries = entries(ctx).await.into_iter();
    entries.map(|(action, _, _)| action).collect()
}

/// The failures that the throttle holds for [`EMAIL`], or none.
async fn failures(ctx: &AppContext) -> Option<i32> {
    let counter = login_throttle_accounts::Entity::find().one(&ctx.db).await;
    counter.expect("read the counter").map(|row| row.failures)
}

/// A legacy hash of `password`, with the least bcrypt cost, to keep the test
/// quick.
fn legacy_hash(password: &str) -> String {
    bcrypt::hash_with_result(password, 4)
        .expect("bcrypt hash")
        .format_for_version(bcrypt::Version::TwoY)
}

/// Signs in with `password`, which is right but due, and changes it to
/// [`NEW`], for the account that `prepare` makes. The same password again is
/// refused first, with the code `same`.
async fn assert_forced_change(password: &str, same: &str, prepare: impl FnOnce(&mut ActiveModel)) {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx, prepare).await;

        // A script gets no token, whatever it sends next.
        let script = sign_in(&server, TOKEN, password).await;
        assert_refused(
            &script,
            StatusCode::FORBIDDEN,
            "password_change_required",
            None,
        );
        assert!(script.json::<Value>().get("token").is_none());

        // The password is right, so the failures before it are forgotten.
        earlier_failures(&ctx, 4).await;
        let browser = sign_in(&server, LOGIN, password).await;
        assert_eq!(browser.status_code(), StatusCode::OK);
        assert_eq!(browser.text(), r#"{"step":"change_password"}"#);
        let restricted = renewed_cookie(&browser).expect("a session cookie");
        assert_eq!(restricted.max_age, 7200);
        assert_eq!(
            scope(&server, &restricted.token).await,
            json!("password_change")
        );
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db);
        assert_eq!(counters.await.expect("count"), 0);

        // Neither sign-in is complete: no `last_login_at` and no entry.
        let due = stored(&ctx, &user).await;
        let expected = Model {
            password_hash: due.password_hash.clone(),
            must_change_password: true,
            ..user.clone()
        };
        assert_eq!(due, expected);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());

        // The session extends itself nowhere.
        let refresh = server
            .post(REFRESH)
            .add_header(COOKIE, cookie_header(&restricted.token))
            .add_header(ORIGIN, ADMIN_ORIGIN)
            .await;
        assert_refused(&refresh, StatusCode::UNAUTHORIZED, "unauthorized", None);

        // The refusal neither counts as a failure nor forgets the earlier
        // ones, as a new password would.
        earlier_failures(&ctx, 3).await;
        let refused = change(&server, &restricted.token, password, password).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(&refused, status, same, Some("new_password"));
        assert_eq!(failures(&ctx).await, Some(3));
        assert_eq!(stored(&ctx, &user).await, due);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        assert_eq!(
            scope(&server, &restricted.token).await,
            json!("password_change")
        );

        let wrong = change(&server, &restricted.token, WRONG, NEW).await;
        assert_refused(
            &wrong,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            Some("current_password"),
        );
        let changed = change(&server, &restricted.token, password, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let full = renewed_cookie(&changed).expect("a full session cookie");
        assert_eq!(scope(&server, &full.token).await, json!("admin"));
        // The absolute limit still counts from the password step.
        let signed_in_at = token_times(&ctx, &full.token).auth_time;
        assert_eq!(signed_in_at, instant().timestamp());
        let old = me(&server, &restricted.token).await;
        assert_eq!(old, StatusCode::UNAUTHORIZED);

        // The change completes the sign-in. An account event: `updated_at`
        // stays.
        let after = stored(&ctx, &user).await;
        assert!(after.last_login_at.is_some());
        let expected = Model {
            password_hash: after.password_hash.clone(),
            must_change_password: false,
            temp_password_expires_at: None,
            token_version: user.token_version + 1,
            last_login_at: after.last_login_at,
            ..user.clone()
        };
        assert_eq!(after, expected);
        let by_account = |action: &str| (action.to_owned(), Some(user.id), Actor::User(user.id));
        assert_eq!(
            entries(&ctx).await[1..],
            [by_account("password_changed"), by_account("login")]
        );

        let next = sign_in(&server, LOGIN, NEW).await;
        assert_eq!(next.text(), r#"{"step":"done"}"#);
    })
    .await;
}

#[tokio::test]
async fn an_account_that_must_change_its_password_changes_it_first() {
    assert_forced_change(PASSWORD, "password.unchanged", |new| {
        new.must_change_password = ActiveValue::Set(true);
    })
    .await;
}

#[tokio::test]
async fn a_temporary_password_changes_first() {
    assert_forced_change(PASSWORD, "password.unchanged", |new| {
        let until = instant() + TimeDelta::hours(72);
        new.temp_password_expires_at = ActiveValue::Set(Some(until.fixed_offset()));
    })
    .await;
}

#[tokio::test]
async fn a_short_legacy_password_changes_first() {
    // Too short to stay, so the length refuses it, with or without the rule
    // of ADR 0061 §1.
    assert_forced_change(SHORT, "password.too_short", |new| {
        new.password_hash = ActiveValue::Set(Some(legacy_hash(SHORT)));
    })
    .await;
}

#[tokio::test]
async fn a_longer_legacy_password_that_must_change_is_replaced_by_another() {
    assert_forced_change(PASSWORD, "password.unchanged", |new| {
        new.password_hash = ActiveValue::Set(Some(legacy_hash(PASSWORD)));
        new.must_change_password = ActiveValue::Set(true);
    })
    .await;
}

#[tokio::test]
async fn the_same_password_is_refused_after_the_length_and_the_current_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx, |new| {
            new.must_change_password = ActiveValue::Set(true);
        })
        .await;
        let session = token_with(&ctx, &user, SessionScope::PasswordChange);

        // The length first, as in every password change: it tells nothing
        // about the account, and nothing is counted.
        for current in [SHORT, PASSWORD] {
            let short = change(&server, &session, current, SHORT).await;
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            assert_refused(&short, status, "password.too_short", Some("new_password"));
        }
        assert_eq!(failures(&ctx).await, None);

        // Then the current password. A wrong one gets one answer and counts,
        // also when the new one is the same or is the real one.
        for (counted, new) in (1..).zip([NEW, WRONG, PASSWORD]) {
            let wrong = change(&server, &session, WRONG, new).await;
            let status = StatusCode::UNAUTHORIZED;
            let field = Some("current_password");
            assert_refused(&wrong, status, "invalid_credentials", field);
            assert_eq!(failures(&ctx).await, Some(counted), "{new}");
        }

        // Then the comparison, however the accent of the new one was typed.
        for new in [PASSWORD, "helyes jelszo\u{301} 2026"] {
            let same = change(&server, &session, PASSWORD, new).await;
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            assert_refused(&same, status, "password.unchanged", Some("new_password"));
            assert_eq!(same.json::<Value>()["params"], json!({}));
        }
        assert_eq!(failures(&ctx).await, Some(3));
        assert_eq!(stored(&ctx, &user).await, user);

        let changed = change(&server, &session, PASSWORD, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(failures(&ctx).await, None);
    })
    .await;
}

#[tokio::test]
async fn an_expired_temporary_password_opens_nothing_but_an_open_session_still_changes_it() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let until = instant() + TimeDelta::minutes(1);
        let user = account(&ctx, |new| {
            new.must_change_password = ActiveValue::Set(true);
            new.temp_password_expires_at = ActiveValue::Set(Some(until.fixed_offset()));
        })
        .await;
        let in_time = sign_in(&server, LOGIN, PASSWORD).await;
        assert_eq!(in_time.text(), r#"{"step":"change_password"}"#);
        let session = renewed_cookie(&in_time).expect("a session cookie");

        clock.set(until);
        for path in [LOGIN, TOKEN] {
            let late = sign_in(&server, path, PASSWORD).await;
            let status = StatusCode::UNAUTHORIZED;
            assert_refused(&late, status, "invalid_credentials", None);
        }
        assert_eq!(actions(&ctx).await, ["login_failed", "login_failed"]);

        // The expiry is the sign-in's rule: the owner who signed in with it
        // in time finishes (ADR 0061 §2), with another password.
        let same = change(&server, &session.token, PASSWORD, PASSWORD).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(&same, status, "password.unchanged", Some("new_password"));
        let changed = change(&server, &session.token, PASSWORD, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(stored(&ctx, &user).await.temp_password_expires_at, None);
    })
    .await;
}

#[tokio::test]
async fn a_locked_address_gets_429_before_its_due_password_is_checked() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx, |new| {
            new.must_change_password = ActiveValue::Set(true);
        })
        .await;
        earlier_failures(&ctx, 5).await;
        for path in [LOGIN, TOKEN] {
            let locked = sign_in(&server, path, PASSWORD).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
        }
        assert_eq!(stored(&ctx, &user).await, user);
    })
    .await;
}

#[tokio::test]
async fn a_bearer_password_change_session_gets_no_full_session() {
    // No sign-in hands a script such a token; the cookie's works as one.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx, |new| {
            new.must_change_password = ActiveValue::Set(true);
        })
        .await;
        let token = session_token(&ctx, &user, SessionScope::PasswordChange);
        let send = |new: &str| {
            server
                .post(CHANGE)
                .authorization_bearer(&token)
                .json(&json!({ "current_password": PASSWORD, "new_password": new }))
        };
        let same = send(PASSWORD).await;
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(&same, status, "password.unchanged", Some("new_password"));
        let changed = send(NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        let cleared = backend3::domain::session_cookie::cleared_session_cookie();
        assert_eq!(set_cookies(&changed), [cleared]);
        // No full session was issued, so the sign-in is not complete.
        let after = stored(&ctx, &user).await;
        assert!(!after.must_change_password);
        assert_eq!(after.last_login_at, None);
        assert_eq!(actions(&ctx).await, ["password_changed"]);
    })
    .await;
}
