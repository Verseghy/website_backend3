//! The password sign-ins' share of the database pool
//! (`src/models/sign_in_connections.rs`), through HTTP: while the database
//! answers slowly, or sign-ins wait for each other's row locks, only a few of
//! them use the pool, so `/_readiness` finds a connection; a sign-in that gets
//! none in time, before or after its password check, answers
//! `503 server_busy` with `Retry-After`, the same for a right and a wrong
//! password and without an account, and nothing is counted or recorded; and a
//! dropped request keeps its place until its step in the database has ended.
//!
//! The sign-ins use a pool of their own, of production's size: the test
//! configuration's has two connections. Every account and password is
//! invented.

use std::{
    cell::Cell,
    num::NonZeroUsize,
    pin::pin,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header::CONTENT_TYPE},
    routing::{get, post},
};
use axum_test::TestResponse;
use backend3::{
    controllers::admin::{auth, sign_in_connections},
    domain::connection_share::sign_in_places,
    models::{
        login_throttle_accounts, password_hashing::PasswordHashing,
        sign_in_connections::SignInConnections, users::Model,
    },
};
use futures_util::{
    StreamExt as _,
    future::{Either, join_all, select},
    stream::FuturesUnordered,
};
use loco_rs::{app::AppContext, controller::monitoring};
use sea_orm::{ConnectOptions, DatabaseConnection, EntityTrait, TransactionTrait};
use serde_json::json;
use tokio::{sync::oneshot, time::timeout};
use tower::ServiceExt as _;

use super::auth_password_hashing::{
    HANG, KNOWN, LOGIN, PASSWORD, UNKNOWN, WRONG, account, fail, held_hash, instant, observable,
    one_permit, sign_in, until_looked_up, written,
};
use crate::support::{
    concurrent::{until_one_waits, until_waiting, with_pool, with_second_pool},
    slow_database::{Delays, slow_database},
    test_server, time_limit, with_app, with_app_at, with_server,
};

/// The size of production's pool (config/production.yaml).
const POOL: u32 = 5;

/// The browser sign-in and the readiness probe of the app of `ctx`, with
/// `pool` as the application's pool. The sign-ins get the share that a pool of
/// `size` connections gives them, and wait `wait` for a place.
fn app_on(
    ctx: &AppContext,
    pool: &DatabaseConnection,
    size: u32,
    wait: Duration,
) -> (Router, SignInConnections) {
    let connections = SignInConnections::new(sign_in_places(size), wait);
    ctx.shared_store.insert(connections.clone());
    let mut ctx = ctx.clone();
    ctx.db = pool.clone();
    let router = Router::new()
        .route(LOGIN, post(auth::login))
        .route("/_readiness", get(monitoring::readiness))
        .with_state(ctx);
    (router, connections)
}

/// How many connections of `pool` are in use, those that are being opened or
/// given back included.
pub(super) fn in_use(pool: &DatabaseConnection) -> usize {
    let pool = pool.get_postgres_connection_pool();
    (pool.size() as usize).saturating_sub(pool.num_idle())
}

/// The failures that the throttle counted for its one key.
async fn counted(ctx: &AppContext) -> i32 {
    let counter = login_throttle_accounts::Entity::find().one(&ctx.db).await;
    counter.expect("read the counter").expect("one").failures
}

/// The answer to `request` when another sign-in takes the only place in the
/// database while the request's password is being checked: after its first
/// step and before the one that records the outcome.
///
/// - `hashing`: the app's hashing, with one permit, which is free.
/// - `connections`: the app's places: one, which is free.
/// - `first_step`: ends once the request's first step has ended.
/// - `request`: the request.
pub(super) async fn answer_without_a_second_place(
    hashing: &PasswordHashing,
    connections: &SignInConnections,
    first_step: impl Future<Output = ()>,
    request: impl Future<Output = TestResponse>,
) -> TestResponse {
    let (hash, checking, release_hash) = held_hash();
    let (take, taken) = oneshot::channel();
    let (release, released) = oneshot::channel::<()>();
    let (checked, answer, held, ()) = tokio::join!(
        hashing.run(hash),
        async {
            let answer = request.await;
            release.send(()).expect("the other still has the place");
            answer
        },
        async {
            checking.await.expect("the hash started");
            first_step.await;
            let other = async move {
                // A test that has failed dropped the receiver.
                let _ = take.send(());
                Ok(timeout(HANG, released).await.is_ok())
            };
            connections.step(other).await
        },
        async {
            taken.await.expect("the other has the place");
            release_hash.send(()).expect("the hash still runs");
        }
    );
    assert_eq!(checked.expect("no panic"), Ok(true));
    assert_eq!(held.expect("no error"), Ok(true));
    answer
}

#[tokio::test]
async fn sign_ins_leave_a_connection_free_while_the_database_answers_slowly() {
    with_app(|_router, ctx| async move {
        let delays = Delays {
            answer: Duration::from_millis(25),
            ..Delays::default()
        };
        let uri = slow_database(&ctx.config.database.uri, delays);
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, POOL, |pool| async move {
            let (router, _) = app_on(&ctx, &pool, POOL, HANG);
            let server = test_server(router);
            let emails: Vec<_> = (0..8).map(|n| format!("nincs{n}@example.test")).collect();
            let sign_ins = emails
                .iter()
                .map(|email| sign_in(&server, LOGIN, email, WRONG));
            let (done, most) = (Cell::new(false), Cell::new(0));
            let (answers, ()) = tokio::join!(
                async {
                    let answers = join_all(sign_ins).await;
                    done.set(true);
                    answers
                },
                async {
                    while !done.get() {
                        most.set(most.get().max(in_use(&pool)));
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                }
            );
            for answer in answers {
                assert_eq!(answer.status_code(), StatusCode::UNAUTHORIZED);
            }
            let most = most.get();
            assert!((2..POOL as usize).contains(&most), "{most} were in use");
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn sign_ins_that_wait_for_one_row_leave_the_readiness_probe_a_connection() {
    // Another failure of the same address is being recorded, and its
    // transaction does not end.
    with_app_at(instant(), |_router, ctx, _clock| async move {
        account(&ctx).await;
        let first = fail(&ctx, &ctx.db, 1).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, POOL, |pool| async move {
            let (router, connections) = app_on(&ctx, &pool, POOL, Duration::from_secs(1));
            assert_eq!(connections.places().get(), 2);
            let server = test_server(router);
            let mut answers: FuturesUnordered<_> = (0..6)
                .map(|_| sign_in(&server, LOGIN, KNOWN, WRONG))
                .collect();
            let (probed, has_probed) = oneshot::channel();
            tokio::join!(
                async {
                    // More than the two places.
                    for _ in 0..4 {
                        let busy = answers.next().await.expect("an answer");
                        assert_eq!(busy.status_code(), StatusCode::SERVICE_UNAVAILABLE);
                        assert_eq!(busy.header("retry-after"), "1");
                    }
                    has_probed.await.expect("the probe was answered");
                    first.commit().await.expect("commit");
                    while let Some(failed) = answers.next().await {
                        assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
                    }
                },
                async {
                    until_waiting(&ctx.db, 2).await;
                    let ready = server.get("/_readiness").await;
                    assert_eq!(ready.status_code(), StatusCode::OK);
                    probed.send(()).expect("the sign-ins still wait");
                }
            );
            // The first and the two that had a place.
            assert_eq!(counted(&ctx).await, 3);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_checked_password_that_cannot_be_recorded_answers_alike_right_or_wrong() {
    with_server(|server, ctx| async move {
        let user = account(&ctx).await;
        let hashing = one_permit(&ctx, HANG);
        let mut answers = Vec::new();
        for (case, email, password) in [
            ("right", KNOWN, PASSWORD),
            ("wrong", KNOWN, WRONG),
            ("unknown", UNKNOWN, WRONG),
        ] {
            let uri = format!("{}?application_name={case}", ctx.config.database.uri);
            let (ctx, hashing, answers) = (&ctx, &hashing, &mut answers);
            Box::pin(with_second_pool(&uri, 1, |pool| async move {
                let (router, connections) = app_on(ctx, &pool, 1, Duration::from_millis(300));
                let sign_ins = test_server(router);
                let answer = answer_without_a_second_place(
                    hashing,
                    &connections,
                    until_looked_up(&ctx.db, case),
                    sign_in(&sign_ins, LOGIN, email, password),
                );
                answers.push((case, observable(&answer.await)));
            }))
            .await;
        }
        let (_, right) = &answers[0];
        assert_eq!(right.0, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(right.1["retry-after"], "1");
        assert!(!right.1.contains_key("set-cookie"));
        for (case, answer) in &answers {
            assert_eq!(answer, right, "{case}");
        }
        assert_eq!(written(&ctx).await, (0, 0));
        let stored = Model::find_by_pid(&ctx.db, &user.pid.to_string()).await;
        assert_eq!(stored.expect("the account"), user);

        // The places are free again.
        let signed_in = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_sign_in_is_busy_while_other_requests_hold_the_whole_pool() {
    with_app(|_router, ctx| async move {
        account(&ctx).await;
        // Short, because a request waits it out. `with_pool` opens the pool
        // again when its first connection takes longer.
        let wait = time_limit(Duration::from_secs(2));
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1).acquire_timeout(wait);
        Box::pin(with_pool(options, |pool| async move {
            let (router, _) = app_on(&ctx, &pool, 1, wait);
            let server = test_server(router);
            let other = pool.begin().await.expect("the only connection");
            // One has the place and finds no connection, the other waits for
            // the place.
            let (known, unknown) = tokio::join!(
                sign_in(&server, LOGIN, KNOWN, PASSWORD),
                sign_in(&server, LOGIN, UNKNOWN, WRONG)
            );
            let retry_after = wait.as_secs_f64().ceil().to_string();
            for busy in [known, unknown] {
                assert_eq!(busy.status_code(), StatusCode::SERVICE_UNAVAILABLE);
                assert_eq!(busy.header("retry-after"), retry_after);
            }
            assert_eq!(written(&ctx).await, (0, 0));
            other.rollback().await.expect("give the connection back");
            let signed_in = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
            assert_eq!(signed_in.status_code(), StatusCode::OK);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_dropped_sign_in_is_still_counted_and_keeps_its_place_until_then() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        account(&ctx).await;
        let first = fail(&ctx, &ctx.db, 1).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, 2, |pool| async move {
            let (router, _) = app_on(&ctx, &pool, 2, Duration::from_millis(300));
            let body = json!({ "email": KNOWN, "password": WRONG });
            let request = Request::post(LOGIN)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .expect("a request");
            {
                // The client disconnects while the failure waits for the row.
                let dropped = pin!(router.clone().oneshot(request));
                let waits = pin!(until_one_waits(&ctx.db));
                match select(dropped, waits).await {
                    Either::Left(_) => panic!("answered before the row was free"),
                    Either::Right(((), _dropped)) => {}
                }
            }
            let server = test_server(router);
            let busy = sign_in(&server, LOGIN, UNKNOWN, WRONG).await;
            assert_eq!(busy.status_code(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(in_use(&pool), 1);

            first.commit().await.expect("commit");
            let limit = time_limit(Duration::from_secs(10));
            let start = Instant::now();
            while counted(&ctx).await < 2 {
                assert!(start.elapsed() < limit, "the failure was never counted");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let failed = sign_in(&server, LOGIN, KNOWN, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
            assert_eq!(counted(&ctx).await, 3);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_places_and_the_wait_come_from_the_pool_s_configuration() {
    with_server(|server, ctx| async move {
        let connections = sign_in_connections(&ctx).expect("stored");
        // config/test.yaml: 2 connections, 5000 ms.
        assert_eq!(connections.places(), NonZeroUsize::MIN);
        assert_eq!(connections.wait(), Duration::from_secs(5));

        ctx.shared_store
            .remove::<SignInConnections>()
            .expect("the app's places");
        let error = sign_in_connections(&ctx).expect_err("removed").to_string();
        assert!(error.contains("App::after_context"), "{error}");
        let response = sign_in(&server, LOGIN, UNKNOWN, WRONG).await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(written(&ctx).await, (0, 0));
    })
    .await;
}
