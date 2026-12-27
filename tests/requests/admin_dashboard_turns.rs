//! Many people on the dashboard at once, beside the public site
//! (`GET /api/admin/dashboard`; ADR 0019 §6; `backend3::models::dashboard`, "One
//! read at a time").
//!
//! While the figures are being read for more people than the application's pool
//! has connections, one session of the database reads them, `/_readiness` and a
//! public route are answered, and in the end every section was read once and
//! each account has its own sections and no word of the others. While the edits
//! per user are being read, the most expensive section, nobody else waits. The
//! rules of the turns themselves are tested in
//! `tests/models/dashboard_turns.rs`, and what the sections hold in
//! `super::admin_dashboard`. Every account and record is invented.
//!
//! No test waits by the clock for a read to be under way: another transaction
//! locks a table that the read needs, so the read stands in the database until
//! the test ends that transaction.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use axum::{Router, http::StatusCode};
use axum_test::TestServer;
use backend3::{
    app::App,
    controllers::{
        admin::{dashboard::dashboard_reads, routes::routes},
        v1::{self, site_settings},
    },
    models::dashboard::DashboardReads,
};
use futures_util::future::{join, join_all};
use loco_rs::{app::AppContext, controller::AppRoutes};
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};
use tokio::time::timeout;

use super::{
    admin_dashboard::{EDITS, ROWS, body, december, read, sections, viewers},
    admin_posts_write::write,
    auth_password_hashing::HANG,
    public_search_share::POOL,
};
use crate::support::{
    LockRequest, caches::Recording, concurrent::with_second_pool, lock_requests, test_server,
    wait_for_lock_request, with_server_at,
};

/// The whole router of the app of `ctx`, for the health routes, `/api/v1` and
/// the admin, with `pool` as its pool and `driver` as its cache.
fn app_on(
    ctx: &AppContext,
    pool: &DatabaseConnection,
    driver: &Recording,
) -> (TestServer, AppContext) {
    let reads = DashboardReads::beside(pool).expect("a pool");
    // The test's harness closes these.
    ctx.shared_store.insert(reads);
    let mut ctx = ctx.clone();
    ctx.db = pool.clone();
    ctx.cache = Arc::new(driver.cache());
    let router = AppRoutes::with_default_routes()
        .add_route(v1::routes())
        .add_route(routes())
        .to_router::<App>(ctx.clone(), Router::new())
        .expect("build the router");
    (test_server(router), ctx)
}

/// Locks `table` in a transaction on `db` against every reader until it ends.
async fn lock(db: &DatabaseConnection, table: &str) -> DatabaseTransaction {
    let txn = db.begin().await.expect("begin");
    txn.execute_unprepared(&format!("LOCK TABLE {table} IN ACCESS EXCLUSIVE MODE"))
        .await
        .expect("lock the table");
    txn
}

/// What a reader of `table` waits for while [`lock`] holds it.
fn reader_of(table: &'static str) -> LockRequest {
    LockRequest::Table {
        table,
        mode: "AccessShareLock",
    }
}

/// The tables of the sections that somebody's first read can be of.
const FIRST_READ: [&str; 4] = [
    "posts",
    "canteen_days",
    "public_read_counts",
    "media_storage_scans",
];

/// How many sessions wait to read one of [`FIRST_READ`].
async fn readers(db: &DatabaseConnection) -> i64 {
    let mut readers = 0;
    for table in FIRST_READ {
        readers += lock_requests(db, reader_of(table)).await;
    }
    readers
}

/// The output of `answer`, which must not wait for a lock of the test.
async fn in_time<T>(answer: impl IntoFuture<Output = T>) -> T {
    timeout(HANG, answer)
        .await
        .expect("no answer while the table was locked")
}

/// Asserts that the readiness probe and a public route are answered now.
async fn assert_others_are_answered(server: &TestServer) {
    for path in ["/_readiness", site_settings::ROUTE] {
        let answer = in_time(server.get(path)).await;
        assert_eq!(answer.status_code(), StatusCode::OK, "{path}");
    }
}

/// How often each key was stored.
fn stored(driver: &Recording) -> BTreeMap<String, usize> {
    let mut stored = BTreeMap::new();
    for (key, _) in driver.inserts() {
        *stored.entry(key).or_default() += 1;
    }
    stored
}

#[tokio::test]
async fn many_people_at_once_leave_the_database_to_the_public_site() {
    with_server_at(december(), |direct, ctx, _clock| async move {
        write(&ctx, ROWS).await;
        write(&ctx, EDITS).await;
        let viewers = viewers(&ctx).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, POOL, |pool| async move {
            let driver = Recording::keeping();
            let (server, app) = app_on(&ctx, &pool, &driver);
            // Everybody twice; the accounts without a section never wait.
            let people: Vec<_> = viewers.iter().chain(&viewers).collect();
            let waiting = people.iter().filter(|(_, own)| !own.is_empty()).count();
            assert!(waiting > POOL as usize);
            // Whoever comes first reads one of these, so all of them are locked.
            let locks = lock(&ctx.db, &FIRST_READ.join(", ")).await;
            let answers = join_all(
                people
                    .iter()
                    .map(|(user, _)| read(&server, &app, Some(user))),
            );
            let (answers, ()) = join(answers, async {
                // One look before the turn from everybody, and the second one of
                // whoever has it, who then stands before a lock.
                in_time(async {
                    while driver.looks().len() < waiting + 1 || readers(&ctx.db).await == 0 {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await;
                assert_others_are_answered(&server).await;
                assert_eq!(readers(&ctx.db).await, 1, "one session reads the figures");
                assert_eq!(driver.looks().len(), waiting + 1);
                assert_eq!(driver.inserts(), []);
                locks.rollback().await.expect("unlock the tables");
            })
            .await;
            for ((user, own), answer) in people.into_iter().zip(answers) {
                let case = format!("{:?}", user.email);
                let answer = body(&answer, &case);
                assert_eq!(sections(&answer, &case), *own, "{case}");
                let alone = read(&direct, &ctx, Some(user)).await;
                assert_eq!(answer, body(&alone, &case), "{case}");
            }
            let stored = stored(&driver);
            assert_eq!(stored.len(), 7, "every section: {stored:?}");
            assert!(stored.values().all(|times| *times == 1), "{stored:?}");
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn while_the_edits_are_read_nobody_else_waits() {
    with_server_at(december(), |_server, ctx, _clock| async move {
        write(&ctx, ROWS).await;
        write(&ctx, EDITS).await;
        let viewers = viewers(&ctx).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, POOL, |pool| async move {
            let driver = Recording::keeping();
            let (server, app) = app_on(&ctx, &pool, &driver);
            let (admins, others): (Vec<_>, Vec<_>) = viewers
                .iter()
                .partition(|(_, own)| own.contains(&"edits_per_user"));
            let log = lock(&ctx.db, "activity_log").await;
            let (answer, ()) = join(read(&server, &app, Some(&admins[0].0)), async {
                wait_for_lock_request(&ctx.db, reader_of("activity_log")).await;
                // Every other section is in the cache by now.
                for (user, own) in others {
                    let case = format!("{:?}", user.email);
                    let answer = in_time(read(&server, &app, Some(user))).await;
                    assert_eq!(sections(&body(&answer, &case), &case), *own, "{case}");
                }
                assert_others_are_answered(&server).await;
                log.rollback().await.expect("unlock the log");
            })
            .await;
            assert_eq!(sections(&body(&answer, "admin"), "admin"), admins[0].1);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_context_without_the_reads_says_what_is_missing() {
    with_server_at(december(), |_server, ctx, _clock| async move {
        // The store of a context that the application's hook did not fill.
        let mut bare = ctx.clone();
        bare.shared_store = Arc::default();
        let error = dashboard_reads(&bare).expect_err("none").to_string();
        assert!(error.contains("App::after_context"), "{error}");
    })
    .await;
}
