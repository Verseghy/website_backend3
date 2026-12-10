//! `workers::queue_table::set_up_queue_table`: the set-up of Loco's job
//! queue table that `backend3-cli` runs after `db migrate` (ADR 0075).
//! `tests/cli/queue_table.rs` runs that command through the built binary.
//!
//! `config/test.yaml` runs jobs inline and has no queue, so the test's
//! database has no `pg_loco_queue` until a test sets it up. Each test gives
//! the set-up a copy of the test's configuration with production's way to
//! run jobs where it needs one ([`with_queue`]); the queue's connections are
//! tagged, so that the test can wait for them to end before `with_app` drops
//! the database.

use backend3::workers::queue_table::{QueueTable, set_up_queue_table};
use loco_rs::{
    app::AppContext,
    bgworker::pg::initialize_database,
    config::{Config, QueueConfig, WorkerMode},
    environment::Environment,
};
use sea_orm::ConnectionTrait;

use crate::support::{
    child_database_url, enqueue_job, load_committed_config, queue_jobs, queue_table_shape,
    wait_for_children_to_disconnect, with_app,
};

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

#[tokio::test]
async fn sets_up_the_table_that_a_start_finds_complete() {
    with_app(|_router, ctx| async move {
        assert_eq!(queue_table_shape(&ctx.db).await, Vec::<String>::new());

        let outcome = set_up_queue_table(&with_queue(&ctx))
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
        set_up_queue_table(&config).await.expect("the first set-up");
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
        let outcome = set_up_queue_table(&config)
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
            set_up_queue_table(&ctx.config).await.expect("no set-up"),
            QueueTable::NoQueue
        );
        // A queue section without `BackgroundQueue` is no queue either: a
        // start builds none from it.
        let mut config = with_queue(&ctx);
        config.workers.mode = WorkerMode::ForegroundBlocking;
        assert_eq!(
            set_up_queue_table(&config).await.expect("no set-up"),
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
        let error = set_up_queue_table(&config)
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
        let error = set_up_queue_table(&with_queue(&ctx))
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
