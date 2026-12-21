//! `content_normalize`: brings every stored rich-text body of the posts and
//! pages back to `S(normalise(content))` under the current policy and key,
//! writing a new tag, or a new body with its revision, only where one is
//! needed (ADR 0013 §6, editor.md §8.3, data-migration.md §7.3).
//!
//! ```sh
//! backend3-cli task content_normalize              # dry run: reports and writes the report, writes nothing to the database
//! backend3-cli task content_normalize mode:apply   # writes the new tags and bodies
//! backend3-cli task content_normalize mode:apply report:/tmp/content_normalize/after-rotation
//! ```
//!
//! An operator runs it after a change of `POLICY_VERSION`, after a key
//! rotation (with the old key as `previous_key`, before that key is
//! removed), after a lost key and after a backup was restored into another
//! environment (editor.md §8.3), and when
//! `backend3_rich_text_read_resanitized_total` rises: a dry run first, then
//! `mode:apply` once its report reads right. Which rows it selects, what it
//! writes for each, its entries and the form of its output and report are
//! `domain::content_normalize`'s; its reads and writes are
//! `models::content_normalize`'s.
//!
//! What a run does, all of it under the task lock (ADR 0016 §4):
//!
//! 1. **The report directory.** The `report` argument, or a new directory
//!    below `/tmp/content_normalize` named after the run's start and mode,
//!    is checked to lie outside `settings.media.root`, which the media
//!    server publishes, on the canonical form of its nearest existing
//!    ancestor, before anything is created; it is then created, with its
//!    missing parents, readable by the owner only, or, when it exists, used
//!    only while it is an empty directory, so a run never mixes with another
//!    run's report.
//! 2. **The rows.** It reads the posts, then the pages, with a body, live or
//!    in the trash, in batches of at most 100 rows and 16 MiB
//!    (`models::content_normalize::read_batch`), and for each one the verdict
//!    on its tag and `S(normalise(content))`, made with its new tag and, for
//!    a body off the fixed point, its diff, on a blocking thread under one of
//!    the sanitiser's permits (`ContentSanitising::renormalise`).
//! 3. **What it writes.** A selected row whose bytes are at the fixed point
//!    gets only the policy and the tag, with no revision; one whose bytes are
//!    not gets the new body with its revision and entry by the system; a
//!    refused body keeps its bytes and its tag. The replaced bytes of every
//!    body that it rewrites, or would rewrite, go into the report directory
//!    first, as `<table>-<id>.before.html`, with the diff as
//!    `<table>-<id>.diff`, so a failed file write stops the run before that
//!    row is written. In the default directory, which lies in the pod's
//!    small `/tmp`, the two files of a row are first counted against
//!    `DEFAULT_REPORT_BUDGET`, and a row that would pass it stops the run
//!    before its files and its write, naming the argument `report`. A dry
//!    run writes nothing to the database. Each write is a compare-and-set on
//!    what was read: a row that changed meanwhile is skipped, and the change
//!    stands.
//! 4. **The end.** After the last row, or after an error stopped the run,
//!    an applying run that wrote a tag alone writes the run's one entry that
//!    counts those rows, and every run writes `summary.json` into the report
//!    directory, last, then prints its counts and what became of that entry
//!    (written, not needed, or failed). The run's error is the first of the
//!    walk's, the summary's and the entry's, with the others' messages after
//!    it. A run that refused a body fails after the other rows, naming the
//!    summary. Every report file is created new (never overwriting one) and
//!    readable by the owner only (mode `0600`), and synced to disk.
//!
//! A run that finds the lock held prints one line and returns successfully.
//! A second run after a successful `mode:apply` writes nothing: every row it
//! selected is at the fixed point under the current tag by then. Each row is
//! written on its own, so an interrupted run leaves every row either as it
//! was or as the run wrote it, and the next run takes up the rest; only the
//! run's one entry for the new tags is then missing, for the tags that it
//! wrote before it stopped.

use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;

use crate::{
    app::clock,
    domain::{
        content_normalize::{
            BEFORE_SUFFIX, DIFF_SUFFIX, Mode, NormalizeOptions, Outcome, Plan, ReportBudget,
            RetagEntry, RowReport, RunSummary, SKIPPED_RUN, SUMMARY_FILE, Step, TASK_NAME, Totals,
            check_report_outside_media_root, plan, removal_counts, render_footer, render_header,
            render_row, retag_details, rewrite_details, row_file_stem, rule_counts, sha256_hex,
            summary_json,
        },
        rich_text::integrity::{ContentEntity, Verdict, verify},
    },
    models::{
        content::{ContentSanitising, Renormalised, RenormalisedBody},
        content_normalize::{ReadBatches, StoredRow, read_batch, record_retags, retag, rewrite},
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::Settings,
};

/// The mode of every report file: read and write for the owner only. The
/// umask can only take bits away.
pub const REPORT_FILE_MODE: u32 = 0o600;

/// The mode of a report directory that a run creates, and of the parents it
/// creates for it: the owner only.
pub const REPORT_DIR_MODE: u32 = 0o700;

/// The task: `backend3-cli task content_normalize [mode:dry-run|mode:apply]
/// [report:<directory>]`.
pub struct ContentNormalize;

#[async_trait]
impl Task for ContentNormalize {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Brings every post and page body back to S(normalise(content)) under the \
                     current policy and key: reports it (mode:dry-run, the default), or writes \
                     new tags, and new bodies with their revisions (mode:apply) (editor.md §8.3)"
                .to_owned(),
        }
    }

    /// Checks the arguments, then runs [`normalize`] under the task lock,
    /// printing to stdout.
    ///
    /// - `ctx`: the application context: the database, the app clock, the
    ///   content write service in the shared store (`App::after_context`)
    ///   and `settings.media.root`.
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which an
    ///   argument given twice is told.
    ///
    /// # Errors
    ///
    /// Every refusal of `NormalizeOptions::from_arguments`, before the lock
    /// is taken; settings that do not read and a context without the content
    /// write service; the errors of [`with_task_lock`] and of [`normalize`];
    /// and a stdout that does not take [`SKIPPED_RUN`]. A run that finds the
    /// lock held returns `Ok(())`.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let started_at = clock(ctx)?.now();
        let options = NormalizeOptions::from_arguments(&vars.cli, vars.args(), started_at)
            .map_err(|refusal| Error::Message(refusal.to_string()))?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let sanitising = ctx.shared_store.get::<ContentSanitising>().ok_or_else(|| {
            Error::string(
                "content_normalize: the content write service is missing from the shared \
                 store; App::after_context registers it, so this context was not built by \
                 App::boot. Nothing was read or written.",
            )
        })?;
        let (db, sanitising, options_ref) = (&ctx.db, &sanitising, &options);
        let media_root = settings.media.root.as_path();
        let stdout = &mut io::stdout();
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async move {
            normalize(db, sanitising, options_ref, started_at, media_root, stdout).await
        })
        .await?;
        match outcome {
            TaskLockOutcome::Ran(totals) => tracing::info!(
                task = TASK_NAME,
                mode = options.mode.as_str(),
                posts_read = totals.posts.read,
                posts_retagged = totals.posts.retag,
                posts_rewritten = totals.posts.rewrite,
                pages_read = totals.pages.read,
                pages_retagged = totals.pages.retag,
                pages_rewritten = totals.pages.rewrite,
                skipped = totals.posts.skipped + totals.pages.skipped,
                "normalised the stored rich-text bodies"
            ),
            TaskLockOutcome::AlreadyRunning => print(&mut io::stdout(), SKIPPED_RUN)?,
        }
        Ok(())
    }
}

/// One run of the task, as [`ContentNormalize`] runs it under its lock: the
/// report directory, every row of the posts and then the pages, the run's
/// entry for the new tags, the summary and the counts (the module
/// documentation).
///
/// - `db`: the application's pool, on which every write is a transaction or
///   a statement of its own.
/// - `sanitising`: the content write service of the process, whose
///   sanitiser, permits and key ring the run uses.
/// - `options`: the checked arguments.
/// - `started_at`: the run's start on the app clock, which the summary
///   records.
/// - `media_root`: `settings.media.root`, which the report directory must
///   lie outside.
/// - `out`: where the lines go: stdout in the task, a buffer in a test.
///
/// Returns the counts of the run.
///
/// # Errors
///
/// Before anything is read: a report directory inside the media root, not
/// a directory, not empty, or that cannot be created or listed, each naming
/// the argument `report`. While the rows are read: a failed query or write,
/// a report file that cannot be written, a report that would pass its
/// budget (`options.report_budget`, naming the argument `report`) and a
/// sanitiser that is busy or panicked; the rows done before it stay done,
/// the run's entry for the new tags and the summary are still written, and
/// a second run takes up the rest. Then a summary or an entry for the new
/// tags that could not be written; when more than one of these failed, the
/// error is the first, with the others' messages after it. At the end:
/// `domain::content_normalize::Incomplete` when a body was refused. A failed
/// write to `out` too.
pub async fn normalize(
    db: &DatabaseConnection,
    sanitising: &ContentSanitising,
    options: &NormalizeOptions,
    started_at: DateTime<Utc>,
    media_root: &Path,
    out: &mut (dyn Write + Send),
) -> Result<Totals> {
    let report = options.report.clone();
    let root = media_root.to_path_buf();
    blocking(move || prepare_report_dir(&report, &root)).await??;
    print(out, &render_header(options.mode, &options.report))?;
    let mut run = RunState {
        totals: Totals::default(),
        rows: Vec::new(),
        budget: options.report_budget.map(ReportBudget::new),
    };
    let walked = walk(db, sanitising, options, &mut run, out).await;
    // The new tags of the rows done so far are committed, so their entry is
    // written whatever stopped the run.
    let entry = match (options.mode, retag_details(&run.totals)) {
        (Mode::Apply, Some(details)) => Some(record_retags(db, details).await),
        _ => None,
    };
    let retag_entry = match &entry {
        None => RetagEntry::NotNeeded,
        Some(Ok(_)) => RetagEntry::Written,
        Some(Err(_)) => RetagEntry::Failed,
    };
    let summary = summary_json(&RunSummary {
        mode: options.mode,
        started_at,
        complete: walked.is_ok(),
        totals: &run.totals,
        retag_entry,
        rows: &run.rows,
    });
    let summary_written =
        write_report_file(&options.report, SUMMARY_FILE, summary.into_bytes()).await;
    print(out, &render_footer(options.mode, &run.totals, retag_entry))?;
    let entry_written = match entry {
        Some(Err(error)) => Err(Error::Message(format!(
            "{TASK_NAME}: the new tags were written, but the activity entry that counts them \
             was not ({error})"
        ))),
        None | Some(Ok(_)) => Ok(()),
    };
    // The error that stopped the run first, since it is the cause of the
    // others; theirs follow it, so that a failed entry is never hidden
    // behind the walk's error.
    first_of([walked, summary_written, entry_written])?;
    run.totals
        .finished(&options.report)
        .map_err(|incomplete| Error::Message(incomplete.to_string()))?;
    Ok(run.totals)
}

/// The first error of `results`, with the messages of the later errors
/// after its own, or `Ok(())` when none failed. A single error is returned
/// as it is.
///
/// - `results`: the results, the one that stopped the run first.
///
/// # Errors
///
/// The first error, as an [`Error::Message`] that also holds the later
/// ones when there are any.
fn first_of<const N: usize>(results: [Result<()>; N]) -> Result<()> {
    let mut errors = results.into_iter().filter_map(Result::err);
    let Some(first) = errors.next() else {
        return Ok(());
    };
    let later: Vec<String> = errors.map(|error| error.to_string()).collect();
    if later.is_empty() {
        return Err(first);
    }
    Err(Error::Message(format!(
        "{first}; then also: {}",
        later.join("; then also: ")
    )))
}

/// What a run has done so far.
#[derive(Debug)]
struct RunState {
    /// The counts.
    totals: Totals,
    /// Every selected row, for the summary.
    rows: Vec<RowReport>,
    /// The bytes of row files that the run may still write into its report
    /// directory, `None` for no bound (`NormalizeOptions::report_budget`).
    budget: Option<ReportBudget>,
}

/// Every row of the posts and then the pages, in batches, each through
/// [`normalize_row`].
///
/// - `db`, `sanitising`, `options`, `out`: as for [`normalize`].
/// - `run`: what the run has done, which this adds to.
///
/// # Errors
///
/// The first error of a read or of [`normalize_row`].
async fn walk(
    db: &DatabaseConnection,
    sanitising: &ContentSanitising,
    options: &NormalizeOptions,
    run: &mut RunState,
    out: &mut (dyn Write + Send),
) -> Result<()> {
    for entity in ContentEntity::ALL {
        let mut after = i64::MIN;
        loop {
            let batch = read_batch(db, entity, after, ReadBatches::TASK).await?;
            let Some(last) = batch.last() else {
                break;
            };
            after = last.id;
            for row in batch {
                normalize_row(db, sanitising, options, entity, row, run, out).await?;
            }
        }
    }
    Ok(())
}

/// One row: its verdict and `S(normalise(content))`, the plan, the report
/// files of a rewrite, the write of an applying run, its count, and its line
/// and summary entry when it was selected.
///
/// - `db`, `sanitising`, `options`, `out`: as for [`normalize`].
/// - `entity`: the row's table.
/// - `row`: the row as read.
/// - `run`: what the run has done, which this adds to.
///
/// # Errors
///
/// A sanitiser that is busy or panicked, a report file that cannot be
/// written, a failed write, and a failed write to `out`.
async fn normalize_row(
    db: &DatabaseConnection,
    sanitising: &ContentSanitising,
    options: &NormalizeOptions,
    entity: ContentEntity,
    row: StoredRow,
    run: &mut RunState,
    out: &mut (dyn Write + Send),
) -> Result<()> {
    // `read_batch` reads no NULL body; such a row has nothing to normalise.
    let Some(body) = row.content.clone() else {
        return Ok(());
    };
    let verdict = verify(&row.stored_body(entity), sanitising.integrity());
    let renormalised = sanitising
        .renormalise(entity, row.id, body.clone())
        .await?
        .map_err(|busy| {
            Error::Message(format!(
                "{TASK_NAME}: no sanitiser permit became free for {} {} ({busy}); the rows \
                 before it are done, and a second run takes up the rest",
                entity.as_str(),
                row.id
            ))
        })?;
    let (settled, refusal) = match renormalised {
        Renormalised::Settled(settled) => (Some(settled), None),
        Renormalised::Refused(refusal) => (None, Some(refusal)),
    };
    let outcome = match &settled {
        None => Outcome::Refused,
        Some(settled) if settled.stored.html() == body => Outcome::Unchanged,
        Some(_) => Outcome::Changed,
    };
    let plan = plan(verdict, outcome);
    let step = match (plan, &settled) {
        (Plan::Leave, _) => {
            run.totals.count(entity, plan, Step::Planned);
            return Ok(());
        }
        (Plan::Refuse, _) | (_, None) => Step::Refused,
        (Plan::Retag, Some(settled)) => match options.mode {
            Mode::DryRun => Step::Planned,
            Mode::Apply => {
                if retag(db, entity, &row, &settled.stored).await? {
                    Step::Written { revision_no: None }
                } else {
                    Step::Skipped
                }
            }
        },
        (Plan::Rewrite, Some(settled)) => {
            let target = RowRewrite {
                entity,
                row: &row,
                body: &body,
                verdict,
                settled,
            };
            rewrite_row(db, options, &mut run.budget, target).await?
        }
    };
    run.totals.count(entity, plan, step);
    let report = settled.as_ref().map(|settled| &settled.report);
    let reported = RowReport {
        entity,
        id: row.id,
        verdict,
        plan,
        step,
        before_sha256: sha256_hex(&body),
        after_sha256: settled
            .as_ref()
            .map(|settled| sha256_hex(settled.stored.html())),
        rules: report.map(rule_counts).unwrap_or_default(),
        removals: report.map(removal_counts).unwrap_or_default(),
        // The findings that an admin write's check would make of `c'`
        // (editor.md §7.6: the task never calls `validate_content`, and
        // records them instead), for the selected rows only: a row left
        // alone holds bytes that the write service or the import stored
        // under the current tag, whose own checks or report had them.
        images_without_alt: report
            .map(|report| report.images_without_alt().to_vec())
            .unwrap_or_default(),
        wide_images: report
            .map(|report| report.wide_images().to_vec())
            .unwrap_or_default(),
        refusal,
    };
    print(out, &render_row(&reported))?;
    run.rows.push(reported);
    Ok(())
}

/// A row whose body is off the fixed point, for [`rewrite_row`].
struct RowRewrite<'a> {
    /// The row's table.
    entity: ContentEntity,
    /// The row as read, whose `updated_at` and bytes the write compares.
    row: &'a StoredRow,
    /// Its stored body.
    body: &'a str,
    /// The verdict on its tag, for the entry's details.
    verdict: Verdict,
    /// `S(normalise(body))` with its tag, the normaliser's report and the
    /// diff.
    settled: &'a RenormalisedBody,
}

/// A row whose body is off the fixed point: its replaced bytes and its diff
/// into the report directory first, once the budget has taken them, then,
/// in an applying run, the new body with its revision and entry
/// (`models::content_normalize::rewrite`).
///
/// - `db`, `options`: as for [`normalize`].
/// - `budget`: the run's budget of row files, which takes this row's, or
///   `None` for no bound.
/// - `target`: the row, its body, the verdict on its tag and what the
///   normaliser made of it.
///
/// Returns the step that the row took: planned in a dry run, written with
/// its revision's number, or skipped when a save came in between.
///
/// # Errors
///
/// A report whose budget this row's files would pass, before any file of
/// the row is written; a report file that cannot be written; and a failed
/// write.
async fn rewrite_row(
    db: &DatabaseConnection,
    options: &NormalizeOptions,
    budget: &mut Option<ReportBudget>,
    target: RowRewrite<'_>,
) -> Result<Step> {
    let RowRewrite {
        entity,
        row,
        body,
        verdict,
        settled,
    } = target;
    let stem = row_file_stem(entity, row.id);
    let diff = settled.diff.clone().unwrap_or_default();
    if let Some(budget) = budget {
        // Both files or neither: the operator never finds a row's replaced
        // bytes without its diff. A `usize` always fits a `u64` here.
        let needed = u64::try_from(body.len() + diff.len()).unwrap_or(u64::MAX);
        budget.take(needed).map_err(|full| {
            Error::Message(format!(
                "{TASK_NAME}: {} {}: {full}",
                entity.as_str(),
                row.id
            ))
        })?;
    }
    // The replaced bytes reach the report before the row changes, so a run
    // that stops between the two has lost no byte.
    write_report_file(
        &options.report,
        &format!("{stem}{BEFORE_SUFFIX}"),
        body.as_bytes().to_vec(),
    )
    .await?;
    write_report_file(
        &options.report,
        &format!("{stem}{DIFF_SUFFIX}"),
        diff.into_bytes(),
    )
    .await?;
    Ok(match options.mode {
        Mode::DryRun => Step::Planned,
        Mode::Apply => {
            let details = rewrite_details(body, verdict, &settled.report);
            match rewrite(db, entity, row, &settled.stored, details).await? {
                Some(saved) => Step::Written {
                    revision_no: Some(saved.revision.revision_no),
                },
                None => Step::Skipped,
            }
        }
    })
}

/// Checks the report directory and creates it when it is missing (the module
/// documentation, step 1).
///
/// - `report`: the directory, absolute and plain, as
///   `NormalizeOptions::from_arguments` checked it.
/// - `media_root`: `settings.media.root`, absolute or relative to the
///   working directory, which need not exist.
///
/// # Errors
///
/// An [`Error::Message`] that names the argument `report` and the path: a
/// directory inside the media root, a path that is not a directory, one
/// that is not empty, and one that cannot be created, read or listed.
fn prepare_report_dir(report: &Path, media_root: &Path) -> Result<()> {
    let refuse = |problem: String| {
        Error::Message(format!(
            "Refusing to run task `content_normalize`: the argument `report` is {:?}, {problem}. \
             Nothing was read or written.",
            report.to_string_lossy()
        ))
    };
    // Before anything is created: a symbolic link on the way, or a relative
    // media root, cannot hide the media root from the comparison.
    let resolved_report = resolved(report)
        .map_err(|error| refuse(format!("whose path cannot be resolved ({error})")))?;
    let resolved_root = std::path::absolute(media_root)
        .and_then(|root| resolved(&root))
        .map_err(|error| {
            refuse(format!(
                "and settings.media.root {:?} cannot be resolved ({error})",
                media_root.to_string_lossy()
            ))
        })?;
    check_report_outside_media_root(&resolved_report, &resolved_root)
        .map_err(|refusal| Error::Message(refusal.to_string()))?;
    match fs::symlink_metadata(report) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirBuilder::new()
            .recursive(true)
            .mode(REPORT_DIR_MODE)
            .create(report)
            .map_err(|error| refuse(format!("which cannot be created ({error})"))),
        Err(error) => Err(refuse(format!("which cannot be read ({error})"))),
        Ok(metadata) if !metadata.is_dir() => Err(refuse(
            "which is not a directory; give a new or an empty directory".to_owned(),
        )),
        Ok(_) => {
            let mut entries = fs::read_dir(report)
                .map_err(|error| refuse(format!("which cannot be listed ({error})")))?;
            match entries.next() {
                None => Ok(()),
                Some(Ok(_)) => Err(refuse(
                    "which is not empty, so it may hold the report of another run; give a new \
                     or an empty directory"
                        .to_owned(),
                )),
                Some(Err(error)) => Err(refuse(format!("which cannot be listed ({error})"))),
            }
        }
    }
}

/// The canonical form of `path`'s longest existing ancestor, with the rest
/// of `path` after it: where `path` will be once it is created, with every
/// symbolic link on the way that exists resolved.
///
/// - `path`: an absolute path without `..` components.
///
/// # Errors
///
/// The error of `fs::canonicalize` for an ancestor that exists but cannot be
/// resolved.
fn resolved(path: &Path) -> io::Result<PathBuf> {
    let mut rest = Vec::new();
    let mut existing = path;
    loop {
        match fs::canonicalize(existing) {
            Ok(mut canonical) => {
                canonical.extend(rest.iter().rev());
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Err(error);
                };
                rest.push(name.to_owned());
                existing = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Writes `bytes` as the new file `name` of the report directory `dir`,
/// readable by the owner only ([`REPORT_FILE_MODE`]), and syncs it to disk,
/// on a blocking thread.
///
/// - `dir`: the run's report directory.
/// - `name`: the file's name, which no file there may have yet.
/// - `bytes`: its content.
///
/// # Errors
///
/// An [`Error::Message`] that names the file when it exists already or
/// cannot be written.
async fn write_report_file(dir: &Path, name: &str, bytes: Vec<u8>) -> Result<()> {
    let path = dir.join(name);
    blocking(move || {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(REPORT_FILE_MODE)
            .open(&path)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            })
            .map_err(|error| {
                Error::Message(format!(
                    "{TASK_NAME}: the report file {:?} could not be written ({error})",
                    path.to_string_lossy()
                ))
            })
    })
    .await?
}

/// Runs file-system work on tokio's blocking pool, which the task awaits.
///
/// - `work`: the work.
///
/// # Errors
///
/// [`Error::Message`] when the work panicked.
async fn blocking<T, F>(work: F) -> Result<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work).await.map_err(|error| {
        Error::Message(format!(
            "{TASK_NAME}: the file-system work did not finish: {error}"
        ))
    })
}

/// Writes `text` to `out` and flushes it, so that each row's line reaches
/// the operator's terminal as soon as the row is done.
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
                "{TASK_NAME}: the output could not be written to stdout ({error})"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new directory below the crate's target directory for one test,
    /// which the test removes.
    fn scratch(label: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/tmp")
            .join(format!("content-normalize-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        dir
    }

    #[test]
    fn a_missing_report_directory_is_created_for_the_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = scratch("created");
        let report = dir.join("a/b/run-1");
        prepare_report_dir(&report, &dir.join("media")).expect("a new directory");
        let mode = fs::metadata(&report).expect("created").permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
        // Now it exists and is empty: a second check takes it too.
        prepare_report_dir(&report, &dir.join("media")).expect("an empty directory");
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn a_full_directory_a_file_and_the_media_root_are_refused_by_name() {
        let dir = scratch("refused");
        let media = dir.join("media");
        fs::create_dir_all(media.join("uploads")).expect("a media root");
        let full = dir.join("full");
        fs::create_dir_all(&full).expect("a directory");
        fs::write(full.join(SUMMARY_FILE), "{}").expect("a file");
        let file = dir.join("file");
        fs::write(&file, "x").expect("a file");
        let link = dir.join("link");
        std::os::unix::fs::symlink(&media, &link).expect("a link");
        let cases = [
            (full, "which is not empty"),
            (file, "which is not a directory"),
            (media.join("uploads/run-1"), "inside settings.media.root"),
            (link.join("run-2"), "inside settings.media.root"),
        ];
        for (report, words) in cases {
            let message = prepare_report_dir(&report, &media)
                .expect_err("refused")
                .to_string();
            assert!(message.contains("`report`"), "{message}");
            assert!(message.contains(words), "{message}");
            assert!(
                message.ends_with("Nothing was read or written."),
                "{message}"
            );
        }
        // Nothing was created inside the media root.
        assert!(!media.join("uploads/run-1").exists());
        assert!(!media.join("run-2").exists());
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn the_first_error_comes_first_and_none_is_lost() {
        assert!(first_of([Ok(()), Ok(()), Ok(())]).is_ok());
        let one =
            first_of([Ok(()), Err(Error::string("the summary")), Ok(())]).expect_err("one error");
        assert_eq!(one.to_string(), "the summary");
        let both = first_of([
            Err(Error::string("the walk")),
            Ok(()),
            Err(Error::string("the entry")),
        ])
        .expect_err("two errors");
        assert_eq!(both.to_string(), "the walk; then also: the entry");
        let all = first_of([
            Err(Error::string("a")),
            Err(Error::string("b")),
            Err(Error::string("c")),
        ])
        .expect_err("three errors");
        assert_eq!(all.to_string(), "a; then also: b; then also: c");
    }

    #[test]
    fn a_path_resolves_through_its_existing_ancestor() {
        let dir = scratch("resolved");
        let canonical = fs::canonicalize(&dir).expect("exists");
        assert_eq!(
            resolved(&dir.join("x/y")).expect("resolves"),
            canonical.join("x/y")
        );
        assert_eq!(resolved(&dir).expect("resolves"), canonical);
        fs::remove_dir_all(&dir).expect("removed");
    }
}
