//! `GenerateSitemap`: brings `/storage/sitemap.xml` up to date with the
//! published posts and the visible pages (parity SITE-01, CLI-01; ADR 0019
//! §4, ADR 0136, ADR 0016 §3).
//!
//! The work, and what it guarantees about the file, is
//! `models::sitemap::generate`'s; which addresses it lists is
//! `crate::domain::sitemap`'s.
//!
//! **What queues it** (ADR 0019 §4). Every change of content after which the
//! file says something else, and the `enqueue_sitemap` task
//! (`crate::tasks::enqueue_sitemap`), which a daily `CronJob` runs as a
//! backstop. Whether a write is such a change follows from the row before and
//! after it, and not from the kind of step
//! (`crate::domain::sitemap::SitemapEffect`): it is one when the post is
//! published, or the page visible, on either side. public-api.md §3
//! ("Sitemap") lists every write with its answer and the reason, and
//! `tests/architecture/sitemap_writes.rs` lists every function that makes
//! one, and fails for a function that is not on its list.
//!
//! **After the commit, and never against it** ([`commit_then_enqueue`]). The
//! change is saved before the job is queued, and a queue that takes no job
//! fails no save: it is logged at `ERROR`. That job is then missing, and so it
//! can be when the commit is made and the queueing is cut off, which nothing
//! logs: the client goes away, which drops its request where it is waiting, or
//! the process ends. The next change of the sitemap, or the daily task, brings
//! the file up to date.
//!
//! **One waiting job is enough** ([`enqueue`]). Loco adds no second job with
//! the same key while one waits in the queue, so a bulk delete of a hundred
//! posts leaves one job there and not a hundred. That loses no change: every
//! change commits before it asks for a job, and a job that waits at that
//! moment reads the content only after it was picked up. A job that is
//! already running does not count as waiting, so a change that it may have
//! missed gets a job of its own.
//!
//! **The import queues none**, neither for a row nor at its end: the first
//! job after it writes the file (ADR 0136), whether that is the first change
//! of a listed record, the daily task, or an operator who runs
//! `backend3-cli task enqueue_sitemap`. Until then the old site's file stays,
//! which a window that goes back to the old site still needs.
//!
//! The ADR 0016 §3 rules for every worker, as this job keeps them:
//!
//! - **No arguments** ([`WorkerArgs`]): what the sitemap lists follows from
//!   the database at the moment the job runs, however long it waited in the
//!   queue. So one job answers for every change that was committed before it
//!   started, and of several jobs the last one to run writes the last state,
//!   in whatever order they run.
//! - **Idempotent.** A second run finds the file up to date and leaves it
//!   alone.
//! - **The outcome is the file**, as for every job whose work is files
//!   (`crate::workers::delete_owned_files`). A failed run leaves the last
//!   whole file in place.
//! - **A failure returns an error, without a retry loop.** `jobs retry` runs
//!   it again once the cause is fixed, and so does any later job.
//!
//! **Before the import it does nothing, and succeeds** (ADR 0136; research:
//! DECISIONS R9 (D54)). That is the expected state of production until the
//! cut-over, and no failure that an operator should look at: the first job
//! after the import writes the sitemap.
//!
//! **What the log says** (ADR 0023 §9): one line per run, `INFO` for a file
//! written or left alone and for a run that waits for the import, `ERROR` with
//! the reason for one that failed. Loco 1.4.0 logs a failed job only at
//! `DEBUG` (loco-rs 1.4.0 `src/bgworker/sql.rs`), so without a line of its own
//! nobody would see that the sitemap has stopped following the content.

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, DbErr};
use serde::{Deserialize, Serialize};

use crate::{
    domain::{base_url::BaseUrl, sitemap::SitemapEffect},
    models::sitemap::{Outcome, generate},
    settings::{MediaSettings, Settings},
};

/// The key under which every job is queued: one for all, because every job
/// does the same work ([`enqueue`]).
const UNIQUE_KEY: &str = "sitemap";

/// The `GenerateSitemap` worker. Loco registers it in `App::connect_workers`
/// and names its jobs by [`Worker::class_name`].
pub struct Worker {
    /// The application context of the process that runs the job.
    pub ctx: AppContext,
}

/// The arguments of a `GenerateSitemap` job: none.
///
/// A struct with braces, stored as `{}`: Loco 1.4.0 merges a failed job's
/// error into its stored data as an `error` member (`fail_job` in loco-rs
/// 1.4.0 `src/bgworker/pg.rs`), which needs an object to merge into, and
/// `jobs retry` runs the job with that data, so unknown members are ignored
/// on purpose.
#[derive(Deserialize, Debug, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct WorkerArgs {}

/// What the job needs besides the database. `App::after_context` stores it in
/// the shared store; a test replaces it with its own volume.
#[derive(Debug, Clone)]
pub struct Sitemap {
    /// `settings.media`; `root` gets the file, and `tmp_dir` holds it while it
    /// is written.
    pub media: MediaSettings,
    /// `settings.public_site_url`, on which every address stands.
    pub site: BaseUrl,
    /// `settings.sitemap.allow_without_import`.
    pub allow_without_import: bool,
}

impl Sitemap {
    /// The handle of the process.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            media: settings.media.clone(),
            site: settings.public_site_url.clone(),
            allow_without_import: settings.sitemap.allow_without_import,
        }
    }
}

#[async_trait]
impl BackgroundWorker<WorkerArgs> for Worker {
    /// A worker on `ctx`. Loco calls it when it registers the worker, and
    /// for every job that runs inline (`ForegroundBlocking`).
    ///
    /// - `ctx`: the application context.
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    /// `GenerateSitemap`: the name of this worker's jobs in the queue
    /// (`jobs dump`, `jobs retry`).
    fn class_name() -> String {
        "GenerateSitemap".to_string()
    }

    /// No tags: every process that runs workers runs this one.
    fn tags() -> Vec<String> {
        Vec::new()
    }

    /// Brings the sitemap up to date once and logs what it did.
    ///
    /// - `_args`: none.
    ///
    /// # Errors
    ///
    /// A context that was not built by `App::boot`, and every error of
    /// [`generate`]. The error is the job's outcome in the queue.
    async fn perform(&self, _args: WorkerArgs) -> Result<()> {
        let handle = self.ctx.shared_store.get::<Sitemap>().ok_or_else(|| {
            Error::string(
                "the sitemap handle is missing from the shared store; App::after_context \
                 registers it, so this context was not built by App::boot",
            )
        })?;
        let outcome = generate(
            &self.ctx.db,
            &handle.media,
            &handle.site,
            handle.allow_without_import,
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error = %error,
                "GenerateSitemap: the sitemap is not up to date; the job failed, and the next \
                 one or `jobs retry` tries again"
            );
            Error::Message(format!(
                "GenerateSitemap did not finish, so the sitemap may be out of date until the next \
                 job, or until `jobs retry` runs this one again: {error}"
            ))
        })?;
        log(&outcome);
        Ok(())
    }
}

/// Queues a job, unless one waits in the queue already, and returns the id of
/// the one that waits (module documentation, "One waiting job is enough"). The
/// one way to queue this job, for the content changes and for the task.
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

/// What [`commit_then_enqueue`] and [`enqueue_after_commit`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterCommit {
    /// The write changed nothing in the sitemap, so no job was needed.
    NothingToWrite,
    /// A job waits in the queue; run inline, it has run and succeeded.
    Enqueued,
    /// No job could be queued, or, run inline, it failed. The commit stands,
    /// the error is logged, and the sitemap is out of date until the next job.
    NotEnqueued,
}

/// Commits `txn`, which wrote a post or a page, and only then queues the job
/// that brings the sitemap up to date, if the write needs one. Every write of
/// one of the two commits with it, unless the architecture test lists why not
/// (module documentation, "What queues it").
///
/// - `ctx`: the context of the request; its queue takes the job.
/// - `txn`: the write's transaction.
/// - `effect`: what the write did to the sitemap, from the row before and
///   after it.
///
/// After the commit this never fails ([`enqueue_after_commit`]).
///
/// # Errors
///
/// The commit's error; the write is not made then, and nothing is queued.
pub async fn commit_then_enqueue(
    ctx: &AppContext,
    txn: DatabaseTransaction,
    effect: SitemapEffect,
) -> std::result::Result<AfterCommit, DbErr> {
    txn.commit().await?;
    Ok(match effect {
        SitemapEffect::Changes => enqueue_after_commit(ctx).await,
        SitemapEffect::Nothing => AfterCommit::NothingToWrite,
    })
}

/// Queues the job for a change that is committed already, and never fails: the
/// change stands whatever the queue does, so an error is logged and the
/// caller goes on (module documentation, "After the commit, and never against
/// it").
///
/// - `ctx`: as for [`enqueue`].
pub async fn enqueue_after_commit(ctx: &AppContext) -> AfterCommit {
    match enqueue(ctx).await {
        Ok(_) => AfterCommit::Enqueued,
        Err(error) => {
            tracing::error!(
                error = %error,
                "GenerateSitemap could not be queued, or failed inline, after a change of the \
                 content; the change is saved, and the sitemap is out of date until the next \
                 change or the next run of the task `enqueue_sitemap`"
            );
            AfterCommit::NotEnqueued
        }
    }
}

/// Logs what a run did (module documentation, "What the log says").
///
/// - `outcome`: what it did.
fn log(outcome: &Outcome) {
    match outcome {
        Outcome::WaitsForImport(tables) => tracing::info!(
            waits_for = ?tables,
            "GenerateSitemap: wrote nothing, because the legacy import has not written these \
             tables yet; the first job after the import writes the sitemap"
        ),
        Outcome::Written(contents) => tracing::info!(
            addresses = contents.addresses,
            bytes = contents.bytes,
            "GenerateSitemap: wrote the sitemap"
        ),
        Outcome::Unchanged(contents) => tracing::info!(
            addresses = contents.addresses,
            bytes = contents.bytes,
            "GenerateSitemap: the sitemap is up to date"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jobs_are_named_generate_sitemap() {
        assert_eq!(Worker::class_name(), "GenerateSitemap");
        assert_eq!(Worker::tags(), Vec::<String>::new());
    }

    #[test]
    fn the_stored_arguments_are_an_object_that_takes_an_error() {
        assert_eq!(
            serde_json::to_value(WorkerArgs {}).expect("json"),
            serde_json::json!({})
        );
        // As Loco stores a failed job, and `jobs retry` reads it.
        let data = serde_json::json!({"error": "GenerateSitemap did not finish"});
        assert_eq!(
            serde_json::from_value::<WorkerArgs>(data).expect("args"),
            WorkerArgs {}
        );
    }
}
