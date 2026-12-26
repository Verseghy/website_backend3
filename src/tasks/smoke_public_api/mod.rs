//! `smoke_public_api`: checks a running backend3 from outside, through its
//! public API alone (cutover.md §5.2, §7 G8; data-migration.md §10 V14;
//! parity PLT-27, PLT-28).
//!
//! ```sh
//! backend3-cli task smoke_public_api \
//!   base_url:https://backend3.microshift.verseghy-gimnazium.net \
//!   media_base_url:https://backend.microshift.verseghy-gimnazium.net/storage \
//!   report:/tmp/smoke-1
//! ```
//!
//! The nightly rehearsal runs it on staging after the import, and gate G8 of
//! the cut-over once on production. The server is whatever `base_url` names;
//! the task's own server, database content and settings say nothing about it.
//! The checks and their names are `domain::smoke::checks`, and what each asks
//! for is [`suite`].
//!
//! **What a caller checks.** The task exits with 0 when every check passed,
//! and for nothing else, so the exit code is enough. It ends with an error
//! when a check failed, when one could not look at everything (an empty site
//! has nothing to check), and when another run holds the task lock. Such a
//! run has checked nothing: it prints a line that starts with `SKIPPED` and
//! fails (ADR 0143, Proposed and awaiting the maintainer; it would amend ADR
//! 0016 §4 for this task, as ADR 0123 did for `compare_import_reports`). The
//! last line of a run that asked the server starts with `PASSED` or `FAILED`.
//!
//! **It only reads.** It sends `GET` requests, slowly, one at a time
//! ([`client`]). It writes the two files of its report, and nothing to any
//! database: of its own it uses only the task lock, one advisory lock in a
//! `READ ONLY` transaction, which works while PostgreSQL is read-only. The
//! server that it asks will count its requests as reads, like everybody's,
//! once the read counter of public-api.md §15 exists (cutover.md §5.2).
//!
//! **What it says holds no content.** The output, the log and the report
//! files hold names of checks, counts, route templates, status codes and ids
//! of posts (`domain::smoke`). The verdict, the outcomes and the counts may
//! leave staging; a line that names single posts may not (cutover.md §5.1 and
//! §5.2).
//!
//! **While somebody edits,** two answers of one run can disagree without a
//! mistake: a post that is published between the home list and the archive.
//! On staging and in the window nobody edits. After it, run it again before
//! believing a difference in the lists.

pub mod client;
pub mod suite;
pub mod tls;

use std::{
    io::{self, Write},
    path::Path,
};

use loco_rs::prelude::*;

pub use crate::domain::smoke::TASK_NAME;
use crate::{
    app::clock,
    domain::smoke::{
        contract::Contract,
        options::SmokeOptions,
        report::{MARKDOWN_FILE, RunReport, SKIPPED, SUMMARY_FILE},
    },
    models::{
        report_dir::{create_or_require_empty, resolved, write_new_file},
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::Settings,
};
use client::{ApiClient, Limits};

/// How to make the OpenAPI document of this binary, in the shared store.
///
/// The document belongs to the controllers, which a task does not name (ADR
/// 0008, "Allowed dependencies"), so `App::after_context` hands it over.
#[derive(Debug, Clone, Copy)]
pub struct OwnContract(pub fn() -> serde_json::Result<String>);

/// The task: `backend3-cli task smoke_public_api`.
pub struct SmokePublicApi;

#[async_trait]
impl Task for SmokePublicApi {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Checks a running server's public API from outside, with GET requests only: \
                     base_url:<server> media_base_url:<media server>/storage report:<new or empty \
                     directory>; fails unless every check passed (cutover.md §5.2, G8)"
                .to_owned(),
        }
    }

    /// Runs the suite, prints its result to stdout and writes its report, or
    /// prints [`SKIPPED`] and fails when another run holds the task lock.
    ///
    /// - `ctx`: the application context, for the task lock, the app clock,
    ///   this binary's document and `settings.media.root`.
    /// - `vars`: the arguments `base_url`, `media_base_url` and `report`.
    ///
    /// # Errors
    ///
    /// A refused argument and a report directory that cannot be used, before
    /// anything is requested; [`Error::Message`] with the verdict when not
    /// every check passed, after the result was printed and the report
    /// written; one for a report that could not be written; and one with
    /// [`SKIPPED`], after that line was printed, when another run holds the
    /// lock (ADR 0143).
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let options = SmokeOptions::from_arguments(&vars.cli, vars.args()).map_err(Error::msg)?;
        let document = ctx.shared_store.get::<OwnContract>().ok_or_else(|| {
            Error::string(
                "this binary's OpenAPI document is missing from the shared store; \
                 App::after_context registers it, so this context was not built by App::boot",
            )
        })?;
        let contract = Contract::parse(&(document.0)()?).map_err(Error::msg)?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let clock = clock(ctx)?;
        let (options, contract) = (&options, &contract);
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async move {
            prepare_report_dir(&options.report, Path::new(&settings.media.root))?;
            let client = ApiClient::new(options.server.clone(), tls::public_roots(), Limits::TASK)?;
            let media_base = &options.media_base;
            Ok(suite::run(client, contract, media_base, &*clock, Limits::TASK).await)
        })
        .await?;
        let stdout = &mut io::stdout();
        match outcome {
            TaskLockOutcome::Ran(report) => {
                // The result is printed first, so that a full disk loses the
                // files and not the run.
                print(stdout, &report.to_text())?;
                let written = write_report(&options.report, &report);
                verdict(&report, written)
            }
            // Every other task but `compare_import_reports` returns `Ok(())`
            // here (ADR 0016 §4). This one fails, because its exit code 0
            // says that the server passed, and nothing has asked it.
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

/// What the task returns after a run.
///
/// - `report`: the run.
/// - `written`: whether its report files were written.
///
/// # Errors
///
/// [`Error::Message`] with the verdict when not every check passed, the
/// error of `written`, or both in one.
fn verdict(report: &RunReport, written: Result<()>) -> Result<()> {
    if report.passed() {
        return written;
    }
    let files = written.err().map(|error| format!("; then also: {error}"));
    Err(Error::Message(format!(
        "{TASK_NAME}: {}; the lines above name them{}",
        report.verdict(),
        files.unwrap_or_default()
    )))
}

/// Checks the report directory and creates it when it is missing. It must
/// lie outside the media root, which the media server publishes: the report
/// says what is wrong with the site, which is not for its visitors.
///
/// - `report`: the directory, absolute and without `..`.
/// - `media_root`: `settings.media.root`, which need not exist.
///
/// # Errors
///
/// An [`Error::Message`] that names the argument `report` and says what is
/// wrong with the directory.
fn prepare_report_dir(report: &Path, media_root: &Path) -> Result<()> {
    let refuse = |problem: String| {
        Error::Message(format!(
            "Refusing to run task `{TASK_NAME}`: the argument `report` is {:?}, {problem}. \
             Nothing was requested.",
            report.to_string_lossy()
        ))
    };
    let place =
        resolved(report).map_err(|error| refuse(format!("which cannot be resolved ({error})")))?;
    let published = std::path::absolute(media_root)
        .and_then(|root| resolved(&root))
        .map_err(|error| {
            refuse(format!(
                "and settings.media.root cannot be resolved ({error})"
            ))
        })?;
    if place.starts_with(&published) {
        return Err(refuse(
            "inside settings.media.root, which the media server publishes at /storage; give a \
             directory outside it"
                .to_owned(),
        ));
    }
    create_or_require_empty(report).map_err(refuse)
}

/// Writes the two files of the report.
///
/// - `directory`: the directory that [`prepare_report_dir`] accepted.
/// - `report`: the run.
///
/// # Errors
///
/// An [`Error::Message`] that names the file that could not be written.
fn write_report(directory: &Path, report: &RunReport) -> Result<()> {
    for (name, text) in [
        (MARKDOWN_FILE, report.to_markdown()),
        (SUMMARY_FILE, report.to_json()),
    ] {
        write_new_file(&directory.join(name), text.as_bytes()).map_err(|error| {
            Error::Message(format!(
                "{TASK_NAME}: the report file {name} could not be written ({error})"
            ))
        })?;
    }
    Ok(())
}

/// Writes `text` to `out` and flushes it.
///
/// - `out`: stdout, or a test's buffer.
/// - `text`: what to write.
///
/// # Errors
///
/// [`Error::Message`] when `out` does not take it.
fn print(out: &mut (dyn Write + Send), text: &str) -> Result<()> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            Error::Message(format!(
                "{TASK_NAME}: the result could not be written to stdout ({error}), so take the \
                 server as not checked"
            ))
        })
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;
    use crate::domain::smoke::{checks::Check, options::ServerAddress, report::Ledger};

    /// A new directory below the crate's target directory for one test,
    /// which the test removes.
    fn scratch(label: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/tmp")
            .join(format!("smoke-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        dir
    }

    /// A run in which `checks` ended well.
    fn report(checks: &[Check]) -> RunReport {
        let mut ledger = Ledger::default();
        for check in checks {
            ledger.finish(*check);
        }
        let at = "2026-10-14T10:00:00Z".parse().expect("an instant");
        RunReport {
            server: ServerAddress::parse("http://localhost:5150").expect("an address"),
            contract_version: "1.0.0".to_owned(),
            started_at: at,
            finished_at: at,
            requests: 0,
            busy_retries: 0,
            ledger,
        }
    }

    #[test]
    fn only_a_run_that_passed_and_wrote_its_report_is_good() {
        let full = || Err(Error::string("a full disk"));
        assert!(verdict(&report(&Check::ALL), Ok(())).is_ok());
        let message = |report: &RunReport, written| {
            verdict(report, written).expect_err("an error").to_string()
        };
        assert_eq!(message(&report(&Check::ALL), full()), "a full disk");
        assert!(message(&report(&[]), Ok(())).contains("22 were not run in full"));
        assert!(message(&report(&[]), full()).ends_with("; then also: a full disk"));
    }

    #[test]
    fn a_report_is_written_once_outside_the_media_root() {
        let dir = scratch("report");
        let media = dir.join("media");
        fs::create_dir_all(&media).expect("a media root");
        let refusal = prepare_report_dir(&media.join("run"), &media).expect_err("published");
        assert!(refusal.to_string().contains("settings.media.root"));
        assert!(!media.join("run").exists());

        let run = dir.join("run");
        prepare_report_dir(&run, &media).expect("a new directory");
        write_report(&run, &report(&Check::ALL)).expect("written");
        for name in [MARKDOWN_FILE, SUMMARY_FILE] {
            let text = fs::read_to_string(run.join(name)).expect(name);
            assert!(text.contains("home_paging"), "{name}");
        }
        assert!(write_report(&run, &report(&[])).is_err());
        let refusal = prepare_report_dir(&run, &media).expect_err("used");
        assert!(refusal.to_string().contains("not empty"), "{refusal}");
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn an_output_that_cannot_be_written_fails_the_run() {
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
        print(&mut Vec::new(), "PASSED\n").expect("a buffer takes it");
        let error = print(&mut Closed, "PASSED\n").expect_err("a closed pipe");
        assert!(error.to_string().contains("not checked"), "{error}");
    }
}
