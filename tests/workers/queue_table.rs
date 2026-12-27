//! `workers::queue_table::set_up_queue_table`: the set-up of Loco's job
//! queue table that `backend3-cli` runs after `db migrate` (ADR 0075), and
//! its bounded wait for a lock (ADR 0076), with the bound that its own
//! configuration sets (`set_up_as_configured`). `tests/cli/queue_table.rs`
//! runs that command through the built binary.
//!
//! `config/test.yaml` runs jobs inline and has no queue, so the test's
//! database has no `pg_loco_queue` until a test sets it up. Each test gives
//! the set-up a copy of the test's configuration with production's way to
//! run jobs where it needs one ([`with_queue`]); the queue's connections are
//! tagged, so that the test can wait for them to end before `with_app` drops
//! the database. The tests of the bound hold a lock on the table in a
//! session of their own, as an open transaction that read the table or a
//! `pg_dump` holds it, and watch `pg_locks` to act while the set-up waits.
//! Each watch races the set-up or the read that it waits for. One that ends
//! before it is seen waiting was too fast for a busy machine, and the test
//! then stages that again (`crate::support::staged`).

use std::time::{Duration, Instant};

use backend3::{
    domain::queue_setup::SetupLockTimeout,
    settings::Settings,
    workers::queue_table::{QueueTable, set_up_as_configured, set_up_queue_table},
};
use loco_rs::{
    app::AppContext,
    bgworker::pg::initialize_database,
    config::{Config, QueueConfig, WorkerMode},
    environment::Environment,
};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::support::{
    LockRequest, child_database_url, enqueue_job, load_committed_config, queue_jobs,
    queue_table_shape,
    staged::{TooLate, stage},
    time_limit, wait_for_children_to_disconnect, wait_for_lock_request, with_app,
};

/// What a set-up may take beyond its bound on a loaded machine: a connection
/// of its own, Loco's catalogue reads and the rollback.
const SLACK: Duration = Duration::from_secs(10);

/// How long an answer may take on CI's runners once the set-up has given up
/// on its lock: the end of its statement, the lock passed on to the next
/// session in the queue, and the reply. A wait that began before a test saw
/// it ends within the bound and this.
const ANSWER: Duration = Duration::from_secs(1);

/// A bound that no committed configuration has, in milliseconds: longer than
/// theirs, so that a set-up that waited the committed bound instead gives up
/// too early.
const OWN_BOUND_MS: u64 = 5000;

/// The start of the error of a set-up that gave up on a lock, at the
/// committed bound of config/test.yaml.
const GAVE_UP: &str =
    "the set-up waited 2000 ms (settings.job_queue.setup_lock_timeout_ms) for a lock in vain";

/// The test's configuration with production's way to run jobs: the
/// Postgres queue of config/development.yaml, which `config_files.rs` keeps
/// like production's, on the test's own database.
///
/// - `ctx`: the test's context.
fn with_queue(ctx: &AppContext) -> Config {
    let mut config = ctx.config.clone();
    config.workers.mode = WorkerMode::BackgroundQueue;
    config.queue = load_committed_config(&Environment::Development).queue;
    let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
        panic!("a Postgres queue, got {:?}", config.queue);
    };
    queue.uri = child_database_url(ctx);
    config
}

/// The bound of config/test.yaml, which `db migrate` would give the set-up:
/// 2000 ms, as in every committed configuration.
///
/// - `ctx`: the test's context.
fn committed_bound(ctx: &AppContext) -> SetupLockTimeout {
    Settings::from_section(ctx.config.settings.as_ref())
        .expect("the test's settings")
        .job_queue
        .setup_lock_timeout_ms
}

/// Writes `value` into `settings.job_queue.setup_lock_timeout_ms` of
/// `config`, as a configuration file would set it.
///
/// - `config`: the configuration to change.
/// - `value`: the value of the key, checked only when the set-up reads it.
fn set_bound(config: &mut Config, value: Value) {
    config.settings.as_mut().expect("a settings section")["job_queue"]["setup_lock_timeout_ms"] =
        value;
}

/// A connection of its own to the test's database, tagged like the
/// set-up's, so that [`wait_for_children_to_disconnect`] waits for it too.
///
/// - `ctx`: the test's context.
async fn connect(ctx: &AppContext) -> DatabaseConnection {
    sea_orm::Database::connect(child_database_url(ctx))
        .await
        .expect("connect to the test's database")
}

/// Asserts that a set-up waited at least its bound for a lock, gave up, and
/// said so.
///
/// - `outcome`: what [`set_up_queue_table`] returned.
/// - `took`: how long it ran.
/// - `bound`: the bound that it was given, [`committed_bound`].
fn assert_gave_up(outcome: loco_rs::Result<QueueTable>, took: Duration, bound: SetupLockTimeout) {
    let message = outcome
        .expect_err("the held lock makes the set-up give up")
        .to_string();
    assert!(took >= bound.duration(), "{took:?}");
    assert!(message.starts_with(GAVE_UP), "{message}");
    for part in [
        "canceling statement due to lock timeout",
        "It takes an ACCESS EXCLUSIVE lock on pg_loco_queue, after the advisory lock",
        "a pg_dump of the database",
        "pg_locks and pg_stat_activity show the session",
        "(ADR 0076)",
        "its transaction rolled back, and the table is as it was",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
}

#[tokio::test]
async fn sets_up_the_table_that_a_start_finds_complete() {
    with_app(|_router, ctx| async move {
        assert_eq!(queue_table_shape(&ctx.db).await, Vec::<String>::new());

        let outcome = set_up_queue_table(&with_queue(&ctx), committed_bound(&ctx))
            .await
            .expect("the set-up");
        assert_eq!(outcome, QueueTable::SetUp);
        let shape = queue_table_shape(&ctx.db).await;
        for fact in [
            "column id character varying NO ",
            "column status character varying NO 'queued'::character varying",
            "constraint pg_loco_queue_pkey PRIMARY KEY (id)",
        ] {
            assert!(shape.iter().any(|line| line == fact), "{fact}: {shape:#?}");
        }
        for index in [
            "pg_loco_queue_unique_queued",
            "pg_loco_queue_dequeue",
            "pg_loco_queue_status_updated_at",
        ] {
            assert!(
                shape
                    .iter()
                    .any(|line| line.starts_with("index CREATE") && line.contains(index)),
                "{index}: {shape:#?}"
            );
        }

        // A start runs Loco's set-up on the same table and finds nothing to
        // add, because it is the same set-up.
        initialize_database(ctx.db.get_postgres_connection_pool())
            .await
            .expect("a start's set-up");
        assert_eq!(queue_table_shape(&ctx.db).await, shape);
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn a_second_set_up_changes_nothing_and_never_empties_the_queue() {
    with_app(|_router, ctx| async move {
        let mut config = with_queue(&ctx);
        set_up_queue_table(&config, committed_bound(&ctx))
            .await
            .expect("the first set-up");
        let shape = queue_table_shape(&ctx.db).await;
        enqueue_job(&ctx, -60).await;
        enqueue_job(&ctx, 60).await;
        let jobs = queue_jobs(&ctx.db).await;
        assert_eq!(jobs.len(), 2, "{jobs:?}");

        // A start would empty the queue with this flag; the set-up never does.
        let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
            unreachable!("with_queue gives a Postgres queue");
        };
        queue.dangerously_flush = true;
        let outcome = set_up_queue_table(&config, committed_bound(&ctx))
            .await
            .expect("the second set-up");
        assert_eq!(outcome, QueueTable::SetUp);
        assert_eq!(queue_table_shape(&ctx.db).await, shape);
        assert_eq!(queue_jobs(&ctx.db).await, jobs);
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn a_configuration_that_runs_no_queue_sets_up_nothing() {
    with_app(|_router, ctx| async move {
        // config/test.yaml: jobs inline, no queue section.
        assert_eq!(
            set_up_queue_table(&ctx.config, committed_bound(&ctx))
                .await
                .expect("no set-up"),
            QueueTable::NoQueue
        );
        // A queue section without `BackgroundQueue` is no queue either: a
        // start builds none from it.
        let mut config = with_queue(&ctx);
        config.workers.mode = WorkerMode::ForegroundBlocking;
        assert_eq!(
            set_up_queue_table(&config, committed_bound(&ctx))
                .await
                .expect("no set-up"),
            QueueTable::NoQueue
        );
        assert_eq!(queue_table_shape(&ctx.db).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn background_queue_without_a_queue_section_is_loco_s_error() {
    with_app(|_router, ctx| async move {
        let mut config = ctx.config.clone();
        config.workers.mode = WorkerMode::BackgroundQueue;
        let error = set_up_queue_table(&config, committed_bound(&ctx))
            .await
            .expect_err("no queue to set up");
        assert!(
            error
                .to_string()
                .contains("workers.mode is BackgroundQueue but no `queue` configuration"),
            "{error}"
        );
        assert_eq!(queue_table_shape(&ctx.db).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn a_read_only_database_refuses_the_set_up() {
    with_app(|_router, ctx| async move {
        // Only new connections get the setting, so `ctx` can still read.
        ctx.db
            .execute_unprepared(
                "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET \
                 default_transaction_read_only = on', current_database()); END $$",
            )
            .await
            .expect("make the database read-only");
        let error = set_up_queue_table(&with_queue(&ctx), committed_bound(&ctx))
            .await
            .expect_err("a read-only database takes no table");
        assert!(
            error.to_string().contains("read-only transaction"),
            "{error}"
        );
        assert_eq!(queue_table_shape(&ctx.db).await, Vec::<String>::new());
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

/// Runs the set-up while another session holds the table, and lets a reader
/// ask for the table while the set-up waits for it, as Loco's readiness ping
/// does (`SELECT id from pg_loco_queue LIMIT 1`). PostgreSQL queues the reader
/// behind the set-up's request, and lets it through once the set-up has given
/// up, while the other session still holds the table.
///
/// Asserts what holds however late the reader comes in: the set-up waits at
/// least its bound, gives up and says why, and the reader reads, for which it
/// would wait as long as the holder without the bound.
///
/// - `ctx`: the test's context, whose queue table a session holds.
/// - `config`: the configuration of the set-up ([`with_queue`]).
///
/// Returns [`TooLate`] when the set-up had given up before the reader was seen
/// waiting behind it, or when one of the two waited longer than the bound and
/// an [`ANSWER`], or the reader longer than an [`ANSWER`] after the set-up had
/// given up.
async fn set_up_with_a_reader_behind(ctx: &AppContext, config: &Config) -> Result<(), TooLate> {
    let bound = committed_bound(ctx);
    // Each future notes when it ended, so that the reader's end can be
    // compared with the set-up's.
    let started = Instant::now();
    let mut set_up = Box::pin(async {
        let outcome = set_up_queue_table(config, bound).await;
        (outcome, Instant::now())
    });
    tokio::select! {
        () = wait_for_lock_request(&ctx.db, LockRequest::QueueTable("AccessExclusiveLock")) => {}
        (outcome, ended) = &mut set_up => {
            assert_gave_up(outcome, ended.duration_since(started), bound);
            return Err(TooLate("the set-up gave up before it was seen waiting".to_owned()));
        }
    }
    let asked = Instant::now();

    let reader = async {
        let mut read = Box::pin(async {
            let read = ctx
                .db
                .execute_unprepared("SELECT id FROM pg_loco_queue LIMIT 1")
                .await;
            (read, Instant::now())
        });
        let too_early = tokio::select! {
            () = wait_for_lock_request(&ctx.db, LockRequest::QueueTable("AccessShareLock")) => None,
            answer = &mut read => Some(answer),
        };
        match too_early {
            Some(answer) => (false, answer),
            None => (true, read.await),
        }
    };
    // Without its bound, the set-up would wait as long as the holder, and the
    // reader with it: the limit turns that into a failure.
    let ((outcome, set_up_ended), (queued, (read, read_ended))) =
        timeout(time_limit(bound.duration() + SLACK), async {
            tokio::join!(set_up, reader)
        })
        .await
        .expect("the set-up gives up within its bound, and the reader reads");
    assert_gave_up(outcome, set_up_ended.duration_since(started), bound);
    read.expect("the read");

    if !queued {
        return Err(TooLate(
            "the set-up gave up before the reader was seen waiting behind it".to_owned(),
        ));
    }
    // Both waits began before `asked`, the reader's behind the set-up's, so
    // each ends within the bound after it, give or take the moment that the
    // answer takes, and the reader's a moment after the set-up's.
    for (who, waited, limit) in [
        (
            "the set-up waited",
            set_up_ended.duration_since(asked),
            bound.duration(),
        ),
        (
            "the reader waited",
            read_ended.duration_since(asked),
            bound.duration(),
        ),
        (
            "after the set-up had given up, the reader waited",
            read_ended.saturating_duration_since(set_up_ended),
            Duration::ZERO,
        ),
    ] {
        if waited > limit + time_limit(ANSWER) {
            return Err(TooLate(format!("{who} {waited:?}")));
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_held_table_makes_the_set_up_give_up_and_lets_its_readers_through_at_its_bound() {
    with_app(|_router, ctx| async move {
        let config = with_queue(&ctx);
        let bound = committed_bound(&ctx);
        set_up_queue_table(&config, bound)
            .await
            .expect("the first set-up");
        enqueue_job(&ctx, 60).await;
        let shape = queue_table_shape(&ctx.db).await;
        let jobs = queue_jobs(&ctx.db).await;

        // A session that read the table and keeps its transaction open, as a
        // long read or a pg_dump does: its ACCESS SHARE lock lasts until it
        // ends, which is after every set-up and reader that the test stages.
        let holder = connect(&ctx).await;
        let held = holder.begin().await.expect("begin");
        held.execute_unprepared("SELECT count(*) FROM pg_loco_queue")
            .await
            .expect("read the table");

        stage(async || {
            let outcome = set_up_with_a_reader_behind(&ctx, &config).await;
            assert_eq!(queue_table_shape(&ctx.db).await, shape);
            assert_eq!(queue_jobs(&ctx.db).await, jobs);
            outcome
        })
        .await;

        // Once the holder has ended, the next set-up goes through and finds
        // nothing to change.
        held.rollback().await.expect("end the holder's transaction");
        holder.close().await.expect("close the holder");
        assert_eq!(
            set_up_queue_table(&config, bound).await.expect("the retry"),
            QueueTable::SetUp
        );
        assert_eq!(queue_table_shape(&ctx.db).await, shape);
        assert_eq!(queue_jobs(&ctx.db).await, jobs);
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

/// Runs the set-up while another process's set-up holds the advisory lock
/// that keeps two of them apart, and waits for the table meanwhile.
///
/// Asserts what holds however late the test sees it: the set-up waits at
/// least its bound, gives up and says why, while the other one goes on
/// waiting.
///
/// - `ctx`: the test's context, on whose database the other set-up waits.
/// - `config`: the configuration of the set-up ([`with_queue`]).
///
/// Returns [`TooLate`] when the set-up had given up before it was seen
/// waiting for the advisory lock, or when it waited longer than the bound and
/// an [`ANSWER`].
async fn set_up_behind_another(ctx: &AppContext, config: &Config) -> Result<(), TooLate> {
    let bound = committed_bound(ctx);
    let started = Instant::now();
    let mut ours = Box::pin(async {
        let outcome = set_up_queue_table(config, bound).await;
        (outcome, Instant::now())
    });
    tokio::select! {
        () = wait_for_lock_request(&ctx.db, LockRequest::Advisory) => {}
        (outcome, ended) = &mut ours => {
            assert_gave_up(outcome, ended.duration_since(started), bound);
            return Err(TooLate(
                "our set-up gave up before it was seen waiting for the advisory lock".to_owned(),
            ));
        }
    }
    let seen = Instant::now();
    // Without its bound on this lock too, the set-up would wait as long as
    // the other one.
    let (outcome, ended) = timeout(time_limit(bound.duration() + SLACK), ours)
        .await
        .expect("the set-up gives up on the advisory lock within its bound");
    assert_gave_up(outcome, ended.duration_since(started), bound);
    // Its wait for the advisory lock began before `seen`.
    let waited = ended.duration_since(seen);
    if waited > bound.duration() + time_limit(ANSWER) {
        return Err(TooLate(format!("our set-up waited {waited:?}")));
    }
    Ok(())
}

#[tokio::test]
async fn a_set_up_behind_another_process_s_set_up_gives_up_on_the_advisory_lock() {
    with_app(|_router, ctx| async move {
        let config = with_queue(&ctx);
        set_up_queue_table(&config, committed_bound(&ctx))
            .await
            .expect("the first set-up");
        let shape = queue_table_shape(&ctx.db).await;

        let holder = connect(&ctx).await;
        let held = holder.begin().await.expect("begin");
        held.execute_unprepared("SELECT count(*) FROM pg_loco_queue")
            .await
            .expect("read the table");

        // A starting process's set-up: Loco's own, without a bound, on a
        // pool of its own. It takes the advisory lock and then waits for the
        // table, which the holder keeps.
        let starting = connect(&ctx).await;
        let mut start = Box::pin(initialize_database(
            starting.get_postgres_connection_pool(),
        ));
        tokio::select! {
            () = wait_for_lock_request(&ctx.db, LockRequest::QueueTable("AccessExclusiveLock")) => {}
            result = &mut start => panic!(
                "the start's set-up ended before it was seen waiting for the table: {result:?}"
            ),
        }

        // Ours then waits for the advisory lock that the start's set-up
        // holds, and gives up on it, as often as the test stages it.
        tokio::select! {
            () = stage(async || set_up_behind_another(&ctx, &config).await) => {}
            result = &mut start => panic!(
                "the start's set-up ended while the holder still held the table: {result:?}"
            ),
        }

        // Then the holder ends, and the start's set-up goes on.
        held.rollback().await.expect("end the holder's transaction");
        timeout(time_limit(SLACK), start)
            .await
            .expect("the start's set-up ends once the holder has")
            .expect("the start's set-up");
        assert_eq!(queue_table_shape(&ctx.db).await, shape);

        starting.close().await.expect("close the start's pool");
        holder.close().await.expect("close the holder");
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn the_set_up_after_db_migrate_waits_the_bound_of_its_own_configuration() {
    with_app(|_router, ctx| async move {
        let mut config = with_queue(&ctx);
        assert_eq!(
            set_up_as_configured(&config)
                .await
                .expect("the first set-up"),
            QueueTable::SetUp
        );
        let shape = queue_table_shape(&ctx.db).await;

        let holder = connect(&ctx).await;
        let held = holder.begin().await.expect("begin");
        held.execute_unprepared("SELECT count(*) FROM pg_loco_queue")
            .await
            .expect("read the table");

        // A bound that no committed configuration has, and longer than
        // theirs: a set-up that took its bound from anywhere else would give
        // up too early, or name another bound.
        let own_bound = Duration::from_millis(OWN_BOUND_MS);
        set_bound(&mut config, json!(OWN_BOUND_MS));
        let started = Instant::now();
        let error = timeout(time_limit(own_bound + SLACK), set_up_as_configured(&config))
            .await
            .expect("the set-up gives up within its bound")
            .expect_err("the held table makes the set-up give up");
        let took = started.elapsed();
        let message = error.to_string();
        assert!(
            message.starts_with(
                "the set-up waited 5000 ms (settings.job_queue.setup_lock_timeout_ms) for a \
                 lock in vain"
            ),
            "{message}"
        );
        assert!(took >= own_bound, "{took:?}");

        // A bound that PostgreSQL would read as none is refused, naming
        // the key.
        set_bound(&mut config, json!(0));
        let message = set_up_as_configured(&config)
            .await
            .expect_err("no bound, no set-up")
            .to_string();
        assert!(
            message.contains(
                "invalid configuration at `settings.job_queue.setup_lock_timeout_ms`: is 0; set \
                 a whole number of milliseconds from 100 to 10000"
            ),
            "{message}"
        );
        assert_eq!(queue_table_shape(&ctx.db).await, shape);

        held.rollback().await.expect("end the holder's transaction");
        holder.close().await.expect("close the holder");
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn a_queue_uri_that_is_no_url_is_refused_without_its_text() {
    with_app(|_router, ctx| async move {
        let mut config = with_queue(&ctx);
        let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
            unreachable!("with_queue gives a Postgres queue");
        };
        "postgres://loco:invented-secret@[::1/backend3_test".clone_into(&mut queue.uri);
        let error = set_up_queue_table(&config, committed_bound(&ctx))
            .await
            .expect_err("no URL, no queue");
        let message = error.to_string();
        assert!(
            message.contains("the job queue's URI (queue.uri) is not a URL"),
            "{message}"
        );
        assert!(!message.contains("invented-secret"), "{message}");
        assert_eq!(queue_table_shape(&ctx.db).await, Vec::<String>::new());
    })
    .await;
}
