//! `events_tz_report`: prints the Europe/Budapest wall times of the events
//! that are not over yet, for a tz-data bump (ADR 0010, Consequences; ADR
//! 0041 §3 step 5, as ADR 0118 amends it). It reads and writes nothing else.
//!
//! An event's start and end are stored as instants, and a change of
//! Hungary's rules in the tz data moves the wall times that both APIs show
//! for them. So for a PR that moves chrono-tz, the operator runs the task
//! under the old build and under the new one:
//!
//! ```sh
//! LOG_LEVEL=warn backend3-cli task events_tz_report > events-<tz data version>.txt
//! ```
//!
//! then diffs the two outputs, enters again every event whose line changed,
//! and writes only the count of changed events into the PR (ADR 0003).
//!
//! **Where and when.** From go-live on, both runs are on production: just
//! before the first image with the new chrono-tz is deployed, and right
//! after (ADR 0118; research: DECISIONS R82 (D368)). Staging holds no
//! production events then. Until go-live they are on staging, against the
//! newest copy of the production data, before the PR merges.
//!
//! Run both builds on the same Budapest day: the report lists the events
//! that end on or after that day's midnight, so the two list the same
//! events. That cut, and the trashed events that the report lists too, are
//! the maintainer's reading of "future events" (2026-12-18, DECISIONS R60,
//! D275). The form of the output is `domain::events_tz_report`'s.
//!
//! **stdout holds the log too.** backend3 writes its log lines to stdout
//! (`App::init_logger`, ADR 0023 §9), so the task logs nothing at `info` of
//! its own, and `LOG_LEVEL=warn` keeps out the `info` line of the task lock
//! (below): a run then prints the report and nothing else. A warning that
//! still joins it, such as a lost task lock, shows in the diff as a line of
//! its own and means that the run should be repeated.
//!
//! The task takes no argument. "Now" comes from the app clock. It reads the
//! events in one read-only transaction ([`read_only_transaction`]), under
//! the task lock (ADR 0016 §4), and writes the report to stdout only once
//! the read has ended, so a failed read prints no partial report. A run
//! that finds the lock held exits 0, as every task's does (recipe 6 of the
//! project skill), and prints `domain::events_tz_report::SKIPPED` in the
//! place of the report, so that its saved output says that it is none.

use std::io::{self, Write};

use loco_rs::prelude::*;
use sea_orm::{AccessMode, DatabaseTransaction, TransactionTrait};

use crate::{
    app::clock,
    domain::events_tz_report::{self, ReportCut, ReportedEvent, SKIPPED},
    models::{
        events,
        task_lock::{TaskLockOutcome, with_task_lock},
    },
};

/// The name the task registers and locks under.
pub const TASK_NAME: &str = "events_tz_report";

/// The task: `backend3-cli task events_tz_report`.
pub struct EventsTzReport;

#[async_trait]
impl Task for EventsTzReport {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Prints the Europe/Budapest wall times of the events that are not over yet, \
                     for a tz-data bump (ADR 0041 §3); reads only; run it with LOG_LEVEL=warn"
                .to_owned(),
        }
    }

    /// Writes the report of the events that end on or after the Budapest
    /// midnight of today to stdout, or [`SKIPPED`] when another run holds the
    /// task lock.
    ///
    /// - `ctx`: the application context: the database and the app clock.
    /// - `vars`: the arguments; the task takes none.
    ///
    /// # Errors
    ///
    /// Any argument is refused before the lock is taken, because a mistyped
    /// command should not look like one that worked. Also a "now" without a
    /// Budapest day, the errors of [`with_task_lock`] and [`write_report`],
    /// and a stdout that does not take [`SKIPPED`]. A run that finds the lock
    /// held returns `Ok(())`.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        if !vars.cli.is_empty() {
            let given: Vec<&str> = vars.cli.keys().map(String::as_str).collect();
            return Err(Error::Message(format!(
                "{TASK_NAME} takes no arguments, but got: {}; run it without them",
                given.join(", ")
            )));
        }
        let cut = ReportCut::at(clock(ctx)?.now()).map_err(Error::msg)?;
        let stdout = &mut io::stdout();
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async move {
            write_report(&ctx.db, &cut, stdout).await
        })
        .await?;
        match outcome {
            // Not `info`: the log goes to stdout, beside the report (module
            // documentation).
            TaskLockOutcome::Ran(count) => tracing::debug!(
                task = TASK_NAME,
                events = count,
                "wrote the Budapest wall times of the events that are not over yet to stdout"
            ),
            TaskLockOutcome::AlreadyRunning => {
                print(
                    &mut io::stdout(),
                    SKIPPED,
                    "the line that the run was skipped",
                )?;
            }
        }
        Ok(())
    }
}

/// Opens a transaction on `db` that PostgreSQL holds to reading
/// (`READ ONLY`): any write in it fails, so the report cannot write even by
/// mistake.
///
/// - `db`: the application's pool.
///
/// # Errors
///
/// A database error.
pub async fn read_only_transaction(db: &DatabaseConnection) -> Result<DatabaseTransaction> {
    Ok(db
        .begin_with_config(None, Some(AccessMode::ReadOnly))
        .await?)
}

/// Reads the events that end at or after `cut` in a read-only transaction,
/// trashed ones included, and writes their report to `out`.
///
/// - `db`: the application's pool; the read runs on a transaction of its
///   own ([`read_only_transaction`]).
/// - `cut`: the earliest end, with its day for the header.
/// - `out`: where the report goes: stdout in the task, a buffer in a test.
///
/// Returns how many events the report lists.
///
/// # Errors
///
/// A database error, and [`Error::Message`] when `out` cannot take the
/// report.
pub async fn write_report(
    db: &DatabaseConnection,
    cut: &ReportCut,
    out: &mut (dyn Write + Send),
) -> Result<usize> {
    let txn = read_only_transaction(db).await?;
    let rows = events::Model::ending_from_with_trashed(&txn, cut.from).await?;
    // Nothing to keep: ending it frees the connection at once.
    txn.rollback().await?;
    let events: Vec<ReportedEvent> = rows
        .iter()
        .map(|row| ReportedEvent {
            id: row.id,
            starts_at: row.starts_at.to_utc(),
            ends_at: row.ends_at.to_utc(),
            trashed: row.deleted_at.is_some(),
        })
        .collect();
    print(out, &events_tz_report::render(cut, &events), "the report")?;
    Ok(events.len())
}

/// Writes `text` to `out` and flushes it.
///
/// - `out`: stdout, or a test's buffer.
/// - `text`: what to write.
/// - `what`: what `text` is, for the error.
fn print(out: &mut (dyn Write + Send), text: &str, what: &str) -> Result<()> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            Error::Message(format!(
                "{TASK_NAME}: {what} could not be written to stdout ({error})"
            ))
        })
}
