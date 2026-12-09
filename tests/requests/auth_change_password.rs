//! `POST /api/admin/auth/change-password` (ADR 0006 §2, §6; ADR 0023 §3).
//!
//! A change stores the Argon2id hash of the new password, ends every other
//! session of the account, gives the browser that asked a new cookie and
//! writes `password_changed`, without a revision or a change of `updated_at`.
//! The password rule comes before anything is counted. The current password
//! shares the sign-in's throttle: a wrong one answers `401
//! invalid_credentials` at its field and counts as a failed sign-in, and the
//! sixth attempt answers `429`, also with the right one. An attempt that
//! loses a race (a lock, an ended session) changes nothing. Only a forced
//! change refuses the same password again (`auth_password_step.rs`); the cases
//! in which that refusal must tell nothing are here, beside those of a right
//! password. Every account and password is invented, and the client addresses
//! come from the documentation range of RFC 5737.

use std::{num::NonZeroUsize, sync::mpsc, time::Duration};

use axum::http::{
    StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::{auth::sign_in_rules, routes::routes},
    domain::{
        activity::Actor,
        password_hash::{PasswordHashKind, classify},
        session::SessionScope,
        session_cookie::cleared_session_cookie,
        throttle::ThrottleKey,
    },
    models::{
        activity_log, login_throttle, login_throttle_accounts,
        password_hashing::PasswordHashing,
        sign_in_connections::SignInConnections,
        users::{self, ActiveModel, Model},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ConnectionTrait, EntityTrait, IntoActiveModel, PaginatorTrait,
    QueryOrder, TransactionTrait,
};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::timeout};

use super::{
    auth_busy_database::answer_without_a_second_place,
    auth_password_hashing::{observable, one_permit, until_idle_after, written},
    auth_throttle::{login_samples, refuse_throttle_writes},
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::probe_server,
    concurrent::{commit_once_one_waits, with_second_pool},
    session_refresh::{
        cookie_header, jwt_secret, place_session, renewed_cookie, set_cookies, token_times,
    },
    with_server, with_server_at,
};

const CHANGE: &str = "/api/admin/auth/change-password";
pub(super) const LOGIN: &str = "/api/admin/auth/login";
pub(super) const ME: &str = "/api/admin/auth/me";
pub(super) const EMAIL: &str = "szerkeszto@example.test";
/// The password of the account, and the one it changes to.
pub(super) const PASSWORD: &str = "helyes jelszó 2026";
pub(super) const NEW: &str = "új jelszó 2027";
pub(super) const WRONG: &str = "rossz jelszó";
/// The client, as the router names it in `X-Forwarded-For`.
pub(super) const CLIENT: &str = "203.0.113.9";
/// Ends a test that would hang; no passing test waits this long.
const HANG: Duration = Duration::from_secs(120);

/// The app clock's start, and the account's `updated_at`.
pub(super) fn instant() -> DateTime<Utc> {
    "2026-12-07T08:00:00Z".parse().expect("RFC 3339")
}

/// Inserts the live, active account [`EMAIL`] with the stored hash `hash`.
async fn account_with_hash(ctx: &AppContext, hash: String) -> Model {
    ActiveModel {
        email: ActiveValue::Set(Some(EMAIL.to_owned())),
        name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
        password_hash: ActiveValue::Set(Some(hash)),
        updated_at: ActiveValue::Set(instant().fixed_offset()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert the account")
}

/// Inserts the live, active account [`EMAIL`] with [`PASSWORD`].
pub(super) async fn account(ctx: &AppContext) -> Model {
    account_with_hash(ctx, users::hash_password(PASSWORD).expect("hash")).await
}

/// The stored row of `user`.
pub(super) async fn stored(ctx: &AppContext, user: &Model) -> Model {
    Model::find_by_pid(&ctx.db, &user.pid.to_string())
        .await
        .expect("the stored account")
}

/// A full `admin` session token for `user`, signed in at [`instant`].
pub(super) fn token(ctx: &AppContext, user: &Model) -> String {
    token_with(ctx, user, SessionScope::Admin)
}

/// A session token of `scope` for `user`, signed in at [`instant`].
pub(super) fn token_with(ctx: &AppContext, user: &Model, scope: SessionScope) -> String {
    user.generate_session_token(scope, &jwt_secret(ctx), 7200, instant())
        .expect("signed")
}

/// Sends `body` with `token` in the session cookie, as the admin UI does.
async fn change_with(server: &TestServer, token: &str, body: &Value) -> TestResponse {
    server
        .post(CHANGE)
        .add_header(COOKIE, cookie_header(token))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT)
        .json(body)
        .await
}

/// Asks for a change from `current` to `new` with `token` in the cookie.
pub(super) async fn change(
    server: &TestServer,
    token: &str,
    current: &str,
    new: &str,
) -> TestResponse {
    let body = json!({ "current_password": current, "new_password": new });
    change_with(server, token, &body).await
}

/// The status of a browser sign-in with `password`.
async fn sign_in(server: &TestServer, password: &str) -> StatusCode {
    server
        .post(LOGIN)
        .json(&json!({ "email": EMAIL, "password": password }))
        .await
        .status_code()
}

/// The status of `GET /auth/me` with `token` in the session cookie.
pub(super) async fn me(server: &TestServer, token: &str) -> StatusCode {
    server
        .get(ME)
        .add_header(COOKIE, cookie_header(token))
        .await
        .status_code()
}

/// Every activity entry's action, record and actor, oldest first.
pub(super) async fn entries(ctx: &AppContext) -> Vec<(String, Option<i64>, Actor)> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the log")
        .into_iter()
        .map(|entry| {
            let actor = entry.actor().expect("a known actor");
            (entry.action, entry.entity_id, actor)
        })
        .collect()
}

/// Counts `count` failures of [`EMAIL`] at [`instant`] without a request.
pub(super) async fn earlier_failures(ctx: &AppContext, count: u32) {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let txn = ctx.db.begin().await.expect("begin");
    for _ in 0..count {
        let key = ThrottleKey::email(EMAIL);
        login_throttle::record_failure(&txn, throttle, instant(), &key, None)
            .await
            .expect("write")
            .expect("not locked");
    }
    txn.commit().await.expect("commit");
}

/// Asserts that `response` refuses with `status` and `error` at `field`, and
/// sets no cookie.
pub(super) fn assert_refused(
    response: &TestResponse,
    status: StatusCode,
    error: &str,
    field: Option<&str>,
) {
    assert_eq!(response.status_code(), status, "{error}");
    let body = response.json::<Value>();
    assert_eq!(
        (&body["error"], &body["field"]),
        (&json!(error), &json!(field))
    );
    assert_eq!(response.header("cache-control"), "no-store", "{error}");
    assert_eq!(set_cookies(response), Vec::<String>::new(), "{error}");
}

/// Awaits `requests` while another hash holds the only hashing permit, so a
/// request that gets as far as hashing answers `503 server_busy`.
pub(super) async fn while_nothing_can_be_hashed(
    ctx: &AppContext,
    requests: impl Future<Output = ()>,
) {
    let hashing = PasswordHashing::new(NonZeroUsize::MIN, Duration::from_millis(20));
    ctx.shared_store.insert(hashing.clone());
    let (started, has_started) = oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let held = hashing.run(move || {
        let _ = started.send(());
        released.recv_timeout(HANG).is_ok()
    });
    let (held, ()) = tokio::join!(held, async {
        has_started.await.expect("the hash started");
        requests.await;
        release.send(()).expect("the hash still runs");
    });
    assert_eq!(held.expect("no panic"), Ok(true));
}

/// Awaits `requests` while another sign-in has the only place in the
/// database, so a request that gets as far as the throttle answers
/// `503 server_busy`.
pub(super) async fn while_no_connection_is_free(
    ctx: &AppContext,
    requests: impl Future<Output = ()>,
) {
    let connections = SignInConnections::new(NonZeroUsize::MIN, Duration::from_millis(20));
    ctx.shared_store.insert(connections.clone());
    let (started, has_started) = oneshot::channel();
    let (release, released) = oneshot::channel::<()>();
    let held = connections.step(async move {
        let _ = started.send(());
        Ok(timeout(HANG, released).await.is_ok())
    });
    let (held, ()) = tokio::join!(held, async {
        has_started.await.expect("the step started");
        requests.await;
        release.send(()).expect("the step still runs");
    });
    assert_eq!(held.expect("no panic"), Ok(true));
}

#[tokio::test]
async fn a_change_keeps_this_session_only_and_writes_its_entry() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        earlier_failures(&ctx, 4).await;
        let browser = token(&ctx, &user);
        let elsewhere = user
            .generate_session_token(
                SessionScope::Admin,
                &jwt_secret(&ctx),
                7200,
                instant() - TimeDelta::hours(1),
            )
            .expect("signed");
        assert_eq!(me(&server, &elsewhere).await, StatusCode::OK);

        let response = change(&server, &browser, PASSWORD, NEW).await;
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
        assert_eq!(me(&server, &cookie.token).await, StatusCode::OK);
        for old in [&browser, &elsewhere] {
            assert_eq!(me(&server, old).await, StatusCode::UNAUTHORIZED);
        }

        // An account event (ADR 0011 §4): the hash and the version changed,
        // and nothing else, `updated_at` and `updated_by` included.
        let after = stored(&ctx, &user).await;
        let hash = after.password_hash.clone().expect("a hash");
        assert_eq!(classify(&hash), PasswordHashKind::Argon2id);
        assert_eq!(
            after,
            Model {
                token_version: user.token_version + 1,
                password_hash: Some(hash),
                ..user.clone()
            }
        );
        let log = activity_log::Entity::find().all(&ctx.db).await;
        let log = log.expect("read the log");
        let [entry] = &log[..] else {
            panic!("one entry expected: {log:?}");
        };
        assert_eq!(
            (entry.action.as_str(), entry.entity_type.as_deref()),
            ("password_changed", Some("users"))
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
        let revisions = backend3::models::_entities::revisions::Entity::find();
        assert_eq!(revisions.count(&ctx.db).await.expect("count"), 0);

        // The right password cleared the sign-in's counter.
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
        assert_eq!(counters.expect("count"), 0);
        assert_eq!(sign_in(&server, PASSWORD).await, StatusCode::UNAUTHORIZED);
        assert_eq!(sign_in(&server, NEW).await, StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_legacy_current_password_changes_too() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        // Cost 4, the cheapest; only the prefix decides the verifier.
        let legacy = bcrypt::hash(PASSWORD, 4).expect("bcrypt hash");
        let user = account_with_hash(&ctx, legacy.clone()).await;
        let session = token(&ctx, &user);
        let wrong = change(&server, &session, WRONG, NEW).await;
        let field = Some("current_password");
        assert_refused(
            &wrong,
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            field,
        );
        assert_eq!(stored(&ctx, &user).await.password_hash, Some(legacy));
        let changed = change(&server, &session, PASSWORD, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(sign_in(&server, NEW).await, StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_full_session_may_keep_its_password() {
    // Only a forced change asks for another one (ADR 0061 §1).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let kept = change(&server, &token(&ctx, &user), PASSWORD, PASSWORD).await;
        assert_eq!(kept.status_code(), StatusCode::NO_CONTENT);
        assert!(renewed_cookie(&kept).is_some());
        assert_eq!(entries(&ctx).await.len(), 1);
        assert_eq!(sign_in(&server, PASSWORD).await, StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_wrong_current_password_counts_as_a_failed_sign_in() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        earlier_failures(&ctx, 3).await;
        for _ in 0..2 {
            let wrong = change(&server, &session, WRONG, NEW).await;
            assert_refused(
                &wrong,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                Some("current_password"),
            );
            assert_eq!(
                wrong.json::<Value>()["description"],
                json!("The current password is wrong")
            );
        }

        // The sixth attempt is refused unchecked, the right password too, and
        // so is a sign-in: the two share the counter.
        while_nothing_can_be_hashed(&ctx, async {
            let locked = change(&server, &session, PASSWORD, NEW).await;
            assert_refused(
                &locked,
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                None,
            );
            assert_eq!(locked.header("retry-after"), "60");
            assert_eq!(
                sign_in(&server, PASSWORD).await,
                StatusCode::TOO_MANY_REQUESTS
            );
        })
        .await;
        // Two failures, the lock of the second, and both refusals.
        assert_eq!(login_samples(&ctx), ["2", "1", "0", "2"]);

        // The session holds, the account is untouched, and the entries are a
        // failed sign-in's, with the system as the actor, never the account's
        // owner (research: DECISIONS R43 (D192)).
        assert_eq!(me(&server, &session).await, StatusCode::OK);
        assert_eq!(stored(&ctx, &user).await, user);
        let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
        assert_eq!(
            entries(&ctx).await,
            [
                of_the_system("login_failed"),
                of_the_system("login_failed"),
                of_the_system("account_locked"),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_locked_client_address_cannot_guess_the_current_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let txn = ctx.db.begin().await.expect("begin");
        for number in 0..19 {
            let key = ThrottleKey::email(&format!("{number}@example.test"));
            let client = Some(CLIENT.parse().expect("an address"));
            login_throttle::record_failure(&txn, throttle, instant(), &key, client)
                .await
                .expect("write")
                .expect("not locked");
        }
        txn.commit().await.expect("commit");
        let session = token(&ctx, &user);
        let twentieth = change(&server, &session, WRONG, NEW).await;
        assert_eq!(twentieth.status_code(), StatusCode::UNAUTHORIZED);
        // Refused before anything is hashed (ADR 0023 §3).
        while_nothing_can_be_hashed(&ctx, async {
            let refused = change(&server, &session, PASSWORD, NEW).await;
            assert_eq!(refused.status_code(), StatusCode::TOO_MANY_REQUESTS);
        })
        .await;
        assert_eq!(stored(&ctx, &user).await, user);
    })
    .await;
}

#[tokio::test]
async fn the_rule_and_the_body_are_checked_before_anything_is_counted() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        for (new, error, params) in [
            ("á".repeat(11), "password.too_short", json!({ "min": 12 })),
            (String::new(), "password.too_short", json!({ "min": 12 })),
            ("á".repeat(129), "password.too_long", json!({ "max": 128 })),
        ] {
            // Whether the current password is right is not looked at.
            for current in [PASSWORD, WRONG] {
                let refused = change(&server, &session, current, &new).await;
                assert_refused(
                    &refused,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    error,
                    Some("new_password"),
                );
                assert_eq!(refused.json::<Value>()["params"], params);
            }
        }
        for body in [
            json!({ "new_password": NEW }),
            json!({ "current_password": PASSWORD, "new_password": 5 }),
            json!({ "current_password": PASSWORD, "new_password": NEW, "id": 1 }),
            json!([PASSWORD, NEW]),
        ] {
            let refused = change_with(&server, &session, &body).await;
            assert_refused(
                &refused,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                None,
            );
        }
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
        assert_eq!(counters.expect("count"), 0);
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(stored(&ctx, &user).await, user);

        // Twelve two-byte letters are enough.
        let shortest = change(&server, &session, PASSWORD, &"á".repeat(12)).await;
        assert_eq!(shortest.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn a_bearer_token_ends_with_the_change_and_gets_no_session() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let script = token(&ctx, &user);
        let response = server
            .post(CHANGE)
            .authorization_bearer(&script)
            .json(&json!({ "current_password": PASSWORD, "new_password": NEW }))
            .await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(set_cookies(&response), [cleared_session_cookie()]);
        let after = server.get(ME).authorization_bearer(&script).await;
        assert_eq!(after.status_code(), StatusCode::UNAUTHORIZED);
        assert_eq!(sign_in(&server, NEW).await, StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn the_new_cookie_stays_within_the_absolute_limit() {
    // 600 s left, so the passive refresh is due as well: the answer still
    // sets one cookie, which ends 12 hours after the sign-in.
    with_server_at(instant(), |server, ctx, clock| async move {
        let user = account(&ctx).await;
        let placed = place_session(
            &ctx,
            &clock,
            &user,
            TimeDelta::minutes(11 * 60 + 30),
            TimeDelta::seconds(600),
        );
        let response = change(&server, &placed.token, PASSWORD, NEW).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        let cookie = renewed_cookie(&response).expect("a new session cookie");
        let end = placed.times.auth_time + 12 * 3600;
        assert_eq!(
            i64::try_from(cookie.max_age).expect("small"),
            end - placed.now.timestamp()
        );
        assert_eq!(
            token_times(&ctx, &cookie.token).auth_time,
            placed.times.auth_time
        );
    })
    .await;
}

#[tokio::test]
async fn a_two_factor_token_changes_no_password() {
    // A `password_change` session does (`auth_password_step.rs`).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let mfa = user
            .generate_session_token(SessionScope::Mfa, &jwt_secret(&ctx), 7200, instant())
            .expect("signed");
        for token in [mfa.as_str(), "nem.jwt.token"] {
            let refused = change(&server, token, PASSWORD, NEW).await;
            assert_refused(&refused, StatusCode::UNAUTHORIZED, "unauthorized", None);
        }
        assert_eq!(stored(&ctx, &user).await, user);
    })
    .await;
}

#[tokio::test]
async fn a_busy_server_changes_and_counts_nothing() {
    with_server(|server, ctx| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        while_nothing_can_be_hashed(&ctx, async {
            for current in [PASSWORD, WRONG] {
                let busy = change(&server, &session, current, NEW).await;
                assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
                assert_eq!(busy.header("retry-after"), "1");
            }
        })
        .await;
        while_no_connection_is_free(&ctx, async {
            for current in [PASSWORD, WRONG] {
                let busy = change(&server, &session, current, NEW).await;
                assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
                assert_eq!(busy.header("retry-after"), "1");
            }
        })
        .await;
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(stored(&ctx, &user).await, user);
    })
    .await;
}

#[tokio::test]
async fn a_checked_password_that_cannot_be_recorded_changes_and_counts_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let hashing = one_permit(&ctx, HANG);
        let connections = SignInConnections::new(NonZeroUsize::MIN, Duration::from_millis(300));
        ctx.shared_store.insert(connections.clone());
        let mut answers = Vec::new();
        let forced = token_with(&ctx, &user, SessionScope::PasswordChange);
        for (case, session, current, new) in [
            ("right", &session, PASSWORD, NEW),
            ("wrong", &session, WRONG, NEW),
            ("same", &forced, PASSWORD, PASSWORD),
        ] {
            let uri = format!("{}?application_name={case}", ctx.config.database.uri);
            let (ctx, answers) = (&ctx, &mut answers);
            let (hashing, connections) = (&hashing, &connections);
            // Boxed: the future is larger than clippy's `large_futures` allows.
            Box::pin(with_second_pool(&uri, 1, |pool| async move {
                let mut changing = ctx.clone();
                changing.db = pool;
                let changes = probe_server(&changing, routes());
                let busy = answer_without_a_second_place(
                    hashing,
                    connections,
                    // The throttle check.
                    until_idle_after(&ctx.db, case, "SELECT account.failures%"),
                    change(&changes, session, current, new),
                )
                .await;
                assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
                assert_eq!(busy.header("retry-after"), "1", "{case}");
                answers.push(observable(&busy));
            }))
            .await;
        }
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[0], answers[2]);
        assert_eq!(written(&ctx).await, (0, 0));
        // The hash and the `token_version` included.
        assert_eq!(stored(&ctx, &user).await, user);

        // The place is free again, and the session still holds.
        let changed = change(&server, &session, PASSWORD, NEW).await;
        assert_eq!(changed.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn a_session_that_ended_meanwhile_does_not_overwrite_the_new_password() {
    // An `edit users` holder sets a password while the change is on its way:
    // the change waits for that commit, and then finds its session ended.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let uri = ctx.config.database.uri.clone();
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let issued = users::hash_password("kiadott jelszó 2028").expect("hash");
            let reset = pool.begin().await.expect("begin");
            let mut account = user.clone().into_active_model();
            account.password_hash = ActiveValue::Set(Some(issued.clone()));
            account.revoke_sessions(&reset).await.expect("the reset");
            let (response, ()) = tokio::join!(
                change(&server, &session, PASSWORD, NEW),
                commit_once_one_waits(&ctx.db, reset)
            );
            assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
            let after = stored(&ctx, &user).await;
            assert_eq!(after.password_hash, Some(issued));
            assert_eq!(after.token_version, user.token_version + 1);
            assert_eq!(entries(&ctx).await, []);
        }))
        .await;
    })
    .await;
}

/// Asserts that a change to `new` in a session of `scope` answers `429` when
/// the fifth failure commits while the change waits for the counter, although
/// its current password is right.
async fn assert_locked_meanwhile(scope: SessionScope, new: &str) {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token_with(&ctx, &user, scope);
        earlier_failures(&ctx, 4).await;
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let fifth = pool.begin().await.expect("begin");
            let key = ThrottleKey::email(EMAIL);
            login_throttle::record_failure(&fifth, throttle, instant(), &key, None)
                .await
                .expect("write")
                .expect("the fifth failure");
            let (response, ()) = tokio::join!(
                change(&server, &session, PASSWORD, new),
                commit_once_one_waits(&ctx.db, fifth)
            );
            assert_refused(
                &response,
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                None,
            );
            assert_eq!(stored(&ctx, &user).await, user);
            assert_eq!(entries(&ctx).await, []);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_right_password_is_refused_when_the_account_was_locked_meanwhile() {
    assert_locked_meanwhile(SessionScope::Admin, NEW).await;
}

#[tokio::test]
async fn the_same_password_again_tells_nothing_when_the_account_was_locked_meanwhile() {
    // `password.unchanged` would tell one of many guesses sent at once that it
    // was right (ADR 0061 §1).
    assert_locked_meanwhile(SessionScope::PasswordChange, PASSWORD).await;
}

#[tokio::test]
async fn the_same_password_again_tells_nothing_when_failures_cannot_be_counted() {
    // Nor while every guess would be answered and none counted.
    for table in ["login_throttle_accounts", "login_throttle_addresses"] {
        with_server_at(instant(), |server, ctx, _clock| async move {
            let user = account(&ctx).await;
            let session = token_with(&ctx, &user, SessionScope::PasswordChange);
            refuse_throttle_writes(&ctx, table).await;
            let right = change(&server, &session, PASSWORD, PASSWORD).await;
            let wrong = change(&server, &session, WRONG, WRONG).await;
            assert_eq!(right.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(observable(&right), observable(&wrong), "{table}");
            assert_eq!(stored(&ctx, &user).await, user);
        })
        .await;
    }
}

#[tokio::test]
async fn a_refused_entry_keeps_the_old_password_and_every_session() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        ctx.db
            .execute_unprepared(
                "CREATE FUNCTION refuse_insert() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'test: activity_log is read-only'; END $$; \
                 CREATE TRIGGER refuse_insert BEFORE INSERT ON activity_log \
                 FOR EACH ROW EXECUTE FUNCTION refuse_insert();",
            )
            .await
            .expect("create the refusing trigger");
        let failed = change(&server, &session, PASSWORD, NEW).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(set_cookies(&failed), Vec::<String>::new());
        assert_eq!(stored(&ctx, &user).await, user);
        assert_eq!(me(&server, &session).await, StatusCode::OK);
    })
    .await;
}
