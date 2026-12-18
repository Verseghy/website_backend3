//! backend3 starts and stays ready on a read-only database, as the reverse
//! move of the cut-over needs (ADR 0003, "What must be true";
//! `docs/design/cutover.md` §9.2), although Loco's set-up of the job queue
//! writes at every start (`src/workers/read_only_queue.rs`).

use std::time::Duration;

use axum::http::StatusCode;
use backend3::{
    app::App,
    models::job_queue::{JobsByStatus, jobs_by_status, refuses_writes},
};
use loco_rs::{
    app::{AppContext, Hooks},
    bgworker::pg::initialize_database,
    boot::{BootResult, StartMode},
    config::{Config, QueueConfig, WorkerMode},
    environment::Environment,
};
use sea_orm::ConnectionTrait;

use crate::support::{
    child_database_url, enqueue_job, load_committed_config, test_server,
    wait_for_children_to_disconnect, with_app,
};

/// A limit that a healthy query never reaches.
const GENEROUS: Duration = Duration::from_secs(30);

/// How long the worker runs on the read-only database. Its first poll comes
/// at once, and a worker that crashed would end before this.
const WORKER_RUN: Duration = Duration::from_secs(1);

/// The test's configuration with production's way to run jobs: the Postgres
/// queue of config/development.yaml, which `config_files.rs` keeps like
/// production's, and no migration at boot.
///
/// - `ctx`: the test's context; the server uses its database.
fn production_like(ctx: &AppContext) -> Config {
    let mut config = ctx.config.clone();
    config.database.uri = child_database_url(ctx);
    config.database.auto_migrate = false;
    config.workers.mode = WorkerMode::BackgroundQueue;
    config.queue = load_committed_config(&Environment::Development).queue;
    let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
        panic!("a Postgres queue, got {:?}", config.queue);
    };
    queue.uri.clone_from(&config.database.uri);
    config
}

/// Boots the application as `backend3-cli start` does.
///
/// - `ctx`: the test's context; the server uses its database.
/// - `mode`: the server alone or with its worker.
async fn start(ctx: &AppContext, mode: StartMode) -> BootResult {
    App::boot(mode, &Environment::Test, production_like(ctx))
        .await
        .expect("the application starts")
}

/// Closes the main pool of `server` and drops the rest.
async fn stop(server: BootResult) {
    server
        .app_context
        .db
        .close_by_ref()
        .await
        .expect("close the pool");
}

#[tokio::test]
async fn backend3_starts_and_stays_ready_on_a_read_only_database() {
    with_app(|_router, ctx| async move {
        // The last start before the reverse move sets the queue's table up.
        // Without a worker: a registered worker holds the context, and so the
        // pool of Loco's queue, which nothing here can close. That pool would
        // keep reconnecting, and a connection that is half open when
        // `with_app` blocks the thread to drop the database makes PostgreSQL
        // hold every DROP DATABASE of the server for a minute.
        let writable = start(&ctx, StartMode::ServerOnly).await;
        assert!(
            !refuses_writes(&writable.app_context.db)
                .await
                .expect("query")
        );
        stop(writable).await;
        enqueue_job(&ctx, -60).await;

        // Only new connections get the setting, so `ctx` can still write.
        ctx.db
            .execute_unprepared(
                "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET \
                 default_transaction_read_only = on', current_database()); END $$",
            )
            .await
            .expect("make the database read-only");
        let server = start(&ctx, StartMode::ServerAndWorker).await;
        let db = &server.app_context.db;
        assert!(refuses_writes(db).await.expect("query"));
        // Why the start needs a queue of its own. When this passes after a
        // Loco update, `workers::read_only_queue` can go.
        let refused = initialize_database(db.get_postgres_connection_pool())
            .await
            .expect_err("Loco's own set-up writes");
        assert!(
            refused.to_string().contains("read-only transaction"),
            "{refused}"
        );

        let router = server.router.clone().expect("a router");
        let readiness = test_server(router).get("/_readiness").await;
        assert_eq!(readiness.status_code(), StatusCode::OK);

        // The worker keeps polling and takes no job.
        let queue = server.app_context.queue_provider.clone().expect("a queue");
        let run = tokio::time::timeout(WORKER_RUN, queue.run(Vec::new())).await;
        assert!(run.is_err(), "the worker ended: {run:?}");
        queue.shutdown().expect("stop the worker");
        let jobs = jobs_by_status(db, GENEROUS).await.expect("the queue");
        assert!(
            matches!(&jobs[..], [JobsByStatus { status, jobs: 1, .. }] if status == "queued"),
            "{jobs:?}"
        );

        stop(server).await;
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}
