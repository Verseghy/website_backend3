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
//!
//! **The worker waits, because Loco's does not back off.** Loco's worker loop
//! (loco-rs 1.4.0 `src/bgworker/sql.rs`, `JobRegistry::run`) asks for a job
//! with `SELECT ... FOR UPDATE SKIP LOCKED`, which PostgreSQL refuses on a
//! read-only database. The loop survives that, but writes an `ERROR` line and
//! asks again after `poll_interval_sec`: with production's 5 seconds, 12
//! lines a minute from each worker for as long as the database is read-only,
//! which a reverse move may keep for days. So [`ReadOnlyQueue`] does not start
//! the loop while PostgreSQL refuses writes. It asks whether it still does,
//! after `poll_interval_sec` and then after twice the time before, up to
//! [`LONGEST_PAUSE`], and says so once. When the database takes writes again,
//! Loco's own loop starts, with every handler and without a restart.
//!
//! A server that was already running when the setting changed keeps Loco's
//! loop and its lines until it is restarted, which the reverse move does.
//! The other way round, a session keeps the setting that it began with
//! (`models::job_queue::refuses_writes`), so after the setting is taken back,
//! the sessions of the pool learn of it when they are replaced: at the latest
//! after the 30 minutes that sqlx lets one live, or at once when an operator
//! ends them (`pg_terminate_backend`) or restarts backend3.

use std::{iter::successors, sync::Arc, time::Duration};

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
use sea_orm::{DatabaseConnection, DbErr};
use serde_json::Value;

use crate::models::{database_failure, job_queue};

/// The longest pause between two questions whether the database still
/// refuses writes, and so the longest that a due job waits once the
/// sessions of the pool may write again.
const LONGEST_PAUSE: Duration = Duration::from_mins(1);

/// Loco's Postgres queue, whose [`setup`](QueueProvider::setup) leaves the
/// table as the last start on the writable database left it, and whose
/// [`run`](QueueProvider::run) starts Loco's worker loop only when the
/// database takes writes. Everything else is Loco's: PostgreSQL refuses each
/// write, and the caller gets its error.
struct ReadOnlyQueue {
    /// Loco's queue, on the connections of the main pool.
    queue: PgQueue,
    /// The main pool, as Sea-ORM has it.
    db: DatabaseConnection,
}

/// The pauses between the questions: `first`, then each twice the one before,
/// up to [`LONGEST_PAUSE`].
///
/// - `first`: the queue's own `poll_interval_sec`.
fn pauses(first: Duration) -> impl Iterator<Item = Duration> {
    successors(Some(first.min(LONGEST_PAUSE)), |pause| {
        Some((*pause * 2).min(LONGEST_PAUSE))
    })
}

/// Waits until the database takes writes. It says once that the question
/// failed, until it has got an answer again.
///
/// - `refuses_writes`: asks the database whether it refuses writes.
/// - `pauses`: how long to wait after each question; an endless iterator.
async fn writes_accepted<Fut>(
    mut refuses_writes: impl FnMut() -> Fut,
    pauses: impl Iterator<Item = Duration>,
) where
    Fut: Future<Output = std::result::Result<bool, DbErr>>,
{
    let mut unanswered = false;
    for pause in pauses {
        match refuses_writes().await {
            Ok(false) => return,
            Ok(true) => unanswered = false,
            Err(error) => {
                if !unanswered {
                    let failure = database_failure::of_db_err(&error);
                    tracing::warn!(
                        error.kind = failure.kind.name(),
                        error.sqlstate = failure.sqlstate.as_ref().map(ToString::to_string),
                        "the job queue's worker could not ask whether the database takes writes; \
                         it asks again"
                    );
                }
                unanswered = true;
            }
        }
        tokio::time::sleep(pause).await;
    }
}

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
        self.queue.enqueue(class, queue, args, tags, priority).await
    }

    async fn enqueue_batch(
        &self,
        class: String,
        queue: Option<String>,
        jobs: Vec<(Value, Option<i32>)>,
        tags: Option<Vec<String>>,
    ) -> Result<Vec<JobId>> {
        self.queue.enqueue_batch(class, queue, jobs, tags).await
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
        self.queue
            .enqueue_unique(class, queue, args, tags, priority, key)
            .await
    }

    async fn register_handler(&self, name: String, handler: JobHandler) -> Result<()> {
        self.queue.register_handler(name, handler).await
    }

    async fn set_retry_policy(&self, name: String, policy: RetryPolicy) -> Result<()> {
        self.queue.set_retry_policy(name, policy).await
    }

    async fn run(&self, tags: Vec<String>) -> Result<()> {
        let first = Duration::from_secs(self.queue.run_opts.poll_interval_sec.into());
        tokio::select! {
            () = self.queue.token.cancelled() => return Ok(()),
            () = writes_accepted(|| job_queue::refuses_writes(&self.db), pauses(first)) => {}
        }
        tracing::info!("the database takes writes: the job queue's worker starts");
        self.queue.run(tags).await
    }

    async fn clear(&self) -> Result<()> {
        self.queue.clear().await
    }

    async fn ping(&self) -> Result<()> {
        self.queue.ping().await
    }

    async fn get_jobs(
        &self,
        status: Option<&Vec<JobStatus>>,
        age_days: Option<i64>,
    ) -> Result<Vec<Job>> {
        self.queue.get_jobs(status, age_days).await
    }

    async fn cancel_jobs_by_name(&self, name: &str) -> Result<()> {
        self.queue.cancel_jobs_by_name(name).await
    }

    async fn clear_by_status(&self, status: Vec<JobStatus>) -> Result<()> {
        self.queue.clear_by_status(status).await
    }

    async fn clear_jobs_older_than(
        &self,
        age_days: i64,
        status: Option<&Vec<JobStatus>>,
    ) -> Result<()> {
        self.queue.clear_jobs_older_than(age_days, status).await
    }

    async fn requeue(&self, age_minutes: &i64) -> Result<()> {
        self.queue.requeue(age_minutes).await
    }

    async fn retry_failed(&self, id: Option<&str>) -> Result<u64> {
        self.queue.retry_failed(id).await
    }

    fn describe(&self) -> String {
        self.queue.describe()
    }

    fn shutdown(&self) -> Result<()> {
        self.queue.shutdown()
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
    let db = ctx.db.clone();
    ctx.queue_provider = Some(Arc::new(Queue::from_provider(Arc::new(ReadOnlyQueue {
        queue,
        db,
    }))));
    Ok(ctx)
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, io, sync::Mutex};

    use loco_rs::logger::{Format, init_layer};
    use tracing_subscriber::{layer::SubscriberExt as _, registry};

    use super::*;
    use crate::log_capture::capture;

    /// What the subscriber of a test writes.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("not poisoned").write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Waits with `answers`, each given to one question, and returns those
    /// that no question got, with the lines that the wait logged through
    /// Loco's JSON layer.
    async fn wait(
        answers: impl IntoIterator<Item = std::result::Result<bool, DbErr>>,
    ) -> (Vec<std::result::Result<bool, DbErr>>, Vec<Value>) {
        let answers = RefCell::new(answers.into_iter());
        let lines = Lines::default();
        let writer = lines.clone();
        let layer = init_layer(move || writer.clone(), &Format::Json, false);
        let capture = capture(registry().with(layer));
        writes_accepted(
            || async { answers.borrow_mut().next().expect("an answer") },
            pauses(Duration::from_micros(1)),
        )
        .await;
        drop(capture);
        let text = String::from_utf8(lines.0.lock().expect("not poisoned").clone()).expect("UTF-8");
        let lines = text
            .lines()
            .map(|line| serde_json::from_str(line).expect(line))
            .collect();
        (answers.into_inner().collect(), lines)
    }

    /// The question that gets no answer.
    fn failure() -> std::result::Result<bool, DbErr> {
        Err(DbErr::Custom("no answer".to_owned()))
    }

    /// How many times the worker asks within `time`.
    fn questions_within(time: Duration, first: Duration) -> usize {
        let mut asked_at = Duration::ZERO;
        pauses(first)
            .take_while(|pause| {
                let asked = asked_at <= time;
                asked_at += *pause;
                asked
            })
            .count()
    }

    #[test]
    fn the_pauses_grow_to_a_minute_and_stay_there() {
        let seconds = |first: u64, count: usize| -> Vec<u64> {
            pauses(Duration::from_secs(first))
                .take(count)
                .map(|pause| pause.as_secs())
                .collect()
        };
        assert_eq!(seconds(5, 7), [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(seconds(300, 2), [60, 60]);
        // Production's worker asks four times in the first minute and 63 times
        // in the first hour, where Loco's loop would have logged 720 lines.
        let production = Duration::from_secs(5);
        assert_eq!(questions_within(Duration::from_mins(1), production), 4);
        assert_eq!(questions_within(Duration::from_hours(1), production), 63);
    }

    /// The log of a worker that waits for days must not grow with its
    /// questions: it says once that they fail, and again only after an answer.
    #[tokio::test]
    async fn the_wait_ends_with_the_first_answer_that_writes_are_taken() {
        let (left, lines) = wait([
            Ok(true),
            Ok(true),
            failure(),
            failure(),
            failure(),
            Ok(true),
            failure(),
            failure(),
            Ok(false),
            Ok(true),
        ])
        .await;
        assert!(
            matches!(&left[..], [Ok(true)]),
            "every answer up to the first `false`, and none after it: {left:?}"
        );
        assert_eq!(lines.len(), 2, "one for each run of failures: {lines:?}");
        for line in &lines {
            assert_eq!(line["level"], "WARN", "{line}");
            assert_eq!(
                line["fields"]["message"],
                "the job queue's worker could not ask whether the database takes writes; it asks \
                 again",
                "{line}"
            );
        }
        let (_, lines) = wait([Ok(true), Ok(false)]).await;
        assert!(lines.is_empty(), "an answer is no failure: {lines:?}");
    }
}
