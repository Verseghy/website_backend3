//! How the requests take turns when the dashboard's figures are not cached
//! (`backend3::models::dashboard`, "One read at a time"; ADR 0019 §6).
//!
//! However many ask at once, one session of the database reads a section, and
//! everybody else takes what that one stored. Whoever finds the section cached
//! waits for nobody. A request that is given up hands its turn on, and while the
//! database still works on what it left behind, the next one takes no second
//! connection. A failed read is an error for its own request alone. A cache that
//! keeps nothing changes the time and not the answers, and a figure of one day
//! is not that of the next, also for somebody who waited.
//!
//! No test waits by the clock for a read to be under way: another transaction
//! locks a table that the read needs, so the read stands in the database until
//! the test ends that transaction ([`lock`], [`until_read`]). A request that
//! waits for its turn has been polled once: the cache of these tests answers at
//! once, so it stands in the queue then ([`queued`]). Through HTTP, with the
//! public site beside it, the same is tested in
//! `tests/requests/admin_dashboard_turns.rs`. Every name is invented.

use std::{pin::Pin, time::Duration};

use backend3::{
    controllers::admin::dashboard::dashboard_reads,
    domain::{
        dashboard::{
            CACHE_TTL, EditsPerUser, MostRead, WAITING_DRAFTS_KEY, WaitingDrafts,
            days::{EditPeriods, ReadPeriods},
        },
        read_count::Resource,
    },
    models::dashboard::{self, DashboardReads},
};
use futures_util::future::{join_all, poll_immediate};
use loco_rs::{
    cache::Cache,
    model::{ModelError, ModelResult},
};
use sea_orm::{
    ConnAcquireErr, ConnectOptions, ConnectionTrait, DatabaseConnection, DatabaseTransaction,
    DbErr, TransactionTrait as _,
};
use tokio::time::{Instant, timeout};

use crate::support::{
    LockRequest,
    caches::{Recording, null_cache},
    concurrent::with_pool,
    lock_requests, time_limit, wait_for_lock_request, with_app,
};

/// How long a test waits for something that must not wait for a lock.
const HANG: Duration = Duration::from_secs(60);

/// More people than the application's pool has connections in production.
const PEOPLE: usize = 8;

/// Two drafts, a published post, and reads of it on 21 December 2026.
const ROWS: &str = "INSERT INTO posts (id, title, color, preview_token) VALUES \
     (1, 'Vázlat', '#123456', 't1'), (2, 'Másik vázlat', '#123456', 't2'); \
     INSERT INTO authors (id, name) VALUES (1, 'Próba szakkör'); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token) VALUES \
     (3, 'Megjelent', '2026-11-30 23:00+00', '#123456', true, 1, 'index/a.jpg', 't3'); \
     INSERT INTO public_read_counts (day, resource, resource_id, reads) VALUES \
     ('2026-12-20 23:00+00', 'post', 3, 5)";

/// Runs `sql`.
async fn write(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Opens a transaction on `db` that locks `table` against every reader until it
/// ends.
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

/// A request for a section.
type Asked<'a, T> = Pin<Box<dyn Future<Output = ModelResult<T>> + Send + 'a>>;

/// Polls `asked` until a session of the test's database stands before the lock
/// of `table`, and asserts that it is the only one.
async fn until_read<T>(db: &DatabaseConnection, table: &'static str, asked: &mut Asked<'_, T>) {
    tokio::select! {
        _ = asked => panic!("answered while {table} was locked"),
        () = wait_for_lock_request(db, reader_of(table)) => {}
    }
    assert_eq!(lock_requests(db, reader_of(table)).await, 1, "{table}");
}

/// Polls `asked` once, after which it waits for its turn.
async fn queued<T>(asked: &mut Asked<'_, T>) {
    assert!(poll_immediate(asked).await.is_none(), "it did not wait");
}

/// The output of `answer`, which must not wait for a lock of the test.
async fn in_time<T>(answer: impl Future<Output = T>) -> T {
    timeout(time_limit(HANG), answer)
        .await
        .expect("no answer while the table was locked")
}

/// A request for the waiting drafts.
fn drafts<'a>(reads: &'a DashboardReads, cache: &'a Cache) -> Asked<'a, WaitingDrafts> {
    Box::pin(dashboard::waiting_drafts(reads, cache))
}

/// How many drafts an answer has.
fn total(answer: ModelResult<WaitingDrafts>) -> i64 {
    answer.expect("the drafts").total
}

/// The one insert of the waiting drafts.
fn drafts_once() -> Vec<(String, Option<Duration>)> {
    vec![(WAITING_DRAFTS_KEY.to_owned(), Some(CACHE_TTL))]
}

#[tokio::test]
async fn one_reads_and_everybody_who_waited_takes_what_it_stored() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        let driver = Recording::keeping();
        let cache = driver.cache();
        let lock = lock(&ctx.db, "posts").await;
        let mut first = drafts(&reads, &cache);
        until_read(&ctx.db, "posts", &mut first).await;
        let mut others: Vec<_> = (1..PEOPLE).map(|_| drafts(&reads, &cache)).collect();
        for other in &mut others {
            queued(other).await;
        }
        // One of them closes the page.
        drop(others.remove(3));
        assert_eq!(lock_requests(&ctx.db, reader_of("posts")).await, 1);
        lock.rollback().await.expect("unlock the posts");
        others.push(first);
        for answer in in_time(join_all(others)).await {
            assert_eq!(total(answer), 2);
        }
        assert_eq!(driver.inserts(), drafts_once(), "read once");
    })
    .await;
}

#[tokio::test]
async fn whoever_finds_the_section_cached_waits_for_nobody() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        let cache = Recording::keeping().cache();
        assert_eq!(total(drafts(&reads, &cache).await), 2);
        let lock = lock(&ctx.db, "activity_log").await;
        let periods =
            EditPeriods::at("2026-12-22T09:00:00Z".parse().expect("an instant")).expect("periods");
        let mut edits: Asked<'_, EditsPerUser> =
            Box::pin(dashboard::edits_per_user(&reads, &cache, periods));
        until_read(&ctx.db, "activity_log", &mut edits).await;
        // Answered at the first poll, while another request has the turn.
        let answer = poll_immediate(drafts(&reads, &cache)).await;
        assert_eq!(answer.map(total), Some(2));
        lock.rollback().await.expect("unlock the log");
        in_time(edits).await.expect("the edits");
    })
    .await;
}

#[tokio::test]
async fn a_reader_that_leaves_hands_its_turn_on() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        let driver = Recording::keeping();
        let cache = driver.cache();
        let lock = lock(&ctx.db, "posts").await;
        let mut leaves = drafts(&reads, &cache);
        until_read(&ctx.db, "posts", &mut leaves).await;
        let mut next = drafts(&reads, &cache);
        queued(&mut next).await;
        drop(leaves);
        lock.rollback().await.expect("unlock the posts");
        // Nobody stored anything, so the next one reads for itself.
        assert_eq!(total(in_time(next).await), 2);
        assert_eq!(driver.inserts(), drafts_once());
    })
    .await;
}

#[tokio::test]
async fn reloading_the_page_takes_no_second_connection() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        // A pool like production's, whose requests give up soon. The reads
        // take its timeout over, and more connections than theirs are free.
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options
            .max_connections(5)
            .connect_lazy(true)
            .acquire_timeout(time_limit(Duration::from_secs(2)));
        Box::pin(with_pool(options, |pool| async move {
            let reads = DashboardReads::beside(&pool).expect("a pool");
            // The test's harness closes these.
            ctx.shared_store.insert(reads.clone());
            let driver = Recording::keeping();
            let cache = driver.cache();
            // The first read opens the connection, for which two seconds may be
            // short on a loaded machine.
            until_answered(&reads, &null_cache()).await;
            let lock = lock(&ctx.db, "posts").await;
            let mut leaves = drafts(&reads, &cache);
            until_read(&ctx.db, "posts", &mut leaves).await;
            drop(leaves);
            for _ in 0..2 {
                // The database still works on what the first one left behind, so
                // the next one gets the turn, and no connection for it.
                let refused = in_time(drafts(&reads, &cache)).await;
                assert!(is_pool_timeout(&refused), "{refused:?}");
                assert_eq!(lock_requests(&ctx.db, reader_of("posts")).await, 1);
            }
            assert_eq!(driver.inserts(), [], "a failed read is not cached");
            lock.rollback().await.expect("unlock the posts");
            until_answered(&reads, &cache).await;
            assert_eq!(driver.inserts(), drafts_once());
        }))
        .await;
    })
    .await;
}

/// Whether `answer` is the timeout of a pool without a free connection.
fn is_pool_timeout<T>(answer: &ModelResult<T>) -> bool {
    matches!(
        answer,
        Err(ModelError::DbErr(DbErr::ConnectionAcquire(
            ConnAcquireErr::Timeout
        )))
    )
}

/// Asks for the drafts until the connection of the reads is free and opened in
/// time.
async fn until_answered(reads: &DashboardReads, cache: &Cache) {
    let deadline = Instant::now() + time_limit(HANG);
    loop {
        let answer = drafts(reads, cache).await;
        if !is_pool_timeout(&answer) {
            assert_eq!(total(answer), 2);
            return;
        }
        assert!(Instant::now() < deadline, "the connection was never free");
    }
}

#[tokio::test]
async fn a_failed_read_is_an_error_for_its_own_request_alone() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        let driver = Recording::keeping();
        let cache = driver.cache();
        let lock = lock(&ctx.db, "posts").await;
        let mut first = drafts(&reads, &cache);
        until_read(&ctx.db, "posts", &mut first).await;
        let mut others: Vec<_> = (0..2).map(|_| drafts(&reads, &cache)).collect();
        for other in &mut others {
            queued(other).await;
        }
        // The database ends the statement of the first one with an error.
        write(
            &ctx.db,
            "SELECT pg_cancel_backend(pid) FROM pg_locks \
             WHERE NOT granted AND relation = 'posts'::regclass",
        )
        .await;
        let failed = in_time(first).await;
        assert!(
            matches!(failed, Err(ModelError::DbErr(DbErr::Query(_)))),
            "{failed:?}"
        );
        // The second one has the turn now and reads for itself.
        until_read(&ctx.db, "posts", &mut others[0]).await;
        lock.rollback().await.expect("unlock the posts");
        for answer in in_time(join_all(others)).await {
            assert_eq!(total(answer), 2);
        }
        assert_eq!(driver.inserts(), drafts_once());
    })
    .await;
}

#[tokio::test]
async fn without_a_cache_each_reads_for_itself_one_after_the_other() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        // The `Null` cache; one that keeps nothing and counts the reads; and one
        // that fails.
        let (forgets, fails) = (Recording::default(), Recording::failing());
        for (cache, driver) in [
            (null_cache(), None),
            (forgets.cache(), Some(&forgets)),
            (fails.cache(), Some(&fails)),
        ] {
            let lock = lock(&ctx.db, "posts").await;
            let mut first = drafts(&reads, &cache);
            until_read(&ctx.db, "posts", &mut first).await;
            let mut others: Vec<_> = (0..2).map(|_| drafts(&reads, &cache)).collect();
            for other in &mut others {
                queued(other).await;
            }
            lock.rollback().await.expect("unlock the posts");
            others.push(first);
            for answer in in_time(join_all(others)).await {
                assert_eq!(total(answer), 2);
            }
            if let Some(driver) = driver {
                assert_eq!(driver.inserts(), vec![drafts_once(); 3].concat());
            }
        }
    })
    .await;
}

#[tokio::test]
async fn whoever_waited_gets_the_figures_of_its_own_day() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        let driver = Recording::keeping();
        let cache = driver.cache();
        // The last second of 27 December in Budapest and the first of the 28th:
        // the reads of the 21st are of the last 7 days on the 27th only.
        let days = ["2026-12-27T22:59:59Z", "2026-12-27T23:00:00Z"]
            .map(|now| ReadPeriods::at(now.parse().expect("an instant")).expect("the periods"));
        let ask = |periods| -> Asked<'_, MostRead> {
            Box::pin(dashboard::most_read_posts(&reads, &cache, periods))
        };
        let lock = lock(&ctx.db, "public_read_counts").await;
        let mut first = ask(days[0]);
        until_read(&ctx.db, "public_read_counts", &mut first).await;
        let mut next = ask(days[1]);
        queued(&mut next).await;
        lock.rollback().await.expect("unlock the counts");
        let answers = in_time(join_all([first, next])).await;
        let posts: Vec<_> = answers
            .into_iter()
            .map(|answer| answer.expect("the posts").short.len())
            .collect();
        assert_eq!(posts, [1, 0]);
        let keys = days.map(|day| (day.cache_key(Resource::Post), Some(CACHE_TTL)));
        assert_eq!(driver.inserts(), keys);
    })
    .await;
}
