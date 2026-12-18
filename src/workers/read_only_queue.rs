//! The job queue of a server that starts on a read-only database.
//!
//! The reverse move of the cut-over makes the database read-only and restarts
//! backend3, which must boot and answer `/_readiness` there, while its queue
//! worker logs the refused writes and backs off (ADR 0003 §8 and "What must
//! be true", `docs/design/cutover.md` §9.2). Since loco-rs 1.3.0 the set-up of
//! the Postgres queue runs `ALTER TABLE pg_loco_queue ADD COLUMN IF NOT
//! EXISTS` at every server start (`src/bgworker/pg.rs`,
//! `initialize_database`). PostgreSQL refuses that in a read-only transaction
//! even when it would change nothing, and the start would end there.
//!
//! So [`install`], which `App::after_context` runs, gives such a server
//! [`ReadOnlyQueue`]: Loco's own queue without the set-up. `App::boot` cannot
//! do it, because `backend3-cli start` calls Loco's `create_app` itself
//! (`src/cli.rs`). `tests/boot/read_only_database.rs` starts the application
//! on a read-only database.

use std::sync::Arc;

use async_trait::async_trait;
use loco_rs::{
    Error, Result,
    app::AppContext,
    bgworker::{
        Job, JobHandler, JobId, JobStatus, Queue, QueueProvider, RetryPolicy,
        pg::{JobRegistry, PgQueue, RunOpts},
    },
    config::QueueConfig,
};
use serde_json::Value;

use crate::models::job_queue;

/// Loco's Postgres queue, whose [`setup`](QueueProvider::setup) leaves the
/// table as the last start on the writable database left it. Everything else
/// is Loco's: PostgreSQL refuses each write, and the worker logs that and
/// waits for its next poll.
struct ReadOnlyQueue(PgQueue);

#[async_trait]
impl QueueProvider for ReadOnlyQueue {
    async fn setup(&self) -> Result<()> {
        tracing::warn!(
            "the database is read-only: the job queue's table stays as it is, and no job runs \
             until the database takes writes again"
        );
        Ok(())
    }

    async fn enqueue(
        &self,
        class: String,
        queue: Option<String>,
        args: Value,
        tags: Option<Vec<String>>,
        priority: Option<i32>,
    ) -> Result<Option<String>> {
        self.0.enqueue(class, queue, args, tags, priority).await
    }

    async fn enqueue_batch(
        &self,
        class: String,
        queue: Option<String>,
        jobs: Vec<(Value, Option<i32>)>,
        tags: Option<Vec<String>>,
    ) -> Result<Vec<JobId>> {
        self.0.enqueue_batch(class, queue, jobs, tags).await
    }

    async fn enqueue_unique(
        &self,
        class: String,
        queue: Option<String>,
        args: Value,
        tags: Option<Vec<String>>,
        priority: Option<i32>,
        key: String,
    ) -> Result<Option<String>> {
        self.0
            .enqueue_unique(class, queue, args, tags, priority, key)
            .await
    }

    async fn register_handler(&self, name: String, handler: JobHandler) -> Result<()> {
        self.0.register_handler(name, handler).await
    }

    async fn set_retry_policy(&self, name: String, policy: RetryPolicy) -> Result<()> {
        self.0.set_retry_policy(name, policy).await
    }

    async fn run(&self, tags: Vec<String>) -> Result<()> {
        self.0.run(tags).await
    }

    async fn clear(&self) -> Result<()> {
        self.0.clear().await
    }

    async fn ping(&self) -> Result<()> {
        self.0.ping().await
    }

    async fn get_jobs(
        &self,
        status: Option<&Vec<JobStatus>>,
        age_days: Option<i64>,
    ) -> Result<Vec<Job>> {
        self.0.get_jobs(status, age_days).await
    }

    async fn cancel_jobs_by_name(&self, name: &str) -> Result<()> {
        self.0.cancel_jobs_by_name(name).await
    }

    async fn clear_by_status(&self, status: Vec<JobStatus>) -> Result<()> {
        self.0.clear_by_status(status).await
    }

    async fn clear_jobs_older_than(
        &self,
        age_days: i64,
        status: Option<&Vec<JobStatus>>,
    ) -> Result<()> {
        self.0.clear_jobs_older_than(age_days, status).await
    }

    async fn requeue(&self, age_minutes: &i64) -> Result<()> {
        self.0.requeue(age_minutes).await
    }

    async fn retry_failed(&self, id: Option<&str>) -> Result<u64> {
        self.0.retry_failed(id).await
    }

    fn describe(&self) -> String {
        self.0.describe()
    }

    fn shutdown(&self) -> Result<()> {
        self.0.shutdown()
    }
}

/// Replaces the context's Postgres queue with a [`ReadOnlyQueue`] when the
/// database is read-only, and returns the context unchanged otherwise, also
/// when it has no queue.
///
/// The replacement takes its connections from the main pool, because Loco
/// keeps the queue's own pool to itself. Both connect to the same
/// `DATABASE_URL` (ADR 0016 §3), so the main pool also knows whether the
/// queue's writes would be refused.
///
/// - `ctx`: the context that Loco has just built.
///
/// # Errors
///
/// When the database does not answer whether it is read-only.
pub async fn install(mut ctx: AppContext) -> Result<AppContext> {
    if ctx.queue_provider.is_none() {
        return Ok(ctx);
    }
    let Some(QueueConfig::Postgres(config)) = &ctx.config.queue else {
        return Ok(ctx);
    };
    if !job_queue::refuses_writes(&ctx.db)
        .await
        .map_err(Error::wrap)?
    {
        return Ok(ctx);
    }
    #[allow(
        clippy::default_trait_access,
        reason = "the token is tokio-util's CancellationToken, a crate backend3 does not \
                  depend on, so its type is not named here"
    )]
    let queue = PgQueue {
        pool: ctx.db.get_postgres_connection_pool().clone(),
        registry: Arc::new(tokio::sync::Mutex::new(JobRegistry::new())),
        run_opts: RunOpts {
            num_workers: config.num_workers,
            poll_interval_sec: config.poll_interval_sec,
            reaper: config.reaper.clone(),
            retention: config.retention.clone(),
        },
        token: Default::default(),
    };
    ctx.queue_provider = Some(Arc::new(Queue::from_provider(Arc::new(ReadOnlyQueue(
        queue,
    )))));
    Ok(ctx)
}
