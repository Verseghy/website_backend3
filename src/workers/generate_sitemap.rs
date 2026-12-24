//! `GenerateSitemap`: brings `/storage/sitemap.xml` up to date with the
//! published posts and the visible pages (parity SITE-01, CLI-01; ADR 0019
//! §4, ADR 0136, ADR 0016 §3).
//!
//! The work, and what it guarantees about the file, is
//! `models::sitemap::generate`'s; which addresses it lists is
//! `crate::domain::sitemap`'s.
//!
//! **Nothing queues this job yet.** ADR 0019 §4 has every change that alters
//! the set of public addresses queue it after its commit, and a daily
//! `CronJob` as a backstop. Both come with a change of their own; until then
//! no sitemap is written.
//!
//! The ADR 0016 §3 rules for every worker, as this job keeps them:
//!
//! - **No arguments** ([`WorkerArgs`]): what the sitemap lists follows from
//!   the database at the moment the job runs, however long it waited in the
//!   queue. So a burst of changes may queue many jobs, and the last one to
//!   run writes the last state, in whatever order they run.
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
use serde::{Deserialize, Serialize};

use crate::{
    domain::base_url::BaseUrl,
    models::sitemap::{Outcome, generate},
    settings::{MediaSettings, Settings},
};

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
