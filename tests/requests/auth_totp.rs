//! The sign-in's TOTP step (ADR 0006 §4, §6; ADR 0023 §3; parity AUTH-01,
//! AUTH-03, NEW-09): `POST /api/admin/auth/login` with the right password of
//! an account with two-factor on, then `POST /api/admin/auth/totp`.
//!
//! The password step answers `{"step":"totp"}` and sets only the
//! `__Host-admin_mfa` cookie, an `mfa` token for five minutes; it opens no
//! session, writes no entry and resets no throttle counter. The code step
//! reads that cookie itself, and only it: no cookie, another credential, a
//! token that fails validation or has expired, another scope, and an
//! account that changed since the password step all answer
//! `401 unauthorized` before the body or the code is looked at, and count
//! nothing. A right code clears the `mfa` cookie, sets the session cookie of
//! the step that the password rules decided, keeps the password step's
//! `auth_time`, resets the counter, and writes `last_login_at` and `login`
//! only for the full session. A wrong or used code answers
//! `401 invalid_credentials` on `code` and counts as a failed sign-in; five
//! lock the address, and a locked address answers `429` before any code is
//! checked. A temporary password that expires between the steps still opens
//! the forced change, because its expiry is judged at the password step
//! (ADR 0061 §2). Each of the code step's three database steps runs under a
//! place of the sign-ins: one that gets none, or a lookup that gets no
//! connection, answers `503 server_busy` with `Retry-After` and counts
//! nothing, for a right code and a wrong one; a request dropped while it
//! waits for a place runs nothing, and one dropped during its write or its
//! count still signs in or is still counted (ADR 0067, which names this
//! step in ADR 0057 §1 and §2). That the
//! `mfa` token opens no other route, as the session cookie, as a Bearer token
//! or in its own cookie, is
//! `admin_routes::every_route_but_the_sign_in_steps_needs_a_signed_in_account`.
//! The codes come from an invented secret, encrypted with the published
//! local key that the test configuration derives too, at the app clock's
//! instant. Every account and password is invented.

use std::{num::NonZeroUsize, pin::pin, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{
        Request, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN},
    },
    routing::post,
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::{JSON_BODY_LIMIT, auth::sign_in_rules, totp_step},
    domain::{
        activity::Actor,
        connection_share::sign_in_places,
        hashing_limits::retry_after_secs,
        session::SessionScope,
        session_cookie::{MFA_COOKIE_NAME, SESSION_COOKIE_NAME, cleared_mfa_cookie},
        throttle::ThrottleKey,
        totp::{SKEW_STEPS, TotpSecret, code_for_step, step_at},
        totp_secret::{NONCE_LEN, PUBLISHED_LOCAL_KEY, TotpEncryptionKey, encrypt},
    },
    models::{
        login_throttle, login_throttle_accounts,
        sign_in_connections::SignInConnections,
        users::{self, ActiveModel, Column, Entity, Model},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use futures_util::future::poll_immediate;
use loco_rs::{app::AppContext, auth::jwt::JWT};
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, ConnectOptions, ConnectionTrait,
    DatabaseConnection, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter, Statement,
    TransactionTrait,
};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::timeout};
use tower::ServiceExt as _;

use super::{
    account::{counters, disconnect_once, lock_account, until},
    auth_change_password::{
        CLIENT, EMAIL, PASSWORD, WRONG, assert_refused, earlier_failures, entries, instant, stored,
        token_with, while_no_connection_is_free,
    },
    auth_session::{Signing, hand_made, other_secret},
};
use crate::support::{
    ADMIN_ORIGIN,
    concurrent::{until_one_waits, with_pool, with_second_pool},
    session_refresh::{cookie_header, jwt_secret, set_cookies},
    test_server, time_limit, with_app_at, with_server_at,
};

const LOGIN: &str = "/api/admin/auth/login";
pub(super) const TOTP: &str = "/api/admin/auth/totp";
const ME: &str = "/api/admin/auth/me";
/// The attributes of both cookies of the admin (ADR 0006 §1, §4).
const ATTRIBUTES: &str = "HttpOnly; Secure; SameSite=Strict; Path=/";
/// Ends a test that would hang; no passing test waits this long.
pub(super) const HANG: Duration = Duration::from_secs(120);
/// The cookie's account lookup (`users::Model::find_by_pid`), the code
/// step's first step, as `pg_stat_activity` shows it, for
/// [`until_a_statement_waits`]. It matches the password sign-in's lookup
/// (`users::Model::find_for_sign_in`) too.
pub(super) const LOOKUP: &str = "SELECT%FROM \"users\"%";
/// The throttle check (`login_throttle::throttle_check`), the code step's
/// second step, as `pg_stat_activity` shows it, for
/// [`until_a_statement_waits`].
pub(super) const THROTTLE_CHECK: &str = "SELECT account.failures%";

/// The invented secret of every account below.
fn secret() -> TotpSecret {
    TotpSecret::from_bytes([9; 20])
}

/// The published local key, which the test configuration derives too.
fn key() -> TotpEncryptionKey {
    TotpEncryptionKey::from_base64(PUBLISHED_LOCAL_KEY).expect("the published local key")
}

/// The code of [`secret`] for the step `offset` steps from the one of `now`.
pub(super) fn code_at(now: DateTime<Utc>, offset: i64) -> String {
    let step = step_at(now.timestamp()) + offset;
    code_for_step(
        &secret(),
        u64::try_from(step).expect("a step after the epoch"),
    )
}

/// A code that no step around `now` has, so it is wrong whatever was used.
pub(super) fn wrong_code(now: DateTime<Utc>) -> String {
    let window: Vec<String> = (-SKEW_STEPS..=SKEW_STEPS)
        .map(|offset| code_at(now, offset))
        .collect();
    (SKEW_STEPS + 2..SKEW_STEPS + 100)
        .map(|offset| code_at(now, offset))
        .find(|code| !window.contains(code))
        .expect("another code")
}

/// Inserts the live, active account `email` with [`PASSWORD`] and
/// two-factor on with [`secret`], after `change` has adjusted it, and
/// returns it as stored.
pub(super) async fn two_factor_account(
    ctx: &AppContext,
    email: &str,
    change: impl FnOnce(&mut ActiveModel),
) -> Model {
    let inserted = ActiveModel {
        email: ActiveValue::Set(Some(email.to_owned())),
        name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
        password_hash: ActiveValue::Set(Some(users::hash_password(PASSWORD).expect("hash"))),
        updated_at: ActiveValue::Set(instant().fixed_offset()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert the account");
    let mut columns = ActiveModel {
        totp_secret_encrypted: ActiveValue::Set(Some(
            encrypt(&key(), inserted.id, [5; NONCE_LEN], &secret()).to_vec(),
        )),
        totp_enabled_at: ActiveValue::Set(Some(instant().fixed_offset())),
        ..Default::default()
    };
    change(&mut columns);
    update(ctx, &inserted, columns).await
}

/// Changes the stored row of `user` with `columns`, outside every write of
/// backend3, and returns it as stored.
pub(super) async fn update(ctx: &AppContext, user: &Model, columns: ActiveModel) -> Model {
    Entity::update_many()
        .set(columns)
        .filter(Column::Id.eq(user.id))
        .exec(&ctx.db)
        .await
        .expect("change the row");
    stored(ctx, user).await
}

/// The browser's password step for `email` with `password`.
pub(super) async fn password_step(
    server: &TestServer,
    email: &str,
    password: &str,
) -> TestResponse {
    server
        .post(LOGIN)
        .add_header("x-forwarded-for", CLIENT)
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// The `mfa` token of the password step's answer, after checking that it is
/// the one cookie that the answer sets, with the session cookie's
/// attributes and five minutes.
pub(super) fn mfa_token(response: &TestResponse) -> String {
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{}",
        response.text()
    );
    let cookies = set_cookies(response);
    let [cookie] = &cookies[..] else {
        panic!("one Set-Cookie expected: {cookies:?}");
    };
    let (pair, attributes) = cookie.split_once("; ").expect("attributes");
    assert_eq!(attributes, format!("{ATTRIBUTES}; Max-Age=300"));
    pair.strip_prefix(&format!("{MFA_COOKIE_NAME}="))
        .unwrap_or_else(|| panic!("the mfa cookie expected: {cookie}"))
        .to_owned()
}

/// The `Cookie` header with `token` in the `mfa` cookie, beside another
/// cookie.
pub(super) fn mfa_cookie_header(token: &str) -> String {
    format!("theme=dark; {MFA_COOKIE_NAME}={token}")
}

/// Posts `code` to the code step with the `Cookie` header `cookie`, from the
/// admin origin, as the admin UI does.
pub(super) async fn code_step(
    server: &TestServer,
    cookie: Option<&str>,
    code: &str,
) -> TestResponse {
    code_step_body(server, cookie, &json!({ "code": code })).await
}

/// Posts `body` to the code step with the `Cookie` header `cookie`.
pub(super) async fn code_step_body(
    server: &TestServer,
    cookie: Option<&str>,
    body: &Value,
) -> TestResponse {
    let request = server
        .post(TOTP)
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT);
    match cookie {
        Some(cookie) => request.add_header(COOKIE, cookie.to_owned()),
        None => request,
    }
    .json(body)
    .await
}

/// The code step's request with `token` in the `mfa` cookie and `body`, for a
/// router whose client the test can disconnect ([`disconnect_once`]).
pub(super) fn code_request(token: &str, body: &Value) -> Request<Body> {
    Request::post(TOTP)
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, mfa_cookie_header(token))
        .header(ORIGIN, ADMIN_ORIGIN)
        .body(Body::from(body.to_string()))
        .expect("a request")
}

/// A code step's body of exactly `len` bytes: `code`, then white space that
/// JSON ignores.
fn code_body_of_length(code: &str, len: usize) -> String {
    let head = format!(r#"{{"code":"{code}""#);
    let padding = len
        .checked_sub(head.len() + 1)
        .expect("longer than the code");
    format!("{head}{}}}", " ".repeat(padding))
}

/// Counts `count` failures of [`EMAIL`] at [`instant`] on a transaction of
/// `pool` and returns it uncommitted, so that a later count of the same
/// address waits for it.
pub(super) async fn failing(
    ctx: &AppContext,
    pool: &DatabaseConnection,
    count: u32,
) -> DatabaseTransaction {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let txn = pool.begin().await.expect("begin");
    for _ in 0..count {
        let key = ThrottleKey::email(EMAIL);
        login_throttle::record_failure(&txn, throttle, instant(), &key, None)
            .await
            .expect("write")
            .expect("not locked");
    }
    txn
}

/// Polls until a statement of the test's database whose text is `like`
/// waits for a lock that another transaction holds, such as a table lock;
/// panics after about 30 seconds.
///
/// - `db`: a pool for the poll; its own query waits for nothing.
/// - `like`: a `LIKE` pattern of the statement's text, without a single
///   quote: [`LOOKUP`] or [`THROTTLE_CHECK`].
pub(super) async fn until_a_statement_waits(db: &DatabaseConnection, like: &str) {
    let sql = format!(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
         AND wait_event_type = 'Lock' AND query LIKE '{like}'"
    );
    for _ in 0..3000 {
        let found: i64 = db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.as_str()))
            .await
            .expect("query")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
        if found == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no statement like {like} waited for a lock");
}

/// The claims of `token`, which must validate with the configured secret.
pub(super) fn claims(ctx: &AppContext, token: &str) -> Value {
    let data = JWT::new(&jwt_secret(ctx))
        .validate(token)
        .expect("a valid token");
    serde_json::to_value(&data.claims).expect("serializes")
}

/// The session token of the code step's answer, after checking its two
/// cookies: the `mfa` cookie cleared, then the session cookie for two hours.
pub(super) fn session_token(response: &TestResponse) -> String {
    let cookies = set_cookies(response);
    let [cleared, session] = &cookies[..] else {
        panic!("two Set-Cookie expected: {cookies:?}");
    };
    assert_eq!(*cleared, cleared_mfa_cookie());
    let (pair, attributes) = session.split_once("; ").expect("attributes");
    assert_eq!(attributes, format!("{ATTRIBUTES}; Max-Age=7200"));
    pair.strip_prefix(&format!("{SESSION_COOKIE_NAME}="))
        .unwrap_or_else(|| panic!("the session cookie expected: {session}"))
        .to_owned()
}

/// The `scope` that `/auth/me` answers for `token`, or the status when it
/// refuses.
pub(super) async fn me_scope(server: &TestServer, token: &str) -> Result<String, StatusCode> {
    let response = server
        .get(ME)
        .add_header(COOKIE, cookie_header(token))
        .await;
    if response.status_code() != StatusCode::OK {
        return Err(response.status_code());
    }
    let body = response.json::<Value>();
    Ok(body["scope"].as_str().expect("a scope").to_owned())
}

/// The actions of every activity entry, oldest first.
pub(super) async fn actions(ctx: &AppContext) -> Vec<String> {
    entries(ctx)
        .await
        .into_iter()
        .map(|(action, _, _)| action)
        .collect()
}

/// The failures of every throttle counter of an e-mail address.
pub(super) async fn counted(ctx: &AppContext) -> Vec<i32> {
    let rows = login_throttle_accounts::Entity::find().all(&ctx.db).await;
    rows.expect("read the counters")
        .into_iter()
        .map(|row| row.failures)
        .collect()
}

#[tokio::test]
async fn the_right_password_answers_the_code_step_and_opens_no_session() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        earlier_failures(&ctx, 2).await;
        // Wall-clock readings around the request, only for Loco's `exp`
        // (recipe 7 step 4 of the project skill).
        let before = Utc::now().timestamp();
        let response = password_step(&server, EMAIL, PASSWORD).await;
        let after = Utc::now().timestamp();

        assert_eq!(response.text(), r#"{"step":"totp"}"#);
        assert_eq!(response.header("cache-control"), "no-store");
        let token = mfa_token(&response);
        let claims = claims(&ctx, &token);
        assert_eq!(claims["pid"], json!(user.pid.to_string()));
        assert_eq!(
            (&claims["tv"], &claims["scope"], &claims["auth_time"]),
            (&json!(0), &json!("mfa"), &json!(instant().timestamp()))
        );
        let exp = claims["exp"].as_i64().expect("exp");
        assert!((before + 300..=after + 300).contains(&exp), "{exp}");

        // The token opens no session, in either cookie.
        assert_eq!(
            me_scope(&server, &token).await,
            Err(StatusCode::UNAUTHORIZED)
        );
        let me = server
            .get(ME)
            .add_header(COOKIE, mfa_cookie_header(&token))
            .await;
        assert_eq!(me.status_code(), StatusCode::UNAUTHORIZED);
        // Nothing that a completed sign-in writes, and the counter stays:
        // a reset here would give every password step five more codes.
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        assert_eq!(counted(&ctx).await, [2]);
    })
    .await;
}

#[tokio::test]
async fn a_right_code_opens_the_session_and_is_not_accepted_again() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        earlier_failures(&ctx, 2).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);

        let response = code_step(&server, Some(&cookie), &code_at(instant(), 0)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.text(), r#"{"step":"done"}"#);
        assert_eq!(response.header("cache-control"), "no-store");
        let session = session_token(&response);
        let claims = claims(&ctx, &session);
        // The session counts its absolute limit from the password step.
        assert_eq!(
            (&claims["tv"], &claims["scope"], &claims["auth_time"]),
            (&json!(0), &json!("admin"), &json!(instant().timestamp()))
        );
        assert_eq!(me_scope(&server, &session).await, Ok("admin".to_owned()));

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

        // The same code with the same cookie: used, and counted.
        let again = code_step(&server, Some(&cookie), &code_at(instant(), 0)).await;
        assert_refused(
            &again,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            Some("code"),
        );
        assert_eq!(
            again.json::<Value>()["description"],
            json!("The code is wrong or was used already")
        );
        assert_eq!(actions(&ctx).await, ["login", "login_failed"]);
        assert_eq!(counted(&ctx).await, [1]);
        assert_eq!(stored(&ctx, &user).await, signed_in);
    })
    .await;
}

#[tokio::test]
async fn wrong_codes_count_as_failed_sign_ins_and_lock_the_address() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);
        // The `mfa` cookie stays, so each next code may follow at once.
        for _ in 0..5 {
            let response = code_step(&server, Some(&cookie), &wrong_code(instant())).await;
            assert_refused(
                &response,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                Some("code"),
            );
        }
        let failures = actions(&ctx).await;
        assert_eq!(
            failures
                .iter()
                .filter(|action| *action == "login_failed")
                .count(),
            5
        );
        assert!(
            failures.contains(&"account_locked".to_owned()),
            "{failures:?}"
        );
        // Locked: the right code is not even checked.
        let locked = code_step(&server, Some(&cookie), &code_at(instant(), 0)).await;
        assert_refused(
            &locked,
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            None,
        );
        let after = stored(&ctx, &user).await;
        assert_eq!((after.totp_last_step, after.last_login_at), (None, None));
    })
    .await;
}

#[tokio::test]
async fn a_locked_address_answers_429_before_the_code_is_checked() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        // Other attempts lock the address after the password step.
        earlier_failures(&ctx, 5).await;
        let response = code_step(
            &server,
            Some(&mfa_cookie_header(&token)),
            &code_at(instant(), 0),
        )
        .await;
        assert_refused(
            &response,
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            None,
        );
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn a_due_password_change_opens_only_the_password_change() {
    // ADR 0006 §4: the code opens the step that the password rules decided;
    // the forced change completes the sign-in, so neither `last_login_at`
    // nor `login` is written yet.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |row| {
            row.must_change_password = ActiveValue::Set(true);
        })
        .await;
        earlier_failures(&ctx, 2).await;
        let response = password_step(&server, EMAIL, PASSWORD).await;
        assert_eq!(response.text(), r#"{"step":"totp"}"#);
        let token = mfa_token(&response);

        let response = code_step(
            &server,
            Some(&mfa_cookie_header(&token)),
            &code_at(instant(), 0),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.text(), r#"{"step":"change_password"}"#);
        let session = session_token(&response);
        assert_eq!(claims(&ctx, &session)["scope"], json!("password_change"));
        assert_eq!(
            me_scope(&server, &session).await,
            Ok("password_change".to_owned())
        );
        let after = stored(&ctx, &user).await;
        assert_eq!(after.last_login_at, None);
        assert_eq!(after.totp_last_step, Some(step_at(instant().timestamp())));
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        // As for the forced change without two-factor: the password and the
        // code were right.
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_code_step_reads_only_its_own_cookie() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let pid = user.pid.to_string();
        let mfa_claims = |exp: i64| {
            json!({
                "pid": pid,
                "exp": exp,
                "tv": 0,
                "scope": "mfa",
                "auth_time": instant().timestamp(),
            })
        };
        let foreign_claims = json!({
            "tv": 0,
            "scope": "mfa",
            "auth_time": instant().timestamp(),
        });
        let foreign = JWT::new(&other_secret(&jwt_secret(&ctx)))
            .generate_token(
                300,
                pid.clone(),
                foreign_claims.as_object().expect("an object").clone(),
            )
            .expect("signed");
        let expired = hand_made(
            Signing::Hs512,
            &jwt_secret(&ctx),
            &mfa_claims(1_000_000_000),
        );
        let admin = token_with(&ctx, &user, SessionScope::Admin);
        let password_change = token_with(&ctx, &user, SessionScope::PasswordChange);
        let code = code_at(instant(), 0);

        let mut refusals = vec![
            ("no cookie", code_step(&server, None, &code).await),
            (
                "the mfa token as the session cookie",
                code_step(&server, Some(&cookie_header(&token)), &code).await,
            ),
            (
                "the mfa token as a Bearer token",
                server
                    .post(TOTP)
                    .add_header(ORIGIN, ADMIN_ORIGIN)
                    .add_header(AUTHORIZATION, format!("Bearer {token}"))
                    .json(&json!({ "code": code }))
                    .await,
            ),
        ];
        for (case, value) in [
            ("an empty mfa cookie", String::new()),
            ("not a JWT", "nem.jwt.token".to_owned()),
            ("signed with another key", foreign),
            ("expired", expired),
            ("a full session's token", admin),
            ("a password change's token", password_change),
        ] {
            let cookie = mfa_cookie_header(&value);
            refusals.push((case, code_step(&server, Some(&cookie), &code).await));
        }
        for (case, response) in &refusals {
            assert_refused(response, StatusCode::UNAUTHORIZED, "unauthorized", None);
            assert_eq!(
                response.json::<Value>()["description"],
                json!("There is no valid admin session; sign in again"),
                "{case}"
            );
        }
        // Nothing was checked, counted or written.
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        assert_eq!(counters(&ctx).await, 0);
        // The cookie of the password step still completes the sign-in.
        let response = code_step(&server, Some(&mfa_cookie_header(&token)), &code).await;
        assert_eq!(response.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn an_account_that_changed_since_the_password_step_starts_again() {
    with_server_at(instant(), |server, ctx, clock| async move {
        // `(case, change)`: what happens to the account between the steps.
        /// The columns that change, from the account as the password step
        /// saw it.
        type Change = fn(&Model) -> ActiveModel;
        let between_steps: [(&str, Change); 4] = [
            ("its sessions ended", |user| ActiveModel {
                token_version: ActiveValue::Set(user.token_version + 1),
                ..Default::default()
            }),
            ("deactivated", |_| ActiveModel {
                active: ActiveValue::Set(false),
                ..Default::default()
            }),
            ("trashed", |_| ActiveModel {
                deleted_at: ActiveValue::Set(Some(instant().fixed_offset())),
                ..Default::default()
            }),
            ("two-factor turned off", |_| ActiveModel {
                totp_secret_encrypted: ActiveValue::Set(None),
                totp_enabled_at: ActiveValue::Set(None),
                ..Default::default()
            }),
        ];
        for (index, (case, change)) in between_steps.into_iter().enumerate() {
            let email = format!("valtozott{index}@example.test");
            let user = two_factor_account(&ctx, &email, |_| {}).await;
            let token = mfa_token(&password_step(&server, &email, PASSWORD).await);
            let changed = update(&ctx, &user, change(&user)).await;
            let response = code_step(
                &server,
                Some(&mfa_cookie_header(&token)),
                &code_at(instant(), 0),
            )
            .await;
            assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
            assert_eq!(stored(&ctx, &user).await, changed, "{case}");
        }

        // Nor does a code step after the session's absolute limit, which
        // only a clock that jumped can reach within five minutes.
        let late = two_factor_account(&ctx, "kesoi@example.test", |_| {}).await;
        let token = mfa_token(&password_step(&server, "kesoi@example.test", PASSWORD).await);
        let after_limit = instant() + TimeDelta::seconds(43_200);
        clock.set(after_limit);
        let response = code_step(
            &server,
            Some(&mfa_cookie_header(&token)),
            &code_at(after_limit, 0),
        )
        .await;
        assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
        assert_eq!(stored(&ctx, &late).await, late);

        // None of them counted or wrote anything.
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_body_is_read_only_with_a_usable_cookie() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        // Without the cookie, even a body that is not the DTO is a 401.
        let response = code_step_body(&server, None, &json!({})).await;
        assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);

        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let cookie = mfa_cookie_header(&token);
        for body in [
            json!({}),
            json!({ "code": 123_456 }),
            json!({ "code": "123456", "email": EMAIL }),
            json!(["123456"]),
        ] {
            let response = code_step_body(&server, Some(&cookie), &body).await;
            assert_refused(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                None,
            );
        }
        for (code, error) in [
            ("   ", "field_required"),
            ("12345", "totp.code_malformed"),
            ("12a456", "totp.code_malformed"),
        ] {
            let response = code_step(&server, Some(&cookie), code).await;
            assert_refused(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                error,
                Some("code"),
            );
        }
        // The admin API's JSON limit holds here too, although the handler
        // reads the body itself (ADR 0023 §5): a body at the limit is read,
        // one byte more is refused before it is parsed, and without the
        // cookie even that body is a 401.
        let send = |cookie: Option<String>, len: usize| {
            let request = server
                .post(TOTP)
                .add_header(ORIGIN, ADMIN_ORIGIN)
                .add_header("x-forwarded-for", CLIENT);
            match cookie {
                Some(cookie) => request.add_header(COOKIE, cookie),
                None => request,
            }
            .bytes(code_body_of_length("12345", len).into())
            .content_type("application/json")
        };
        let at_limit = send(Some(cookie.clone()), JSON_BODY_LIMIT).await;
        assert_refused(
            &at_limit,
            StatusCode::UNPROCESSABLE_ENTITY,
            "totp.code_malformed",
            Some("code"),
        );
        let above = send(Some(cookie.clone()), JSON_BODY_LIMIT + 1).await;
        assert_refused(
            &above,
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
            None,
        );
        let without_cookie = send(None, JSON_BODY_LIMIT + 1).await;
        assert_refused(
            &without_cookie,
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            None,
        );
        // White space in a right code is dropped, as the app shows it.
        let spaced = code_at(instant(), 0);
        let spaced = format!(" {} {} ", &spaced[..3], &spaced[3..]);
        let response = code_step(&server, Some(&cookie), &spaced).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // Only the last request counted for anything.
        assert_eq!(actions(&ctx).await, ["login"]);
        assert!(stored(&ctx, &user).await.last_login_at.is_some());
    })
    .await;
}

#[tokio::test]
async fn a_code_step_from_another_origin_is_refused_by_the_guard() {
    // The `Origin` check is the route table guard's first step, and the
    // `mfa` cookie is a credential cookie (ADR 0044).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let response = server
            .post(TOTP)
            .add_header(ORIGIN, "https://evil.example")
            .add_header(COOKIE, mfa_cookie_header(&token))
            .json(&json!({ "code": code_at(instant(), 0) }))
            .await;
        assert_refused(&response, StatusCode::FORBIDDEN, "origin_mismatch", None);
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn a_wrong_password_of_a_two_factor_account_gets_no_code_step() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        two_factor_account(&ctx, EMAIL, |_| {}).await;
        let response = password_step(&server, EMAIL, WRONG).await;
        assert_refused(
            &response,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            None,
        );
        assert_eq!(actions(&ctx).await, ["login_failed"]);
    })
    .await;
}

#[tokio::test]
async fn a_code_step_without_a_free_place_answers_503_and_counts_nothing() {
    // ADR 0067 §2: the code step's database steps run under the sign-ins'
    // places, as the password step's do, and a request that gets none in
    // time is no failed sign-in. Here the first of them, the cookie's
    // account lookup, gets none; the next test covers the two after it.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let before = stored(&ctx, &user).await;
        let cookie = mfa_cookie_header(&token);
        while_no_connection_is_free(&ctx, async {
            for code in [code_at(instant(), 0), wrong_code(instant())] {
                let response = code_step(&server, Some(&cookie), &code).await;
                assert_refused(
                    &response,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server_busy",
                    None,
                );
                // The 20 ms wait of `while_no_connection_is_free`, rounded
                // up to whole seconds.
                assert_eq!(response.header("retry-after"), "1", "{code}");
                assert!(response.maybe_header("set-cookie").is_none());
            }
        })
        .await;
        assert_eq!(stored(&ctx, &user).await, before);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
        assert_eq!(counters(&ctx).await, 0);
        // The same code signs in once a place is free again.
        let response = code_step(&server, Some(&cookie), &code_at(instant(), 0)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(actions(&ctx).await, ["login"]);
    })
    .await;
}

/// The answer to `request`, a code step or a script's sign-in with its
/// code (`auth_token_totp.rs`), when its step that reads `table` waits for a
/// lock on that table with the only place of `connections`, and another step
/// queues for the place meanwhile: the request's next step then finds no
/// place in time.
///
/// - `ctx`: the test's context; the poll uses its pool.
/// - `connections`: the sign-ins' places, one in all, which the handler
///   uses too.
/// - `pool`: a second pool, whose transaction holds the lock.
/// - `(table, statement)`: the table that the held step reads, and its
///   statement for [`until_a_statement_waits`].
/// - `request`: the request, not yet sent.
pub(super) async fn answer_after_a_held_step(
    ctx: &AppContext,
    connections: &SignInConnections,
    pool: &DatabaseConnection,
    (table, statement): (&str, &str),
    request: impl Future<Output = TestResponse>,
) -> TestResponse {
    let holding = pool.begin().await.expect("begin");
    let lock = format!("LOCK TABLE {table} IN ACCESS EXCLUSIVE MODE");
    holding.execute_unprepared(&lock).await.expect("lock");
    let (release, released) = oneshot::channel::<()>();
    let (answer, held) = tokio::join!(
        async {
            let answer = request.await;
            release.send(()).expect("the other still has the place");
            answer
        },
        async {
            until_a_statement_waits(&ctx.db, statement).await;
            let other = async move { Ok(timeout(HANG, released).await.is_ok()) };
            let mut other = pin!(connections.step(other));
            // Queued behind the step that holds the only place, so it gets
            // the place before the code step's next step asks for it.
            assert!(poll_immediate(other.as_mut()).await.is_none());
            holding.commit().await.expect("commit");
            other.await
        }
    );
    assert_eq!(held.expect("no error"), Ok(true), "{table}");
    answer
}

#[tokio::test]
async fn a_later_step_of_the_code_step_without_a_place_answers_503_and_counts_nothing() {
    // ADR 0067 §2: each of the code step's three database steps takes a
    // place of its own, so each can find none: the throttle check after the
    // account's lookup, and the code's check with its record after the
    // throttle check. A right code and a wrong one get the same answer, and
    // neither is counted.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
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
        let (server, ctx, connections, cookie) = (&server, &ctx, &connections, &cookie);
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
            for code in [code_at(instant(), 0), wrong_code(instant())] {
                let request = code_step(server, Some(cookie), &code);
                let held = ("users", LOOKUP);
                let answer = answer_after_a_held_step(ctx, connections, &pool, held, request);
                assert_busy(&Box::pin(answer).await, &code);
            }
            assert_eq!(counted(ctx).await, [5]);
            let unlocked = login_throttle_accounts::Entity::delete_many()
                .exec(&ctx.db)
                .await;
            unlocked.expect("end the lock");

            // The code's check finds no place. One that ran without a place
            // would sign in with the right code and count the wrong one.
            for code in [code_at(instant(), 0), wrong_code(instant())] {
                let request = code_step(server, Some(cookie), &code);
                let held = ("login_throttle_accounts", THROTTLE_CHECK);
                let answer = answer_after_a_held_step(ctx, connections, &pool, held, request);
                assert_busy(&Box::pin(answer).await, &code);
            }
        }))
        .await;
        assert_eq!(stored(ctx, &user).await, before);
        assert_eq!(actions(ctx).await, Vec::<String>::new());
        assert_eq!(counters(ctx).await, 0);
        // The place is free again, and the same cookie and code sign in.
        let response = code_step(server, Some(cookie), &code_at(instant(), 0)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(actions(ctx).await, ["login"]);
    })
    .await;
}

#[tokio::test]
async fn a_temporary_password_that_expires_between_the_steps_still_opens_the_change() {
    // ADR 0061 §2 (research: DECISIONS R48 (D207)): the expiry is a rule of
    // the sign-in's password, judged when the password was typed, as for a
    // `password_change` session that was opened in time.
    with_server_at(instant(), |server, ctx, clock| async move {
        let email = "ideiglenes@example.test";
        let user = two_factor_account(&ctx, email, |row| {
            row.must_change_password = ActiveValue::Set(true);
            row.temp_password_expires_at =
                ActiveValue::Set(Some((instant() + TimeDelta::seconds(60)).fixed_offset()));
        })
        .await;
        let token = mfa_token(&password_step(&server, email, PASSWORD).await);
        let later = instant() + TimeDelta::seconds(120);
        clock.set(later);
        let response = code_step(
            &server,
            Some(&mfa_cookie_header(&token)),
            &code_at(later, 0),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.text(), r#"{"step":"change_password"}"#);
        let session = session_token(&response);
        assert_eq!(
            me_scope(&server, &session).await,
            Ok("password_change".to_owned())
        );
        let after = stored(&ctx, &user).await;
        assert_eq!(after.last_login_at, None);
        assert_eq!(after.totp_last_step, Some(step_at(later.timestamp())));
        assert_eq!(actions(&ctx).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn a_code_step_is_busy_while_other_requests_hold_the_whole_pool() {
    // ADR 0067 §2 (research: DECISIONS R45 (D198)): the cookie's account
    // lookup runs under a place too, so a pool that gives it no connection
    // answers the sign-in's `503`, not an internal error.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        // Short, because a request waits it out. `with_pool` opens the pool
        // again when its first connection takes longer.
        let wait = time_limit(Duration::from_secs(2));
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1).acquire_timeout(wait);
        let (ctx, user, cookie) = (&ctx, &user, &mfa_cookie_header(&token));
        // Boxed, so that the future stays below clippy's `large_futures`.
        Box::pin(with_pool(options, |pool| async move {
            ctx.shared_store
                .insert(SignInConnections::new(sign_in_places(1), wait));
            let mut on_pool = ctx.clone();
            on_pool.db = pool.clone();
            let router = Router::new()
                .route(TOTP, post(totp_step::totp))
                .with_state(on_pool);
            let codes = test_server(router);
            let other = pool.begin().await.expect("the only connection");
            let retry_after = wait.as_secs_f64().ceil().to_string();
            // A right code and a wrong one get the same answer.
            for code in [code_at(instant(), 0), wrong_code(instant())] {
                let busy = code_step(&codes, Some(cookie), &code).await;
                // The handler alone, without the admin API's `no-store`
                // layer.
                assert_eq!(
                    busy.status_code(),
                    StatusCode::SERVICE_UNAVAILABLE,
                    "{code}"
                );
                assert_eq!(busy.json::<Value>()["error"], json!("server_busy"));
                assert_eq!(busy.header("retry-after"), retry_after);
                assert!(busy.maybe_header("set-cookie").is_none());
            }
            assert_eq!(stored(ctx, user).await, *user);
            assert_eq!(actions(ctx).await, Vec::<String>::new());
            assert_eq!(counters(ctx).await, 0);

            other.rollback().await.expect("give the connection back");
            let response = code_step(&codes, Some(cookie), &code_at(instant(), 0)).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            assert_eq!(actions(ctx).await, ["login"]);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_right_code_signs_in_when_the_client_disconnects_during_its_write() {
    // A started step runs to its end (ADR 0067 §1).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        earlier_failures(&ctx, 2).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let request = code_request(&token, &json!({ "code": code_at(instant(), 0) }));
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // The code's write waits for the account's row, then its client
            // goes.
            let holding = lock_account(&pool, &user).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(stored(&ctx, &user).await, user);
            holding.commit().await.expect("commit");
            until("the sign-in was recorded", async || {
                stored(&ctx, &user).await.last_login_at.is_some()
            })
            .await;

            // Everything that an answered sign-in writes: the code's step,
            // the entry, and the counter removed.
            let after = stored(&ctx, &user).await;
            assert_eq!(after.totp_last_step, Some(step_at(instant().timestamp())));
            assert_eq!(
                entries(&ctx).await,
                [("login".to_owned(), Some(user.id), Actor::User(user.id))]
            );
            assert_eq!(counters(&ctx).await, 0);
            // So the code was used.
            let server = test_server(router);
            let again = code_step(
                &server,
                Some(&mfa_cookie_header(&token)),
                &code_at(instant(), 0),
            )
            .await;
            assert_refused(
                &again,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                Some("code"),
            );
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_code_is_counted_when_the_client_disconnects_during_the_count() {
    // A wrong code counts as a failed sign-in (ADR 0023 §3), in the step
    // that checked it, which runs to its end (ADR 0067 §1).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let request = code_request(&token, &json!({ "code": wrong_code(instant()) }));
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded. The
            // code step's reset does not wait for them, as they are not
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
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await,
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
            let server = test_server(router);
            let locked = code_step(
                &server,
                Some(&mfa_cookie_header(&token)),
                &code_at(instant(), 0),
            )
            .await;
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
async fn a_code_step_dropped_while_it_waits_for_a_place_runs_nothing() {
    // ADR 0067 §1, "Before the start": a client that disconnects while its
    // request waits for a place leaves the queue, and nothing runs.
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let user = two_factor_account(&ctx, EMAIL, |_| {}).await;
        let token = mfa_token(&password_step(&server, EMAIL, PASSWORD).await);
        let connections = SignInConnections::new(NonZeroUsize::MIN, HANG);
        ctx.shared_store.insert(connections.clone());
        let (started, has_started) = oneshot::channel();
        let (release, released) = oneshot::channel::<()>();
        let held = connections.step(async move {
            started.send(()).expect("the test waits for the place");
            Ok(timeout(HANG, released).await.is_ok())
        });
        let (held, ()) = tokio::join!(held, async {
            has_started.await.expect("the place is taken");
            for code in [code_at(instant(), 0), wrong_code(instant())] {
                let request = code_request(&token, &json!({ "code": code }));
                let mut waiting = pin!(router.clone().oneshot(request));
                // The cookie's signature needs no database; the account's
                // lookup then waits for the only place, held above. Leaving
                // this block drops the request, as a disconnect does.
                assert!(poll_immediate(waiting.as_mut()).await.is_none(), "{code}");
            }
            release.send(()).expect("the place is still held");
        });
        assert_eq!(held.expect("no error"), Ok(true));
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(actions(&ctx).await, Vec::<String>::new());

        // The places are handed out in order: a dropped request still in
        // the queue would run before this one, and use the right code or
        // count the wrong one.
        let response = code_step(
            &server,
            Some(&mfa_cookie_header(&token)),
            &code_at(instant(), 0),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(actions(&ctx).await, ["login"]);
        assert_eq!(counters(&ctx).await, 0);
    })
    .await;
}
