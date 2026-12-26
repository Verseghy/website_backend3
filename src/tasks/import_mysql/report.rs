//! Writes the run report into the run's `report` directory
//! (data-migration.md §11.3). The contents come from
//! `domain::import_mysql::report`; this module writes the files and decides
//! what a run returns once its report is written.
//!
//! `report.md` is written first, then the editors' sign-off sheet
//! `signoff.md` (data-migration.md §8.2), and `summary.json` last, so a
//! directory with a `summary.json` holds a complete report: the nightly
//! rehearsal saves that file (cutover.md §5.2). Each file is created with
//! `create_new`, so a run never overwrites a file, and synced to disk before
//! the task reports success.
//!
//! All three files are created readable and writable by the task's own
//! user only (mode `0600`; the umask can only take bits away), and so are the
//! files with the diffs of the bodies, which [`super::body_diffs`] writes
//! while the run goes on: the report holds draft content and account counts
//! and stays private (§11.3), so other users of the machine or the pod may
//! not read it. The sign-off sheet holds no content, but it is the
//! maintainer's to hand to the editors, so it gets the same mode. The
//! directory itself is the operator's, who made it empty for this run.

use std::{
    fs::{File, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};

use crate::domain::import_mysql::{
    options::ImportOptions,
    report::{
        MARKDOWN_FILE, Outcome, ReportParts, RunSummary, SIGNOFF_FILE, SUMMARY_FILE, TASK_NAME,
    },
    resolutions::FileDigest,
};

/// The mode of every report file: read and write for the owner only.
pub const REPORT_FILE_MODE: u32 = 0o600;

/// Ends a run: writes its report into `options.report`, logs how it ended
/// and returns what the task returns.
///
/// - `options`: the run's validated arguments; the report goes into
///   `options.report`, and the summary lists them.
/// - `started_at`: the app clock's reading at the start of the run.
/// - `finished_at`: the app clock's reading at its end, taken after the
///   import returned.
/// - `resolutions`: the SHA-256 of the resolution file that the run validated.
/// - `parts`: what the import's steps found, filled by each step as it
///   ended, so a run that failed later still reports them.
/// - `result`: what the import returned. An error becomes the `failed`
///   outcome and its message the report's error.
///
/// The report is written for a failed run too, so the operator can see
/// which step refused and why (§11.3).
///
/// # Errors
///
/// The run's own error when the run failed, whether or not its report was
/// written: that is the one to fix, and a report that a failed run could
/// not write is logged instead. A completed run returns the error of a
/// report file that cannot be written ([`write`]).
pub fn finish(
    options: &ImportOptions,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
    resolutions: FileDigest,
    parts: ReportParts,
    result: Result<()>,
) -> Result<()> {
    let summary = RunSummary {
        options: options.clone(),
        started_at,
        finished_at,
        resolutions,
        outcome: match &result {
            Ok(()) => Outcome::Completed,
            Err(error) => Outcome::Failed {
                message: error.to_string(),
            },
        },
        parts,
    };
    let written = write(&options.report, &summary);
    match &written {
        Ok(()) => tracing::info!(
            task = TASK_NAME,
            outcome = summary.outcome.as_str(),
            duration_ms = summary.duration().num_milliseconds(),
            report = %options.report.display(),
            "the import run has written its report"
        ),
        Err(report_error) if result.is_err() => tracing::error!(
            task = TASK_NAME,
            %report_error,
            "the failed import run could not write its report"
        ),
        // A completed run returns this error below.
        Err(_) => {}
    }
    result.and(written)
}

/// Writes `report.md`, `signoff.md` and `summary.json` for `summary` into
/// `directory`, in that order.
///
/// - `directory`: the run's `report` directory, which the path checks found
///   empty.
/// - `summary`: the finished run.
///
/// # Errors
///
/// An [`Error::Message`] naming the file and the operating system's reason
/// when a file exists already or cannot be written. A file that exists
/// already is left as it was.
pub fn write(directory: &Path, summary: &RunSummary) -> Result<()> {
    write_new(&directory.join(MARKDOWN_FILE), &summary.to_markdown())?;
    write_new(&directory.join(SIGNOFF_FILE), &summary.to_signoff())?;
    write_new(&directory.join(SUMMARY_FILE), &summary.to_json())
}

/// Creates `path` with [`REPORT_FILE_MODE`], which must not exist, writes
/// `contents` and syncs it.
fn write_new(path: &Path, contents: &str) -> Result<()> {
    let mut file = create_new(path)?;
    file.write_all(contents.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| refuse(path, &error))
}

/// Creates the report file `path` with [`REPORT_FILE_MODE`] and opens it for
/// writing.
///
/// - `path`: a file directly in the run's `report` directory.
///
/// # Errors
///
/// An [`Error::Message`] naming the file and the operating system's reason
/// when it exists already or cannot be created.
pub fn create_new(path: &Path) -> Result<File> {
    // `create_new` fails if the path exists, also as a dangling symbolic
    // link, so nothing that is there already is truncated or followed. The
    // mode applies only to the file this call creates.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(REPORT_FILE_MODE)
        .open(path)
        .map_err(|error| refuse(path, &error))
}

/// The error of the report file `path` that cannot be written.
pub(super) fn refuse(path: &Path, error: &std::io::Error) -> Error {
    Error::Message(format!(
        "cannot write the run report file {}: {error}",
        path.display()
    ))
}
