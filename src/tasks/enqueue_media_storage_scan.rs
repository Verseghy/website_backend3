//! `enqueue_media_storage_scan`: queues the `ScanMediaStorage` job, which
//! measures the uploads volume for the dashboard (ADR 0019 §6, ADR 0016 §4;
//! parity NEW-12).
//!
//! ```sh
//! backend3-cli task enqueue_media_storage_scan
//! ```
//!
//! A daily `CronJob` runs it, and an operator may run it at any time, for
//! instance to see the figures after a large upload or a clean-up.
//!
//! It reads and changes nothing on the uploads volume, which a `CronJob` pod
//! never mounts (ADR 0015 §3): the worker of the running backend3, which has
//! the volume, does the work, and its outcome is the job's, not the task's. A
//! task that ends well says only that a job waits in the queue.
//!
//! Idempotent: a second run finds the job of the first still waiting and adds
//! none, or queues one that measures again. The configurations that run jobs
//! inline (test, e2e) run it here, so there the task fails when the job does.

use loco_rs::prelude::*;

use crate::{
    models::task_lock::{TaskLockOutcome, with_task_lock},
    workers::scan_media_storage::enqueue,
};

/// The name the task registers and locks under.
pub const TASK_NAME: &str = "enqueue_media_storage_scan";

/// The task: `backend3-cli task enqueue_media_storage_scan`.
pub struct EnqueueMediaStorageScan;

#[async_trait]
impl Task for EnqueueMediaStorageScan {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Queues ScanMediaStorage, which measures what each folder of the uploads \
                     volume holds, for the dashboard (ADR 0019 §6)"
                .to_owned(),
        }
    }

    /// Queues one job, unless one waits already, under the task lock, and
    /// logs the id of the one that waits.
    ///
    /// - `ctx`: the application context: the database, for the lock, and the
    ///   queue.
    /// - `vars`: the arguments; the task takes none.
    ///
    /// # Errors
    ///
    /// Any argument is refused before the lock is taken, because a mistyped
    /// command should not look like one that worked. Also the errors of
    /// [`with_task_lock`], and a job that could not be queued.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        if !vars.cli.is_empty() {
            let given: Vec<&str> = vars.cli.keys().map(String::as_str).collect();
            return Err(Error::Message(format!(
                "{TASK_NAME} takes no arguments, but got: {}; run it without them",
                given.join(", ")
            )));
        }
        let outcome = with_task_lock(&ctx.db, &self.task().name, || enqueue(ctx)).await?;
        if let TaskLockOutcome::Ran(job) = outcome {
            tracing::info!(
                task = TASK_NAME,
                job,
                "queued the scan of the media storage"
            );
        }
        Ok(())
    }
}
