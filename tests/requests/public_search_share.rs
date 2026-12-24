//! The public searches' share of the database pool (ADR 0130;
//! `src/models/search_connections.rs`), through HTTP: while every place of the
//! searches is taken, and those of the sign-ins too, `/_readiness` and the
//! other public routes are answered; a search that gets no place in time, or
//! then no connection, answers `503 server_busy` with `Retry-After` in the
//! public error form (public-api.md §7.2, §8); a refused parameter takes no
//! place; the searches run in the order in which they came; and a client that
//! leaves gives its turn back, or keeps its place for as long as the database
//! works on its search.
//!
//! No test waits by the clock for a search to be under way: another
//! transaction locks `posts`, so a search that has a place stands in the
//! database until the test ends that transaction ([`lock_posts`],
//! [`until_searching`]). A search that got a place against the rules would
//! therefore stand there for ever, so whatever a test awaits meanwhile has a
//! time limit ([`in_time`]). The searches use a pool of their own, whose size
//! each test chooses. The search itself is tested in `super::public_search`.
//! Every value is invented.

use std::{
    pin::pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    http::{
        Method, Request, StatusCode,
        header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH, RETRY_AFTER},
    },
    routing::post,
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    controllers::{
        admin::{auth, sign_in_connections},
        v1::{
            self,
            posts::{LIST_ROUTE, SEARCH_ROUTE},
            search_connections, site_settings,
        },
    },
    domain::connection_share::{search_places, search_wait, sign_in_places},
    dtos::v1::error::ErrorCode,
    models::{search_connections::SearchConnections, sign_in_connections::SignInConnections},
};
use futures_util::future::{Either, join_all, poll_immediate, select};
use loco_rs::{
    app::{AppContext, Hooks as _, SharedStore},
    controller::AppRoutes,
};
use sea_orm::{
    ConnectOptions, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement,
    TransactionTrait,
};
use serde_json::{Value, json};
use tokio::time::timeout;
use tower::ServiceExt as _;

use super::{
    auth_busy_database::in_use,
    auth_password_hashing::{HANG, KNOWN, LOGIN, WRONG, account, fail, instant, sign_in},
    public_archive::assert_internal_error,
    public_authors::assert_refused,
    public_search::search_path,
    request_log::Log,
};
use crate::support::{
    assert_public_cors,
    concurrent::{until_waiting, with_pool, with_second_pool},
    fixtures::{self, posts::SEARCH_TITLE},
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, test_server, time_limit, with_app, with_app_at, with_server,
};

/// The size of production's pool (config/production.yaml).
const POOL: u32 = 5;

/// A wait for a place that ends within a test.
const SHORT: Duration = Duration::from_millis(300);

/// The whole router of the app of `ctx` with `pool` as its pool, for the
/// health routes, `/api/v1` and the browser sign-in. The searches and the
/// sign-ins get the shares that a pool of `size` connections gives them, and
/// wait `wait` for a place.
fn app_on(
    ctx: &AppContext,
    pool: &DatabaseConnection,
    size: u32,
    wait: Duration,
) -> (Router, SearchConnections) {
    let connections = SearchConnections::new(search_places(size), wait);
    ctx.shared_store.insert(connections.clone());
    ctx.shared_store
        .insert(SignInConnections::new(sign_in_places(size), wait));
    let mut ctx = ctx.clone();
    ctx.db = pool.clone();
    let router = AppRoutes::with_default_routes()
        .add_route(v1::routes())
        .to_router::<App>(ctx.clone(), Router::new())
        .expect("build the router")
        .merge(
            Router::new()
                .route(LOGIN, post(auth::login))
                .with_state(ctx),
        );
    (router, connections)
}

/// Locks `posts` in `txn` against every reader: a search then stands in the
/// database until `txn` ends.
async fn lock_posts(txn: &DatabaseTransaction) {
    txn.execute_unprepared("LOCK TABLE posts IN ACCESS EXCLUSIVE MODE")
        .await
        .expect("lock the posts");
}

/// Polls through `db` until `searches` sessions of the test's database wait
/// for the lock of [`lock_posts`]; panics after about ten seconds.
async fn until_searching(db: &DatabaseConnection, searches: usize) {
    let sql = "SELECT count(*) FROM pg_locks WHERE NOT granted AND locktype = 'relation' \
               AND database = (SELECT oid FROM pg_database WHERE datname = current_database())";
    let deadline = Instant::now() + time_limit(Duration::from_secs(10));
    loop {
        let waiting: i64 = db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .expect(sql)
            .expect("one row")
            .try_get_by_index(0)
            .expect(sql);
        if usize::try_from(waiting) == Ok(searches) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{waiting} searches wait for the posts, not {searches}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The output of `answer`, which must not wait for the lock of
/// [`lock_posts`]: panics after [`HANG`], so that a search that got a place
/// against the rules fails its test by name instead of hanging it.
async fn in_time<T>(answer: impl IntoFuture<Output = T>) -> T {
    timeout(HANG, answer)
        .await
        .expect("no answer while the posts were locked")
}

/// The answer to a search for `term` ([`in_time`]).
async fn search(server: &TestServer, term: &str) -> TestResponse {
    in_time(public_get(server, &search_path(term, ""))).await
}

/// Asserts that `response` is the refusal of a search that got no connection
/// in time, as §8 writes it: never stored, with the CORS header, with
/// [`SHORT`], rounded up to a second, in `Retry-After`, and with a body that
/// the operation declares.
async fn assert_busy(server: &TestServer, response: &TestResponse) {
    assert_eq!(response.status_code(), StatusCode::SERVICE_UNAVAILABLE);
    assert_busy_headers(response);
    let body: Value = response.json();
    let description = ErrorCode::ServerBusy.default_description();
    assert_eq!(
        body,
        json!({ "error": "server_busy", "description": description })
    );
    let document = served_document(server).await;
    let status = StatusCode::SERVICE_UNAVAILABLE;
    assert_matches_operation(&document, SEARCH_ROUTE, status, &body, "a busy search");
}

/// The headers that [`assert_busy`] names.
fn assert_busy_headers(response: &TestResponse) {
    let header = |name| header_text(response, name);
    assert_eq!(header(&RETRY_AFTER).as_deref(), Some("1"));
    assert_eq!(header(&CACHE_CONTROL).as_deref(), Some("no-store"));
    assert_eq!(header(&ETAG), None);
    assert_public_cors(response, "a busy search");
}

/// Repeats a search until it is answered with a `200`: the read of a request
/// that has left ends a moment after the lock that it waited for.
async fn until_answered(server: &TestServer) {
    let deadline = Instant::now() + time_limit(Duration::from_secs(20));
    while search(server, "nincs ilyen").await.status_code() != StatusCode::OK {
        assert!(Instant::now() < deadline, "the place was never free again");
    }
}

/// Takes every place of the searches and of the sign-ins in a pool of `size`
/// connections, while more of each arrive than the pool has connections, and
/// asserts that `/_readiness` and another public route are answered
/// meanwhile. Without a limit on either kind, that kind alone would use up
/// the pool.
async fn others_are_answered_while_every_place_is_taken(size: u32) {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        account(&ctx).await;
        // One transaction holds up both: it counts a failure of the account
        // that the sign-ins name, and locks the posts.
        let first = fail(&ctx, &ctx.db, 1).await;
        lock_posts(&first).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, size, |pool| async move {
            let (router, connections) = app_on(&ctx, &pool, size, HANG);
            let server = test_server(router);
            let searches = connections.places().get();
            let sign_ins = sign_in_places(size).get();
            let (found, signed_in, ()) = tokio::join!(
                join_all((0..=size).map(|_| search(&server, "nincs ilyen"))),
                join_all((0..=size).map(|_| sign_in(&server, LOGIN, KNOWN, WRONG))),
                async {
                    until_searching(&ctx.db, searches).await;
                    let sessions = i64::try_from(sign_ins).expect("a few");
                    until_waiting(&ctx.db, sessions).await;
                    for path in ["/_readiness", site_settings::ROUTE] {
                        let answer = in_time(server.get(path)).await;
                        assert_eq!(answer.status_code(), StatusCode::OK, "{path}");
                    }
                    // Still no more than the places.
                    until_searching(&ctx.db, searches).await;
                    first.commit().await.expect("commit");
                }
            );
            for answer in found {
                assert_eq!(answer.status_code(), StatusCode::OK);
            }
            for answer in signed_in {
                // The throttle refuses the ones after the fifth failure.
                let refused = [StatusCode::UNAUTHORIZED, StatusCode::TOO_MANY_REQUESTS];
                let status = answer.status_code();
                assert!(refused.contains(&status), "{status}");
            }
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn searches_and_sign_ins_leave_the_others_a_connection_of_production_s_pool() {
    others_are_answered_while_every_place_is_taken(POOL).await;
}

#[tokio::test]
async fn searches_and_sign_ins_leave_the_others_a_connection_of_a_pool_of_three() {
    // The smallest pool in which one place each and a free connection fit.
    others_are_answered_while_every_place_is_taken(3).await;
}

#[tokio::test]
async fn a_search_without_a_place_is_a_503_and_a_refused_parameter_needs_none() {
    with_app(|_router, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        let lock = ctx.db.begin().await.expect("begin");
        lock_posts(&lock).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, POOL, |pool| async move {
            let (router, connections) = app_on(&ctx, &pool, POOL, SHORT);
            let server = test_server(router);
            let places = connections.places().get();
            let running = join_all((0..places).map(|_| search(&server, SEARCH_TITLE)));
            let (answers, ()) = tokio::join!(running, async {
                until_searching(&ctx.db, places).await;
                assert_busy(&server, &search(&server, SEARCH_TITLE).await).await;
                // `HEAD` gets the same without a body, and a client's stored
                // answer is not confirmed by a refusal.
                let path = search_path(SEARCH_TITLE, "");
                let head = in_time(server.method(Method::HEAD, &path)).await;
                assert_eq!(head.status_code(), StatusCode::SERVICE_UNAVAILABLE);
                assert_busy_headers(&head);
                assert_eq!(head.as_bytes().len(), 0);
                let stored = server.get(&path).add_header(IF_NONE_MATCH, "*");
                assert_busy(&server, &in_time(stored).await).await;
                // §8: these are refused before a place is asked for.
                for (path, refusal) in [
                    (
                        search_path("ünnep", "limit=0"),
                        (
                            "invalid_limit",
                            "limit must be an integer between 1 and 100",
                        ),
                    ),
                    (
                        search_path("ünnep", "before=tegnap"),
                        ("invalid_cursor", "Wrong cursor format"),
                    ),
                    (
                        search_path("  ", ""),
                        ("invalid_query", "q must not be empty"),
                    ),
                ] {
                    let refused = in_time(public_get(&server, &path)).await;
                    assert_refused(&server, &refused, SEARCH_ROUTE, refusal, &path).await;
                }
                lock.rollback().await.expect("unlock the posts");
            });
            for answer in answers {
                assert_eq!(answer.status_code(), StatusCode::OK);
            }
            // The places are free again.
            let next = search(&server, SEARCH_TITLE).await;
            assert_eq!(next.status_code(), StatusCode::OK);
            // The other lists need no place.
            let list = public_get(&server, LIST_ROUTE).await;
            assert_eq!(list.status_code(), StatusCode::OK);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn searches_run_in_the_order_they_came_and_one_that_leaves_gives_its_turn_back() {
    with_app(|_router, ctx| async move {
        let lock = ctx.db.begin().await.expect("begin");
        lock_posts(&lock).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, POOL, |mut pool| async move {
            // The terms of the searches, as the database answers them.
            let ran: Arc<Mutex<Vec<String>>> = Arc::default();
            let record = Arc::clone(&ran);
            pool.set_metric_callback(move |info| {
                let values = format!("{:?}", info.statement.values);
                let term = ["alma", "barack", "cseresznye", "datolya"]
                    .into_iter()
                    .find(|term| values.contains(term));
                record
                    .lock()
                    .expect("not poisoned")
                    .extend(term.map(str::to_owned));
            });
            // One place, whatever the pool's share is.
            let (router, _) = app_on(&ctx, &pool, 3, HANG);
            let request = |term| {
                let path = search_path(term, "");
                let request = Request::get(path).body(Body::empty()).expect("a request");
                Box::pin(router.clone().oneshot(request))
            };
            let mut first = request("cseresznye");
            assert!(poll_immediate(&mut first).await.is_none());
            until_searching(&ctx.db, 1).await;
            let mut second = request("alma");
            let mut leaves = request("datolya");
            let mut last = request("barack");
            // Polled once, each stands in the queue.
            for waiting in [&mut second, &mut leaves, &mut last] {
                assert!(poll_immediate(waiting).await.is_none());
            }
            drop(leaves);
            lock.rollback().await.expect("unlock the posts");
            for answer in join_all([last, second, first]).await {
                assert_eq!(answer.expect("infallible").status(), StatusCode::OK);
            }
            assert_eq!(
                *ran.lock().expect("not poisoned"),
                ["cseresznye", "alma", "barack"]
            );
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_client_that_leaves_and_asks_again_takes_no_second_connection() {
    with_app(|_router, ctx| async move {
        let lock = ctx.db.begin().await.expect("begin");
        lock_posts(&lock).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, POOL, |pool| async move {
            // One place in production's pool.
            let (router, connections) = app_on(&ctx, &pool, 3, SHORT);
            assert_eq!(connections.places().get(), 1);
            let request = Request::get(search_path("nincs ilyen", ""))
                .body(Body::empty())
                .expect("a request");
            {
                // The client leaves while the database works on its search.
                let left = pin!(router.clone().oneshot(request));
                let works = pin!(until_searching(&ctx.db, 1));
                match select(left, works).await {
                    Either::Left(_) => panic!("answered while the posts were locked"),
                    Either::Right(((), _left)) => {}
                }
            }
            let server = test_server(router);
            for _ in 0..3 {
                let busy = search(&server, "nincs ilyen").await;
                assert_busy(&server, &busy).await;
                assert_eq!(in_use(&pool), 1);
            }
            lock.rollback().await.expect("unlock the posts");
            until_answered(&server).await;
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_search_is_busy_while_other_requests_hold_the_whole_pool() {
    with_app(|_router, ctx| async move {
        // Long enough to open the pool's connection on a loaded machine.
        let pool_wait = time_limit(Duration::from_secs(2));
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1).acquire_timeout(pool_wait);
        Box::pin(with_pool(options, |pool| async move {
            let (router, _) = app_on(&ctx, &pool, 1, SHORT);
            let server = test_server(router);
            let other = pool.begin().await.expect("the only connection");
            let (log, guard) = Log::capture();
            let busy = search(&server, "titkos").await;
            drop(guard);
            assert_busy(&server, &busy).await;
            // The framework logs every 5xx answer inside its own span, which
            // holds the address with its query (`controllers::logger` keeps
            // only preview tokens from it), so that line holds the term.
            // backend3's own two do not, their spans included.
            let (framework, own): (Vec<_>, Vec<_>) = log
                .take()
                .into_iter()
                .partition(|(_, line)| line["target"] == "tower_http::trace::on_failure");
            assert_eq!(framework.len(), 1, "{framework:?}");
            let messages: Vec<_> = own
                .iter()
                .map(|(_, line)| (&line["level"], &line["fields"]["message"]))
                .collect();
            assert_eq!(
                json!(messages),
                json!([
                    ["WARN", "a search found no free database connection"],
                    ["INFO", "request answered"],
                ])
            );
            for (text, _) in &own {
                assert!(!text.contains("titkos"), "{text}");
            }
            other.rollback().await.expect("give the connection back");
            let next = search(&server, "nincs ilyen").await;
            assert_eq!(next.status_code(), StatusCode::OK);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_places_and_the_wait_come_from_the_pool_s_configuration() {
    with_server(|server, ctx| async move {
        let connections = search_connections(&ctx).expect("stored");
        // config/test.yaml: 2 connections, 5000 ms.
        assert_eq!(connections.places(), search_places(2));
        assert_eq!(connections.wait(), search_wait(Duration::from_secs(5)));

        assert!(ctx.shared_store.remove::<SearchConnections>().is_some());
        let error = search_connections(&ctx).expect_err("removed").to_string();
        assert!(error.contains("App::after_context"), "{error}");
        let path = search_path("ünnep", "");
        assert_internal_error(&server, &path, SEARCH_ROUTE, "without the places").await;
    })
    .await;
}

#[tokio::test]
async fn the_app_gives_the_sign_ins_and_the_searches_the_shares_of_production_s_pool() {
    // config/test.yaml's pool of 2 gives each kind one place, so a mix-up of
    // the two shares shows only in a larger one. The app's hook fills a store
    // of its own from a copy of the configuration. Boxed, because two contexts
    // are more than clippy's `large_futures` allows.
    with_app(|_router, mut ctx| {
        Box::pin(async move {
            ctx.shared_store = Arc::new(SharedStore::default());
            ctx.config.database.max_connections = POOL;
            ctx.config.database.acquire_timeout = Some(3_000);
            let ctx = App::after_context(ctx).await.expect("the app's hook");
            let searches = search_connections(&ctx).expect("stored");
            assert_eq!(searches.places().get(), 1);
            assert_eq!(searches.wait(), Duration::from_millis(1_500));
            let sign_ins = sign_in_connections(&ctx).expect("stored");
            assert_eq!(sign_ins.places().get(), 2);
            assert_eq!(sign_ins.wait(), Duration::from_secs(3));
        })
    })
    .await;
}
