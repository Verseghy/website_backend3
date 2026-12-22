//! `enqueue_media_trash_purge`: queues the `PurgeMediaTrash` job, the 30-day
//! clean-up of the media trash (ADR 0015 §5, ADR 0016 §4; parity NEW-05,
//! PLT-22).
//!
//! ```sh
//! backend3-cli task enqueue_media_trash_purge
//! ```
//!
//! A daily `CronJob` runs it, and an operator may run it at any time. It
//! reads and changes nothing on the uploads volume, which a `CronJob` pod
//! never mounts (ADR 0015 §3): the worker of the running backend3, which has
//! the volume, does the work (`crate::workers::purge_media_trash`), and its
//! outcome is the job's, not the task's. A task that ends well says only that
//! the job is queued.
//!
//! Idempotent: a second run queues a second job, which finds nothing left to
//! do. The configurations that run jobs inline (test, e2e) run it here, so
//! there the task fails when the job does.

use loco_rs::prelude::*;

use crate::{
    models::task_lock::{TaskLockOutcome, with_task_lock},
    workers::purge_media_trash::{Worker, WorkerArgs},
};

/// The name the task registers and locks under.
pub const TASK_NAME: &str = "enqueue_media_trash_purge";

/// The task: `backend3-cli task enqueue_media_trash_purge`.
pub struct EnqueueMediaTrashPurge;

#[async_trait]
impl Task for EnqueueMediaTrashPurge {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Queues PurgeMediaTrash, which deletes for good what has been in the media \
                     trash for more than 30 days (ADR 0015 §5)"
                .to_owned(),
        }
    }

    /// Queues one job, under the task lock, and logs its id.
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
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async {
            Worker::perform_later(ctx, WorkerArgs {}).await
        })
        .await?;
        if let TaskLockOutcome::Ran(job) = outcome {
            tracing::info!(
                task = TASK_NAME,
                job,
                "queued the clean-up of the media trash"
            );
        }
        Ok(())
    }
}
