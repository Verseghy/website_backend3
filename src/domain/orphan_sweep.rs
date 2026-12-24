//! The pure rules of the `orphan_sweep` task: its one argument, the guard
//! that keeps it from sweeping a folder before the import has written the
//! folder's owner tables, the folders it lists, which of their entries it
//! takes, how old a file must be, and what it prints (research: DECISIONS
//! R31 (D141), R65 (D298); ADR 0011 §6, ADR 0016 §3).
//!
//! **Why the sweep exists.** An owned file that nothing refers to stays on
//! the uploads volume in three cases, each harmless by ADR 0011 §6 but never
//! removed by anything else:
//!
//! - a permanent delete whose `DeleteOwnedFiles` job could not be enqueued
//!   after its commit (`workers::delete_owned_files::AfterCommit::NotEnqueued`),
//!   which leaves no job row for `jobs retry`, only a log line that names
//!   the files;
//! - an upload whose request was dropped after its optimised file had been
//!   renamed into its folder, before its row named it (`models::media`);
//! - the legacy files on the volume that no backend1 row names.
//!
//! ADR 0016 §3 names a reconciliation task as a recovery path. The
//! maintainer chose one that an operator runs by hand (2026-11-15, D141):
//! the task lists the files directly inside every folder of the file-owner
//! registry and queues `DeleteOwnedFiles` for them, so that the worker's own
//! reference check (`models::owned_files::is_referenced`: rows, live or
//! trashed, and revisions) decides what goes. The task itself removes
//! nothing and writes no activity entry, because it changes no row.
//!
//! - **The argument** ([`SweepMode::from_arguments`]): without one the run is
//!   a dry run, which lists the same files, asks the same read-only reference
//!   check which of them the worker would remove, and queues nothing;
//!   [`APPLY`]`:`[`APPLY_YES`] queues the jobs. Every other argument or value
//!   is refused with a message that names it, as is `apply` given twice
//!   (Loco's map keeps only the last of two equal keys).
//! - **The import guard, per folder** ([`owner_tables`], [`sweep_plan`]): in
//!   every environment a run sweeps a folder only once the activity log
//!   holds the `import` entry of each of the folder's owner tables, the
//!   tables whose columns the file-owner registry registers for that folder,
//!   as the sitemap waits for the import (research: DECISIONS R9 (D54)).
//!   Until the import has written a table, no row names the legacy images of
//!   its folder that the volume already holds (backend3 mounts the
//!   production uploads read-write from the media server's cut-over on, with
//!   an empty database), so every one of them would look unreferenced. The
//!   legacy import writes one `import` entry per table, also for a table
//!   without rows, all with its run's commit (data-migration.md §5.4), so a
//!   table's entry says that the import has written that table. A database
//!   that an older importer filled, one without a step yet for an owner
//!   table (a rehearsal from before that step), has no entry for that table,
//!   and the folder waits; any `import` entry, the guard as first built
//!   (D141), would have had the worker remove all of that folder's files.
//!   The maintainer chose the check per table on 2026-12-19 (research:
//!   DECISIONS R65 (D298)). A folder that waits is skipped, named in the
//!   output with the tables it waits for, and fails the run at its end,
//!   after the folders that could be swept ([`Incomplete`]); before any
//!   import, every folder waits. The error's advice depends on whether any
//!   import has committed on the database ([`ImportHistory`]), because the
//!   importer refuses a database in which a table that it writes holds a row
//!   (data-migration.md §4.2): before any import, it says to run the import
//!   ([`RUN_THE_IMPORT`]); after an import without an owner table's step,
//!   which cannot run again there, to recreate the database and import it
//!   again with this release's importer, or to leave the folder unswept
//!   ([`RECREATE_THE_DATABASE`]). The tables that hold an entry, and whether
//!   any `import` entry exists, are arguments: the task reads them with
//!   `models::activity_log::imported_tables` and `has_import_entry`.
//!   The owner tables come from the registry alone, never from a list of
//!   their own, so a slice that registers a new column joins the guard with
//!   its one line in `FILE_OWNERS`. Nothing lifts the guard: tests and local
//!   runs write the owner tables' `import` entries first. The
//!   `create_account` task keeps its own guard, which any `import` entry
//!   lifts (`create_account::ImportGuard`): D298 is about the sweep alone.
//! - **The folders** ([`swept_folders`]): only the folders that the registry
//!   gives an owner, never `uploads/`, the media trash or anything else on
//!   the volume.
//! - **The entries** ([`judge`]): only the regular files directly inside a
//!   folder whose paths `OwnedPath::parse` accepts. A directory (such as
//!   `posts_images/index/` inside `posts_images/`, which is listed as a
//!   folder of its own), a symbolic link, which is never followed, any other
//!   kind of entry and a refused name are skipped and named with the reason.
//! - **The age** ([`MIN_AGE`], [`is_old_enough`]): a file younger than 24
//!   hours is counted and left alone, its age taken from the later of its
//!   modification and status-change times against the app clock.
//! - **The output** ([`render_header`], [`render_folder`], [`render_footer`]):
//!   per folder, the tables it waits for, or the entries listed, those too
//!   young, those skipped with the reason, and then the paths that the worker
//!   would remove (dry run) or the jobs and paths queued (apply). A name that
//!   the run skips is printed escaped, so that a name with control characters
//!   cannot drive the operator's terminal.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use chrono::{DateTime, TimeDelta, Utc};

use super::{
    media_rules::EntityImageFolder,
    owned_files::{FileOwner, OwnedPath, OwnedPathError, owners_of},
};

/// The task's name, as `backend3-cli task orphan_sweep` calls it and as it
/// locks under (ADR 0016 §4).
pub const TASK_NAME: &str = "orphan_sweep";

/// The one argument: `apply:yes` queues the jobs.
pub const APPLY: &str = "apply";

/// The one value of [`APPLY`]. Leaving the argument out runs a dry run, so
/// no value says "no".
pub const APPLY_YES: &str = "yes";

/// The usage line, which every refusal of an argument ends with.
pub const USAGE: &str = "backend3-cli task orphan_sweep [apply:yes]";

/// What a run does with the files old enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepMode {
    /// Lists them and reports which ones the worker would remove; queues
    /// nothing. The default.
    DryRun,
    /// Queues `DeleteOwnedFiles` for them.
    Apply,
}

/// An argument that the task refuses. The `Display` text is the message the
/// operator sees; it repeats a key or a value only in escaped form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key other than [`APPLY`].
    #[error(
        "Refusing to run task `orphan_sweep`: it takes no argument {name:?}. Its only argument \
         is `apply:yes`, which queues the removals; without it the run is a dry run. Usage: \
         {USAGE}. Nothing was listed or queued."
    )]
    Unknown {
        /// The refused key.
        name: String,
    },
    /// [`APPLY`] given more than once.
    #[error(
        "Refusing to run task `orphan_sweep`: the argument `apply` is given more than once; give \
         it once, as `apply:yes`. Usage: {USAGE}. Nothing was listed or queued."
    )]
    Repeated,
    /// A value of [`APPLY`] other than [`APPLY_YES`].
    #[error(
        "Refusing to run task `orphan_sweep`: the argument `apply` takes only the value `yes`, \
         not {value:?}. Leave the argument out for a dry run. Usage: {USAGE}. Nothing was listed \
         or queued."
    )]
    Apply {
        /// The refused value.
        value: String,
    },
}

impl SweepMode {
    /// Reads the task's arguments.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which an `apply` given twice is told.
    ///
    /// # Errors
    ///
    /// The first problem, in this order: a key other than [`APPLY`] (the
    /// first in key order), [`APPLY`] given more than once, and a value of it
    /// other than [`APPLY_YES`].
    pub fn from_arguments(
        arguments: &BTreeMap<String, String>,
        given: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = arguments.keys().find(|name| name.as_str() != APPLY) {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        // The key ends at the first colon, as Loco reads it.
        let applies = given
            .iter()
            .filter(|token| token.split_once(':').is_some_and(|(key, _)| key == APPLY))
            .count();
        if applies > 1 {
            return Err(ArgumentError::Repeated);
        }
        match arguments.get(APPLY).map(String::as_str) {
            None => Ok(Self::DryRun),
            Some(APPLY_YES) => Ok(Self::Apply),
            Some(value) => Err(ArgumentError::Apply {
                value: value.to_owned(),
            }),
        }
    }
}

/// The folders that a run takes up: those of [`EntityImageFolder::ALL`]
/// that the registry gives at least one owner, in that order. A folder
/// without an owner is never listed: the worker would refuse its paths, and
/// nothing could tell whether a row still names its files. Which of them a
/// run lists is [`sweep_plan`]'s.
///
/// - `owners`: the file-owner registry (`owned_files::FILE_OWNERS`, or a
///   test's own).
#[must_use]
pub fn swept_folders(owners: &[FileOwner]) -> Vec<EntityImageFolder> {
    EntityImageFolder::ALL
        .into_iter()
        .filter(|folder| !owners_of(owners, *folder).is_empty())
        .collect()
}

/// The tables whose `import` entries a run reads: the table of every owner
/// in the registry, once each, in the registry's order (module
/// documentation, "The import guard, per folder"). The task asks
/// `models::activity_log::imported_tables` about these and no others, so a
/// column that a slice registers brings its table into the guard with no
/// other change.
///
/// - `owners`: the file-owner registry (`owned_files::FILE_OWNERS`, or a
///   test's own).
#[must_use]
pub fn owner_tables(owners: &[FileOwner]) -> Vec<&'static str> {
    distinct_tables(owners)
}

/// The owner tables of `folder`: the tables of the registry's owners of the
/// folder (`owned_files::owners_of`, the same owners that the worker checks a
/// file against), once each, in the registry's order.
///
/// - `owners`: the registry.
/// - `folder`: the folder.
fn folder_tables(owners: &[FileOwner], folder: EntityImageFolder) -> Vec<&'static str> {
    distinct_tables(&owners_of(owners, folder))
}

/// The tables of `owners`, each once, in their order. A table with two
/// registered columns, such as `posts`, is one table to the guard: the
/// import writes one `import` entry for it.
///
/// - `owners`: some owners of the registry.
fn distinct_tables(owners: &[FileOwner]) -> Vec<&'static str> {
    let mut tables: Vec<&'static str> = Vec::new();
    for owner in owners {
        if !tables.contains(&owner.entity) {
            tables.push(owner.entity);
        }
    }
    tables
}

/// Whether what needs the import of some tables may go on: whether a run may
/// list a folder (module documentation, "The import guard, per folder"), and
/// whether the sitemap may be written (`super::sitemap::import_gate`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportGate {
    /// The activity log holds the `import` entry of each of the tables: for a
    /// folder, the run lists it.
    Open,
    /// It holds none for these of the tables, in the order in which they were
    /// asked about, for a folder the registry's: the run skips the folder,
    /// names it with them, and fails at its end ([`Incomplete`]).
    WaitsFor(Vec<&'static str>),
}

impl ImportGate {
    /// The gate of what needs every one of `tables` imported: open when the
    /// import has written each of them, otherwise waiting for those that it
    /// has not, in the order of `tables`. A folder of the sweep and the
    /// sitemap (`super::sitemap::import_gate`) ask it.
    ///
    /// - `tables`: the tables, each once.
    /// - `imported`: the tables for which the activity log holds the `import`
    ///   entry that the legacy import writes for a table
    ///   (`models::activity_log::imported_tables`). One that is not among
    ///   `tables` changes nothing.
    #[must_use]
    pub fn of(tables: impl IntoIterator<Item = &'static str>, imported: &BTreeSet<String>) -> Self {
        let waits_for: Vec<&'static str> = tables
            .into_iter()
            .filter(|table| !imported.contains(*table))
            .collect();
        if waits_for.is_empty() {
            Self::Open
        } else {
            Self::WaitsFor(waits_for)
        }
    }
}

/// The folders of a run, in the order of [`swept_folders`], each with
/// whether the run may list it: [`ImportGate::Open`] when every owner table
/// of the folder is in `imported`, otherwise [`ImportGate::WaitsFor`] with
/// the owner tables that are not.
///
/// - `owners`: the file-owner registry, from which alone the owner tables
///   of each folder come (`owned_files::FILE_OWNERS`, or a test's own).
/// - `imported`: the tables for which the activity log holds the `import`
///   entry that the legacy import writes for a table, as
///   `models::activity_log::imported_tables` reads them for
///   [`owner_tables`]. A table in it that owns no file changes nothing.
#[must_use]
pub fn sweep_plan(
    owners: &[FileOwner],
    imported: &BTreeSet<String>,
) -> Vec<(EntityImageFolder, ImportGate)> {
    swept_folders(owners)
        .into_iter()
        .map(|folder| {
            (
                folder,
                ImportGate::of(folder_tables(owners, folder), imported),
            )
        })
        .collect()
}

/// The youngest a file may be for a run to take it: 24 hours.
///
/// An upload's optimised file is renamed into its folder before the
/// endpoint's transaction stores its name on the row (`models::media`,
/// recipe 12 step 9 of the project skill), so for a moment a new file is
/// named by nothing, and a dropped request leaves it so for good. A run
/// that took such a file while its upload was still under way would have
/// the worker remove a file that a row is about to name. A day is far
/// longer than any request can take, and the files that the sweep is for
/// (module documentation) wait for the next run at no cost.
pub const MIN_AGE: TimeDelta = TimeDelta::hours(24);

/// Whether a file is old enough for a run to take it: at least [`MIN_AGE`]
/// has passed since the later of its two times.
///
/// - `modified`: the file's modification time, or `None` when the file
///   system gave one that is no instant (out of chrono's range).
/// - `changed`: its status-change time, the same way. A rename into the
///   folder sets it and keeps the modification time, so a file that an
///   upload has just moved into place is young whatever its content's age.
/// - `now`: the instant of the run, from the app clock.
///
/// A time after `now` counts as young, however far ahead, and so does a
/// time that is `None`: the file stays until a run can tell its age.
#[must_use]
pub fn is_old_enough(
    modified: Option<DateTime<Utc>>,
    changed: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    match (modified, changed) {
        (Some(modified), Some(changed)) => {
            now.signed_duration_since(modified.max(changed)) >= MIN_AGE
        }
        _ => false,
    }
}

/// The kind of an entry of a folder, as the file system tells it without
/// following a symbolic link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file: the only kind a run takes.
    RegularFile,
    /// A directory.
    Directory,
    /// A symbolic link, which a run never follows.
    SymbolicLink,
    /// Anything else: a FIFO, a socket, a device.
    Other,
}

/// What the file system tells of an entry: its kind and its two times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryStatus {
    /// Its kind.
    pub kind: EntryKind,
    /// Its modification time, or `None` when it is no instant.
    pub modified: Option<DateTime<Utc>>,
    /// Its status-change time, or `None` when it is no instant.
    pub changed: Option<DateTime<Utc>>,
}

/// One entry directly inside a listed folder, as the task read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryFacts {
    /// The entry's name: `Ok` when it is UTF-8, otherwise `Err` with its
    /// lossy form (U+FFFD in place of what is not UTF-8), for the output.
    pub name: Result<String, String>,
    /// Its kind and times, read without following a symbolic link, or the
    /// operating system's reason why they could not be read.
    pub status: Result<EntryStatus, String>,
}

/// Why a run skips an entry. The `Display` text follows the entry's path in
/// the output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkipReason {
    /// The entry is a directory.
    #[error("a directory; a run takes only the files directly inside a folder")]
    Directory,
    /// The entry is a symbolic link.
    #[error("a symbolic link, which is never followed")]
    SymbolicLink,
    /// The entry is neither a regular file, a directory nor a link.
    #[error("neither a regular file nor a directory")]
    NotARegularFile,
    /// The regular file's name is not UTF-8, so no row can name it.
    #[error("its name is not UTF-8, so no row can name it")]
    NotUtf8,
    /// `OwnedPath::parse` refuses the file's path.
    #[error("no owned file can have this path: {0}")]
    Refused(OwnedPathError),
    /// The entry's kind and times could not be read.
    #[error("its kind and times cannot be read: {0}")]
    Unreadable(String),
}

/// An entry that a run skips, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The entry's name in its folder, in the lossy form of a name that is
    /// not UTF-8.
    pub name: String,
    /// Why it is skipped.
    pub reason: SkipReason,
}

/// What a run makes of one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not a file that the run takes.
    Skipped(Skipped),
    /// A file of the folder, younger than [`MIN_AGE`]: left alone.
    TooYoung(OwnedPath),
    /// A file of the folder, old enough: the worker decides whether it goes.
    OldEnough(OwnedPath),
}

/// Judges one entry directly inside `folder`.
///
/// - `folder`: the folder that was listed.
/// - `facts`: the entry's name, kind and times.
/// - `now`: the instant of the run, from the app clock.
///
/// The checks, in order: the kind could not be read; the kind is not a
/// regular file; the name is not UTF-8; `OwnedPath::parse` refuses
/// `<folder>/<name>`, or reads it as a file of another folder (a name with a
/// `/`, which no file system lists); and last the age
/// ([`is_old_enough`]).
#[must_use]
pub fn judge(folder: EntityImageFolder, facts: EntryFacts, now: DateTime<Utc>) -> Verdict {
    let shown = match &facts.name {
        Ok(name) | Err(name) => name.clone(),
    };
    let skip = |reason| {
        Verdict::Skipped(Skipped {
            name: shown.clone(),
            reason,
        })
    };
    let status = match facts.status {
        Ok(status) => status,
        Err(reason) => return skip(SkipReason::Unreadable(reason)),
    };
    match status.kind {
        EntryKind::RegularFile => {}
        EntryKind::Directory => return skip(SkipReason::Directory),
        EntryKind::SymbolicLink => return skip(SkipReason::SymbolicLink),
        EntryKind::Other => return skip(SkipReason::NotARegularFile),
    }
    let Ok(name) = facts.name else {
        return skip(SkipReason::NotUtf8);
    };
    let path = match OwnedPath::parse(&format!("{}/{name}", folder.path())) {
        Ok(path) if path.folder() == folder => path,
        Ok(path) => {
            return skip(SkipReason::Refused(OwnedPathError::FolderMismatch {
                expected: folder,
                found: path.folder(),
            }));
        }
        Err(error) => return skip(SkipReason::Refused(error)),
    };
    if is_old_enough(status.modified, status.changed, now) {
        Verdict::OldEnough(path)
    } else {
        Verdict::TooYoung(path)
    }
}

/// What a run found directly inside one folder, each list sorted: the files
/// by path, the skipped entries by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entries {
    /// The entries skipped, with the reasons.
    pub skipped: Vec<Skipped>,
    /// The files younger than [`MIN_AGE`].
    pub too_young: Vec<OwnedPath>,
    /// The files old enough.
    pub old_enough: Vec<OwnedPath>,
}

impl Entries {
    /// The entries of `verdicts`, sorted, so that two runs over the same
    /// folder print the same lines in the same order, whatever order the
    /// file system lists them in.
    ///
    /// - `verdicts`: what [`judge`] made of each entry.
    #[must_use]
    pub fn of(verdicts: impl IntoIterator<Item = Verdict>) -> Self {
        let mut entries = Self::default();
        for verdict in verdicts {
            match verdict {
                Verdict::Skipped(skipped) => entries.skipped.push(skipped),
                Verdict::TooYoung(path) => entries.too_young.push(path),
                Verdict::OldEnough(path) => entries.old_enough.push(path),
            }
        }
        entries.skipped.sort_by(|a, b| a.name.cmp(&b.name));
        entries.too_young.sort_by(|a, b| a.path().cmp(b.path()));
        entries.old_enough.sort_by(|a, b| a.path().cmp(b.path()));
        entries
    }

    /// How many entries the folder listed: those skipped, too young and old
    /// enough together.
    #[must_use]
    pub fn total(&self) -> usize {
        self.skipped.len() + self.too_young.len() + self.old_enough.len()
    }
}

/// What a run did with a folder's files old enough.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposal {
    /// A dry run: those that nothing refers to, which the worker would
    /// remove, in the order of [`Entries::old_enough`].
    WouldRemove(Vec<OwnedPath>),
    /// An apply: the jobs queued, each with its paths
    /// (`owned_files::job_batches` of [`Entries::old_enough`]).
    Queued(Vec<Vec<String>>),
}

impl Disposal {
    /// How many paths it names: those that the worker would remove, or
    /// those queued.
    #[must_use]
    pub fn paths(&self) -> usize {
        match self {
            Self::WouldRemove(paths) => paths.len(),
            Self::Queued(jobs) => jobs.iter().map(Vec::len).sum(),
        }
    }

    /// How many jobs it queued: none for a dry run.
    #[must_use]
    pub fn jobs(&self) -> usize {
        match self {
            Self::WouldRemove(_) => 0,
            Self::Queued(jobs) => jobs.len(),
        }
    }
}

/// What a run made of one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderState {
    /// The folder was not listed, because the activity log holds no `import`
    /// entry of these owner tables of it ([`ImportGate::WaitsFor`]). Nothing
    /// in it is checked or queued, and the run fails at its end.
    Waiting(Vec<&'static str>),
    /// The folder does not exist, as `colleagues_images/` before the first
    /// colleague photo: it holds no file.
    Missing,
    /// The folder could not be listed, for this reason: it is a symbolic
    /// link or not a directory, which a run never follows, or it cannot be
    /// opened or read. Nothing in it is checked or queued.
    Unlistable(String),
    /// The folder was listed.
    Swept {
        /// What it holds directly inside it.
        entries: Entries,
        /// What the run did with its files old enough.
        disposal: Disposal,
    },
}

/// The first line of a run's output.
///
/// - `mode`: the run's mode.
#[must_use]
pub fn render_header(mode: SweepMode) -> String {
    match mode {
        SweepMode::DryRun => format!(
            "{TASK_NAME}: dry run: lists the files of every registered folder and reports those \
             that DeleteOwnedFiles would remove; nothing is queued, `apply:yes` queues them\n"
        ),
        SweepMode::Apply => format!(
            "{TASK_NAME}: apply: queues DeleteOwnedFiles for the files old enough in every \
             registered folder; the worker removes those that nothing refers to\n"
        ),
    }
}

/// The lines of one folder: a summary line, then one line per file too
/// young, per entry skipped with its reason, and per path that the worker
/// would remove (dry run) or that was queued, with its job (apply). A folder
/// that waits for the import, is missing or cannot be listed has its one
/// line.
///
/// - `folder`: the folder.
/// - `state`: what the run made of it.
#[must_use]
pub fn render_folder(folder: EntityImageFolder, state: &FolderState) -> String {
    let path = folder.path();
    let (entries, disposal) = match state {
        FolderState::Waiting(tables) => {
            let (named, verb) = match tables.as_slice() {
                [table] => (format!("the table {table}"), "has"),
                _ => (format!("the tables {}", tables.join(", ")), "have"),
            };
            return format!(
                "{path}/: not swept: waits for the import of {named}, which {verb} no `import` \
                 entry yet; nothing in it was listed\n"
            );
        }
        FolderState::Missing => return format!("{path}/: no such folder, so no file to sweep\n"),
        FolderState::Unlistable(reason) => return format!("{path}/: not listed: {reason}\n"),
        FolderState::Swept { entries, disposal } => (entries, disposal),
    };
    let old_enough = entries.old_enough.len();
    let outcome = match disposal {
        Disposal::WouldRemove(paths) => {
            format!("of which the worker would remove {}", paths.len())
        }
        Disposal::Queued(jobs) => format!("queued in {}", counted(jobs.len(), "job", "jobs")),
    };
    let mut text = format!(
        "{path}/: {} listed: {} skipped, {} too young, {old_enough} old enough, {outcome}\n",
        counted(entries.total(), "entry", "entries"),
        entries.skipped.len(),
        entries.too_young.len(),
    );
    for file in &entries.too_young {
        // `writeln!` into a `String` cannot fail.
        let _ = writeln!(text, "  too young: {file}");
    }
    for skipped in &entries.skipped {
        let _ = writeln!(
            text,
            "  skipped: {path}/{}: {}",
            skipped.name.escape_debug(),
            skipped.reason
        );
    }
    match disposal {
        Disposal::WouldRemove(paths) => {
            for file in paths {
                let _ = writeln!(text, "  would remove: {file}");
            }
        }
        Disposal::Queued(jobs) => {
            for (number, job) in (1_usize..).zip(jobs) {
                for file in job {
                    let _ = writeln!(text, "  job {number}: {file}");
                }
            }
        }
    }
    text
}

/// A folder that a run did not list because the activity log holds no
/// `import` entry of some of its owner tables ([`FolderState::Waiting`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// The folder.
    pub folder: EntityImageFolder,
    /// Its owner tables without an `import` entry, in the registry's order.
    pub tables: Vec<&'static str>,
}

/// The totals of a run, which its last line and its log line report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Totals {
    /// The folders that the run took up: listed, missing or unlistable. A
    /// folder that waits for the import is not one of them; [`Self::waiting`]
    /// names it.
    pub folders: usize,
    /// The entries listed in them.
    pub entries: usize,
    /// The entries skipped.
    pub skipped: usize,
    /// The files too young.
    pub too_young: usize,
    /// The files old enough.
    pub old_enough: usize,
    /// The paths that the worker would remove (dry run) or that were queued
    /// (apply).
    pub paths: usize,
    /// The jobs queued.
    pub jobs: usize,
    /// The folders that waited for the import, in the run's order.
    pub waiting: Vec<Waiting>,
    /// The folders that could not be listed, in the run's order.
    pub unlisted: Vec<EntityImageFolder>,
}

impl Totals {
    /// Adds one folder's state.
    ///
    /// - `folder`: the folder.
    /// - `state`: what the run made of it.
    pub fn add(&mut self, folder: EntityImageFolder, state: &FolderState) {
        match state {
            // Not taken up: named apart, and not counted in `folders`.
            FolderState::Waiting(tables) => self.waiting.push(Waiting {
                folder,
                tables: tables.clone(),
            }),
            FolderState::Missing => self.folders += 1,
            FolderState::Unlistable(_) => {
                self.folders += 1;
                self.unlisted.push(folder);
            }
            FolderState::Swept { entries, disposal } => {
                self.folders += 1;
                self.entries += entries.total();
                self.skipped += entries.skipped.len();
                self.too_young += entries.too_young.len();
                self.old_enough += entries.old_enough.len();
                self.paths += disposal.paths();
                self.jobs += disposal.jobs();
            }
        }
    }

    /// Whether the run swept every folder: none waited for the import and
    /// every one could be listed. This is the run's exit status: the task
    /// returns the error, so the operator sees a failed run, as a
    /// `DeleteOwnedFiles` job fails on a folder that it cannot open.
    ///
    /// - `history`: whether an import has committed on the run's database,
    ///   which decides what the error tells the operator to do about a
    ///   folder that waited; it changes nothing else.
    ///
    /// # Errors
    ///
    /// [`Incomplete`] with the folders that waited, those that could not be
    /// listed and `history`.
    pub fn finished(&self, history: ImportHistory) -> Result<(), Incomplete> {
        if self.waiting.is_empty() && self.unlisted.is_empty() {
            Ok(())
        } else {
            Err(Incomplete {
                waiting: self.waiting.clone(),
                unlisted: self.unlisted.clone(),
                history,
            })
        }
    }
}

/// Whether an import has committed on the database that a run reads. A
/// folder waits for the same missing entries in either case, but what the
/// operator can do about it differs, because the legacy import runs only
/// once on a database ([`Incomplete`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportHistory {
    /// The activity log holds no `import` entry: no import has committed on
    /// the database, so the import can still run there and write every
    /// owner table.
    NoImport,
    /// It holds one: an import has committed, and the importer refuses a
    /// database in which a table that it writes holds a row, the activity
    /// log included (data-migration.md §4.2), so it cannot add here the
    /// tables that the committed one left out.
    Imported,
}

impl ImportHistory {
    /// The history that `models::activity_log::has_import_entry` tells.
    ///
    /// - `has_import_entry`: whether the activity log holds any `import`
    ///   entry, of a table or of a record.
    #[must_use]
    pub const fn of(has_import_entry: bool) -> Self {
        if has_import_entry {
            Self::Imported
        } else {
            Self::NoImport
        }
    }
}

/// The error of a run that left out a folder, once it had taken up every
/// other one: a folder that waited for the import of an owner table, or one
/// that it could not list. The run printed each one's line, and this text
/// says what to do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", incomplete_text(.waiting, .unlisted, *.history))]
pub struct Incomplete {
    /// The folders that waited for the import, in the run's order.
    pub waiting: Vec<Waiting>,
    /// The folders that could not be listed, in the run's order.
    pub unlisted: Vec<EntityImageFolder>,
    /// Whether an import has committed on the run's database: the text's
    /// advice for the folders that waited follows it.
    pub history: ImportHistory,
}

/// What the error of a run advises for the folders that waited when no
/// import has committed on its database ([`ImportHistory::NoImport`]). This
/// release's importer writes every owner table: `tests/tasks/import_mysql.rs`
/// checks that its `apply` commits each one's `import` entry.
pub const RUN_THE_IMPORT: &str = "No import has committed on this database yet: run this \
                                  release's legacy import (the cut-over import, or a rehearsal \
                                  import), which writes every owner table, then run the task \
                                  again.";

/// What the error of a run advises for the folders that waited when an
/// import has committed on its database ([`ImportHistory::Imported`]): an
/// importer without the steps of those tables filled it, and the import
/// never runs on it again (data-migration.md §4.2).
pub const RECREATE_THE_DATABASE: &str = "An import has committed on this database without \
                                         these tables, because its importer had no step for \
                                         them, and the importer refuses a database in which a \
                                         table that it writes holds a row (data-migration.md \
                                         §4.2), so it cannot add them here. To sweep these \
                                         folders, recreate the database, import it again with \
                                         this release's legacy import, which writes every owner \
                                         table, and run the task again. Or leave them unswept: \
                                         their files stay on the volume, which is harmless (ADR \
                                         0011 §6), and every run names these folders and fails.";

/// The text of an [`Incomplete`]: a sentence for the folders that waited,
/// with the advice that `history` calls for, one for those that could not be
/// listed, each only when there are any, and the closing sentence.
///
/// - `waiting`: the folders that waited for the import.
/// - `unlisted`: the folders that could not be listed.
/// - `history`: whether an import has committed on the run's database.
fn incomplete_text(
    waiting: &[Waiting],
    unlisted: &[EntityImageFolder],
    history: ImportHistory,
) -> String {
    let mut parts = Vec::new();
    if !waiting.is_empty() {
        let advice = match history {
            ImportHistory::NoImport => RUN_THE_IMPORT,
            ImportHistory::Imported => RECREATE_THE_DATABASE,
        };
        parts.push(format!(
            "{TASK_NAME} did not sweep {}: the activity log holds no `import` entry of the owner \
             tables in brackets, so the legacy import has not written them on this database. \
             Until it has, no row names the legacy files of those folders and every one of them \
             would look unreferenced, so the files in them were neither checked nor queued. \
             {advice}",
            waiting_list(waiting)
        ));
    }
    if !unlisted.is_empty() {
        parts.push(format!(
            "{TASK_NAME} could not list {}: the files in them were neither checked nor queued \
             (the output above gives the reason). A folder that is a symbolic link, or a file in \
             a folder's place, is never followed; replace it with the folder and run the task \
             again.",
            folder_list(unlisted)
        ));
    }
    parts.push("The output above says what the run did with every other folder.".to_owned());
    parts.join(" ")
}

/// The folders as `a/, b/`.
fn folder_list(folders: &[EntityImageFolder]) -> String {
    folders
        .iter()
        .map(|folder| format!("{}/", folder.path()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The folders that waited, each with its tables, as
/// `a/ (authors), b/ (posts, probes)`.
fn waiting_list(waiting: &[Waiting]) -> String {
    waiting
        .iter()
        .map(|waiting| format!("{}/ ({})", waiting.folder.path(), waiting.tables.join(", ")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The last line of a run's output.
///
/// - `mode`: the run's mode.
/// - `totals`: what the run did.
#[must_use]
pub fn render_footer(mode: SweepMode, totals: &Totals) -> String {
    let listed = format!(
        "{} in {}: {} skipped, {} too young, {} old enough",
        counted(totals.entries, "entry", "entries"),
        counted(totals.folders, "folder", "folders"),
        totals.skipped,
        totals.too_young,
        totals.old_enough,
    );
    let outcome = match mode {
        SweepMode::DryRun => format!(
            "the worker would remove {}; nothing was queued",
            counted(totals.paths, "file", "files")
        ),
        SweepMode::Apply => format!(
            "queued {} in {}",
            counted(totals.paths, "path", "paths"),
            counted(totals.jobs, "job", "jobs")
        ),
    };
    let waiting = if totals.waiting.is_empty() {
        String::new()
    } else {
        format!(
            "; not swept, waiting for the import: {}",
            waiting_list(&totals.waiting)
        )
    };
    let unlisted = if totals.unlisted.is_empty() {
        String::new()
    } else {
        format!("; not listed: {}", folder_list(&totals.unlisted))
    };
    let done = match mode {
        SweepMode::DryRun => "dry run done",
        SweepMode::Apply => "apply done",
    };
    format!("{TASK_NAME}: {done}: {listed}; {outcome}{waiting}{unlisted}\n")
}

/// The one line of a run that found the task lock held: it listed and
/// queued nothing.
pub const SKIPPED_RUN: &str =
    "orphan_sweep: skipped: another run holds the task lock; nothing was listed or queued\n";

/// `count` with the noun that fits it: `1 entry`, `2 entries`.
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        import_mysql::target::IMPORT_TARGET_TABLES,
        media_rules::PathRuleError,
        owned_files::{FILE_OWNERS, MAX_PATHS_PER_JOB, job_batches},
    };
    use proptest::{collection::vec, option, prelude::*, sample::select};

    const AUTHORS: EntityImageFolder = EntityImageFolder::AuthorImages;
    const GALLERY: EntityImageFolder = EntityImageFolder::PostImages;
    const INDEX: EntityImageFolder = EntityImageFolder::PostIndexImages;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    fn arguments(pairs: &[(&str, &str)]) -> (BTreeMap<String, String>, Vec<String>) {
        let map = pairs
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let given = pairs
            .iter()
            .map(|&(key, value)| format!("{key}:{value}"))
            .collect();
        (map, given)
    }

    fn mode(pairs: &[(&str, &str)]) -> Result<SweepMode, ArgumentError> {
        let (map, given) = arguments(pairs);
        SweepMode::from_arguments(&map, &given)
    }

    fn path(folder: EntityImageFolder, name: &str) -> OwnedPath {
        OwnedPath::parse(&format!("{}/{name}", folder.path())).expect("an owned path")
    }

    fn file(name: &str, modified: DateTime<Utc>, changed: DateTime<Utc>) -> EntryFacts {
        EntryFacts {
            name: Ok(name.to_owned()),
            status: Ok(EntryStatus {
                kind: EntryKind::RegularFile,
                modified: Some(modified),
                changed: Some(changed),
            }),
        }
    }

    fn of_kind(name: &str, kind: EntryKind) -> EntryFacts {
        let long_ago = Some(at("2000-01-01T00:00:00Z"));
        EntryFacts {
            name: Ok(name.to_owned()),
            status: Ok(EntryStatus {
                kind,
                modified: long_ago,
                changed: long_ago,
            }),
        }
    }

    fn skipped(name: &str, reason: SkipReason) -> Verdict {
        Verdict::Skipped(Skipped {
            name: name.to_owned(),
            reason,
        })
    }

    #[test]
    fn no_argument_is_a_dry_run_and_apply_yes_applies() {
        assert_eq!(mode(&[]), Ok(SweepMode::DryRun));
        assert_eq!(mode(&[("apply", "yes")]), Ok(SweepMode::Apply));
    }

    #[test]
    fn every_other_argument_or_value_is_refused_by_name() {
        let refusal = mode(&[("dry_run", "no")]).expect_err("unknown");
        assert_eq!(
            refusal,
            ArgumentError::Unknown {
                name: "dry_run".to_owned()
            }
        );
        let text = refusal.to_string();
        assert!(text.contains("no argument \"dry_run\""), "{text}");
        assert!(text.contains(USAGE), "{text}");
        assert!(text.ends_with("Nothing was listed or queued."), "{text}");
        // An unknown key is named before a bad value, the first in key order.
        assert_eq!(
            mode(&[("zeta", "1"), ("apply", "no"), ("beta", "2")]),
            Err(ArgumentError::Unknown {
                name: "beta".to_owned()
            })
        );
        for value in ["no", "YES", "true", "", "yes ", "1"] {
            let refusal = mode(&[("apply", value)]).expect_err(value);
            assert_eq!(
                refusal,
                ArgumentError::Apply {
                    value: value.to_owned()
                }
            );
            let text = refusal.to_string();
            assert!(text.contains(&format!("not {value:?}")), "{text}");
            assert!(text.contains("Leave the argument out"), "{text}");
        }
        // Keys are compared exactly, as Loco compares them.
        assert!(matches!(
            mode(&[("Apply", "yes")]),
            Err(ArgumentError::Unknown { .. })
        ));
    }

    #[test]
    fn apply_given_twice_is_refused_even_when_loco_kept_yes() {
        // Loco's map keeps the last value, `yes`; the typed tokens hold both.
        let map = BTreeMap::from([("apply".to_owned(), "yes".to_owned())]);
        let given = vec!["apply:no".to_owned(), "apply:yes".to_owned()];
        let refusal = SweepMode::from_arguments(&map, &given).expect_err("twice");
        assert_eq!(refusal, ArgumentError::Repeated);
        assert!(refusal.to_string().contains("more than once"), "{refusal}");
        let given = vec!["apply:yes".to_owned(), "apply:yes".to_owned()];
        assert_eq!(
            SweepMode::from_arguments(&map, &given),
            Err(ArgumentError::Repeated)
        );
        // A value with a colon is one argument.
        let map = BTreeMap::from([("apply".to_owned(), "yes:no".to_owned())]);
        let given = vec!["apply:yes:no".to_owned()];
        assert_eq!(
            SweepMode::from_arguments(&map, &given),
            Err(ArgumentError::Apply {
                value: "yes:no".to_owned()
            })
        );
    }

    #[test]
    fn a_refused_value_with_control_characters_is_escaped() {
        let text = mode(&[("apply", "\u{1b}[2Jyes")])
            .expect_err("refused")
            .to_string();
        assert!(!text.contains('\u{1b}'), "{text}");
        assert!(text.contains("\\u{1b}[2Jyes"), "{text}");
    }

    /// The set of tables with an `import` entry, as the finder returns it.
    fn imported(tables: &[&str]) -> BTreeSet<String> {
        tables.iter().map(|&table| table.to_owned()).collect()
    }

    /// The tables that `owners` registers in `folder`, each once, in their
    /// order, read straight from the list: what the guard must wait for.
    fn registered_tables(owners: &[FileOwner], folder: EntityImageFolder) -> Vec<&'static str> {
        let mut tables = Vec::new();
        for owner in owners.iter().filter(|owner| owner.folder == folder) {
            if !tables.contains(&owner.entity) {
                tables.push(owner.entity);
            }
        }
        tables
    }

    /// A registry of the examples, with the shape of the production one when
    /// this rule was written: two columns of one table in two folders, and
    /// two tables of their own. `FILE_OWNERS` itself is tested without a
    /// copy of its lines, so that a slice adds its line there alone.
    const EXAMPLE: [FileOwner; 5] = [
        FileOwner {
            entity: "authors",
            column: "image",
            folder: AUTHORS,
        },
        FileOwner {
            entity: "colleagues",
            column: "image",
            folder: EntityImageFolder::ColleagueImages,
        },
        FileOwner {
            entity: "posts",
            column: "index_image",
            folder: INDEX,
        },
        FileOwner {
            entity: "posts",
            column: "images",
            folder: GALLERY,
        },
        // A second table in one folder: the folder waits for both.
        FileOwner {
            entity: "probes",
            column: "images",
            folder: GALLERY,
        },
    ];

    #[test]
    fn the_tables_asked_about_are_the_registered_ones_once_each_in_its_order() {
        // `posts` has two columns, and is one table to the guard.
        assert_eq!(
            owner_tables(&EXAMPLE),
            ["authors", "colleagues", "posts", "probes"]
        );
        assert_eq!(owner_tables(&[]), Vec::<&str>::new());
        // The production registry: every table it names is asked about,
        // once, and no other.
        let asked = owner_tables(FILE_OWNERS);
        let distinct: BTreeSet<&str> = asked.iter().copied().collect();
        assert_eq!(distinct.len(), asked.len(), "each once: {asked:?}");
        let registered: BTreeSet<&str> = FILE_OWNERS.iter().map(|owner| owner.entity).collect();
        assert_eq!(distinct, registered);
    }

    #[test]
    fn a_folder_is_swept_only_once_each_of_its_owner_tables_has_its_entry() {
        let all = imported(&owner_tables(&EXAMPLE));
        assert_eq!(
            sweep_plan(&EXAMPLE, &all),
            EntityImageFolder::ALL
                .into_iter()
                .map(|folder| (folder, ImportGate::Open))
                .collect::<Vec<_>>()
        );
        // An older importer's database without the colleagues step: only
        // their folder waits, and names the table (D298). The entries of
        // tables that own no file change nothing.
        let no_colleagues = imported(&["users", "authors", "labels", "posts", "probes", "events"]);
        assert_eq!(
            sweep_plan(&EXAMPLE, &no_colleagues),
            vec![
                (GALLERY, ImportGate::Open),
                (INDEX, ImportGate::Open),
                (AUTHORS, ImportGate::Open),
                (
                    EntityImageFolder::ColleagueImages,
                    ImportGate::WaitsFor(vec!["colleagues"])
                ),
            ]
        );
        // One of two tables of a folder is not enough.
        let no_probes = imported(&["authors", "colleagues", "posts"]);
        assert_eq!(
            sweep_plan(&EXAMPLE, &no_probes)[0],
            (GALLERY, ImportGate::WaitsFor(vec!["probes"]))
        );
        // Before any import every folder waits, each for all of its tables.
        assert_eq!(
            sweep_plan(&EXAMPLE, &imported(&["users", "labels"])),
            vec![
                (GALLERY, ImportGate::WaitsFor(vec!["posts", "probes"])),
                (INDEX, ImportGate::WaitsFor(vec!["posts"])),
                (AUTHORS, ImportGate::WaitsFor(vec!["authors"])),
                (
                    EntityImageFolder::ColleagueImages,
                    ImportGate::WaitsFor(vec!["colleagues"])
                ),
            ]
        );
        // The production registry: the entries of all its tables open every
        // folder, and without any, each folder waits for exactly the tables
        // that the registry names in it.
        let all = imported(&owner_tables(FILE_OWNERS));
        for (folder, gate) in sweep_plan(FILE_OWNERS, &all) {
            assert_eq!(gate, ImportGate::Open, "{folder:?}");
        }
        let none = sweep_plan(FILE_OWNERS, &BTreeSet::new());
        assert_eq!(
            none.iter().map(|(folder, _)| *folder).collect::<Vec<_>>(),
            swept_folders(FILE_OWNERS)
        );
        for (folder, gate) in none {
            assert_eq!(
                gate,
                ImportGate::WaitsFor(registered_tables(FILE_OWNERS, folder)),
                "{folder:?}"
            );
        }
    }

    /// Every table of the registry is consulted: without its entry, exactly
    /// the folders in which it owns a column wait, and wait for it alone.
    /// The owners of a folder come from `FILE_OWNERS` and nothing else, so a
    /// slice that registers a column joins the guard with that one line.
    #[test]
    fn every_registered_table_holds_back_exactly_the_folders_of_its_columns() {
        for table in owner_tables(FILE_OWNERS) {
            let others: Vec<&str> = owner_tables(FILE_OWNERS)
                .into_iter()
                .filter(|other| *other != table)
                .collect();
            let plan = sweep_plan(FILE_OWNERS, &imported(&others));
            for (folder, gate) in plan {
                let owns_here = FILE_OWNERS
                    .iter()
                    .any(|owner| owner.entity == table && owner.folder == folder);
                let expected = if owns_here {
                    ImportGate::WaitsFor(vec![table])
                } else {
                    ImportGate::Open
                };
                assert_eq!(gate, expected, "{table}: {folder:?}");
            }
        }
        // One more registered column, of a table that the import has not
        // written, holds its folder back with no other change.
        let mut owners = FILE_OWNERS.to_vec();
        owners.push(FileOwner {
            entity: "probes",
            column: "image",
            folder: AUTHORS,
        });
        assert!(owner_tables(&owners).contains(&"probes"));
        let plan = sweep_plan(&owners, &imported(&owner_tables(FILE_OWNERS)));
        assert!(
            plan.contains(&(AUTHORS, ImportGate::WaitsFor(vec!["probes"]))),
            "{plan:?}"
        );
        assert_eq!(
            plan.iter()
                .filter(|(_, gate)| *gate != ImportGate::Open)
                .count(),
            1,
            "{plan:?}"
        );
    }

    /// `IMPORT_TARGET_TABLES` lists the tables that the legacy import may
    /// write. A registered column of a table outside that list would hold its
    /// folder back for good, since no import ever writes the table's
    /// `import` entry: such a slice must decide how its folder is ever
    /// swept, and this test says so. That the importer has the step, and
    /// commits the entry, is the other half, which this pure test cannot
    /// see: `tests/tasks/import_mysql.rs`,
    /// `a_dry_run_leaves_the_target_empty_and_apply_its_activity_entries`,
    /// checks that an `apply` commits the entry of every owner table, so it
    /// fails on a column of a listed table that has no step yet.
    #[test]
    fn every_owner_table_is_a_table_that_the_import_may_write() {
        for table in owner_tables(FILE_OWNERS) {
            assert!(
                IMPORT_TARGET_TABLES.contains(&table),
                "{table} owns files but is not on IMPORT_TARGET_TABLES, the tables that the \
                 legacy import may write, so no import ever writes its `import` entry and \
                 orphan_sweep would never sweep its folder (research: DECISIONS R65 (D298)); \
                 decide how that folder is swept before registering the column"
            );
        }
    }

    #[test]
    fn only_the_registered_folders_are_swept() {
        assert_eq!(swept_folders(FILE_OWNERS), EntityImageFolder::ALL.to_vec());
        assert_eq!(swept_folders(&[]), Vec::new());
        let authors_only = [FileOwner {
            entity: "authors",
            column: "image",
            folder: AUTHORS,
        }];
        assert_eq!(swept_folders(&authors_only), vec![AUTHORS]);
        // Two owners of one folder list it once, in the order of ALL.
        let twice = [
            FileOwner {
                entity: "b",
                column: "c",
                folder: AUTHORS,
            },
            FileOwner {
                entity: "a",
                column: "b",
                folder: INDEX,
            },
            authors_only[0],
        ];
        assert_eq!(swept_folders(&twice), vec![INDEX, AUTHORS]);
    }

    #[test]
    fn the_minimum_age_is_a_day_and_its_boundary_is_old_enough() {
        assert_eq!(MIN_AGE, TimeDelta::hours(24));
        let now = at("2026-12-19T12:00:00Z");
        let day_ago = now - MIN_AGE;
        assert!(is_old_enough(Some(day_ago), Some(day_ago), now));
        let just_younger = day_ago + TimeDelta::nanoseconds(1);
        assert!(!is_old_enough(Some(just_younger), Some(day_ago), now));
        assert!(!is_old_enough(Some(day_ago), Some(just_younger), now));
        assert!(is_old_enough(
            Some(day_ago - TimeDelta::nanoseconds(1)),
            Some(day_ago),
            now
        ));
    }

    #[test]
    fn the_later_of_the_two_times_counts() {
        let now = at("2026-12-19T12:00:00Z");
        let long_ago = Some(at("2001-03-04T05:06:07Z"));
        let an_hour_ago = Some(now - TimeDelta::hours(1));
        // A file renamed into its folder an hour ago keeps its old
        // modification time; its status-change time makes it young.
        assert!(!is_old_enough(long_ago, an_hour_ago, now));
        assert!(!is_old_enough(an_hour_ago, long_ago, now));
        assert!(is_old_enough(long_ago, long_ago, now));
    }

    #[test]
    fn a_time_in_the_future_or_out_of_range_counts_as_young() {
        let now = at("2026-12-19T12:00:00Z");
        let long_ago = Some(at("2001-03-04T05:06:07Z"));
        for future in [
            now + TimeDelta::nanoseconds(1),
            now + TimeDelta::days(400),
            DateTime::<Utc>::MAX_UTC,
        ] {
            assert!(!is_old_enough(Some(future), long_ago, now), "{future}");
            assert!(!is_old_enough(long_ago, Some(future), now), "{future}");
        }
        assert!(!is_old_enough(None, long_ago, now));
        assert!(!is_old_enough(long_ago, None, now));
        assert!(!is_old_enough(None, None, now));
        // At the edges of chrono's range nothing overflows.
        assert!(is_old_enough(
            Some(DateTime::<Utc>::MIN_UTC),
            Some(DateTime::<Utc>::MIN_UTC),
            DateTime::<Utc>::MAX_UTC
        ));
    }

    #[test]
    fn a_regular_file_is_judged_by_its_age() {
        let now = at("2026-12-19T12:00:00Z");
        let old = now - TimeDelta::days(3);
        let name = "0123456789abcdef0123456789abcdef.jpg";
        assert_eq!(
            judge(AUTHORS, file(name, old, old), now),
            Verdict::OldEnough(path(AUTHORS, name))
        );
        assert_eq!(
            judge(AUTHORS, file(name, old, now), now),
            Verdict::TooYoung(path(AUTHORS, name))
        );
        // A legacy name need not be 32 hex digits (data-migration.md §6.1).
        assert_eq!(
            judge(INDEX, file("régi kép (1).JPG", old, old), now),
            Verdict::OldEnough(path(INDEX, "régi kép (1).JPG"))
        );
        let indexed = judge(INDEX, file(name, old, old), now);
        assert_eq!(indexed, Verdict::OldEnough(path(INDEX, name)));
        if let Verdict::OldEnough(found) = indexed {
            assert_eq!(found.path(), format!("posts_images/index/{name}"));
        }
    }

    #[test]
    fn what_is_no_regular_file_is_skipped_with_its_kind() {
        let now = at("2026-12-19T12:00:00Z");
        assert_eq!(
            judge(GALLERY, of_kind("index", EntryKind::Directory), now),
            skipped("index", SkipReason::Directory)
        );
        assert_eq!(
            judge(AUTHORS, of_kind("a.jpg", EntryKind::SymbolicLink), now),
            skipped("a.jpg", SkipReason::SymbolicLink)
        );
        assert_eq!(
            judge(AUTHORS, of_kind("fifo", EntryKind::Other), now),
            skipped("fifo", SkipReason::NotARegularFile)
        );
        // The kind is judged before the name.
        let unreadable_name = EntryFacts {
            name: Err("a\u{fffd}.jpg".to_owned()),
            ..of_kind("x", EntryKind::Directory)
        };
        assert_eq!(
            judge(AUTHORS, unreadable_name, now),
            skipped("a\u{fffd}.jpg", SkipReason::Directory)
        );
        let unreadable = EntryFacts {
            name: Ok("gone.jpg".to_owned()),
            status: Err("Permission denied (os error 13)".to_owned()),
        };
        let verdict = judge(AUTHORS, unreadable, now);
        assert_eq!(
            verdict,
            skipped(
                "gone.jpg",
                SkipReason::Unreadable("Permission denied (os error 13)".to_owned())
            )
        );
    }

    #[test]
    fn a_regular_file_that_no_owned_path_can_name_is_skipped_with_the_reason() {
        let now = at("2026-12-19T12:00:00Z");
        let not_utf8 = EntryFacts {
            name: Err("k\u{fffd}p.jpg".to_owned()),
            ..of_kind("x", EntryKind::RegularFile)
        };
        assert_eq!(
            judge(AUTHORS, not_utf8, now),
            skipped("k\u{fffd}p.jpg", SkipReason::NotUtf8)
        );
        for (name, error) in [
            (
                ".hidden.jpg",
                OwnedPathError::Unsafe(PathRuleError::DotSegment),
            ),
            (
                "a\u{1b}b.jpg",
                OwnedPathError::Unsafe(PathRuleError::ForbiddenCharacter),
            ),
            ("", OwnedPathError::Unsafe(PathRuleError::EmptySegment)),
            ("index", OwnedPathError::NamesAFolder),
            ("a/b.jpg", OwnedPathError::NotInAnEntityImageFolder),
        ] {
            let facts = of_kind(name, EntryKind::RegularFile);
            let folder = if name == "index" { GALLERY } else { AUTHORS };
            assert_eq!(
                judge(folder, facts, now),
                skipped(name, SkipReason::Refused(error)),
                "{name:?}"
            );
        }
        // A name with a `/` that lands in another registered folder.
        assert_eq!(
            judge(GALLERY, of_kind("index/a.jpg", EntryKind::RegularFile), now),
            skipped(
                "index/a.jpg",
                SkipReason::Refused(OwnedPathError::FolderMismatch {
                    expected: GALLERY,
                    found: INDEX
                })
            )
        );
        let long = "a".repeat(256);
        assert_eq!(
            judge(AUTHORS, of_kind(&long, EntryKind::RegularFile), now),
            skipped(
                &long,
                SkipReason::Refused(OwnedPathError::Unsafe(PathRuleError::SegmentTooLong))
            )
        );
    }

    #[test]
    fn the_entries_are_sorted_and_counted() {
        let entries = Entries::of([
            Verdict::OldEnough(path(AUTHORS, "c.jpg")),
            skipped("z", SkipReason::Directory),
            Verdict::TooYoung(path(AUTHORS, "b.jpg")),
            Verdict::OldEnough(path(AUTHORS, "a.jpg")),
            skipped("y", SkipReason::SymbolicLink),
            Verdict::TooYoung(path(AUTHORS, "a2.jpg")),
        ]);
        assert_eq!(
            entries.old_enough,
            vec![path(AUTHORS, "a.jpg"), path(AUTHORS, "c.jpg")]
        );
        assert_eq!(
            entries.too_young,
            vec![path(AUTHORS, "a2.jpg"), path(AUTHORS, "b.jpg")]
        );
        let names: Vec<&str> = entries.skipped.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["y", "z"]);
        assert_eq!(entries.total(), 6);
        assert_eq!(Entries::of([]), Entries::default());
        assert_eq!(Entries::default().total(), 0);
    }

    #[test]
    fn a_disposal_counts_its_paths_and_jobs() {
        let would = Disposal::WouldRemove(vec![path(AUTHORS, "a.jpg")]);
        assert_eq!((would.paths(), would.jobs()), (1, 0));
        let queued = Disposal::Queued(vec![
            vec!["authors_images/a.jpg".to_owned(); 3],
            vec!["authors_images/b.jpg".to_owned()],
        ]);
        assert_eq!((queued.paths(), queued.jobs()), (4, 2));
        assert_eq!(
            (
                Disposal::Queued(Vec::new()).paths(),
                Disposal::Queued(Vec::new()).jobs()
            ),
            (0, 0)
        );
    }

    fn sample_entries() -> Entries {
        Entries::of([
            Verdict::TooYoung(path(GALLERY, "new.jpg")),
            skipped("index", SkipReason::Directory),
            skipped("link.jpg", SkipReason::SymbolicLink),
            skipped("\u{1b}[31mred", SkipReason::NotARegularFile),
            Verdict::OldEnough(path(GALLERY, "a.jpg")),
            Verdict::OldEnough(path(GALLERY, "b.jpg")),
        ])
    }

    #[test]
    fn a_dry_runs_folder_names_each_file_too_young_skipped_and_to_be_removed() {
        let state = FolderState::Swept {
            entries: sample_entries(),
            disposal: Disposal::WouldRemove(vec![path(GALLERY, "b.jpg")]),
        };
        assert_eq!(
            render_folder(GALLERY, &state),
            "posts_images/: 6 entries listed: 3 skipped, 1 too young, 2 old enough, of which the \
             worker would remove 1\n\
             \x20 too young: posts_images/new.jpg\n\
             \x20 skipped: posts_images/\\u{1b}[31mred: neither a regular file nor a directory\n\
             \x20 skipped: posts_images/index: a directory; a run takes only the files directly \
             inside a folder\n\
             \x20 skipped: posts_images/link.jpg: a symbolic link, which is never followed\n\
             \x20 would remove: posts_images/b.jpg\n"
        );
    }

    #[test]
    fn an_applys_folder_names_each_job_with_its_paths() {
        let state = FolderState::Swept {
            entries: sample_entries(),
            disposal: Disposal::Queued(vec![
                vec!["posts_images/a.jpg".to_owned()],
                vec!["posts_images/b.jpg".to_owned()],
            ]),
        };
        let text = render_folder(GALLERY, &state);
        assert!(
            text.starts_with(
                "posts_images/: 6 entries listed: 3 skipped, 1 too young, 2 old enough, queued \
                 in 2 jobs\n"
            ),
            "{text}"
        );
        assert!(
            text.ends_with("  job 1: posts_images/a.jpg\n  job 2: posts_images/b.jpg\n"),
            "{text}"
        );
        let one = FolderState::Swept {
            entries: Entries::of([Verdict::OldEnough(path(AUTHORS, "a.jpg"))]),
            disposal: Disposal::Queued(vec![vec!["authors_images/a.jpg".to_owned()]]),
        };
        assert_eq!(
            render_folder(AUTHORS, &one),
            "authors_images/: 1 entry listed: 0 skipped, 0 too young, 1 old enough, queued in \
             1 job\n  job 1: authors_images/a.jpg\n"
        );
    }

    #[test]
    fn a_missing_or_unlistable_folder_says_so_in_one_line() {
        assert_eq!(
            render_folder(EntityImageFolder::ColleagueImages, &FolderState::Missing),
            "colleagues_images/: no such folder, so no file to sweep\n"
        );
        assert_eq!(
            render_folder(
                INDEX,
                &FolderState::Unlistable("posts_images/ is a symbolic link".to_owned())
            ),
            "posts_images/index/: not listed: posts_images/ is a symbolic link\n"
        );
    }

    #[test]
    fn the_header_says_what_the_mode_does() {
        assert!(render_header(SweepMode::DryRun).starts_with("orphan_sweep: dry run: "));
        assert!(render_header(SweepMode::DryRun).contains("nothing is queued"));
        assert!(render_header(SweepMode::Apply).starts_with("orphan_sweep: apply: "));
        for mode in [SweepMode::DryRun, SweepMode::Apply] {
            let header = render_header(mode);
            assert_eq!(header.matches('\n').count(), 1, "{header}");
            assert!(header.ends_with('\n'), "{header}");
        }
        assert!(SKIPPED_RUN.starts_with("orphan_sweep: skipped: "));
        assert!(SKIPPED_RUN.ends_with("nothing was listed or queued\n"));
    }

    #[test]
    fn a_folder_that_waits_for_the_import_names_its_tables_in_one_line() {
        assert_eq!(
            render_folder(
                EntityImageFolder::ColleagueImages,
                &FolderState::Waiting(vec!["colleagues"])
            ),
            "colleagues_images/: not swept: waits for the import of the table colleagues, which \
             has no `import` entry yet; nothing in it was listed\n"
        );
        assert_eq!(
            render_folder(GALLERY, &FolderState::Waiting(vec!["posts", "probes"])),
            "posts_images/: not swept: waits for the import of the tables posts, probes, which \
             have no `import` entry yet; nothing in it was listed\n"
        );
    }

    #[test]
    fn the_history_is_an_import_exactly_when_an_import_entry_exists() {
        assert_eq!(ImportHistory::of(false), ImportHistory::NoImport);
        assert_eq!(ImportHistory::of(true), ImportHistory::Imported);
    }

    /// The error's first sentences, which name the folders and say why they
    /// were left out, before the advice that the history calls for.
    const WAITED: &str = "orphan_sweep did not sweep colleagues_images/ (colleagues), \
                          posts_images/ (posts, probes): the activity log holds no `import` \
                          entry of the owner tables in brackets, so the legacy import has not \
                          written them on this database. Until it has, no row names the legacy \
                          files of those folders and every one of them would look \
                          unreferenced, so the files in them were neither checked nor queued.";

    /// The error's last sentence, after every other.
    const CLOSING: &str = "The output above says what the run did with every other folder.";

    #[test]
    fn a_run_that_waited_for_the_import_fails_naming_each_folder_with_its_tables() {
        let mut totals = Totals::default();
        for history in [ImportHistory::NoImport, ImportHistory::Imported] {
            assert_eq!(totals.finished(history), Ok(()));
        }
        totals.add(
            AUTHORS,
            &FolderState::Swept {
                entries: Entries::of([Verdict::OldEnough(path(AUTHORS, "a.jpg"))]),
                disposal: Disposal::Queued(vec![vec!["authors_images/a.jpg".to_owned()]]),
            },
        );
        for history in [ImportHistory::NoImport, ImportHistory::Imported] {
            assert_eq!(totals.finished(history), Ok(()), "every folder swept");
        }
        totals.add(
            EntityImageFolder::ColleagueImages,
            &FolderState::Waiting(vec!["colleagues"]),
        );
        totals.add(GALLERY, &FolderState::Waiting(vec!["posts", "probes"]));
        // A folder that waits is not taken up: it counts in no total.
        assert_eq!(
            totals,
            Totals {
                folders: 1,
                entries: 1,
                old_enough: 1,
                paths: 1,
                jobs: 1,
                waiting: vec![
                    Waiting {
                        folder: EntityImageFolder::ColleagueImages,
                        tables: vec!["colleagues"],
                    },
                    Waiting {
                        folder: GALLERY,
                        tables: vec!["posts", "probes"],
                    },
                ],
                ..Totals::default()
            }
        );
        assert_eq!(
            render_footer(SweepMode::Apply, &totals),
            "orphan_sweep: apply done: 1 entry in 1 folder: 0 skipped, 0 too young, 1 old \
             enough; queued 1 path in 1 job; not swept, waiting for the import: \
             colleagues_images/ (colleagues), posts_images/ (posts, probes)\n"
        );
        for history in [ImportHistory::NoImport, ImportHistory::Imported] {
            let error = totals.finished(history).expect_err("two folders waited");
            assert_eq!(error.waiting, totals.waiting);
            assert_eq!(error.unlisted, Vec::new());
            assert_eq!(error.history, history);
            let text = error.to_string();
            assert!(text.starts_with(WAITED), "{text}");
            assert!(text.ends_with(CLOSING), "{text}");
        }
        // With a folder that could not be listed too, the error names both,
        // with the advice for the waiting ones before the other sentence.
        totals.add(INDEX, &FolderState::Unlistable("a link".to_owned()));
        for (history, advice) in [
            (ImportHistory::NoImport, RUN_THE_IMPORT),
            (ImportHistory::Imported, RECREATE_THE_DATABASE),
        ] {
            let text = totals
                .finished(history)
                .expect_err("three folders")
                .to_string();
            assert!(
                text.starts_with(&format!(
                    "{WAITED} {advice} orphan_sweep could not list posts_images/index/: the \
                     files in them were neither checked nor queued"
                )),
                "{text}"
            );
            assert!(text.ends_with(CLOSING), "{text}");
        }
        assert!(
            render_footer(SweepMode::DryRun, &totals).ends_with(
                "; not swept, waiting for the import: colleagues_images/ (colleagues), \
                 posts_images/ (posts, probes); not listed: posts_images/index/\n"
            ),
            "{}",
            render_footer(SweepMode::DryRun, &totals)
        );
    }

    /// The legacy import runs only once on a database (data-migration.md
    /// §4.2), so the error tells an operator to run it only before any
    /// import, and otherwise to recreate the database or leave the folders
    /// unswept.
    #[test]
    fn the_advice_for_the_folders_that_waited_follows_the_import_s_history() {
        let mut totals = Totals::default();
        totals.add(
            EntityImageFolder::ColleagueImages,
            &FolderState::Waiting(vec!["colleagues"]),
        );
        totals.add(GALLERY, &FolderState::Waiting(vec!["posts", "probes"]));
        assert_eq!(
            totals
                .finished(ImportHistory::NoImport)
                .expect_err("two folders waited")
                .to_string(),
            format!(
                "{WAITED} No import has committed on this database yet: run this release's \
                 legacy import (the cut-over import, or a rehearsal import), which writes every \
                 owner table, then run the task again. {CLOSING}"
            )
        );
        assert_eq!(
            totals
                .finished(ImportHistory::Imported)
                .expect_err("two folders waited")
                .to_string(),
            format!(
                "{WAITED} An import has committed on this database without these tables, \
                 because its importer had no step for them, and the importer refuses a database \
                 in which a table that it writes holds a row (data-migration.md §4.2), so it \
                 cannot add them here. To sweep these folders, recreate the database, import it \
                 again with this release's legacy import, which writes every owner table, and \
                 run the task again. Or leave them unswept: their files stay on the volume, \
                 which is harmless (ADR 0011 §6), and every run names these folders and fails. \
                 {CLOSING}"
            )
        );
    }

    #[test]
    fn the_totals_add_up_the_folders_and_name_the_unlisted_ones() {
        let mut totals = Totals::default();
        assert_eq!(totals.finished(ImportHistory::Imported), Ok(()));
        totals.add(
            GALLERY,
            &FolderState::Swept {
                entries: sample_entries(),
                disposal: Disposal::WouldRemove(vec![path(GALLERY, "b.jpg")]),
            },
        );
        totals.add(INDEX, &FolderState::Unlistable("a link".to_owned()));
        totals.add(AUTHORS, &FolderState::Missing);
        totals.add(
            EntityImageFolder::ColleagueImages,
            &FolderState::Unlistable("not a directory".to_owned()),
        );
        assert_eq!(
            totals,
            Totals {
                folders: 4,
                entries: 6,
                skipped: 3,
                too_young: 1,
                old_enough: 2,
                paths: 1,
                jobs: 0,
                waiting: Vec::new(),
                unlisted: vec![INDEX, EntityImageFolder::ColleagueImages],
            }
        );
        let error = totals
            .finished(ImportHistory::Imported)
            .expect_err("two unlisted");
        assert_eq!(error.waiting, Vec::new());
        let text = error.to_string();
        assert_eq!(
            text,
            "orphan_sweep could not list posts_images/index/, colleagues_images/: the files in \
             them were neither checked nor queued (the output above gives the reason). A folder \
             that is a symbolic link, or a file in a folder's place, is never followed; replace \
             it with the folder and run the task again. The output above says what the run did \
             with every other folder."
        );
        // Without a folder that waited, the import's history changes nothing.
        assert_eq!(
            totals
                .finished(ImportHistory::NoImport)
                .expect_err("two unlisted")
                .to_string(),
            text
        );
        assert_eq!(
            render_footer(SweepMode::DryRun, &totals),
            "orphan_sweep: dry run done: 6 entries in 4 folders: 3 skipped, 1 too young, 2 old \
             enough; the worker would remove 1 file; nothing was queued; not listed: \
             posts_images/index/, colleagues_images/\n"
        );
    }

    #[test]
    fn the_footer_of_an_apply_counts_the_queued_paths_and_jobs() {
        let mut totals = Totals::default();
        totals.add(
            AUTHORS,
            &FolderState::Swept {
                entries: Entries::of([Verdict::OldEnough(path(AUTHORS, "a.jpg"))]),
                disposal: Disposal::Queued(vec![vec!["authors_images/a.jpg".to_owned()]]),
            },
        );
        assert_eq!(
            render_footer(SweepMode::Apply, &totals),
            "orphan_sweep: apply done: 1 entry in 1 folder: 0 skipped, 0 too young, 1 old \
             enough; queued 1 path in 1 job\n"
        );
        assert_eq!(
            render_footer(SweepMode::DryRun, &Totals::default()),
            "orphan_sweep: dry run done: 0 entries in 0 folders: 0 skipped, 0 too young, 0 old \
             enough; the worker would remove 0 files; nothing was queued\n"
        );
    }

    /// Any instant within a few centuries of the epoch.
    fn instant() -> impl Strategy<Value = DateTime<Utc>> {
        (-5_000_000_000_i64..10_000_000_000, 0_u32..1_000_000_000).prop_map(|(secs, nanos)| {
            DateTime::from_timestamp(secs, nanos).expect("in chrono's range")
        })
    }

    /// A plain file name that `OwnedPath::parse` accepts in any folder but
    /// `posts_images/` (where `index` names a folder).
    fn plain_name() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9_éő][a-zA-Z0-9_. éő()-]{0,40}"
    }

    fn kind() -> impl Strategy<Value = EntryKind> {
        select(vec![
            EntryKind::RegularFile,
            EntryKind::Directory,
            EntryKind::SymbolicLink,
            EntryKind::Other,
        ])
    }

    /// Any of the four entity image folders.
    fn folder() -> impl Strategy<Value = EntityImageFolder> {
        select(EntityImageFolder::ALL.to_vec())
    }

    /// A table from a small pool, so that two owners often share one.
    fn table() -> impl Strategy<Value = &'static str> {
        select(vec!["authors", "posts", "colleagues", "probes"])
    }

    /// The tables with an `import` entry: some of the pool's, and some that
    /// own no file, as the import writes `users` and `labels` too.
    fn imported_set() -> impl Strategy<Value = BTreeSet<String>> {
        vec(
            prop_oneof![table(), select(vec!["users", "labels", "events"])],
            0..7,
        )
        .prop_map(|tables| tables.into_iter().map(str::to_owned).collect())
    }

    /// A registration of a column in any folder. The tables and columns come
    /// from a small pool, so that two owners often share a folder or a name.
    fn owner() -> impl Strategy<Value = FileOwner> {
        (
            table(),
            select(vec!["image", "images", "index_image"]),
            folder(),
        )
            .prop_map(|(entity, column, folder)| FileOwner {
                entity,
                column,
                folder,
            })
    }

    /// An owned path in any folder (a plain name that names a folder there,
    /// `index` in `posts_images/`, is left out).
    fn owned_path() -> impl Strategy<Value = OwnedPath> {
        (folder(), plain_name()).prop_filter_map("a name of a folder", |(folder, name)| {
            OwnedPath::parse(&format!("{}/{name}", folder.path())).ok()
        })
    }

    /// Any reason to skip an entry.
    fn reason() -> impl Strategy<Value = SkipReason> {
        prop_oneof![
            Just(SkipReason::Directory),
            Just(SkipReason::SymbolicLink),
            Just(SkipReason::NotARegularFile),
            Just(SkipReason::NotUtf8),
            Just(SkipReason::Refused(OwnedPathError::NamesAFolder)),
            "[a-z ]{0,12}".prop_map(SkipReason::Unreadable),
        ]
    }

    /// A skipped entry: any name, or one of a few short ones, so that two
    /// entries often share a name.
    fn skipped_entry() -> impl Strategy<Value = Skipped> {
        (prop_oneof![any::<String>(), "[ab]{0,2}"], reason())
            .prop_map(|(name, reason)| Skipped { name, reason })
    }

    /// Any verdict of [`judge`].
    fn verdict() -> impl Strategy<Value = Verdict> {
        prop_oneof![
            skipped_entry().prop_map(Verdict::Skipped),
            owned_path().prop_map(Verdict::TooYoung),
            owned_path().prop_map(Verdict::OldEnough),
        ]
    }

    /// What a folder may hold, built directly rather than through
    /// [`Entries::of`], so that the totals are checked on their own.
    fn entries() -> impl Strategy<Value = Entries> {
        (
            vec(skipped_entry(), 0..4),
            vec(owned_path(), 0..4),
            vec(owned_path(), 0..4),
        )
            .prop_map(|(skipped, too_young, old_enough)| Entries {
                skipped,
                too_young,
                old_enough,
            })
    }

    /// Either disposal, with any number of paths and jobs.
    fn disposal() -> impl Strategy<Value = Disposal> {
        prop_oneof![
            vec(owned_path(), 0..4).prop_map(Disposal::WouldRemove),
            vec(vec("[a-z_/.]{1,12}", 0..4), 0..4).prop_map(Disposal::Queued),
        ]
    }

    /// The owner tables that a folder waits for: one or more.
    fn waited_tables() -> impl Strategy<Value = Vec<&'static str>> {
        vec(table(), 1..4)
    }

    /// Any state of a folder.
    fn folder_state() -> impl Strategy<Value = FolderState> {
        prop_oneof![
            waited_tables().prop_map(FolderState::Waiting),
            Just(FolderState::Missing),
            "[a-z ]{0,12}".prop_map(FolderState::Unlistable),
            (entries(), disposal())
                .prop_map(|(entries, disposal)| FolderState::Swept { entries, disposal }),
        ]
    }

    /// Any totals, the counts around 1 included, where a noun changes.
    fn totals() -> impl Strategy<Value = Totals> {
        let count = || prop_oneof![0_usize..3, 0_usize..100_000];
        (
            (count(), count(), count(), count()),
            (count(), count(), count()),
            (vec((folder(), waited_tables()), 0..4), vec(folder(), 0..5)),
        )
            .prop_map(
                |(
                    (folders, entries, skipped, too_young),
                    (old_enough, paths, jobs),
                    (waiting, unlisted),
                )| {
                    Totals {
                        folders,
                        entries,
                        skipped,
                        too_young,
                        old_enough,
                        paths,
                        jobs,
                        waiting: waiting
                            .into_iter()
                            .map(|(folder, tables)| Waiting { folder, tables })
                            .collect(),
                        unlisted,
                    }
                },
            )
    }

    /// The folders that waited, as the footer and the error name them.
    fn named_waiting(waiting: &[Waiting]) -> String {
        waiting
            .iter()
            .map(|waiting| format!("{}/ ({})", waiting.folder.path(), waiting.tables.join(", ")))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Whether `a` and `b` hold the same items, each as often, in any order.
    fn same_items<T: PartialEq>(a: &[T], b: &[T]) -> bool {
        a.len() == b.len()
            && a.iter().all(|item| {
                a.iter().filter(|other| *other == item).count()
                    == b.iter().filter(|other| *other == item).count()
            })
    }

    /// Whether `items` are in order by `key`.
    fn sorted_by<T, K: PartialOrd>(items: &[T], key: impl Fn(&T) -> K) -> bool {
        items.windows(2).all(|pair| key(&pair[0]) <= key(&pair[1]))
    }

    /// `count` and the noun that fits it, as the output writes them.
    fn noun(count: usize, one: &str, many: &str) -> String {
        format!("{count} {}", if count == 1 { one } else { many })
    }

    proptest! {
        #[test]
        fn the_swept_folders_are_the_registered_ones_once_each_in_the_order_of_all(
            owners in vec(owner(), 0..8),
        ) {
            let folders = swept_folders(&owners);
            let expected: Vec<EntityImageFolder> = EntityImageFolder::ALL
                .into_iter()
                .filter(|folder| owners.iter().any(|owner| owner.folder == *folder))
                .collect();
            prop_assert_eq!(&folders, &expected);
            // Each once, in the order of ALL, whatever the registry's order.
            let places: Vec<usize> = folders
                .iter()
                .filter_map(|folder| EntityImageFolder::ALL.iter().position(|f| f == folder))
                .collect();
            prop_assert_eq!(places.len(), folders.len());
            prop_assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{:?}", places);
            let mut reversed = owners.clone();
            reversed.reverse();
            prop_assert_eq!(swept_folders(&reversed), folders);
        }

        #[test]
        fn the_entries_keep_every_verdict_in_its_list_and_sort_each_list(
            verdicts in vec(verdict(), 0..16),
        ) {
            let entries = Entries::of(verdicts.clone());
            prop_assert_eq!(entries.total(), verdicts.len());
            prop_assert!(sorted_by(&entries.skipped, |skipped| skipped.name.clone()));
            prop_assert!(sorted_by(&entries.too_young, |path| path.path().to_owned()));
            prop_assert!(sorted_by(&entries.old_enough, |path| path.path().to_owned()));
            let (mut skipped, mut too_young, mut old_enough) = (Vec::new(), Vec::new(), Vec::new());
            for verdict in verdicts {
                match verdict {
                    Verdict::Skipped(entry) => skipped.push(entry),
                    Verdict::TooYoung(path) => too_young.push(path),
                    Verdict::OldEnough(path) => old_enough.push(path),
                }
            }
            prop_assert!(same_items(&entries.skipped, &skipped));
            prop_assert!(same_items(&entries.too_young, &too_young));
            prop_assert!(same_items(&entries.old_enough, &old_enough));
            // Listing the same entries again changes nothing.
            prop_assert_eq!(
                Entries::of(
                    entries.skipped.iter().cloned().map(Verdict::Skipped)
                        .chain(entries.too_young.iter().cloned().map(Verdict::TooYoung))
                        .chain(entries.old_enough.iter().cloned().map(Verdict::OldEnough))
                ),
                entries.clone()
            );
        }

        #[test]
        fn a_disposal_counts_the_paths_and_the_jobs_it_holds(
            would in vec(owned_path(), 0..8),
            jobs in vec(vec("[a-z_/.]{1,12}", 0..4), 0..6),
        ) {
            let dry_run = Disposal::WouldRemove(would.clone());
            prop_assert_eq!((dry_run.paths(), dry_run.jobs()), (would.len(), 0));
            let apply = Disposal::Queued(jobs.clone());
            prop_assert_eq!(apply.paths(), jobs.iter().map(Vec::len).sum::<usize>());
            prop_assert_eq!(apply.jobs(), jobs.len());
        }

        #[test]
        fn an_applys_disposal_counts_each_file_once_in_as_few_jobs_as_the_limit_allows(
            count in 0..=(2 * MAX_PATHS_PER_JOB + 2),
            repeats in 1_usize..3,
        ) {
            let unique: Vec<OwnedPath> =
                (0..count).map(|n| path(AUTHORS, &format!("{n}.jpg"))).collect();
            let files: Vec<OwnedPath> =
                unique.iter().cycle().take(count * repeats).cloned().collect();
            let disposal = Disposal::Queued(job_batches(&files));
            prop_assert_eq!(disposal.paths(), count);
            prop_assert_eq!(disposal.jobs(), count.div_ceil(MAX_PATHS_PER_JOB));
        }

        #[test]
        fn the_totals_are_the_sums_over_the_folders_and_name_each_folder_left_out(
            states in vec((folder(), folder_state()), 0..8),
            history in select(vec![ImportHistory::NoImport, ImportHistory::Imported]),
        ) {
            let mut totals = Totals::default();
            for (folder, state) in &states {
                totals.add(*folder, state);
            }
            let swept: Vec<(&Entries, &Disposal)> = states
                .iter()
                .filter_map(|(_, state)| match state {
                    FolderState::Swept { entries, disposal } => Some((entries, disposal)),
                    FolderState::Waiting(_) | FolderState::Missing | FolderState::Unlistable(_) => {
                        None
                    }
                })
                .collect();
            let waiting: Vec<Waiting> = states
                .iter()
                .filter_map(|(folder, state)| match state {
                    FolderState::Waiting(tables) => {
                        Some(Waiting { folder: *folder, tables: tables.clone() })
                    }
                    _ => None,
                })
                .collect();
            let sum = |count: fn(&Entries, &Disposal) -> usize| -> usize {
                swept.iter().map(|(entries, disposal)| count(entries, disposal)).sum()
            };
            let unlisted: Vec<EntityImageFolder> = states
                .iter()
                .filter(|(_, state)| matches!(state, FolderState::Unlistable(_)))
                .map(|(folder, _)| *folder)
                .collect();
            prop_assert_eq!(
                &totals,
                &Totals {
                    // A folder that waits for the import is not taken up.
                    folders: states.len() - waiting.len(),
                    entries: sum(|entries, _| {
                        entries.skipped.len() + entries.too_young.len() + entries.old_enough.len()
                    }),
                    skipped: sum(|entries, _| entries.skipped.len()),
                    too_young: sum(|entries, _| entries.too_young.len()),
                    old_enough: sum(|entries, _| entries.old_enough.len()),
                    paths: sum(|_, disposal| match disposal {
                        Disposal::WouldRemove(paths) => paths.len(),
                        Disposal::Queued(jobs) => jobs.iter().map(Vec::len).sum(),
                    }),
                    jobs: sum(|_, disposal| match disposal {
                        Disposal::WouldRemove(_) => 0,
                        Disposal::Queued(jobs) => jobs.len(),
                    }),
                    waiting: waiting.clone(),
                    unlisted: unlisted.clone(),
                }
            );
            // The exit status: a failure exactly when a folder waited or
            // could not be listed, naming each one.
            match totals.finished(history) {
                Ok(()) => prop_assert!(waiting.is_empty() && unlisted.is_empty()),
                Err(error) => {
                    prop_assert!(!waiting.is_empty() || !unlisted.is_empty());
                    prop_assert_eq!(&error.waiting, &waiting);
                    prop_assert_eq!(&error.unlisted, &unlisted);
                    prop_assert_eq!(error.history, history);
                    let text = error.to_string();
                    // The advice for the folders that waited is the one
                    // that the history calls for, and only when one waited:
                    // never to run an import that would refuse the database.
                    let (advice, other) = match history {
                        ImportHistory::NoImport => (RUN_THE_IMPORT, RECREATE_THE_DATABASE),
                        ImportHistory::Imported => (RECREATE_THE_DATABASE, RUN_THE_IMPORT),
                    };
                    prop_assert_eq!(text.contains(advice), !waiting.is_empty(), "{}", text);
                    prop_assert!(!text.contains(other), "{}", text);
                    prop_assert!(
                        text.ends_with(
                            "The output above says what the run did with every other folder."
                        ),
                        "{}",
                        text
                    );
                    let waited = format!(
                        "orphan_sweep did not sweep {}: ",
                        named_waiting(&waiting)
                    );
                    prop_assert_eq!(text.starts_with(&waited), !waiting.is_empty(), "{}", text);
                    let named: Vec<String> =
                        unlisted.iter().map(|folder| format!("{}/", folder.path())).collect();
                    let not_listed = format!("orphan_sweep could not list {}: ", named.join(", "));
                    prop_assert_eq!(text.contains(&not_listed), !unlisted.is_empty(), "{}", text);
                    if waiting.is_empty() {
                        prop_assert!(text.starts_with(&not_listed), "{}", text);
                    }
                }
            }
        }

        #[test]
        fn the_tables_asked_about_are_the_registry_s_once_each_in_its_order(
            owners in vec(owner(), 0..10),
        ) {
            let tables = owner_tables(&owners);
            let distinct: BTreeSet<&str> = tables.iter().copied().collect();
            prop_assert_eq!(distinct.len(), tables.len(), "each once: {:?}", tables);
            let registered: BTreeSet<&str> = owners.iter().map(|owner| owner.entity).collect();
            prop_assert_eq!(&distinct, &registered);
            // In the order of each table's first line.
            let first: Vec<usize> = tables
                .iter()
                .filter_map(|table| owners.iter().position(|owner| owner.entity == *table))
                .collect();
            prop_assert!(first.windows(2).all(|pair| pair[0] < pair[1]), "{:?}", first);
            // Every folder's tables are among them.
            for (_, gate) in sweep_plan(&owners, &BTreeSet::new()) {
                if let ImportGate::WaitsFor(waited) = gate {
                    prop_assert!(waited.iter().all(|table| tables.contains(table)));
                }
            }
        }

        #[test]
        fn a_folder_is_swept_exactly_when_each_of_its_owner_tables_has_its_entry(
            owners in vec(owner(), 0..10),
            imported in imported_set(),
            more in table(),
        ) {
            let plan = sweep_plan(&owners, &imported);
            prop_assert_eq!(
                plan.iter().map(|(folder, _)| *folder).collect::<Vec<_>>(),
                swept_folders(&owners)
            );
            for (folder, gate) in &plan {
                let missing: Vec<&str> = registered_tables(&owners, *folder)
                    .into_iter()
                    .filter(|table| !imported.contains(*table))
                    .collect();
                match gate {
                    // Swept: every owner of the folder has its entry.
                    ImportGate::Open => prop_assert!(
                        owners
                            .iter()
                            .filter(|owner| owner.folder == *folder)
                            .all(|owner| imported.contains(owner.entity)),
                        "{:?}",
                        folder
                    ),
                    // Skipped and named: exactly its owner tables without an
                    // entry, each once, in the registry's order.
                    ImportGate::WaitsFor(tables) => {
                        prop_assert!(!tables.is_empty());
                        prop_assert_eq!(tables, &missing);
                    }
                }
            }
            // Another table's entry never holds back a folder that was
            // swept, and opens exactly the folders that waited for it alone.
            let mut more_imported = imported.clone();
            more_imported.insert(more.to_owned());
            let widened = sweep_plan(&owners, &more_imported);
            for ((folder, before), (_, after)) in plan.iter().zip(widened) {
                match (before, &after) {
                    (ImportGate::Open, after) => prop_assert_eq!(after, &ImportGate::Open),
                    (ImportGate::WaitsFor(tables), ImportGate::Open) => {
                        prop_assert_eq!(tables, &vec![more], "{:?}", folder);
                    }
                    (ImportGate::WaitsFor(tables), ImportGate::WaitsFor(left)) => {
                        let expected: Vec<&str> =
                            tables.iter().copied().filter(|table| *table != more).collect();
                        prop_assert_eq!(left, &expected);
                    }
                }
            }
            // All of the registry's tables open every folder; none holds
            // each back for all of its tables.
            let all: BTreeSet<String> =
                owner_tables(&owners).into_iter().map(str::to_owned).collect();
            prop_assert!(
                sweep_plan(&owners, &all).iter().all(|(_, gate)| *gate == ImportGate::Open)
            );
            for (folder, gate) in sweep_plan(&owners, &BTreeSet::new()) {
                prop_assert_eq!(gate, ImportGate::WaitsFor(registered_tables(&owners, folder)));
            }
        }

        #[test]
        fn a_folder_that_waits_is_one_line_that_names_it_and_each_table(
            folder in folder(),
            tables in waited_tables(),
        ) {
            let line = render_folder(folder, &FolderState::Waiting(tables.clone()));
            prop_assert_eq!(line.matches('\n').count(), 1, "{}", line);
            let start = format!("{}/: not swept: waits for the import of the table", folder.path());
            prop_assert!(line.starts_with(&start), "{}", line);
            prop_assert!(line.contains(&tables.join(", ")), "{}", line);
            prop_assert!(line.ends_with("; nothing in it was listed\n"), "{}", line);
        }

        #[test]
        fn the_footer_is_one_line_with_every_count_and_every_folder_left_out(
            apply in any::<bool>(),
            totals in totals(),
        ) {
            let mode = if apply { SweepMode::Apply } else { SweepMode::DryRun };
            let footer = render_footer(mode, &totals);
            prop_assert_eq!(footer.matches('\n').count(), 1, "{}", footer);
            prop_assert!(footer.ends_with('\n'));
            prop_assert!(!footer.chars().any(|c| c.is_control() && c != '\n'));
            let done = if apply { "apply done" } else { "dry run done" };
            prop_assert!(
                footer.starts_with(&format!(
                    "orphan_sweep: {done}: {} in {}: {} skipped, {} too young, {} old enough; ",
                    noun(totals.entries, "entry", "entries"),
                    noun(totals.folders, "folder", "folders"),
                    totals.skipped,
                    totals.too_young,
                    totals.old_enough,
                )),
                "{}",
                footer
            );
            let outcome = if apply {
                format!(
                    "; queued {} in {}",
                    noun(totals.paths, "path", "paths"),
                    noun(totals.jobs, "job", "jobs")
                )
            } else {
                format!(
                    "; the worker would remove {}; nothing was queued",
                    noun(totals.paths, "file", "files")
                )
            };
            prop_assert!(footer.contains(&outcome), "{}", footer);
            prop_assert_eq!(footer.contains("not listed:"), !totals.unlisted.is_empty());
            prop_assert_eq!(
                footer.contains("not swept, waiting for the import:"),
                !totals.waiting.is_empty()
            );
            let waiting = if totals.waiting.is_empty() {
                String::new()
            } else {
                format!("; not swept, waiting for the import: {}", named_waiting(&totals.waiting))
            };
            let unlisted = if totals.unlisted.is_empty() {
                String::new()
            } else {
                let named: Vec<String> = totals
                    .unlisted
                    .iter()
                    .map(|folder| format!("{}/", folder.path()))
                    .collect();
                format!("; not listed: {}", named.join(", "))
            };
            let tail = format!("{outcome}{waiting}{unlisted}\n");
            prop_assert!(footer.ends_with(&tail), "{}", footer);
        }

        #[test]
        fn a_missing_or_unlistable_folder_is_one_line_that_names_it(
            folder in folder(),
            reason in "[a-zA-Z0-9 /:_.()-]{0,60}",
        ) {
            let missing = render_folder(folder, &FolderState::Missing);
            prop_assert_eq!(
                missing,
                format!("{}/: no such folder, so no file to sweep\n", folder.path())
            );
            let unlistable = render_folder(folder, &FolderState::Unlistable(reason.clone()));
            prop_assert_eq!(
                unlistable,
                format!("{}/: not listed: {reason}\n", folder.path())
            );
        }

        #[test]
        fn the_age_is_the_time_since_the_later_of_the_two(
            modified in instant(),
            changed in instant(),
            now in instant(),
        ) {
            let expected = now - modified.max(changed) >= MIN_AGE;
            prop_assert_eq!(is_old_enough(Some(modified), Some(changed), now), expected);
            prop_assert_eq!(
                is_old_enough(Some(modified), Some(changed), now),
                is_old_enough(Some(changed), Some(modified), now)
            );
            // Old enough stays so as the clock goes on.
            if expected {
                prop_assert!(is_old_enough(
                    Some(modified),
                    Some(changed),
                    now + TimeDelta::days(1)
                ));
            }
            // A time after now is never old enough.
            prop_assert!(!is_old_enough(
                Some(now + TimeDelta::nanoseconds(1)),
                Some(changed),
                now
            ));
        }

        #[test]
        fn an_unknown_time_is_never_old_enough(
            known in option::of(instant()),
            now in instant(),
        ) {
            prop_assert!(!is_old_enough(None, known, now));
            prop_assert!(!is_old_enough(known, None, now));
        }

        #[test]
        fn only_a_regular_file_with_a_plain_name_is_taken_and_in_its_folder(
            folder in select(EntityImageFolder::ALL.to_vec()),
            name in plain_name(),
            kind in kind(),
            modified in instant(),
            changed in instant(),
            now in instant(),
        ) {
            let facts = EntryFacts {
                name: Ok(name.clone()),
                status: Ok(EntryStatus { kind, modified: Some(modified), changed: Some(changed) }),
            };
            match judge(folder, facts, now) {
                Verdict::Skipped(skipped) => {
                    prop_assert_eq!(skipped.name, name.clone());
                    prop_assert!(
                        kind != EntryKind::RegularFile
                            || (folder == GALLERY && name == "index"),
                        "{:?}", skipped.reason
                    );
                }
                Verdict::TooYoung(path) | Verdict::OldEnough(path)
                    if kind != EntryKind::RegularFile =>
                {
                    return Err(TestCaseError::fail(format!("a {kind:?} was taken: {path}")));
                }
                Verdict::TooYoung(path) => {
                    prop_assert_eq!(path.folder(), folder);
                    prop_assert_eq!(path.name(), name.as_str());
                    prop_assert!(!is_old_enough(Some(modified), Some(changed), now));
                }
                Verdict::OldEnough(path) => {
                    prop_assert_eq!(path.folder(), folder);
                    prop_assert_eq!(path.name(), name.as_str());
                    prop_assert!(is_old_enough(Some(modified), Some(changed), now));
                }
            }
        }

        #[test]
        fn any_name_is_judged_without_a_panic_and_kept_for_the_output(
            folder in select(EntityImageFolder::ALL.to_vec()),
            name in any::<String>(),
            utf8 in any::<bool>(),
            now in instant(),
        ) {
            let facts = EntryFacts {
                name: if utf8 { Ok(name.clone()) } else { Err(name.clone()) },
                status: Ok(EntryStatus {
                    kind: EntryKind::RegularFile,
                    modified: Some(now - TimeDelta::days(2)),
                    changed: Some(now - TimeDelta::days(2)),
                }),
            };
            match judge(folder, facts, now) {
                Verdict::Skipped(skipped) => prop_assert_eq!(skipped.name, name),
                Verdict::TooYoung(path) => {
                    return Err(TestCaseError::fail(format!("too young: {path}")));
                }
                Verdict::OldEnough(path) => {
                    prop_assert!(utf8);
                    prop_assert_eq!(path.folder(), folder);
                    prop_assert_eq!(path.name(), name.as_str());
                }
            }
        }

        #[test]
        fn the_arguments_give_a_mode_only_for_none_or_apply_yes(
            pairs in vec(("[a-z_]{1,8}", "[a-z]{0,4}"), 0..4),
        ) {
            let pairs: Vec<(&str, &str)> =
                pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let result = mode(&pairs);
            let applies = pairs.iter().filter(|(key, _)| *key == APPLY).count();
            let unknown = pairs.iter().any(|(key, _)| *key != APPLY);
            match result {
                Ok(SweepMode::DryRun) => prop_assert!(pairs.is_empty()),
                Ok(SweepMode::Apply) => {
                    prop_assert_eq!(pairs.clone(), vec![(APPLY, APPLY_YES)]);
                }
                Err(ArgumentError::Unknown { name }) => {
                    prop_assert!(unknown);
                    prop_assert_ne!(name, APPLY);
                }
                Err(ArgumentError::Repeated) => prop_assert!(!unknown && applies > 1),
                Err(ArgumentError::Apply { value }) => {
                    prop_assert!(!unknown && applies == 1);
                    prop_assert_ne!(value, APPLY_YES);
                }
            }
        }

        #[test]
        fn a_folders_lines_name_every_entry_once_and_hold_no_control_character(
            names in vec(any::<String>(), 0..8),
            old in vec(plain_name(), 0..8),
            apply in any::<bool>(),
        ) {
            let skipped_entries: Vec<Verdict> = names
                .iter()
                .map(|name| skipped(name, SkipReason::NotARegularFile))
                .collect();
            // Each name once, as a folder lists it.
            let old: Vec<OwnedPath> = old
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(|name| path(AUTHORS, name))
                .collect();
            let entries = Entries::of(
                skipped_entries
                    .into_iter()
                    .chain(old.iter().cloned().map(Verdict::OldEnough)),
            );
            let disposal = if apply {
                Disposal::Queued(job_batches(&entries.old_enough))
            } else {
                Disposal::WouldRemove(entries.old_enough.clone())
            };
            let text = render_folder(AUTHORS, &FolderState::Swept { entries, disposal });
            prop_assert!(text.ends_with('\n'));
            prop_assert!(
                !text.chars().any(|c| c.is_control() && c != '\n'),
                "{text:?}"
            );
            let lines: Vec<&str> = text.lines().collect();
            prop_assert_eq!(lines.len(), 1 + names.len() + old.len());
            let marker = if apply { "  job 1: " } else { "  would remove: " };
            for file in &old {
                let line = format!("{marker}{file}");
                prop_assert_eq!(lines.iter().filter(|l| **l == line).count(), 1);
            }
        }
    }
}
