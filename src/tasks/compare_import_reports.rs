//! `compare_import_reports`: whether two runs of the legacy import gave the
//! same data, from the reports that they wrote (data-migration.md §10 V12).
//!
//! ```sh
//! backend3-cli task compare_import_reports a:<report directory> b:<report directory>
//! ```
//!
//! The nightly rehearsal runs it on the reports of its dry run and its
//! `apply` run, and gate G3 of the cut-over on those of the final import and
//! the same-day rehearsal (cutover.md §5.2, §7). It reads `summary.json` of
//! both directories and prints which rows differ, by table and id, where else
//! the two differ, and what is not compared; never a value of a row. The
//! rules are `domain::import_mysql::compare`'s.
//!
//! **What a caller checks.** The task exits with 0 for an equal pair and for
//! nothing else, so the exit code is enough. It ends with an error for a pair
//! that differs, for every directory that holds no report of a completed
//! import, and for a run that finds the task lock held. Such a run has compared
//! nothing: it prints a line that starts with `SKIPPED` and then fails, where
//! every other task exits with 0 (ADR 0123, which amends ADR 0016 §4 for this
//! task alone), so that nobody takes it for an equal pair. A script may also
//! look for the line that starts with `EQUAL`, which only an equal pair has.
//!
//! **It writes nothing**, neither to the two directories nor to the database,
//! of which it uses only the task lock. That lock is the task's own, so a
//! comparison and an import never wait for each other: the import holds
//! another key, and the holder of this one is a `READ ONLY` transaction that
//! touches no table.
//!
//! The task is in every build, also in one without the `import-mysql`
//! feature: it reads files and has nothing of MySQL. The PR that removes the
//! importer removes it (data-migration.md §13 item 9).

use std::{
    io::{self, Write},
    path::Path,
};

use loco_rs::prelude::*;

pub use crate::domain::import_mysql::compare::TASK_NAME;
use crate::{
    domain::import_mysql::{
        compare::{A, B, CompareOptions, Comparison, ImportReport, SKIPPED, compare},
        report::SUMMARY_FILE,
    },
    models::task_lock::{TaskLockOutcome, with_task_lock},
};

/// The task: `backend3-cli task compare_import_reports`.
pub struct CompareImportReports;

#[async_trait]
impl Task for CompareImportReports {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Compares the reports of two import_mysql runs, a:<directory> and \
                     b:<directory>, and names the rows that differ; fails unless they are equal; \
                     reads only (data-migration.md §10 V12)"
                .to_owned(),
        }
    }

    /// Compares the two reports and prints the result to stdout, or prints
    /// [`SKIPPED`] and fails when another run holds the task lock.
    ///
    /// - `ctx`: the application context, for the task lock.
    /// - `vars`: the arguments `a` and `b`, the two report directories.
    ///
    /// # Errors
    ///
    /// A refused argument, before the lock is taken; the errors of
    /// [`compare_directories`]; [`Error::Message`] with the verdict when the
    /// two reports differ, after the differences were printed; and one with
    /// [`SKIPPED`], after that line was printed, when another run holds the
    /// lock (ADR 0123).
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let options = CompareOptions::from_arguments(&vars.cli, vars.args()).map_err(Error::msg)?;
        let options = &options;
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async move {
            compare_directories(&options.a, &options.b).await
        })
        .await?;
        let stdout = &mut io::stdout();
        match outcome {
            TaskLockOutcome::Ran(comparison) => {
                print(stdout, &comparison.to_string())?;
                if comparison.is_equal() {
                    Ok(())
                } else {
                    Err(Error::Message(format!(
                        "{TASK_NAME}: {}; the lines above name them",
                        comparison.verdict()
                    )))
                }
            }
            // Every other task returns `Ok(())` here (ADR 0016 §4). This one
            // fails, because its exit code 0 says that the two reports are
            // equal, and nothing has compared them (ADR 0123).
            TaskLockOutcome::AlreadyRunning => {
                print(stdout, SKIPPED)?;
                Err(Error::Message(format!(
                    "{TASK_NAME}: {}",
                    SKIPPED.trim_end()
                )))
            }
        }
    }
}

/// Reads and compares the reports in two directories.
///
/// - `a`, `b`: the report directories of two import runs.
///
/// # Errors
///
/// An [`Error::Message`] that names the directory and what is wrong with it:
/// missing, no directory, without a `summary.json`, or one that is no report
/// of a completed import; and one for two directories that are one, or that
/// hold the report of one run.
pub async fn compare_directories(a: &Path, b: &Path) -> Result<Comparison> {
    let (of_a, of_b) = (read_report(A, a).await?, read_report(B, b).await?);
    compare(&of_a, &of_b).map_err(|error| {
        Error::Message(format!(
            "{TASK_NAME}: {} and {} cannot be compared: {error}",
            a.display(),
            b.display()
        ))
    })
}

/// Reads the `summary.json` of one report directory.
///
/// - `argument`: the argument that names the directory, for the message.
/// - `directory`: the directory.
async fn read_report(argument: &str, directory: &Path) -> Result<ImportReport> {
    let refuse = |problem: String| {
        Error::Message(format!(
            "{TASK_NAME}: cannot compare `{argument}`, {}: {problem}",
            directory.display()
        ))
    };
    let kind = tokio::fs::metadata(directory)
        .await
        .map_err(|error| refuse(format!("the directory cannot be opened ({error})")))?;
    if !kind.is_dir() {
        return Err(refuse(
            "it is a file; give the report directory of the run".to_owned(),
        ));
    }
    let bytes = tokio::fs::read(directory.join(SUMMARY_FILE))
        .await
        .map_err(|error| {
            refuse(if error.kind() == io::ErrorKind::NotFound {
                format!(
                    "it holds no {SUMMARY_FILE}, which the import writes last: the run has not \
                     ended, it was stopped before its report was whole, or this is no report \
                     directory"
                )
            } else {
                format!("its {SUMMARY_FILE} cannot be read ({error})")
            })
        })?;
    let text = String::from_utf8(bytes)
        .map_err(|_| refuse(format!("its {SUMMARY_FILE} is not UTF-8 text")))?;
    ImportReport::parse(&text).map_err(|error| refuse(format!("{SUMMARY_FILE}: {error}")))
}

/// Writes `text` to `out` and flushes it.
///
/// - `out`: stdout, or a test's buffer.
/// - `text`: what to write.
fn print(out: &mut (dyn Write + Send), text: &str) -> Result<()> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            Error::Message(format!(
                "{TASK_NAME}: the result could not be written to stdout ({error}), so take the \
                 two reports as not compared"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An output that takes nothing, as a closed pipe.
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_output_that_cannot_be_written_fails_the_run() {
        let mut buffer = Vec::new();
        print(&mut buffer, "EQUAL: 1 rows\n").expect("a buffer takes it");
        assert_eq!(buffer, b"EQUAL: 1 rows\n");
        let error = print(&mut Closed, "EQUAL\n").expect_err("a closed pipe");
        assert!(
            error
                .to_string()
                .contains("take the two reports as not compared"),
            "{error}"
        );
    }
}
