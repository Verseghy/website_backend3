//! `enqueue_sitemap`: queues the `GenerateSitemap` job, which brings
//! `/storage/sitemap.xml` up to date (ADR 0019 §4, ADR 0016 §4; parity
//! CLI-01, PLT-22).
//!
//! ```sh
//! backend3-cli task enqueue_sitemap
//! ```
//!
//! A daily `CronJob` runs it, and an operator may run it at any time. Every
//! change of content that changes the sitemap queues the same job
//! (`crate::workers::generate_sitemap`), so on most days this one finds the
//! file up to date. It is the backstop for a change whose job was lost: the
//! queue took no job, or the client went away or the process ended between the
//! commit and the queueing. After the cut-over import it may also be the first
//! job, the one that writes the first file (ADR 0136).
//!
//! It reads and changes nothing on the uploads volume, which a `CronJob` pod
//! never mounts (ADR 0015 §3): the worker of the running backend3, which has
//! the volume, does the work, and its outcome is the job's, not the task's. A
//! task that ends well says only that a job waits in the queue.
//!
//! Idempotent: a second run finds the job of the first still waiting and adds
//! none, or queues one that finds the file up to date. The configurations that
//! run jobs inline (test, e2e) run it here, so there the task fails when the
//! job does.

use loco_rs::prelude::*;

use crate::{
    models::task_lock::{TaskLockOutcome, with_task_lock},
    workers::generate_sitemap::enqueue,
};

/// The name the task registers and locks under.
pub const TASK_NAME: &str = "enqueue_sitemap";

/// The task: `backend3-cli task enqueue_sitemap`.
pub struct EnqueueSitemap;

#[async_trait]
impl Task for EnqueueSitemap {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Queues GenerateSitemap, which brings the public site's sitemap up to date \
                     with the published posts and the visible pages (ADR 0019 §4)"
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
            tracing::info!(task = TASK_NAME, job, "queued the update of the sitemap");
        }
        Ok(())
    }
}
