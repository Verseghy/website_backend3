//! The two password sign-ins and the hashing permits
//! (`src/models/password_hashing.rs`), through HTTP: while every permit is
//! taken, other requests keep answering and a sign-in waits without a
//! database connection; when its turn does not come in time it answers
//! `503 server_busy` with `Retry-After`, the same with and without an
//! account, and nothing is counted or recorded; the throttle still comes
//! first; and a sign-in that fails after its password was checked needs no
//! second permit, whose wait would tell that the password was right.
//!
//! The tests run on one thread, the only one their runtime has for async
//! code, so a hash on that thread would stop everything else. Every account
//! and password is invented.

use std::{
    num::NonZeroUsize,
    sync::mpsc::{self, Sender},
    thread,
    time::Duration,
};

use axum::{
    Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::{
        auth::{self, sign_in_rules},
        password_hashing,
    },
    domain::throttle::ThrottleKey,
    models::{
        activity_log, login_throttle, login_throttle_accounts,
        password_hashing::PasswordHashing,
        users::{self, ActiveModel, Model},
    },
    settings::Settings,
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    PaginatorTrait, Statement, TransactionTrait,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::support::{
    concurrent::{until_one_waits, with_second_pool},
    test_server, with_app, with_server, with_server_at,
};

pub(super) const LOGIN: &str = "/api/admin/auth/login";
const TOKEN: &str = "/api/admin/auth/token";
/// The password of [`KNOWN`].
pub(super) const PASSWORD: &str = "helyes jelszó 2026";
pub(super) const WRONG: &str = "rossz jelszó";
/// An address with an account, and one without.
pub(super) const KNOWN: &str = "szerkeszto@example.test";
pub(super) const UNKNOWN: &str = "nincs@example.test";
/// Ends a test that would hang; no passing test waits this long.
pub(super) const HANG: Duration = Duration::from_secs(120);

/// Inserts the live, active account [`KNOWN`].
pub(super) async fn account(ctx: &AppContext) -> Model {
    ActiveModel {
        email: ActiveValue::Set(Some(KNOWN.to_owned())),
        name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
        password_hash: ActiveValue::Set(Some(users::hash_password(PASSWORD).expect("hash"))),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert the account")
}

pub(super) async fn sign_in(
    server: &TestServer,
    path: &str,
    email: &str,
    password: &str,
) -> TestResponse {
    server
        .post(path)
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// Gives the app of `ctx` one hashing permit, for which a sign-in waits
/// `wait`, and returns it.
pub(super) fn one_permit(ctx: &AppContext, wait: Duration) -> PasswordHashing {
    let hashing = PasswordHashing::new(NonZeroUsize::MIN, wait);
    ctx.shared_store.insert(hashing.clone());
    hashing
}

/// A stub for a hash that takes until the test releases it: the work for
/// [`PasswordHashing::run`], the signal that it has started, and the sender
/// that ends it. The work returns whether the test released it.
pub(super) fn held_hash() -> (
    impl FnOnce() -> bool + Send + 'static,
    oneshot::Receiver<()>,
    Sender<()>,
) {
    let (started, has_started) = oneshot::channel();
    let (release, released) = mpsc::channel();
    let work = move || {
        // A test that has failed may have dropped the receiver.
        let _ = started.send(());
        released.recv_timeout(HANG).is_ok()
    };
    (work, has_started, release)
}

/// Everything a client can see of a response, except the two headers that
/// differ on every response: the `x-request-id` and the `date`.
pub(super) fn observable(response: &TestResponse) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut headers = response.headers().clone();
    headers.remove("x-request-id");
    headers.remove("date");
    (
        response.status_code(),
        headers,
        response.as_bytes().to_vec(),
    )
}

/// The throttle counters and the activity entries, counted.
pub(super) async fn written(ctx: &AppContext) -> (u64, u64) {
    let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
    let entries = activity_log::Entity::find().count(&ctx.db).await;
    (counters.expect("count"), entries.expect("count"))
}

/// Polls until the session named `application` has run the sign-in's account
/// lookup and is idle again; panics after about 30 seconds.
pub(super) async fn until_looked_up(db: &DatabaseConnection, application: &str) {
    until_idle_after(db, application, "SELECT%FROM \"users\"%").await;
}

/// Polls until the session named `application` is idle and a statement like
/// `query` was its last; panics after about 30 seconds.
///
/// - `db`: a pool for the poll whose sessions have another name.
/// - `application`: the `application_name` of the session.
/// - `query`: a `LIKE` pattern, without a single quote.
pub(super) async fn until_idle_after(db: &DatabaseConnection, application: &str, query: &str) {
    let sql = format!(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
         AND application_name = '{application}' AND state = 'idle' AND query LIKE '{query}'"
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
    panic!("the session {application} was never idle after {query}");
}

#[tokio::test]
async fn a_waiting_sign_in_holds_up_nothing_and_keeps_no_connection() {
    with_server(|server, ctx| async move {
        account(&ctx).await;
        let hashing = one_permit(&ctx, HANG);
        for (email, application) in [(KNOWN, "known"), (UNKNOWN, "unknown")] {
            let uri = format!("{}?application_name={application}", ctx.config.database.uri);
            // The sign-in's own pool has a single connection.
            let (server, ctx, hashing) = (&server, &ctx, &hashing);
            with_second_pool(&uri, 1, |single| async move {
                let mut waiting = ctx.clone();
                waiting.db = single.clone();
                let sign_ins = test_server(
                    Router::new()
                        .route(LOGIN, post(auth::login))
                        .with_state(waiting),
                );
                let (work, has_started, release) = held_hash();
                let (released, response, ()) = tokio::join!(
                    hashing.run(work),
                    sign_in(&sign_ins, LOGIN, email, WRONG),
                    async {
                        has_started.await.expect("the hash started");
                        until_looked_up(&ctx.db, application).await;
                        // The one connection is free, and the app answers.
                        single
                            .execute_unprepared("SELECT 1")
                            .await
                            .expect("a free connection");
                        for path in ["/_ping", "/_readiness", "/admin"] {
                            let answer = server.get(path).await;
                            assert_eq!(answer.status_code(), StatusCode::OK, "{path}");
                        }
                        release.send(()).expect("the hash still runs");
                    }
                );
                assert_eq!(released.expect("no panic"), Ok(true), "{email}");
                assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED, "{email}");
            })
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_sign_in_whose_turn_does_not_come_is_busy_and_counts_nothing() {
    with_server(|server, ctx| async move {
        let user = account(&ctx).await;
        let hashing = one_permit(&ctx, Duration::from_millis(20));
        let (work, has_started, release) = held_hash();
        let (released, ()) = tokio::join!(hashing.run(work), async {
            has_started.await.expect("the hash started");
            let busy = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
            assert_eq!(busy.status_code(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(busy.header("retry-after"), "1");
            assert!(busy.maybe_header("set-cookie").is_none());
            let body = busy.json::<Value>();
            assert_eq!(body["error"], json!("server_busy"));
            assert_eq!(
                (&body["field"], &body["params"]),
                (&json!(null), &json!({}))
            );
            // More often than the throttle allows failures.
            for _ in 0..3 {
                for (path, email, password) in [
                    (LOGIN, KNOWN, WRONG),
                    (LOGIN, UNKNOWN, WRONG),
                    (TOKEN, KNOWN, PASSWORD),
                    (TOKEN, UNKNOWN, PASSWORD),
                ] {
                    let response = sign_in(&server, path, email, password).await;
                    assert_eq!(observable(&response), observable(&busy), "{path} {email}");
                }
            }
            release.send(()).expect("the hash still runs");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        assert_eq!(written(&ctx).await, (0, 0));
        let stored = Model::find_by_pid(&ctx.db, &user.pid.to_string()).await;
        assert_eq!(stored.expect("the account"), user);

        let signed_in = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
    })
    .await;
}

pub(super) fn instant() -> DateTime<Utc> {
    "2026-12-07T08:00:00Z".parse().expect("RFC 3339")
}

/// Counts `count` failures of [`KNOWN`] on `db`, at [`instant`].
pub(super) async fn fail<C: TransactionTrait<Transaction = sea_orm::DatabaseTransaction>>(
    ctx: &AppContext,
    db: &C,
    count: u32,
) -> sea_orm::DatabaseTransaction {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let txn = db.begin().await.expect("begin");
    for _ in 0..count {
        let key = ThrottleKey::email(KNOWN);
        login_throttle::record_failure(&txn, throttle, instant(), &key, None)
            .await
            .expect("write")
            .expect("not locked");
    }
    txn
}

#[tokio::test]
async fn a_locked_address_is_refused_without_waiting_for_a_permit() {
    // ADR 0023 §3, "Order of checks".
    with_server_at(instant(), |server, ctx, _clock| async move {
        fail(&ctx, &ctx.db, 5).await.commit().await.expect("commit");
        let hashing = one_permit(&ctx, HANG);
        let (work, has_started, release) = held_hash();
        let (released, ()) = tokio::join!(hashing.run(work), async {
            has_started.await.expect("the hash started");
            let locked = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
            assert_eq!(locked.status_code(), StatusCode::TOO_MANY_REQUESTS);
            release.send(()).expect("the hash still runs");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
    })
    .await;
}

#[tokio::test]
async fn a_right_password_that_fails_late_waits_for_no_second_permit() {
    // Another attempt, the fifth to fail, locks the address while this one,
    // whose password is right, is about to record its sign-in. By then the
    // only permit is taken again: a second hash would wait, and answer
    // `503` here.
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        fail(&ctx, &ctx.db, 4).await.commit().await.expect("commit");
        let hashing = one_permit(&ctx, Duration::from_millis(20));
        let uri = ctx.config.database.uri.clone();
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let fifth = fail(&ctx, &pool, 1).await;
            let (work, has_started, release) = held_hash();
            let (response, released, ()) = tokio::join!(
                async {
                    let response = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
                    release.send(()).expect("the hash still runs");
                    response
                },
                async {
                    until_one_waits(&ctx.db).await;
                    hashing.run(work).await
                },
                async {
                    has_started.await.expect("the hash started");
                    fifth.commit().await.expect("commit the fifth failure");
                }
            );
            assert_eq!(released.expect("no panic"), Ok(true));
            assert_eq!(response.status_code(), StatusCode::TOO_MANY_REQUESTS);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_permits_come_from_the_settings_and_the_cpus() {
    with_app(|_router, ctx| async move {
        let settings = Settings::from_section(ctx.config.settings.as_ref()).expect("settings");
        let limits = settings.password_hashing;
        let cpus = thread::available_parallelism().expect("the CPUs of this process");
        let hashing = password_hashing(&ctx).expect("stored");
        assert_eq!(hashing.permits(), limits.permits.count(cpus));
        assert_eq!(hashing.wait(), Duration::from_secs(5));
    })
    .await;
}

#[tokio::test]
async fn a_context_without_permits_hashes_nothing() {
    with_server(|server, ctx| async move {
        ctx.shared_store
            .remove::<PasswordHashing>()
            .expect("the app's permits");
        let error = password_hashing(&ctx).expect_err("removed").to_string();
        assert!(error.contains("App::after_context"), "{error}");
        let response = sign_in(&server, LOGIN, UNKNOWN, WRONG).await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(written(&ctx).await, (0, 0));
    })
    .await;
}
