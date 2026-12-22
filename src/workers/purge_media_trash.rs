//! `PurgeMediaTrash`: the 30-day clean-up of the media trash (ADR 0015 §5,
//! ADR 0016 §3 and §4, ADR 0111; parity NEW-05, PLT-22).
//!
//! A deleted file or folder of the media library waits in `media.trash_dir`,
//! from where an editor restores it, for 30 days
//! (`domain::media_trash::KEPT_FOR`). This job then deletes it for good. The
//! work, and what it does with the leftovers of steps that a crash cut off,
//! is `models::media_library::trash::clean_up`'s.
//!
//! A daily `CronJob` runs the `enqueue_media_trash_purge` task
//! (`crate::tasks::enqueue_media_trash_purge`), which only queues the job: a
//! `CronJob` pod never mounts the uploads volume, and the backend3 process,
//! which runs the queue, does (ADR 0015 §3).
//!
//! The ADR 0016 §3 rules for every worker, as this job keeps them:
//!
//! - **No arguments** ([`WorkerArgs`]): what is due follows from the log, the
//!   volume and the app clock at the moment the job runs, however long it
//!   waited in the queue.
//! - **Idempotent.** A second run finds nothing left to do, and two runs at
//!   the same time delete each item once, with one entry: each item is taken
//!   by one rename, which only one of them can make.
//! - **The outcome is the state of the trash**, as for every job whose work
//!   is files (`crate::workers::delete_owned_files`): it holds nothing older
//!   than 30 days but what a record still needs.
//! - **A failure returns an error, without a retry loop.** The job tries
//!   every item before it fails, and its error names what it could not
//!   settle. The next day's job tries again by itself; `jobs retry` does it
//!   at once, because a failed item is due again at once (`clean_up`).
//!
//! **What the log says** (ADR 0023 §9). One line per run gives the counts,
//! at a level that tells how the run ended: `INFO` when it settled all that
//! it could, `WARN` with the names of the failed items when some failed, and
//! `ERROR` with the reason when it stopped before it had looked at
//! everything, as without the volume. Loco 1.4.0 logs a failed job only at
//! `DEBUG` (loco-rs 1.4.0 `src/bgworker/sql.rs`), so without these levels
//! nobody would see in the log that a daily job does nothing.
//!
//! Three things have a warning of their own: an item that is kept because a
//! Diáktoll issue or a partner banner still needs it, on every run, with its
//! trash id, by which the media library's „Lomtár” view and the activity log
//! name it, and the ids of those records (research: DECISIONS R81 (D367));
//! the items that went without that question, because no entry tells where
//! they were; and what is no item. No line holds a former path or a record's
//! title, which editors write; the activity log in the database has them.

use loco_rs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    app::clock,
    domain::media_trash::MAX_ITEMS_PER_RUN,
    models::media_library::trash::clean_up::{CleanUp, clean_up_trash},
    settings::{MediaSettings, Settings},
};

/// How many failed items the job's error names, and how many items or names
/// one log line has: enough to see what is wrong, and short enough to read.
const MAX_NAMED: usize = 20;

/// The `PurgeMediaTrash` worker. Loco registers it in `App::connect_workers`
/// and names its jobs by [`Worker::class_name`].
pub struct Worker {
    /// The application context of the process that runs the job.
    pub ctx: AppContext,
}

/// The arguments of a `PurgeMediaTrash` job: none.
///
/// A struct with braces, stored as `{}`: Loco 1.4.0 merges a failed job's
/// error into its stored data as an `error` member (`fail_job` in loco-rs
/// 1.4.0 `src/bgworker/pg.rs`), which needs an object to merge into, and
/// `jobs retry` runs the job with that data, so unknown members are ignored
/// on purpose.
#[derive(Deserialize, Debug, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct WorkerArgs {}

/// What the job needs besides the database: the media settings.
/// `App::after_context` stores it in the shared store; a test replaces it
/// with its own volume.
#[derive(Debug, Clone)]
pub struct MediaTrash {
    /// `settings.media`; `root` and `trash_dir` are used.
    pub media: MediaSettings,
}

impl MediaTrash {
    /// The handle of the process.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            media: settings.media.clone(),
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

    /// `PurgeMediaTrash`: the name of this worker's jobs in the queue
    /// (`jobs dump`, `jobs retry`).
    fn class_name() -> String {
        "PurgeMediaTrash".to_string()
    }

    /// No tags: every process that runs workers runs this one.
    fn tags() -> Vec<String> {
        Vec::new()
    }

    /// Cleans the media trash up once and logs what it did.
    ///
    /// - `_args`: none.
    ///
    /// # Errors
    ///
    /// A context that was not built by `App::boot`, and, after everything
    /// else was done, what could not be settled or what stopped the run:
    /// a media root or a trash folder that cannot be read, or the database.
    /// The error is the job's outcome in the queue (module documentation).
    async fn perform(&self, _args: WorkerArgs) -> Result<()> {
        let handle = self.ctx.shared_store.get::<MediaTrash>().ok_or_else(|| {
            Error::string(
                "the media trash handle is missing from the shared store; App::after_context \
                 registers it, so this context was not built by App::boot",
            )
        })?;
        let now = clock(&self.ctx)?.now();
        let report = clean_up_trash(&self.ctx.db, &handle.media, now, MAX_ITEMS_PER_RUN).await;
        log(&report);
        failure(&report).map_or(Ok(()), Err)
    }
}

/// Logs what a run did (module documentation, "What the log says").
///
/// - `report`: what it did.
fn log(report: &CleanUp) {
    for item in &report.kept {
        tracing::warn!(
            trash_id = item.id,
            needed_by = ?item.needed_by.keeper,
            records = ?item.needed_by.ids,
            total = item.needed_by.records.total,
            "PurgeMediaTrash: kept a media trash item older than 30 days, because these records \
             still name a file of it that the media library does not have; the next run asks \
             again"
        );
    }
    if !report.foreign.is_empty() {
        tracing::warn!(
            total = report.foreign.len(),
            names = ?report.foreign.iter().take(MAX_NAMED).collect::<Vec<_>>(),
            "PurgeMediaTrash: left alone what is no item of the media trash in its folder"
        );
    }
    if !report.unchecked.is_empty() {
        tracing::warn!(
            total = report.unchecked.len(),
            trash_ids = ?report.unchecked.iter().take(MAX_NAMED).collect::<Vec<_>>(),
            "PurgeMediaTrash: deleted items that no activity entry listed and whose former path \
             none tells, so no record could be asked whether it needs them"
        );
    }
    // The counts, which every end of a run has; a level is part of a tracing
    // call site, so each end has a call of its own.
    macro_rules! end {
        ($level:ident, $($field:tt)+) => {
            tracing::$level!(
                purged = report.purged.len(),
                removed = report.removed.len(),
                put_back = report.put_back.len(),
                cleared = report.cleared.len(),
                kept = report.kept.len(),
                waiting = report.waiting.len(),
                failed = report.failed.len(),
                more = report.more,
                $($field)+
            )
        };
    }
    let failed: Vec<&str> = report
        .failed
        .iter()
        .take(MAX_NAMED)
        .map(|item| item.name.as_str())
        .collect();
    if let Some(error) = &report.stopped {
        end!(
            error,
            error = %error,
            failed_items = ?failed,
            "PurgeMediaTrash: stopped before it had looked at the whole media trash; the job \
             failed, and the next run or `jobs retry` tries again"
        );
    } else if report.failed.is_empty() {
        end!(info, "PurgeMediaTrash: cleaned the media trash up");
    } else {
        end!(
            warn,
            failed_items = ?failed,
            "PurgeMediaTrash: could not settle every item of the media trash; the job failed, \
             and its error in the queue has the reasons"
        );
    }
}

/// The job's error when an item failed or the run stopped early: what
/// stopped it, then the failed items, the first [`MAX_NAMED`] with their
/// reasons.
///
/// - `report`: what the run did.
fn failure(report: &CleanUp) -> Option<Error> {
    if report.is_complete() {
        return None;
    }
    let mut problems = Vec::new();
    if let Some(error) = &report.stopped {
        problems.push(format!("it stopped early: {error}"));
    }
    if !report.failed.is_empty() {
        let named: Vec<String> = report
            .failed
            .iter()
            .take(MAX_NAMED)
            .map(|item| format!("{}: {}", item.name, item.reason))
            .collect();
        let unnamed = report.failed.len() - named.len();
        let rest = if unnamed == 0 {
            String::new()
        } else {
            format!("; and {unnamed} more")
        };
        problems.push(format!(
            "{} of its items could not be settled: {}{rest}",
            report.failed.len(),
            named.join("; ")
        ));
    }
    Some(Error::Message(format!(
        "PurgeMediaTrash did not finish; what it did not settle stays in the media trash until \
         the next run, or until `jobs retry` runs this one again: {}",
        problems.join(". ")
    )))
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::PathBuf};

    use super::*;
    use crate::models::media_library::trash::{TrashError, clean_up::FailedItem};

    #[test]
    fn the_jobs_are_named_purge_media_trash() {
        assert_eq!(Worker::class_name(), "PurgeMediaTrash");
        assert_eq!(Worker::tags(), Vec::<String>::new());
    }

    #[test]
    fn the_stored_arguments_are_an_object_that_takes_an_error() {
        assert_eq!(
            serde_json::to_value(WorkerArgs {}).expect("json"),
            serde_json::json!({})
        );
        // As Loco stores a failed job, and `jobs retry` reads it.
        let data = serde_json::json!({"error": "PurgeMediaTrash did not finish"});
        assert_eq!(
            serde_json::from_value::<WorkerArgs>(data).expect("args"),
            WorkerArgs {}
        );
    }

    #[test]
    fn a_run_that_kept_or_left_something_is_no_failure() {
        let report = CleanUp {
            purged: vec![1],
            unchecked: vec![1],
            waiting: BTreeSet::from([2, 3]),
            foreign: vec!["lost+found".to_owned()],
            more: true,
            ..CleanUp::default()
        };
        assert!(failure(&report).is_none());
    }

    #[test]
    fn the_error_names_what_stopped_the_run_and_the_first_failed_items() {
        let failed = |id: usize| FailedItem {
            name: id.to_string(),
            reason: "an invented reason".to_owned(),
        };
        let mut report = CleanUp {
            failed: vec![failed(1), failed(2)],
            ..CleanUp::default()
        };
        let text = failure(&report).expect("a failure").to_string();
        assert!(
            text.ends_with(
                "2 of its items could not be settled: 1: an invented reason; 2: an invented reason"
            ),
            "{text}"
        );
        assert!(text.contains("jobs retry"), "{text}");
        assert!(!text.contains("stopped early"), "{text}");

        report.failed = (1..=MAX_NAMED + 3).map(failed).collect();
        report.stopped = Some(TrashError::Storage {
            action: "cannot read the media trash folder",
            path: PathBuf::from("/data/backend3/trash"),
            source: std::io::Error::other("an invented failure"),
        });
        let text = failure(&report).expect("a failure").to_string();
        assert!(text.contains("it stopped early: cannot read"), "{text}");
        assert!(text.contains("settings.media.trash_dir"), "{text}");
        assert!(text.contains("23 of its items"), "{text}");
        assert!(
            text.contains("20: an invented reason; and 3 more"),
            "{text}"
        );
        assert!(!text.contains("21: an invented reason"), "{text}");

        report.failed.clear();
        let text = failure(&report).expect("a failure").to_string();
        assert!(!text.contains("of its items"), "{text}");
    }
}
