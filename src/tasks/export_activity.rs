//! `export_activity`: lists what people changed in backend3 since an instant,
//! for the person who redoes it by hand in the old admin (cutover.md §9.2, the
//! reverse move; ADR 0003 §8; ADR 0011 §5).
//!
//! ```sh
//! backend3-cli task export_activity since:2027-01-15T21:30:00+01:00 \
//!   report:/data/backend3/reverse-move/run-1
//! ```
//!
//! The report has two files: `summary.md`, the list to work through, in the
//! order of the work, and `changes.jsonl`, one line of JSON for each entry by
//! time, for a script or a question. `domain::activity_export` holds what
//! they say, the arguments and why no title and no other content of a record
//! is in either.
//!
//! **It runs on a read-only database**, which the reverse move has made of it
//! before: the lock of ADR 0016 §4 is an advisory one in a `READ ONLY`
//! transaction, and every read is in one `REPEATABLE READ`, `READ ONLY`
//! transaction. On a database that still takes writes it runs too, for a
//! rehearsal, and the summary then says that a later change is missing. It
//! knows this of its own, new session only: a server that runs since before
//! the setting may go on writing, so the summary asks for its restart.
//!
//! What a run does:
//!
//! 1. It checks the arguments, that the log goes back to the instant (the log
//!    is append-only, so its first entry never changes), and the directory,
//!    which it creates when it is missing. A refused run leaves nothing.
//! 2. Under the task lock it checks the directory again, because another run
//!    may have filled it meanwhile, and reads the log in batches of
//!    [`BATCH`] entries, each written before the next one is read, so the
//!    memory stays flat.
//! 3. It writes both files under temporary names, for the owner only (mode
//!    `0600`), syncs them, and gives `summary.md` its name last. So a
//!    directory with a `summary.md` holds a complete report. A run that fails
//!    removes what it wrote; where that is impossible, its error says so.
//! 4. It prints one line with the numbers. A report whose line stdout does
//!    not take is complete and stays, and the error says where it is.
//!
//! **A run that finds the lock held** says so, writes nothing and exits with 0,
//! the general rule of ADR 0016 §4. The two tasks that fail then answer a
//! question with their exit code, which a gate reads (ADR 0123, ADR 0143).
//! The answer of this one is the report, which a person reads: a skipped run
//! has checked before that its directory is empty, so there is nothing in it
//! that could be taken for a complete list.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use chrono::{DateTime, Utc};
use loco_rs::{model::ModelResult, prelude::*};
use sea_orm::{AccessMode, DatabaseTransaction, IsolationLevel, TransactionTrait};

use crate::{
    app::clock,
    domain::activity_export::{
        CHANGES_FILE, Change, ExportOptions, Head, MediaSection, REPORT, RecordSection, SKIPPED,
        SUMMARY_FILE, TASK_NAME, Totals, UNFINISHED_SUFFIX, check_dir_outside_media_root,
        check_reaches, in_redo_order, push_change_line, push_end_line, render_done, render_end,
        render_head,
    },
    models::{
        activity_export::{
            by_record, by_time, count_listed, counted, first_instant, media_backwards, resources,
        },
        job_queue, private_dir,
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::{MediaSettings, Settings},
};

/// The most entries of one batch. An entry of the log is a few hundred bytes.
pub const BATCH: u32 = 500;

/// The task: `backend3-cli task export_activity since:<instant>
/// report:<directory>`.
pub struct ExportActivity;

/// What one export needs to know.
#[derive(Debug, Clone, Copy)]
pub struct Export<'a> {
    /// The instant from which on the changes are listed, itself included.
    pub since: DateTime<Utc>,
    /// The application clock's instant, which the summary names.
    pub now: DateTime<Utc>,
    /// The directory of the report, absolute and plain.
    pub dir: &'a Path,
    /// `settings.media`: the directory must lie outside its `root`, and the
    /// summary names its `root` and `trash_dir`.
    pub media: &'a MediaSettings,
    /// The origin of backend3's admin (`settings.admin_auth.origin`), for the
    /// addresses of the records.
    pub origin: &'a str,
    /// The most entries of one batch ([`BATCH`] for the task).
    pub batch: u32,
}

#[async_trait]
impl Task for ExportActivity {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Lists what people changed since since:<RFC 3339 instant>, for the reverse \
                     move (cutover.md §9.2), into report:<a new or empty private directory>; \
                     reads the database only, so it runs on a read-only one"
                .to_owned(),
        }
    }

    /// Checks the arguments, then runs [`export`] under the task lock and
    /// prints how many entries it listed.
    ///
    /// - `ctx`: the application context: the database, the clock,
    ///   `settings.media` and `settings.admin_auth.origin`.
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which an
    ///   argument given twice is told.
    ///
    /// # Errors
    ///
    /// Every refusal of `ExportOptions::from_arguments` and `check_reaches`,
    /// settings that do not read and a directory that [`export`] refuses,
    /// before the lock is taken; the errors of [`with_task_lock`] and of
    /// [`export`]; and a stdout that does not take the last line, after which
    /// the report is there all the same ([`say`]). A run that finds the lock
    /// held returns `Ok(())` (the module documentation says why).
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let now = clock(ctx)?.now();
        let options =
            ExportOptions::from_arguments(&vars.cli, vars.args(), now).map_err(refusal)?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        check_reaches(options.since, first_instant(&ctx.db).await?).map_err(refusal)?;
        let dir = options.report.as_path();
        // Also for a run that the lock then skips: it exits with 0, so an
        // older report in its directory would be read as its own.
        prepare_dir(dir, &settings.media.root).await?;
        let export_options = Export {
            since: options.since,
            now,
            dir,
            media: &settings.media,
            origin: settings.admin_auth.origin.as_str(),
            batch: BATCH,
        };
        let outcome = with_task_lock(&ctx.db, &self.task().name, || {
            export(&ctx.db, export_options)
        })
        .await?;
        say(&mut io::stdout(), &outcome, dir)
    }
}

/// The task's error for a refused argument: its text, for the operator.
fn refusal(refusal: impl std::error::Error) -> Error {
    Error::Message(refusal.to_string())
}

/// Writes the last line of a run to `out` and flushes it.
///
/// - `out`: stdout, or a test's buffer.
/// - `outcome`: what the run did.
/// - `dir`: the directory of the report.
///
/// # Errors
///
/// An output that does not take the line. The report is not removed for it,
/// because it is complete; so the message names it.
fn say(out: &mut (dyn Write + Send), outcome: &TaskLockOutcome<Totals>, dir: &Path) -> Result<()> {
    let line = match outcome {
        TaskLockOutcome::Ran(totals) => render_done(dir, *totals),
        TaskLockOutcome::AlreadyRunning => SKIPPED.to_owned(),
    };
    out.write_all(line.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            let left = match outcome {
                TaskLockOutcome::Ran(_) => {
                    format!(
                        "The report itself is complete, in {:?}.",
                        dir.to_string_lossy()
                    )
                }
                TaskLockOutcome::AlreadyRunning => {
                    "Another run of this task holds its lock, so this one wrote no report."
                        .to_owned()
                }
            };
            Error::Message(format!(
                "{TASK_NAME}: the last line could not be written to stdout ({error}). {left}"
            ))
        })
}

/// One export, as [`ExportActivity`] runs it under its lock (the module
/// documentation).
///
/// - `db`: the application's pool; every read of the log is in one
///   transaction of its own.
/// - `options`: what to list and where to.
///
/// Returns how many entries the report lists and counts.
///
/// # Errors
///
/// Before anything is read, a directory inside the media root, not a
/// directory, not empty, or that cannot be created or listed, each naming the
/// argument `report`. Then a failed query and a file that cannot be written:
/// what was written is removed, so the directory is empty again. If it cannot
/// be removed, the error says that too.
pub async fn export(db: &DatabaseConnection, options: Export<'_>) -> Result<Totals> {
    prepare_dir(options.dir, &options.media.root).await?;
    let written = write_report(db, options).await;
    let Err(error) = &written else {
        return written;
    };
    let dir = options.dir.to_path_buf();
    match blocking(move || remove_files(&dir)).await {
        Ok(()) => written,
        Err(left) => Err(Error::Message(format!("{error}; {left}"))),
    }
}

/// Checks the directory of the report and creates it when it is missing, on
/// a blocking thread.
///
/// - `dir`: the directory, absolute and plain.
/// - `media_root`: `settings.media.root`.
///
/// # Errors
///
/// An [`Error::Message`] that names the argument `report` and the path.
async fn prepare_dir(dir: &Path, media_root: &Path) -> Result<()> {
    let (dir, media_root) = (dir.to_path_buf(), media_root.to_path_buf());
    blocking(move || {
        let refuse = |problem: String| {
            Error::Message(format!(
                "Refusing to run task `{TASK_NAME}`: the argument `{REPORT}` is {:?}, {problem}. \
                 Nothing was written.",
                dir.to_string_lossy()
            ))
        };
        // Before anything is created, so that no part of the path appears
        // below the published root.
        let (resolved_dir, resolved_root) =
            private_dir::resolve_beside_media_root(&dir, &media_root).map_err(refuse)?;
        check_dir_outside_media_root(&resolved_dir, &resolved_root).map_err(refusal)?;
        private_dir::create_or_check_empty(&dir).map_err(refuse)
    })
    .await
}

/// A file of the report while it is written, under its temporary name.
struct Unfinished {
    /// The open file, at its end.
    file: File,
}

impl Unfinished {
    /// Creates the file `name` of the report in `dir`.
    async fn create(dir: &Path, name: &str) -> Result<Self> {
        let path = dir.join(format!("{name}{UNFINISHED_SUFFIX}"));
        let file =
            blocking(move || private_dir::create_file(&path).map_err(|error| file_error(&error)))
                .await?;
        Ok(Self { file })
    }

    /// Writes `bytes` at the end.
    async fn append(self, bytes: impl AsRef<[u8]> + Send + 'static) -> Result<Self> {
        let mut file = self.file;
        blocking(move || {
            file.write_all(bytes.as_ref())
                .map_err(|error| file_error(&error))?;
            Ok(Self { file })
        })
        .await
    }

    /// Syncs the file to disk and closes it.
    async fn close(self) -> Result<()> {
        blocking(move || self.file.sync_all().map_err(|error| file_error(&error))).await
    }
}

/// Writes both files and gives them their names.
///
/// - `db`, `options`: as for [`export`]; the directory exists and is empty.
///
/// # Errors
///
/// A failed query or file operation; the caller removes the files.
async fn write_report(db: &DatabaseConnection, options: Export<'_>) -> Result<Totals> {
    let changes = Unfinished::create(options.dir, CHANGES_FILE).await?;
    let summary = Unfinished::create(options.dir, SUMMARY_FILE).await?;
    // Asked outside the transaction, which is read-only on every database. It
    // is the answer of this process's own session, and `render_head` promises
    // no more than that.
    let database_takes_writes = !job_queue::refuses_writes(db).await.map_err(Error::wrap)?;
    // `REPEATABLE READ`, so that every batch and both files see one log, and
    // `READ ONLY`, so that PostgreSQL refuses any write in it.
    let txn = db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    let not_listed = counted(&txn, options.since).await?;
    let totals = Totals {
        listed: count_listed(&txn, options.since).await?,
        ..Totals::of(&not_listed)
    };

    let changes = write_changes(changes, &txn, options, totals).await?;
    let summary = summary
        .append(render_head(&Head {
            since: options.since,
            made_at: options.now,
            database_takes_writes,
            totals,
            origin: options.origin,
        }))
        .await?;
    let summary = write_sections(summary, &txn, options, totals).await?;
    let summary = summary.append(render_end(&not_listed, totals)).await?;
    // Nothing to keep: ending it frees the connection at once.
    txn.rollback().await?;

    changes.close().await?;
    summary.close().await?;
    let dir = options.dir.to_path_buf();
    blocking(move || finish(&dir).map_err(|error| file_error(&error))).await?;
    Ok(totals)
}

/// Writes the lines of `changes.jsonl`, by time, and its last line.
///
/// - `file`: the empty file.
/// - `txn`: the transaction of the report.
/// - `options`: as for [`export`].
/// - `totals`: the numbers that the last line gives.
///
/// # Errors
///
/// A failed query or write, and a number of lines that is not the one that
/// was counted.
async fn write_changes(
    mut file: Unfinished,
    txn: &DatabaseTransaction,
    options: Export<'_>,
    totals: Totals,
) -> Result<Unfinished> {
    let mut listed = 0;
    let mut last = None;
    loop {
        let batch = by_time(txn, options.since, last.as_ref(), options.batch).await?;
        let mut lines = Vec::new();
        for change in &batch {
            push_change_line(&mut lines, change).map_err(|error| file_error(&error.into()))?;
            listed += 1;
        }
        last = batch.into_iter().next_back();
        if last.is_none() {
            break;
        }
        file = file.append(lines).await?;
    }
    check_complete(CHANGES_FILE, listed, totals)?;
    let mut end = Vec::new();
    push_end_line(&mut end, totals).map_err(|error| file_error(&error.into()))?;
    file.append(end).await
}

/// Writes the sections of `summary.md`: the media library, then each
/// resource.
///
/// - `file`: the file with its head.
/// - `txn`, `options`, `totals`: as for [`write_changes`].
///
/// # Errors
///
/// As [`write_changes`].
async fn write_sections(
    mut file: Unfinished,
    txn: &DatabaseTransaction,
    options: Export<'_>,
    totals: Totals,
) -> Result<Unfinished> {
    let Export {
        since,
        media,
        origin,
        batch,
        ..
    } = options;
    let mut listed = 0;
    let mut out = MediaSection::heading(&media.root, &media.trash_dir);
    let mut section = MediaSection::default();
    let mut last: Option<Change> = None;
    loop {
        let read = media_backwards(txn, since, last.as_ref(), batch).await?;
        for change in &read {
            section.push(&mut out, change);
            listed += 1;
        }
        last = read.into_iter().next_back();
        if last.is_none() {
            break;
        }
        file = file.append(std::mem::take(&mut out)).await?;
    }
    // Without an operation, the heading would lead to nothing.
    if listed == 0 {
        out.clear();
    }

    let found = resources(txn, since).await?;
    for resource in in_redo_order(&found) {
        let mut section = RecordSection::begin(&mut out, resource, origin);
        let mut last: Option<Change> = None;
        loop {
            let read: ModelResult<Vec<Change>> =
                by_record(txn, since, resource, last.as_ref(), batch).await;
            let read = read?;
            for change in &read {
                section.push(&mut out, change);
                listed += 1;
            }
            last = read.into_iter().next_back();
            if last.is_none() {
                break;
            }
            file = file.append(std::mem::take(&mut out)).await?;
        }
        section.end(&mut out);
    }
    check_complete(SUMMARY_FILE, listed, totals)?;
    file.append(out).await
}

/// Checks that a file has every entry that was counted, so that an entry
/// which no section takes cannot go missing without a word.
///
/// - `file`: the file's name.
/// - `listed`: how many entries it has.
/// - `totals`: what was counted in the same transaction.
///
/// # Errors
///
/// An [`Error::Message`] that names the file and both numbers.
fn check_complete(file: &str, listed: u64, totals: Totals) -> Result<()> {
    if listed == totals.listed {
        return Ok(());
    }
    Err(Error::Message(format!(
        "{TASK_NAME}: {file} has {listed} of the {} entries that the log holds, which is a defect \
         of the task; no report was written",
        totals.listed
    )))
}

/// Gives the files their names, the summary last, and syncs the directory, so
/// that the names outlive a crash.
///
/// - `dir`: the directory of the report.
///
/// # Errors
///
/// The operating system's error; a file of either name may be left.
fn finish(dir: &Path) -> io::Result<()> {
    for name in [CHANGES_FILE, SUMMARY_FILE] {
        fs::rename(
            dir.join(format!("{name}{UNFINISHED_SUFFIX}")),
            dir.join(name),
        )?;
    }
    File::open(dir)?.sync_all()
}

/// Removes what a failed run wrote, under the temporary and the final names,
/// the summary first. The directory was empty when the run began, so nothing
/// of these names is another run's.
///
/// - `dir`: the directory of the report.
///
/// # Errors
///
/// An [`Error::Message`] that names the file that is still there.
fn remove_files(dir: &Path) -> Result<()> {
    for name in [SUMMARY_FILE, CHANGES_FILE] {
        for path in [
            dir.join(name),
            dir.join(format!("{name}{UNFINISHED_SUFFIX}")),
        ] {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(Error::Message(format!(
                        "what it wrote is still in {:?}, because it could not be removed \
                         ({error}); it is not a complete report, so remove the directory",
                        path.to_string_lossy()
                    )));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The error of a file operation, with what the run leaves behind. The
/// operating system's text names no content.
fn file_error(error: &io::Error) -> Error {
    Error::Message(format!(
        "{TASK_NAME}: the report could not be written ({error}); there is no report"
    ))
}

/// Runs file-system work on tokio's blocking pool, which the task awaits.
///
/// - `work`: the work.
///
/// # Errors
///
/// The work's own error, and an [`Error::Message`] when it panicked.
async fn blocking<T, F>(work: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work).await.map_err(|_| {
        Error::Message(format!(
            "{TASK_NAME}: the file-system work did not finish; there is no report"
        ))
    })?
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A directory below the git-ignored `target/tmp`, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        /// Creates the directory. `label` and the process id keep parallel
        /// tests apart.
        fn new(label: &str) -> Self {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("export-activity-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("a scratch directory");
            Self(dir)
        }

        /// The names in the directory, sorted.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .expect("the directory")
                .map(|entry| entry.expect("an entry").file_name().into_string())
                .collect::<Result<_, _>>()
                .expect("UTF-8");
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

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
    fn a_last_line_that_cannot_be_written_says_what_the_run_left() {
        let dir = Path::new("/data/backend3/reverse-move/run-1");
        let totals = Totals {
            listed: 3,
            ..Totals::default()
        };
        for (outcome, line, left) in [
            (
                TaskLockOutcome::Ran(totals),
                render_done(dir, totals),
                "The report itself is complete, in \"/data/backend3/reverse-move/run-1\".",
            ),
            (
                TaskLockOutcome::AlreadyRunning,
                SKIPPED.to_owned(),
                "Another run of this task holds its lock, so this one wrote no report.",
            ),
        ] {
            let mut buffer = Vec::new();
            say(&mut buffer, &outcome, dir).expect("a buffer takes it");
            assert_eq!(buffer, line.as_bytes());
            let error = say(&mut Closed, &outcome, dir)
                .expect_err("a closed pipe")
                .to_string();
            assert!(error.contains("could not be written to stdout"), "{error}");
            assert!(error.ends_with(left), "{error}");
        }
    }

    /// A directory with a `summary.md` holds a complete report, so the summary
    /// gets its name last: when it cannot, `changes.jsonl` already has its own.
    #[test]
    fn the_summary_gets_its_name_after_the_other_file() {
        let scratch = Scratch::new("finish");
        for name in ["changes.jsonl.part", "summary.md.part"] {
            fs::write(scratch.0.join(name), name).expect("a file");
        }
        // A file cannot take the name of a directory.
        fs::create_dir(scratch.0.join("summary.md")).expect("a directory");
        finish(&scratch.0).expect_err("a taken name");
        assert_eq!(
            scratch.names(),
            ["changes.jsonl", "summary.md", "summary.md.part"]
        );

        fs::remove_dir(scratch.0.join("summary.md")).expect("removed");
        fs::rename(
            scratch.0.join("changes.jsonl"),
            scratch.0.join("changes.jsonl.part"),
        )
        .expect("renamed back");
        finish(&scratch.0).expect("both names are free");
        assert_eq!(scratch.names(), ["changes.jsonl", "summary.md"]);
        for name in ["changes.jsonl", "summary.md"] {
            let text = fs::read_to_string(scratch.0.join(name)).expect(name);
            assert_eq!(text, format!("{name}.part"));
        }
    }

    #[test]
    fn a_file_that_a_failed_run_cannot_remove_is_named() {
        const FILES: [&str; 4] = [
            "changes.jsonl",
            "changes.jsonl.part",
            "summary.md",
            "summary.md.part",
        ];
        let scratch = Scratch::new("remove");
        remove_files(&scratch.0).expect("nothing to remove");
        for name in FILES {
            fs::write(scratch.0.join(name), "x").expect("a file");
        }
        remove_files(&scratch.0).expect("removed");
        assert_eq!(scratch.names(), [""; 0]);
        for name in FILES {
            // `remove_file` removes no directory.
            let left = scratch.0.join(name);
            fs::create_dir(&left).expect("a directory");
            let error = remove_files(&scratch.0)
                .expect_err("a file that stays")
                .to_string();
            for words in [
                format!("what it wrote is still in {left:?}"),
                "it is not a complete report, so remove the directory".to_owned(),
            ] {
                assert!(error.contains(&words), "{words}: {error}");
            }
            fs::remove_dir(&left).expect("removed");
        }
    }

    #[test]
    fn a_file_with_another_number_of_entries_than_the_log_is_an_error() {
        let totals = Totals {
            listed: 3,
            ..Totals::default()
        };
        check_complete(SUMMARY_FILE, 3, totals).expect("every entry");
        for listed in [2, 4] {
            let error = check_complete(SUMMARY_FILE, listed, totals)
                .expect_err("another number")
                .to_string();
            assert!(
                error.contains(&format!("summary.md has {listed} of the 3 entries")),
                "{error}"
            );
        }
    }
}
