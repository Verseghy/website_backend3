//! `ScanMediaStorage`: measures the uploads volume for the dashboard's section
//! "Media storage" (ADR 0019 §6, ADR 0016 §3; parity NEW-12).
//!
//! The `enqueue_media_storage_scan` task (`crate::tasks`), which a daily
//! `CronJob` runs, queues it. The job runs in the backend3 process, which
//! mounts the volume (`start --server-and-worker`, ADR 0016 §3); a `CronJob`
//! pod never does (ADR 0015 §3). The work, and what it guarantees about the
//! volume and the stored figures, is `models::media_storage::scan`'s; which
//! files count is `crate::domain::media_storage`'s.
//!
//! The ADR 0016 §3 rules for every worker, as this job keeps them:
//!
//! - **No arguments** ([`WorkerArgs`]): the volume is the process's own, and
//!   the figures are of the time the job runs, however long it waited in the
//!   queue.
//! - **Idempotent.** A second run measures again and replaces the figures of
//!   the first. Two at the same time leave one whole result: the one of the
//!   scan that began last.
//! - **The outcome is a row**: the figures and their time after a good scan,
//!   and the time of a failed one, which the dashboard shows.
//! - **A failure returns an error, without a retry loop.** The last good
//!   figures stay. The next day's job tries again, and `jobs retry` does at
//!   once, when the cause is fixed.
//!
//! **One waiting job is enough** ([`enqueue`]): Loco adds no second job with
//! the same key while one waits in the queue, so tasks that ran while no
//! worker did leave one scan and not one each.
//!
//! **A process that does not know the job.** During a rolling update a
//! backend3 of the version before this one may take the job from the queue.
//! Loco 1.4.0 has no handler for its name there: it logs `No handler
//! registered for job` at `ERROR` and leaves the row `processing` (loco-rs
//! 1.4.0 `src/bgworker/sql.rs`). Nothing is lost and nothing is written: after
//! 30 minutes the queue's reaper (`queue.reaper` in `config/production.yaml`)
//! puts the job back, unless a later one waits already, and by then the new
//! version runs. The same brings a scan back whose process was killed.
//!
//! **On a read-only database**, that of the parallel run (ADR 0003), no job
//! starts at all (`crate::workers::read_only_queue`). A job that ran there all
//! the same would read the volume, change nothing, and fail at its `INSERT`.
//!
//! **What the log says** (ADR 0023 §9): one line per run, `INFO` with what was
//! measured, `ERROR` with the reason for a scan that failed. Loco 1.4.0 logs a
//! failed job only at `DEBUG`, so this line is what an operator finds. It
//! names no entry of the volume below its top.

use loco_rs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::media_storage::{MediaScan, scan};

/// The key under which every job is queued: one for all, because every job
/// does the same work ([`enqueue`]).
const UNIQUE_KEY: &str = "media_storage_scan";

/// The `ScanMediaStorage` worker. Loco registers it in `App::connect_workers`
/// and names its jobs by [`Worker::class_name`].
pub struct Worker {
    /// The application context of the process that runs the job.
    pub ctx: AppContext,
}

/// The arguments of a `ScanMediaStorage` job: none.
///
/// A struct with braces, stored as `{}`: Loco 1.4.0 merges a failed job's
/// error into its stored data as an `error` member (`fail_job` in loco-rs
/// 1.4.0 `src/bgworker/pg.rs`), which needs an object to merge into, and
/// `jobs retry` runs the job with that data, so unknown members are ignored
/// on purpose.
#[derive(Deserialize, Debug, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct WorkerArgs {}

#[async_trait]
impl BackgroundWorker<WorkerArgs> for Worker {
    /// A worker on `ctx`. Loco calls it when it registers the worker, and
    /// for every job that runs inline (`ForegroundBlocking`).
    ///
    /// - `ctx`: the application context.
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    /// `ScanMediaStorage`: the name of this worker's jobs in the queue
    /// (`jobs dump`, `jobs retry`).
    fn class_name() -> String {
        "ScanMediaStorage".to_string()
    }

    /// No tags: every process that runs workers runs this one.
    fn tags() -> Vec<String> {
        Vec::new()
    }

    /// Measures the volume once and logs what it found.
    ///
    /// - `_args`: none.
    ///
    /// # Errors
    ///
    /// A context that was not built by `App::boot`, and every error of
    /// [`scan`]. The error is the job's outcome in the queue.
    async fn perform(&self, _args: WorkerArgs) -> Result<()> {
        let handle = self.ctx.shared_store.get::<MediaScan>().ok_or_else(|| {
            Error::string(
                "the media scan handle is missing from the shared store; App::after_context \
                 registers it, so this context was not built by App::boot",
            )
        })?;
        let scan = scan(&self.ctx.db, &handle).await.map_err(|error| {
            tracing::error!(
                error = %error,
                "ScanMediaStorage: the uploads volume was not measured; the last good figures \
                 stay, the job failed, and the next one or `jobs retry` tries again"
            );
            Error::Message(format!(
                "ScanMediaStorage did not finish, so the dashboard keeps the last good figures \
                 until the next job, or until `jobs retry` runs this one again: {error}"
            ))
        })?;
        tracing::info!(
            bytes = scan.total.bytes,
            files = scan.total.files,
            left_out = scan.left_out,
            stored = scan.stored,
            "ScanMediaStorage: measured the uploads volume"
        );
        Ok(())
    }
}

/// Queues a job, unless one waits in the queue already, and returns the id of
/// the one that waits (module documentation, "One waiting job is enough"). The
/// one way to queue this job.
///
/// - `ctx`: the context whose queue takes the job. Where jobs run inline (the
///   test and e2e configurations), the job runs here instead, each time.
///
/// # Errors
///
/// The queue takes no job: it cannot be reached, or the database is
/// read-only. Run inline, the job's own error.
pub async fn enqueue(ctx: &AppContext) -> Result<String> {
    Worker::perform_later_unique(ctx, WorkerArgs {}, UNIQUE_KEY.to_owned()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jobs_are_named_scan_media_storage() {
        assert_eq!(Worker::class_name(), "ScanMediaStorage");
        assert_eq!(Worker::tags(), Vec::<String>::new());
    }

    #[test]
    fn the_stored_arguments_are_an_object_that_takes_an_error() {
        assert_eq!(
            serde_json::to_value(WorkerArgs {}).expect("json"),
            serde_json::json!({})
        );
        // As Loco stores a failed job, and `jobs retry` reads it.
        let data = serde_json::json!({"error": "ScanMediaStorage did not finish"});
        assert_eq!(
            serde_json::from_value::<WorkerArgs>(data).expect("args"),
            WorkerArgs {}
        );
    }
}
