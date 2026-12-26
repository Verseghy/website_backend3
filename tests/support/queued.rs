//! Jobs as production's queue stores them, for the tests that run under
//! `config/test.yaml`'s `ForegroundBlocking` (ADR 0016 §3).
//!
//! The test configuration runs every job inline, so a test sees the job's
//! work but never the job itself. [`queued_context`] gives a copy of the
//! test's context in production's mode, `BackgroundQueue`, with a Postgres
//! queue on the test's own database and no worker, so that the jobs it
//! enqueues stay in `pg_loco_queue`, where [`queued_jobs`] reads them. The
//! database needs the queue table first (`super::create_queue_table`). The
//! tests of the `DeleteOwnedFiles` and `GenerateSitemap` workers, of the
//! content changes that queue the second, and of the tasks that queue a job,
//! `orphan_sweep`, `enqueue_media_trash_purge`, `enqueue_sitemap` and
//! `enqueue_media_storage_scan`, use them.

use std::sync::Arc;

use loco_rs::{
    app::AppContext,
    bgworker::{
        Queue,
        pg::{JobRegistry, PgQueue, RunOpts},
    },
    config::WorkerMode,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement};

/// A copy of `ctx` in production's mode, `BackgroundQueue`, with a Postgres
/// queue on the test's own pool, which `with_app` closes. No worker runs
/// its jobs, so they stay in `pg_loco_queue` as a request or a task leaves
/// them. The copy shares the shared store, so the handles that the test put
/// there hold for it too.
///
/// - `ctx`: the test's context, whose database holds the queue table
///   (`super::create_queue_table`).
pub fn queued_context(ctx: &AppContext) -> AppContext {
    let mut queued = ctx.clone();
    queued.config.workers.mode = WorkerMode::BackgroundQueue;
    #[allow(
        clippy::default_trait_access,
        reason = "the token is tokio-util's CancellationToken, a crate backend3 does not \
                  depend on, so its type is not named here"
    )]
    let queue = PgQueue {
        pool: ctx.db.get_postgres_connection_pool().clone(),
        registry: Arc::new(tokio::sync::Mutex::new(JobRegistry::new())),
        run_opts: RunOpts {
            num_workers: 1,
            poll_interval_sec: 5,
            reaper: None,
            retention: None,
        },
        token: Default::default(),
    };
    queued.queue_provider = Some(Arc::new(Queue::from_provider(Arc::new(queue))));
    queued
}

/// The jobs in `pg_loco_queue`, as `(name, status, task_data)`, the one
/// with the most paths first (`task_data -> 'paths'`, the shape of a
/// `DeleteOwnedFiles` job), then by creation time and id, so that two reads
/// give the same order. The jobs of one batch share a creation time and
/// have random ids, so a test compares them as a set beyond their sizes.
///
/// - `ctx`: the test's context.
pub async fn queued_jobs(ctx: &AppContext) -> Vec<(String, String, serde_json::Value)> {
    let rows = ctx
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT name, status, task_data FROM pg_loco_queue \
             ORDER BY jsonb_array_length(task_data -> 'paths') DESC, created_at, id"
                .to_owned(),
        ))
        .await
        .expect("the queue");
    rows.iter()
        .map(|row| {
            (
                row.try_get("", "name").expect("name"),
                row.try_get("", "status").expect("status"),
                row.try_get("", "task_data").expect("task_data"),
            )
        })
        .collect()
}
