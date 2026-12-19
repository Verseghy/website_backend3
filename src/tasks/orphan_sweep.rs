//! `orphan_sweep`: queues `DeleteOwnedFiles` for the files of every
//! registered entity image folder, so that the worker removes those that
//! nothing refers to (research: DECISIONS R31 (D141); ADR 0011 §6, ADR 0015
//! §3, ADR 0016 §3).
//!
//! ```sh
//! backend3-cli task orphan_sweep             # dry run: lists, reports what the worker would remove
//! backend3-cli task orphan_sweep apply:yes   # queues the jobs
//! ```
//!
//! Why the sweep exists, which entries it takes, its two guards and the form
//! of its output are `domain::orphan_sweep`'s. An operator runs it by hand in
//! a backend3 pod (`oc exec`), which mounts the uploads volume at
//! `media.root`; a `CronJob` pod never mounts it (ADR 0015 §3), so the task
//! has no `CronJob`. A schedule would need the listing moved into a worker
//! and a task that only queues that worker's job.
//!
//! What a run does, all of it under the task lock (ADR 0016 §4):
//!
//! 1. **The import guard, per folder.** It reads, in one statement, which of
//!    the registry's owner tables (`domain::orphan_sweep::owner_tables`) have
//!    the `import` entry that the legacy import writes for a table
//!    ([`activity_log::imported_tables`]), and with them decides which folders
//!    it may list (`domain::orphan_sweep::sweep_plan`; research: DECISIONS
//!    R65 (D298)). A folder that waits for an owner table is not opened: its
//!    line names the tables, and the run fails at its end, after the folders
//!    that it could sweep. Then it asks whether the log holds any `import`
//!    entry ([`activity_log::has_import_entry`]), which says whether the
//!    import can still run on the database, and so what the error advises
//!    for a folder that waited: to run the import, or, after an import that
//!    the importer will not repeat, to recreate the database or leave the
//!    folder unswept (`domain::orphan_sweep::ImportHistory`). That answer
//!    lifts no folder: the `create_account` task keeps its own guard, which
//!    any `import` entry lifts.
//! 2. **The folders.** When at least one folder may be listed, it opens
//!    `media.root`, which must exist (the volume is mounted there), and below
//!    it each such folder of the registry, segment by segment and without
//!    following a symbolic link (`O_NOFOLLOW`), as the worker opens them. A
//!    run in which every folder waits, as before any import, opens nothing,
//!    so its message is the import's and never the volume's. A folder that
//!    does not exist holds no file; one that is a symbolic link or cannot be
//!    opened or read is reported, and the run fails after it has taken up
//!    the others.
//! 3. **The entries.** It reads the kind and the two times of each entry
//!    directly inside a folder with `statat` and `AT_SYMLINK_NOFOLLOW`, so
//!    that a link is seen as a link and never followed. The times come from
//!    the file system, so they are read here and not in `src/domain/`
//!    (ADR 0008 rule 2); `domain::orphan_sweep::judge` decides what each
//!    entry is, with "now" from the app clock.
//! 4. **The files old enough.** A dry run asks the worker's own read-only
//!    check, [`is_referenced`], of each one and reports those that nothing
//!    refers to. An apply queues every one of them, in jobs of at most
//!    `MAX_PATHS_PER_JOB` paths (`job_batches`), one `perform_all_later` per
//!    folder, and leaves the decision to the worker, which checks each file
//!    again when its job runs. The task removes nothing itself and writes no
//!    activity entry, because it changes no row; the worker writes none
//!    either (`src/workers/delete_owned_files.rs`).
//! 5. **The output.** It prints each folder's lines to stdout as soon as the
//!    folder is done, then the totals, and logs one `info` line with them
//!    when every folder was swept. stdout holds backend3's log lines too
//!    (ADR 0023 §9).
//!
//! A run that finds the lock held exits 0, as every task's does (recipe 6
//! of the project skill), and prints `SKIPPED_RUN`. Two runs give the result
//! of one: the worker removes a file only once nothing refers to it, and a
//! file already gone counts as removed, so a second apply queues what is
//! left and removes nothing more.

use std::{
    ffi::CStr,
    io::{self, Write},
    os::fd::{AsFd, OwnedFd},
    path::{Path, PathBuf},
    sync::Arc,
};

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use rustix::{
    fs::{self as at, AtFlags, Dir, FileType, Mode, OFlags, Stat},
    io::Errno,
};

use crate::{
    app::clock,
    domain::{
        media_rules::EntityImageFolder,
        orphan_sweep::{
            Disposal, Entries, EntryFacts, EntryKind, EntryStatus, FolderState, ImportGate,
            ImportHistory, SKIPPED_RUN, SweepMode, TASK_NAME, Totals, judge, owner_tables,
            render_folder, render_footer, render_header, sweep_plan,
        },
        owned_files::job_batches,
    },
    models::{
        activity_log,
        owned_files::is_referenced,
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    workers::delete_owned_files::{OwnedFiles, Worker, WorkerArgs, owned_files},
};

/// The full key of `MediaSettings::root`, for messages.
const ROOT_KEY: &str = "settings.media.root";

/// The task: `backend3-cli task orphan_sweep [apply:yes]`.
pub struct OrphanSweep;

#[async_trait]
impl Task for OrphanSweep {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Lists the files of every registered entity image folder and reports those \
                     that nothing refers to (dry run), or queues DeleteOwnedFiles for the files \
                     old enough (apply:yes); skips, and fails on, a folder whose owner tables \
                     the import has not written (D141, D298)"
                .to_owned(),
        }
    }

    /// Checks the argument, then sweeps under the task lock ([`sweep`]),
    /// printing to stdout.
    ///
    /// - `ctx`: the application context: the database, the queue, the app
    ///   clock and the owned-files handles (the media settings and the
    ///   file-owner registry).
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which an
    ///   `apply` given twice is told.
    ///
    /// # Errors
    ///
    /// Every refusal of `SweepMode::from_arguments`, before anything else;
    /// the errors of [`with_task_lock`] and of [`sweep`], among them a run
    /// that left out a folder because the import has not written one of its
    /// owner tables; and a stdout that does not take [`SKIPPED_RUN`]. A run
    /// that finds the lock held returns `Ok(())`.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let mode = SweepMode::from_arguments(&vars.cli, vars.args())
            .map_err(|refusal| Error::Message(refusal.to_string()))?;
        let now = clock(ctx)?.now();
        let stdout = &mut io::stdout();
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async move {
            sweep(ctx, mode, now, stdout).await
        })
        .await?;
        match outcome {
            TaskLockOutcome::Ran(totals) => tracing::info!(
                task = TASK_NAME,
                mode = ?mode,
                folders = totals.folders,
                entries = totals.entries,
                skipped = totals.skipped,
                too_young = totals.too_young,
                old_enough = totals.old_enough,
                paths = totals.paths,
                jobs = totals.jobs,
                "swept the registered entity image folders"
            ),
            TaskLockOutcome::AlreadyRunning => print(&mut io::stdout(), SKIPPED_RUN)?,
        }
        Ok(())
    }
}

/// One run of the sweep, as [`OrphanSweep`] runs it under its lock: the
/// import guard per folder, then each registered folder either named as
/// waiting for the import or listed, judged and either checked (dry run) or
/// queued (apply), its lines written to `out` as soon as it is done, then
/// the totals.
///
/// - `ctx`: the task's context: its database, which also holds the activity
///   log that the guard reads, its queue, which takes the jobs of an apply
///   (run inline under `ForegroundBlocking`), and the owned-files handles
///   ([`owned_files`]), whose media root and registry the worker uses too;
///   the guard takes the owner tables from the same registry.
/// - `mode`: a dry run or an apply.
/// - `now`: the instant of the run, from the app clock; a file younger than
///   `domain::orphan_sweep::MIN_AGE` before it is left alone.
/// - `out`: where the lines go: stdout in the task, a buffer in a test.
///
/// Returns the totals of the run.
///
/// # Errors
///
/// Before anything is listed or written to `out`: a context without the
/// owned-files handles, a failed read of the activity log, and, when a
/// folder may be listed, a media root that does not exist or cannot be
/// opened. While the folders are taken up: a failed reference check (dry
/// run) or a failed enqueue, which, under `ForegroundBlocking`, is also a
/// job that failed (apply); the folders printed before it are done, and a
/// second run takes up the rest. At the end, after the totals:
/// `domain::orphan_sweep::Incomplete` when a folder waited for the import
/// of an owner table or could not be listed, whose advice for a folder that
/// waited follows whether any import has committed on the database. A
/// failed write to `out` too.
pub async fn sweep(
    ctx: &AppContext,
    mode: SweepMode,
    now: DateTime<Utc>,
    out: &mut (dyn Write + Send),
) -> Result<Totals> {
    let handles = owned_files(ctx)?;
    let imported = activity_log::imported_tables(&ctx.db, &owner_tables(handles.owners)).await?;
    // Read after the owner tables' entries: the log is append-only, so an
    // import that commits between the two reads makes this `Imported`, and
    // a database on which an owner table has its entry is never told to run
    // the import, which would refuse it.
    let history = ImportHistory::of(activity_log::has_import_entry(&ctx.db).await?);
    let plan = sweep_plan(handles.owners, &imported);
    // A run in which every folder waits for the import lists nothing, so it
    // leaves the volume alone: before the import its message is the
    // guard's, whether the volume is mounted or not.
    let root = if plan.iter().any(|(_, gate)| *gate == ImportGate::Open) {
        let root_path = handles.media.root.clone();
        Some(Arc::new(blocking(move || open_root(&root_path)).await??))
    } else {
        None
    };
    print(out, &render_header(mode))?;
    let mut totals = Totals::default();
    for (folder, gate) in plan {
        let state = match (gate, &root) {
            (ImportGate::WaitsFor(tables), _) => FolderState::Waiting(tables),
            (ImportGate::Open, Some(root)) => {
                let fd = Arc::clone(root);
                match blocking(move || list_folder(&fd, folder, now)).await? {
                    Listing::Missing => FolderState::Missing,
                    Listing::Unlistable(reason) => FolderState::Unlistable(reason),
                    Listing::Listed(entries) => {
                        let disposal = dispose(ctx, &handles, mode, folder, &entries).await?;
                        FolderState::Swept { entries, disposal }
                    }
                }
            }
            // Never: the root is opened above whenever a folder is open.
            // Should it be, the folder is reported, not passed over.
            (ImportGate::Open, None) => {
                FolderState::Unlistable("the media root was not opened".to_owned())
            }
        };
        print(out, &render_folder(folder, &state))?;
        totals.add(folder, &state);
    }
    print(out, &render_footer(mode, &totals))?;
    totals
        .finished(history)
        .map_err(|incomplete| Error::Message(incomplete.to_string()))?;
    Ok(totals)
}

/// What a run does with one folder's files old enough.
///
/// - `ctx`: the task's context, whose queue takes the jobs.
/// - `handles`: the owned-files handles; their registry is the one the
///   worker checks against.
/// - `mode`: a dry run or an apply.
/// - `folder`: the folder, for the error.
/// - `entries`: what the folder holds.
///
/// # Errors
///
/// A dry run's failed reference check, and an apply's failed enqueue (under
/// `ForegroundBlocking`, a job that failed), each naming the folder.
async fn dispose(
    ctx: &AppContext,
    handles: &OwnedFiles,
    mode: SweepMode,
    folder: EntityImageFolder,
    entries: &Entries,
) -> Result<Disposal> {
    match mode {
        SweepMode::DryRun => {
            let mut unreferenced = Vec::new();
            for path in &entries.old_enough {
                let referenced =
                    is_referenced(&ctx.db, handles.owners, path)
                        .await
                        .map_err(|error| {
                            Error::Message(format!(
                                "{TASK_NAME}: cannot tell whether anything refers to {path}: \
                             {error}; nothing was queued"
                            ))
                        })?;
                if !referenced {
                    unreferenced.push(path.clone());
                }
            }
            Ok(Disposal::WouldRemove(unreferenced))
        }
        SweepMode::Apply => {
            let jobs = job_batches(&entries.old_enough);
            let args = jobs
                .iter()
                .map(|paths| WorkerArgs {
                    paths: paths.clone(),
                })
                .collect();
            // One round trip per folder: the queue enqueues the batch
            // atomically, so a failure leaves none of this folder's jobs.
            Worker::perform_all_later(ctx, args)
                .await
                .map_err(|error| {
                    Error::Message(format!(
                        "{TASK_NAME}: the jobs of {}/ could not be queued, or one failed run \
                         inline: {error}. The folders printed above are done; run the task \
                         again for the rest",
                        folder.path()
                    ))
                })?;
            Ok(Disposal::Queued(jobs))
        }
    }
}

/// What listing one folder gave, before the run decides what to do with its
/// files.
#[derive(Debug)]
enum Listing {
    /// The folder does not exist.
    Missing,
    /// The folder cannot be listed, with the reason.
    Unlistable(String),
    /// The folder's entries.
    Listed(Entries),
}

/// Opens the media root, which must exist: without it the volume is not
/// mounted, and an empty listing would say nothing about the volume's files.
/// The root itself is configuration and may be reached through a link, as
/// the worker and the upload model open it; the folders below it never are.
///
/// - `root`: `media.root`.
///
/// # Errors
///
/// The refusal, for the operator, as [`Error::Message`].
fn open_root(root: &Path) -> Result<OwnedFd> {
    at::open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| {
        let what = if errno == Errno::NOENT {
            "does not exist; mount the media volume there and run the task again".to_owned()
        } else {
            format!("cannot be opened: {}", io::Error::from(errno))
        };
        Error::Message(format!(
            "{TASK_NAME}: the media root {} ({ROOT_KEY}) {what}. Nothing was listed or queued.",
            root.display()
        ))
    })
}

/// Lists the entries directly inside `folder` below the open root, each
/// with its kind and times read without following a link, and judges them.
///
/// - `root`: the open media root.
/// - `folder`: the folder.
/// - `now`: the instant of the run.
fn list_folder(root: &OwnedFd, folder: EntityImageFolder, now: DateTime<Utc>) -> Listing {
    let dir = match open_folder(root, folder) {
        Ok(Some(dir)) => dir,
        Ok(None) => return Listing::Missing,
        Err(reason) => return Listing::Unlistable(reason),
    };
    let unreadable = |errno: Errno| {
        Listing::Unlistable(format!(
            "cannot read the folder: {}",
            io::Error::from(errno)
        ))
    };
    let items = match Dir::read_from(dir.as_fd()) {
        Ok(items) => items,
        Err(errno) => return unreadable(errno),
    };
    let mut verdicts = Vec::new();
    for item in items {
        let item = match item {
            Ok(item) => item,
            Err(errno) => return unreadable(errno),
        };
        let raw_name = item.file_name();
        if matches!(raw_name.to_bytes(), b"." | b"..") {
            continue;
        }
        // `None`: removed since the folder was read, nothing left to sweep.
        let Some(status) = entry_status(&dir, raw_name) else {
            continue;
        };
        let bytes = raw_name.to_bytes();
        let name = std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| String::from_utf8_lossy(bytes).into_owned());
        verdicts.push(judge(folder, EntryFacts { name, status }, now));
    }
    Listing::Listed(Entries::of(verdicts))
}

/// Opens `folder` below the root segment by segment, never following a
/// symbolic link, as the worker does (`models::owned_files`).
///
/// - `root`: the open media root.
/// - `folder`: the folder.
///
/// Returns `None` when a segment does not exist, as `colleagues_images/`
/// before the first colleague photo.
///
/// # Errors
///
/// For the output: the segment that is a symbolic link or not a directory,
/// or that cannot be opened, with the operating system's reason.
fn open_folder(root: &OwnedFd, folder: EntityImageFolder) -> Result<Option<OwnedFd>, String> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut opened: Option<OwnedFd> = None;
    let mut walked = PathBuf::new();
    for segment in folder.segments() {
        walked.push(segment);
        let parent = opened.as_ref().unwrap_or(root);
        opened = Some(match at::openat(parent, *segment, flags, Mode::empty()) {
            Ok(dir) => dir,
            Err(Errno::NOENT) => return Ok(None),
            // `O_NOFOLLOW` answers ELOOP for a link, `O_DIRECTORY` ENOTDIR
            // for anything else that is no directory.
            Err(Errno::LOOP | Errno::NOTDIR) => {
                return Err(format!(
                    "{}/ is a symbolic link or not a directory, which is never followed",
                    walked.display()
                ));
            }
            Err(errno) => {
                return Err(format!(
                    "cannot open {}/: {}",
                    walked.display(),
                    io::Error::from(errno)
                ));
            }
        });
    }
    Ok(opened)
}

/// The kind and times of the entry `name` of the open folder `dir`, read
/// without following a symbolic link (`AT_SYMLINK_NOFOLLOW`): `None` when
/// the entry is gone since the folder was read, `Some(Err)` with the
/// operating system's reason when it cannot be read.
///
/// - `dir`: the open folder.
/// - `name`: the entry's name, as the folder lists it.
fn entry_status(dir: &OwnedFd, name: &CStr) -> Option<std::result::Result<EntryStatus, String>> {
    match at::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => Some(Ok(status_of(&stat))),
        Err(Errno::NOENT) => None,
        Err(errno) => Some(Err(io::Error::from(errno).to_string())),
    }
}

/// The kind and times that `stat` gives.
///
/// - `stat`: an entry's status, read without following a link.
fn status_of(stat: &Stat) -> EntryStatus {
    let kind = match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile => EntryKind::RegularFile,
        FileType::Directory => EntryKind::Directory,
        FileType::Symlink => EntryKind::SymbolicLink,
        _ => EntryKind::Other,
    };
    // A time out of chrono's range, or a nanosecond field out of range,
    // gives `None`, which the age rule counts as young.
    let instant = |seconds, nanoseconds| {
        u32::try_from(nanoseconds)
            .ok()
            .and_then(|nanoseconds| DateTime::from_timestamp(seconds, nanoseconds))
    };
    EntryStatus {
        kind,
        modified: instant(stat.st_mtime, stat.st_mtime_nsec),
        changed: instant(stat.st_ctime, stat.st_ctime_nsec),
    }
}

/// Runs `work` on the runtime's pool for blocking calls, so the file-system
/// calls do not stall the async runtime; the run awaits it, so it is not the
/// background `tokio::spawn` that ADR 0016 rules out.
///
/// - `work`: the blocking calls.
///
/// # Errors
///
/// [`Error::Message`] when `work` panicked.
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

/// Writes `text` to `out` and flushes it, so that each folder's lines reach
/// the operator's terminal as soon as the folder is done.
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

    #[test]
    fn a_missing_root_says_to_mount_the_volume_and_that_nothing_was_done() {
        let error = open_root(Path::new("/nonexistent-backend3-media-root"))
            .expect_err("no such directory")
            .to_string();
        assert!(error.contains("settings.media.root"), "{error}");
        assert!(error.contains("mount the media volume"), "{error}");
        assert!(error.ends_with("Nothing was listed or queued."), "{error}");
    }

    #[test]
    fn a_failed_write_names_the_output() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let error = print(&mut Closed, "a line\n").expect_err("closed");
        assert_eq!(
            error.to_string(),
            "orphan_sweep: the output could not be written to stdout (broken pipe)"
        );
    }
}
