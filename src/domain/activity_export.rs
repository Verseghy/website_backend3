//! The pure rules of the `export_activity` task: its arguments, the lines of
//! `changes.jsonl`, and what `summary.md` tells the person who redoes the
//! changes by hand in the old admin (`docs/design/cutover.md` §9.2, the
//! reverse move; ADR 0003 §8; ADR 0011 §5).
//!
//! **What is listed, and what is only counted.** A listed entry is one of the
//! content or of the media group of ADR 0011 §5 that a person wrote
//! ([`listed_actions`]). The entries of the importer and of the system, and
//! the sign-in and account entries, are counted by kind ([`Counted`]), so the
//! two parts together are every entry from the instant on.
//!
//! **No content of a record.** Both files name a record by its resource and
//! id, and say which fields changed. The entry's label is left out, although
//! ADR 0011 §5 lets the log keep it: it is a title or a name, so it is
//! content, also of a draft or of a record that is deleted for good. The
//! reports of the import name a row by its table and id only, and the reverse
//! move needs no more: a record that came from the old admin has the same id
//! there, and the summary links to the record in backend3's admin, which
//! shows everything else to those who may see it. The paths of the media
//! library are named, because the reverse move moves the files back by hand
//! (ADR 0003 §8). A line is built of an allow-list ([`Line`]), never of the
//! stored `details` as a whole, so a member that a later release adds stays
//! out until somebody adds it here.
//!
//! **What an actor is.** An account's id, and neither its name nor its
//! address: an account that was anonymised since keeps its id.
//!
//! **The order of the summary** is the order of the work: first the media
//! library, the newest operation first, because a rename can only be undone
//! after what came after it; then each resource after those that its records
//! point at ([`REDO_ORDER`]), the records by id and the entries of a record
//! by time. Under the entries of a record stands what to do about them all
//! together ([`RecordSection`]): only what backend3 shows now counts, not each
//! step on the way.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
};

use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::Value;

use super::{
    activity::{self, Action, ActionGroup, Actor, CHANGED_FIELDS_KEY, media_paths},
    budapest,
    history::changed_fields,
    media_trash::TRASH_ENTITY_TYPE,
    menu::moved_parents,
    pages::CLONE_SOURCE_KEY,
    posts::PUBLISHED_FIELD,
    revision::REVERT_OF_KEY,
    task_arguments::{is_plain_absolute, repeated_key},
};

/// The task's name, as `backend3-cli task export_activity` calls it and as
/// it locks under (ADR 0016 §4).
pub const TASK_NAME: &str = "export_activity";

/// The argument that gives the instant of the first change to list.
pub const SINCE: &str = "since";

/// The argument that names the directory of the report.
pub const REPORT: &str = "report";

/// The usage line, which the refusals of the arguments end with.
pub const USAGE: &str = "backend3-cli task export_activity since:<RFC 3339 instant, such as \
                         2027-01-15T21:30:00+01:00> report:<absolute path of a new or empty \
                         directory>";

/// The file with one line of JSON for each listed entry, by time. It gets
/// this name only when it is whole.
pub const CHANGES_FILE: &str = "changes.jsonl";

/// The file for the person who redoes the changes. It gets this name last,
/// so its presence says that the report is complete.
pub const SUMMARY_FILE: &str = "summary.md";

/// What the name of a file ends with while the task still writes it.
pub const UNFINISHED_SUFFIX: &str = ".part";

/// The line of a run that found the task's lock held.
pub const SKIPPED: &str = "export_activity: another run of this task holds its lock, so this one \
                           wrote no report\n";

/// The task's arguments, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    /// The instant from which on the changes are listed; an entry of exactly
    /// this instant is listed too ([`SINCE`]).
    pub since: DateTime<Utc>,
    /// The directory of the report, an absolute path ([`REPORT`]). The task
    /// creates it when it is missing, and otherwise uses it only while it is
    /// empty.
    pub report: PathBuf,
}

/// An argument that the task refuses. The `Display` text is the message the
/// operator sees; it repeats a key or a value only in escaped form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key other than [`SINCE`] and [`REPORT`].
    #[error(
        "Refusing to run task `export_activity`: it takes no argument {name:?}; its arguments are \
         `since` and `report`. Usage: {USAGE}. Nothing was written."
    )]
    Unknown {
        /// The refused key.
        name: String,
    },
    /// An argument given more than once.
    #[error(
        "Refusing to run task `export_activity`: the argument `{name}` is given more than once; \
         give it once. Usage: {USAGE}. Nothing was written."
    )]
    Repeated {
        /// The argument.
        name: &'static str,
    },
    /// No [`SINCE`], or one with an empty value.
    #[error(
        "Refusing to run task `export_activity`: the argument `since` is missing or empty; give \
         the instant from which on the changes are to be listed, such as that of the go-live. \
         Usage: {USAGE}. Nothing was written."
    )]
    MissingSince,
    /// No [`REPORT`], or one with an empty value.
    #[error(
        "Refusing to run task `export_activity`: the argument `report` is missing or empty; give \
         a new or an empty directory for the report. It names accounts and files, so give a \
         private directory outside settings.media.root. Usage: {USAGE}. Nothing was written."
    )]
    MissingReport,
    /// A [`SINCE`] that is a date and a time without its offset from UTC. The
    /// task guesses none: the hour or two between UTC and Budapest would leave
    /// changes out, or an autumn hour would stand for two instants.
    #[error(
        "Refusing to run task `export_activity`: the argument `since` has no time zone: \
         {value:?}. Write its offset from UTC behind it: `Z` for UTC, `+01:00` for Budapest in \
         winter, `+02:00` in summer. Usage: {USAGE}. Nothing was written."
    )]
    NoZone {
        /// The refused value.
        value: String,
    },
    /// A [`SINCE`] that is no RFC 3339 instant for another reason.
    #[error(
        "Refusing to run task `export_activity`: the argument `since` is not an RFC 3339 instant: \
         {value:?}. Usage: {USAGE}. Nothing was written."
    )]
    NotAnInstant {
        /// The refused value.
        value: String,
    },
    /// A [`SINCE`] later than now. Its list would be empty and look like the
    /// answer that nothing was changed.
    #[error(
        "Refusing to run task `export_activity`: the argument `since` is in the future: {since}, \
         and now is {now}. Check the date and the offset from UTC. Nothing was written."
    )]
    InTheFuture {
        /// The refused instant.
        since: String,
        /// The clock's instant.
        now: String,
    },
    /// A [`SINCE`] before the first entry of the activity log. The list would
    /// promise changes that the log does not hold.
    #[error(
        "Refusing to run task `export_activity`: the argument `since` is {since}, before the first \
         entry of the activity log, which is of {first}. The log cannot tell what happened \
         earlier: give that instant or a later one. Nothing was written."
    )]
    BeforeTheFirstEntry {
        /// The refused instant.
        since: String,
        /// The instant of the first entry.
        first: String,
    },
    /// An activity log without an entry: a database that nothing was ever
    /// imported or written into, so probably another one than was meant.
    #[error(
        "Refusing to run task `export_activity`: the activity log of this database has no entry, \
         so there is nothing from the instant of the argument `since` on. Check that the command \
         runs against the right database. Nothing was written."
    )]
    EmptyLog,
    /// A [`REPORT`] that is not an absolute path, or one with a `..`
    /// component, which would make the check that keeps the report out of
    /// the media root depend on where the command runs.
    #[error(
        "Refusing to run task `export_activity`: the argument `report` must be an absolute path \
         without `..` components, not {value:?}. Usage: {USAGE}. Nothing was written."
    )]
    Path {
        /// The refused value.
        value: String,
    },
    /// A directory that is the media root or lies below it.
    #[error(
        "Refusing to run task `export_activity`: the argument `report` is {dir:?}, inside \
         settings.media.root {root:?}, which the media server publishes at /storage; the report \
         is private, so give a directory outside it. Nothing was written."
    )]
    InsideMediaRoot {
        /// The directory, as compared.
        dir: String,
        /// The media root, as compared.
        root: String,
    },
}

impl ExportOptions {
    /// Reads the task's arguments.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which an argument given twice is told.
    /// - `now`: the application clock's instant, which [`SINCE`] must not lie
    ///   after.
    ///
    /// # Errors
    ///
    /// The first problem, in this order: an unknown key (the first in key
    /// order), an argument given more than once, a missing or empty
    /// [`SINCE`], one that is not an RFC 3339 instant or lies in the future, a
    /// missing or empty [`REPORT`], and one that is not absolute and plain.
    /// Whether the log goes back to the instant is [`check_reaches`]'s.
    pub fn from_arguments(
        arguments: &BTreeMap<String, String>,
        given: &[String],
        now: DateTime<Utc>,
    ) -> Result<Self, ArgumentError> {
        const KEYS: [&str; 2] = [SINCE, REPORT];
        if let Some(name) = arguments.keys().find(|name| !KEYS.contains(&name.as_str())) {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        if let Some(name) = repeated_key(&KEYS, given) {
            return Err(ArgumentError::Repeated { name });
        }
        let value = |name: &str| arguments.get(name).filter(|value| !value.is_empty());
        let since = instant(value(SINCE).ok_or(ArgumentError::MissingSince)?)?;
        if since > now {
            return Err(ArgumentError::InTheFuture {
                since: in_budapest(since),
                now: in_budapest(now),
            });
        }
        let report = value(REPORT).ok_or(ArgumentError::MissingReport)?;
        if !is_plain_absolute(Path::new(report)) {
            return Err(ArgumentError::Path {
                value: report.clone(),
            });
        }
        Ok(Self {
            since,
            report: PathBuf::from(report),
        })
    }
}

/// Reads the value of [`SINCE`].
///
/// - `value`: the value as typed.
///
/// # Errors
///
/// [`ArgumentError::NoZone`] for a date and a time without an offset, and
/// [`ArgumentError::NotAnInstant`] for everything else that RFC 3339 does not
/// allow, and for a leap second, which no entry can have.
fn instant(value: &str) -> Result<DateTime<Utc>, ArgumentError> {
    /// How chrono tells the 61st second of a minute.
    const LEAP: u32 = 1_000_000_000;
    match DateTime::parse_from_rfc3339(value) {
        Ok(instant) if instant.timestamp_subsec_nanos() < LEAP => Ok(instant.to_utc()),
        Ok(_) => Err(ArgumentError::NotAnInstant {
            value: value.to_owned(),
        }),
        Err(_) => {
            let without_zone = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
                .iter()
                .any(|form| NaiveDateTime::parse_from_str(value, form).is_ok());
            let value = value.to_owned();
            Err(if without_zone {
                ArgumentError::NoZone { value }
            } else {
                ArgumentError::NotAnInstant { value }
            })
        }
    }
}

/// Checks that the activity log goes back to `since`.
///
/// - `since`: the instant of [`SINCE`].
/// - `first`: the instant of the log's first entry, `None` for an empty log.
///
/// # Errors
///
/// [`ArgumentError::BeforeTheFirstEntry`] and [`ArgumentError::EmptyLog`].
pub fn check_reaches(
    since: DateTime<Utc>,
    first: Option<DateTime<Utc>>,
) -> Result<(), ArgumentError> {
    let first = first.ok_or(ArgumentError::EmptyLog)?;
    if since < first {
        return Err(ArgumentError::BeforeTheFirstEntry {
            since: in_budapest(since),
            // To the microsecond that the log stores: an instant that is cut
            // to the second would lie before the first entry again.
            first: budapest_rfc3339(first),
        });
    }
    Ok(())
}

/// Refuses a directory that is the media root or lies below it: the media
/// server publishes the root at `/storage`, and the report is private.
///
/// - `dir`: the directory of the report, absolute and with every symbolic
///   link resolved.
/// - `root`: `settings.media.root` in the same form.
///
/// # Errors
///
/// [`ArgumentError::InsideMediaRoot`] when `dir` is `root` or lies below it.
pub fn check_dir_outside_media_root(dir: &Path, root: &Path) -> Result<(), ArgumentError> {
    if dir.starts_with(root) {
        return Err(ArgumentError::InsideMediaRoot {
            dir: dir.to_string_lossy().into_owned(),
            root: root.to_string_lossy().into_owned(),
        });
    }
    Ok(())
}

/// The instant in Budapest's wall time with its offset, to the second, as
/// the summary and the messages show it: `2027-01-16 08:12:03 +01:00`. The
/// offset tells the two instants of the repeated autumn hour apart.
///
/// - `instant`: any instant.
#[must_use]
pub fn in_budapest(instant: DateTime<Utc>) -> String {
    instant
        .with_timezone(&budapest::ZONE)
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

/// The instant in Budapest's wall time as RFC 3339 with its microseconds, as
/// [`Line`] has it.
fn budapest_rfc3339(instant: DateTime<Utc>) -> String {
    instant
        .with_timezone(&budapest::ZONE)
        .to_rfc3339_opts(SecondsFormat::Micros, false)
}

/// The actions whose entries are listed when a person wrote them: the
/// content and the media group of ADR 0011 §5, in the order of its table.
pub fn listed_actions() -> impl Iterator<Item = Action> {
    Action::ALL
        .iter()
        .copied()
        .filter(|action| action.group() != ActionGroup::Account)
}

/// One listed entry of the activity log, as the model reads it
/// (`models::activity_export`). The label and the client address are never
/// read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The entry's id.
    pub entry: i64,
    /// When it happened.
    pub occurred_at: DateTime<Utc>,
    /// The id of the account that did it.
    pub actor: i64,
    /// What was done.
    pub action: Action,
    /// The record's table; `None` for a media operation that is about no
    /// item of the media trash.
    pub entity_type: Option<String>,
    /// The record's id, or an item's trash id.
    pub entity_id: Option<i64>,
    /// The request that wrote it. The entries of one save share it.
    pub request_id: Option<String>,
    /// The stored `details`, which only the readers of [`Line`] look into.
    pub details: Option<Value>,
    /// For a `media_delete`, what the log says next about the item of the
    /// media trash, whoever wrote it: `None` while it waits in the trash.
    pub next_step: Option<Action>,
}

impl Change {
    /// The names of the fields that the save changed. A name that has not the
    /// form of one is left out, so no free text can come this way.
    fn fields(&self) -> Vec<String> {
        let mut names = changed_fields(self.details.as_ref());
        names.retain(|name| activity::is_snake_case(name));
        names
    }

    /// Whether the entry says which fields changed, if only that none did.
    fn names_its_fields(&self) -> bool {
        self.details
            .as_ref()
            .and_then(|details| details.get(CHANGED_FIELDS_KEY))
            .is_some_and(Value::is_array)
    }

    /// The integer that `details` holds under `key`.
    fn number(&self, key: &str) -> Option<i64> {
        self.details.as_ref()?.get(key)?.as_i64()
    }

    /// Where the file of a media operation was and is now.
    fn paths(&self) -> (Option<&str>, Option<&str>) {
        media_paths(self.action, self.details.as_ref())
    }
}

/// The two paths of a media operation, below `settings.media.root`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Paths<'a> {
    /// Where the file or folder was; `null` for a new one.
    old_path: Option<&'a str>,
    /// Where it is now; `null` for one that left `uploads`.
    new_path: Option<&'a str>,
}

/// The two parents of a menu item that moved below another one; `null` is
/// the top level (ADR 0090 §2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Parents {
    /// The parent before the move.
    old_parent_id: Option<i64>,
    /// The parent after it.
    new_parent_id: Option<i64>,
}

/// One line of [`CHANGES_FILE`], in the order of its members. A member that
/// the entry has nothing for is left out, but for the resource and the id,
/// which are `null` then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line<'a> {
    /// The id of the entry in the activity log.
    entry: i64,
    /// The record's resource in the admin, `media` for a media operation.
    resource: Option<&'a str>,
    /// The record's id; for `media_delete`, `media_restore` and
    /// `media_purge` the item's id in the media trash.
    id: Option<i64>,
    /// The action, as ADR 0011 §5 names it.
    action: &'static str,
    /// The id of the account.
    actor: i64,
    /// The instant in UTC.
    at_utc: String,
    /// The same instant in Budapest, with its offset.
    at_budapest: String,
    /// The request that wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    request: Option<&'a str>,
    /// The names of the changed fields.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    changed_fields: Vec<String>,
    /// For a revert, the number of the revision that was brought back.
    #[serde(skip_serializing_if = "Option::is_none")]
    revert_of: Option<i64>,
    /// For a page's copy, the id of the page that it was made of.
    #[serde(skip_serializing_if = "Option::is_none")]
    copy_of: Option<i64>,
    /// For a menu item's move to another parent, both parents. A new order
    /// among siblings stores nothing (ADR 0080 §2).
    #[serde(skip_serializing_if = "Option::is_none")]
    moved: Option<Parents>,
    /// For a media operation, both paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    media: Option<Paths<'a>>,
}

impl<'a> Line<'a> {
    /// The line of `change`.
    ///
    /// - `change`: the entry.
    #[must_use]
    pub fn of(change: &'a Change) -> Self {
        let media = change.action.group() == ActionGroup::Media;
        let (old_path, new_path) = change.paths();
        let entity_type = change.entity_type.as_deref();
        Self {
            entry: change.entry,
            resource: entity_type.or(media.then_some(TRASH_ENTITY_TYPE)),
            id: change.entity_id,
            action: change.action.as_str(),
            actor: change.actor,
            at_utc: change
                .occurred_at
                .to_rfc3339_opts(SecondsFormat::Micros, true),
            at_budapest: budapest_rfc3339(change.occurred_at),
            request: change.request_id.as_deref(),
            changed_fields: change.fields(),
            revert_of: change.number(REVERT_OF_KEY),
            copy_of: change.number(CLONE_SOURCE_KEY),
            moved: moved_parents(entity_type, change.action, change.details.as_ref()).map(
                |moved| Parents {
                    old_parent_id: moved.old_parent,
                    new_parent_id: moved.new_parent,
                },
            ),
            media: media.then_some(Paths { old_path, new_path }),
        }
    }
}

/// The entries of one kind that the report does not list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Counted {
    /// Who wrote them: `user`, `system` or `import`.
    pub actor_kind: String,
    /// The table that they are about, if any.
    pub entity_type: Option<String>,
    /// The action.
    pub action: String,
    /// How many there are.
    pub entries: i64,
}

/// How many entries a report holds and leaves out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    /// The entries that people wrote about content and media: the lines of
    /// [`CHANGES_FILE`] above the last one.
    pub listed: u64,
    /// The importer's entries.
    pub import: u64,
    /// The system's entries.
    pub system: u64,
    /// The sign-in and account entries that people wrote.
    pub account: u64,
}

impl Totals {
    /// The totals of `counted`, with no entry listed yet.
    ///
    /// - `counted`: every kind that is not listed.
    #[must_use]
    pub fn of(counted: &[Counted]) -> Self {
        let mut totals = Self::default();
        for kind in counted {
            let sum = if kind.actor_kind == Actor::Import.kind() {
                &mut totals.import
            } else if kind.actor_kind == Actor::System.kind() {
                &mut totals.system
            } else {
                &mut totals.account
            };
            *sum += kind.entries.unsigned_abs();
        }
        totals
    }
}

/// The last line of [`CHANGES_FILE`].
#[derive(Debug, Serialize)]
struct EndLine {
    /// The number of lines above it, and of the entries without one.
    end: Totals,
}

/// Adds the line of one entry to `lines`.
///
/// - `lines`: the lines so far, UTF-8.
/// - `change`: the entry.
///
/// # Errors
///
/// None in practice: neither a `Vec` nor text and numbers make
/// [`serde_json`] fail. Its text names no value.
pub fn push_change_line(lines: &mut Vec<u8>, change: &Change) -> serde_json::Result<()> {
    push_line(lines, &Line::of(change))
}

/// Adds the last line, `{"end":{"listed":...}}`, to `lines`. A file that was
/// cut off has none, or counts more lines than it holds.
///
/// - `lines`: the lines so far.
/// - `totals`: the numbers of the whole report.
///
/// # Errors
///
/// As [`push_change_line`].
pub fn push_end_line(lines: &mut Vec<u8>, totals: Totals) -> serde_json::Result<()> {
    push_line(lines, &EndLine { end: totals })
}

/// Adds `value` as one line of JSON to `lines`.
fn push_line(lines: &mut Vec<u8>, value: &impl Serialize) -> serde_json::Result<()> {
    serde_json::to_writer(&mut *lines, value)?;
    lines.push(b'\n');
    Ok(())
}

/// A resource in the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RedoResource {
    /// The resource, the entries' `entity_type`.
    pub entity_type: &'static str,
    /// Whether the old admin has it, so that a change can be redone there.
    /// The release-1 resources of ADR 0019 are backend3's own.
    pub in_old_admin: bool,
    /// What the person must know about this resource, one sentence or more;
    /// empty when there is nothing.
    pub note: &'static str,
    /// The sentence that every box about a record that backend3 shows ends
    /// with, for what the old admin cannot hide or turn off: to miss it in the
    /// note would make a page public or leave an account open. Empty when
    /// there is nothing.
    pub caution: &'static str,
    /// Whether a restore from the trash puts the record last among the
    /// others, which its `restore` entry does not say (ADR 0099 §2). The
    /// banners do so too (ADR 0082 §3), but the old admin does not have them.
    pub restored_last: bool,
}

impl RedoResource {
    /// A resource that the old admin has, with nothing to know about it.
    const fn of_both(entity_type: &'static str) -> Self {
        Self {
            entity_type,
            in_old_admin: true,
            note: "",
            caution: "",
            restored_last: false,
        }
    }

    /// A resource that only backend3 has.
    const fn new_here(entity_type: &'static str) -> Self {
        Self {
            in_old_admin: false,
            note: "The old admin does not have these, so there is nothing to redo. They stay in \
                   backend3.",
            ..Self::of_both(entity_type)
        }
    }
}

/// Every resource whose records have a history, in the order in which their
/// changes are redone: a resource stands after those that its records point
/// at, and the accounts come first, so that nobody who has left can get back
/// in and those who redo the changes can sign in.
///
/// The notes say where the two admins differ, in what the old one lacks and
/// in the names of its screens, and which records do not have the same id in
/// both: those that the import merged, left out or added
/// (`docs/design/data-migration.md` §8.1, D2, D6 and D8).
pub const REDO_ORDER: [RedoResource; 14] = [
    RedoResource {
        note: "The old admin cannot turn an account off (`active`): delete the account there. It \
               keeps the passwords that it had when it was frozen, and no password is listed here.",
        caution: "If the account is turned off in backend3, the old admin must not have it.",
        ..RedoResource::of_both("users")
    },
    RedoResource {
        note: "The import made one label of several with the same name. The old admin still has \
               each of them, under the ids that the import's report lists: do to all of them what \
               the line says.",
        ..RedoResource::of_both("labels")
    },
    RedoResource {
        note: "The import may have added one author, for posts that had none; its report names \
               it. The old admin does not have that author, and the same id may be another \
               author's there: enter it as a new record.",
        ..RedoResource::of_both("authors")
    },
    RedoResource::of_both("colleagues"),
    RedoResource {
        note: "The old admin has no hidden pages (`published`): everything that is entered there \
               is public at once. So do not enter a page that is hidden in backend3, and delete a \
               page there that was hidden since, with the menu items that link to it. Give a new \
               page the same slug as here, so that links to it keep working. `internal_note` is \
               the page name of the old admin; where it is empty, the name is the title.",
        caution: "If the page is hidden in backend3, the old admin must not have it.",
        ..RedoResource::of_both("pages")
    },
    RedoResource {
        note: "The old admin calls these \"Menu\". Enter a parent before the items below it, and \
               set the order last, on its reorder screen.",
        restored_last: true,
        ..RedoResource::of_both("menu_items")
    },
    RedoResource {
        note: "The old admin calls these \"Menus\".",
        ..RedoResource::of_both("dishes")
    },
    RedoResource {
        note: "The old admin calls these \"Canteens\". Where it has two days of one date, the \
               import took only one of them: before you do what the line says, delete the one \
               whose id backend3 does not have.",
        ..RedoResource::of_both("canteen_days")
    },
    RedoResource::of_both("events"),
    RedoResource::of_both("posts"),
    RedoResource::new_here("notices"),
    RedoResource::new_here("banners"),
    RedoResource::new_here("diaktoll_issues"),
    RedoResource::new_here("site_settings"),
];

/// The resources of `found` in the order of the summary: those of
/// [`REDO_ORDER`] first, and then every other one by name, so that a resource
/// that a later release adds is listed too.
///
/// - `found`: the resources that have a listed entry, the media trash left
///   out.
#[must_use]
pub fn in_redo_order(found: &BTreeSet<String>) -> Vec<&str> {
    let known = REDO_ORDER
        .iter()
        .map(|resource| resource.entity_type)
        .filter(|name| found.contains(*name));
    let others = found.iter().map(String::as_str).filter(|name| {
        REDO_ORDER
            .iter()
            .all(|resource| resource.entity_type != *name)
    });
    known.chain(others).collect()
}

/// What the head of the summary says.
#[derive(Debug, Clone, Copy)]
pub struct Head<'a> {
    /// The instant of [`SINCE`].
    pub since: DateTime<Utc>,
    /// When the report was made.
    pub made_at: DateTime<Utc>,
    /// Whether a new session of the database could still write then, so that a
    /// later change is missing.
    pub database_takes_writes: bool,
    /// How many entries are listed and counted.
    pub totals: Totals,
    /// The origin of backend3's admin (`settings.admin_auth.origin`).
    pub origin: &'a str,
}

/// The head of the summary: what the list is and how to work through it.
///
/// - `head`: what it says.
#[must_use]
pub fn render_head(head: &Head<'_>) -> String {
    let Head {
        since,
        made_at,
        database_takes_writes,
        totals,
        origin,
    } = head;
    let complete = if *database_takes_writes {
        "**The database still took writes when this list was made, so a later change is missing \
         from it.** Make the database read-only first (cutover.md §9.2), then run the task again."
    } else {
        // Only what was asked: a session keeps the setting that it began with, so
        // a server that runs since before the setting goes on writing.
        "When this list was made, a new session of the database could not write. If backend3 was \
         restarted after the database was made read-only (cutover.md §9.2, step 1), no change is \
         missing from this list."
    };
    format!(
        "# Changes to redo in the old admin\n\n\
         What people changed in backend3 since {} (that instant included), for the reverse move \
         of cutover.md §9.2. `backend3-cli task {TASK_NAME}` made this list on {}: {} entries of \
         the activity log. {complete}\n\n\
         How to work through it:\n\n\
         1. Work from top to bottom. Each line with a box is one thing to do. The files come \
         first, because records link to them, and a kind of record comes after those that it \
         points at.\n\
         2. The lines above a box say what happened, by whom and when, in Budapest time. They are \
         not steps to repeat: only what backend3 shows now counts.\n\
         3. Read what a record holds now in backend3's admin, at the address in its line. No new \
         sign-in works there while the database is read-only, so keep a session that was opened \
         before.\n\
         4. A record that came from the old admin has the same id there; the notes below name the \
         few exceptions. A new one gets an id of the old admin's own: write it beside the box, \
         because a later record may point at it.\n\
         5. This list names no title and no other content, only ids and the names of files. An \
         account is `{origin}/admin/users/<id>/show`.\n",
        in_budapest(*since),
        in_budapest(*made_at),
        totals.listed,
    )
}

/// The part of the summary about the media library, one operation after
/// another, the newest first.
#[derive(Debug, Default)]
pub struct MediaSection {
    /// The request and the path of the upload that the last call was about,
    /// if it replaced a file: the next older entry is that file's delete
    /// (`models::media_library`, „Csere").
    replaced_by: Option<(Option<String>, String)>,
}

impl MediaSection {
    /// The heading, with where the files are.
    ///
    /// - `root`: `settings.media.root`, which every path is below.
    /// - `trash_dir`: `settings.media.trash_dir`, where a deleted file waits
    ///   under its trash id.
    #[must_use]
    pub fn heading(root: &Path, trash_dir: &Path) -> String {
        format!(
            "\n## Media library\n\n\
             Undo these on the volume, from top to bottom: the newest comes first. The paths are \
             below {}, and an item of the media trash is {} followed by its id. After that, every \
             file that the old admin knows is under its old path again, so give the old path \
             where a record of this list links to a new one. When another file already has the \
             old path, leave both files as they are: links to the path work.\n\n",
            code(&root.to_string_lossy()),
            code(&format!("{}/", trash_dir.to_string_lossy())),
        )
    }

    /// Adds the line of one operation.
    ///
    /// - `out`: the summary so far.
    /// - `change`: the operation, older than that of the call before.
    pub fn push(&mut self, out: &mut String, change: &Change) {
        let (old, new) = change.paths();
        let shown = |path: Option<&str>| path.map_or_else(|| "an unknown path".to_owned(), code);
        let item = change
            .entity_id
            .map_or_else(|| "?".to_owned(), |id| id.to_string());
        let replaced_by = self.replaced_by.take();
        let (open, what) = match change.action {
            Action::MediaRename | Action::MediaMove => {
                (true, format!("Move {} back to {}.", shown(new), shown(old)))
            }
            Action::MediaDelete => {
                let replaced = replaced_by.is_some_and(|(request, path)| {
                    request == change.request_id && Some(path.as_str()) == old
                });
                match change.next_step {
                    _ if replaced => (
                        false,
                        format!(
                            "Nothing to do: the new file above took the place of {}.",
                            shown(old)
                        ),
                    ),
                    Some(Action::MediaRestore) => (
                        false,
                        format!("Nothing to do: {} was restored later.", shown(old)),
                    ),
                    None => (
                        true,
                        format!(
                            "Move item {item} of the media trash back to {}.",
                            shown(old)
                        ),
                    ),
                    Some(_) => (
                        true,
                        format!(
                            "{} was deleted for good later. If a record of the old admin links to \
                             it, take it from the backup.",
                            shown(old)
                        ),
                    ),
                }
            }
            Action::MediaUpload => {
                if let (Some(old), Some(new)) = (old, new)
                    && old == new
                {
                    self.replaced_by = Some((change.request_id.clone(), new.to_owned()));
                }
                (
                    false,
                    format!("Nothing to do: the new file {} stays.", shown(new)),
                )
            }
            Action::MediaFolderCreate => (
                false,
                format!("Nothing to do: the new folder {} stays.", shown(new)),
            ),
            Action::MediaRestore => (
                false,
                format!("Nothing to do: it brought {} back.", shown(new)),
            ),
            // The permanent delete of an item. The line of its `media_delete`
            // says what to do, if that entry is not older than the instant.
            _ => (
                false,
                format!(
                    "Nothing to do here: what there is to do about {} stands at its \
                     `media_delete` below, unless that is older than this list.",
                    shown(old)
                ),
            ),
        };
        let _ = writeln!(
            out,
            "- {}{}, account {}: `{}`. {what}",
            if open { "[ ] " } else { "" },
            in_budapest(change.occurred_at),
            change.actor,
            change.action,
        );
    }
}

/// Where a record is, as far as its listed entries tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// It can be edited.
    Live,
    /// It is in backend3's trash.
    Trash,
    /// It is gone for good.
    Gone,
}

/// Where a record was at the instant, as far as its listed entries tell. The
/// old admin, if it is as backend3 was then, has only a live one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    /// It could be edited.
    Live,
    /// It was in backend3's trash.
    Trash,
    /// It did not exist: it was created since.
    Nowhere,
}

/// What the entries of one record come to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outcome {
    /// The record.
    id: Option<i64>,
    /// Where it was at the instant.
    before: Before,
    /// Where it is now.
    place: Place,
    /// The fields that any save changed.
    fields: BTreeSet<String>,
    /// Whether its place among other records changed.
    reordered: bool,
    /// Whether a save did not say which fields it changed.
    unnamed: bool,
    /// The request of the last entry, whose line is still open.
    request: Option<String>,
}

impl Outcome {
    /// Nothing yet about the record `id`.
    const fn new(id: Option<i64>) -> Self {
        Self {
            id,
            before: Before::Live,
            place: Place::Live,
            fields: BTreeSet::new(),
            reordered: false,
            unnamed: false,
            request: None,
        }
    }

    /// Takes the next entry in.
    ///
    /// - `change`: the entry, not older than the one before.
    /// - `fields`: its [`Change::fields`].
    /// - `restored_last`: the resource's [`RedoResource::restored_last`].
    fn take(&mut self, change: &Change, fields: Vec<String>, restored_last: bool) {
        // Only what is in the trash can be restored or deleted for good. When
        // no entry of the list put it there, it was there at the instant.
        if matches!(change.action, Action::Restore | Action::Purge)
            && (self.before, self.place) == (Before::Live, Place::Live)
        {
            self.before = Before::Trash;
        }
        match change.action {
            Action::Create => self.before = Before::Nowhere,
            Action::Delete => self.place = Place::Trash,
            Action::Restore => {
                self.place = Place::Live;
                self.reordered |= restored_last;
            }
            Action::Purge => self.place = Place::Gone,
            Action::Reorder => self.reordered = true,
            // A new preview link is nothing to redo: the old admin makes its
            // own.
            Action::PreviewLinkRegenerated => {}
            // These stand beside the save's own entry, which names the field
            // too.
            Action::Publish | Action::Unpublish => {
                self.fields.insert(PUBLISHED_FIELD.to_owned());
            }
            _ => self.unnamed |= !change.names_its_fields(),
        }
        self.fields.extend(fields);
        self.request.clone_from(&change.request_id);
    }

    /// What to do about the record, as a line of the list.
    ///
    /// - `resource`: the record's resource.
    /// - `origin`: the origin of backend3's admin.
    /// - `caution`: the resource's [`RedoResource::caution`].
    fn to_do(&self, resource: &str, origin: &str, caution: &str) -> String {
        let address = self.id.map_or_else(
            || format!("<{origin}/admin/{resource}>"),
            |id| format!("<{origin}/admin/{resource}/{id}>"),
        );
        let changed = self.changed();
        let what = match (self.before, self.place) {
            (Before::Nowhere, Place::Live) => {
                format!("Enter it as a new record, as {address} shows it now.")
            }
            (Before::Nowhere, _) => {
                return "- Nothing to do: it was created and deleted since.".to_owned();
            }
            (Before::Live, Place::Trash | Place::Gone) => {
                return "- [ ] Delete it in the old admin.".to_owned();
            }
            (Before::Trash, Place::Trash | Place::Gone) => {
                return "- [ ] Delete it in the old admin, if it is still there: it was in \
                        backend3's trash before this list begins."
                    .to_owned();
            }
            (Before::Trash, Place::Live) => {
                let mut what = format!(
                    "It was in backend3's trash before this list begins, and was restored. If \
                     the old admin does not have it, enter it as a new record, as {address} shows \
                     it now."
                );
                if let Some(changed) = changed {
                    let _ = write!(what, " If it has it, set {changed} from the same address.");
                }
                what
            }
            (Before::Live, Place::Live) => {
                let Some(changed) = changed else {
                    return "- Nothing to do: it holds what it held before.".to_owned();
                };
                format!("Set {changed} as {address} shows it now.")
            }
        };
        let space = if caution.is_empty() { "" } else { " " };
        format!("- [ ] {what}{space}{caution}")
    }

    /// What its saves changed, as the object of "set", or `None` when it holds
    /// what it held before.
    fn changed(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.unnamed {
            parts.push("every field".to_owned());
        } else {
            parts.extend(self.fields.iter().map(|name| code(name)));
        }
        if self.reordered {
            parts.push("its place among the others".to_owned());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// The part of the summary about one resource: a heading for each record,
/// its entries by time, and what to do about it. It holds only the outcome of
/// the record at hand, so its size does not grow with the log.
#[derive(Debug)]
pub struct RecordSection<'a> {
    /// The resource, as its entries name it.
    resource: &'a str,
    /// The origin of backend3's admin.
    origin: &'a str,
    /// What the list knows about the resource.
    known: RedoResource,
    /// The record whose entries are being written.
    record: Option<Outcome>,
}

impl<'a> RecordSection<'a> {
    /// Begins the section and writes its heading to `out`.
    ///
    /// - `out`: the summary so far.
    /// - `resource`: the resource, an `entity_type` of the log.
    /// - `origin`: the origin of backend3's admin.
    pub fn begin(out: &mut String, resource: &'a str, origin: &'a str) -> Self {
        let known = REDO_ORDER
            .iter()
            .find(|known| known.entity_type == resource)
            .copied()
            .unwrap_or(RedoResource {
                note: "This list does not know this kind of record: find out whether the old \
                       admin has it.",
                ..RedoResource::of_both("")
            });
        let _ = write!(out, "\n## {resource}\n");
        if !known.note.is_empty() {
            let _ = write!(out, "\n{}\n", known.note);
        }
        Self {
            resource,
            origin,
            known,
            record: None,
        }
    }

    /// Adds one entry.
    ///
    /// - `out`: the summary so far.
    /// - `change`: the entry: of the same record as the one before and not
    ///   older, or the first of another record.
    pub fn push(&mut self, out: &mut String, change: &Change) {
        if self
            .record
            .as_ref()
            .is_none_or(|record| record.id != change.entity_id)
        {
            self.end_record(out);
            let _ = match change.entity_id {
                Some(id) => write!(out, "\n### {} {id}\n", self.resource),
                None => write!(out, "\n### {} (the whole table)\n", self.resource),
            };
        }
        let fields = change.fields();
        let mut what = format!("`{}`", change.action);
        if !fields.is_empty() {
            let _ = write!(what, " ({})", fields.join(", "));
        }
        if let Some(source) = change.number(CLONE_SOURCE_KEY) {
            let _ = write!(what, " (a copy of {} {source})", self.resource);
        }
        if let Some(moved) =
            moved_parents(Some(self.resource), change.action, change.details.as_ref())
        {
            let parent = |id: Option<i64>| {
                id.map_or_else(|| "the top level".to_owned(), |id| id.to_string())
            };
            let _ = write!(
                what,
                " (parent: from {} to {})",
                parent(moved.old_parent),
                parent(moved.new_parent)
            );
        }
        let record = self
            .record
            .get_or_insert_with(|| Outcome::new(change.entity_id));
        // One save may write several entries, such as a post's `update` and
        // `publish`, which stand in one line. The line stays open until the
        // next one begins, because the caller may have written `out` to the
        // file since.
        let _ = if record.request.is_some() && record.request == change.request_id {
            write!(out, ", {what}")
        } else {
            write!(
                out,
                "\n- {}, account {}: {what}",
                in_budapest(change.occurred_at),
                change.actor
            )
        };
        record.take(change, fields, self.known.restored_last);
    }

    /// Ends the section with what to do about its last record.
    ///
    /// - `out`: the summary so far.
    pub fn end(mut self, out: &mut String) {
        self.end_record(out);
    }

    /// Ends the record at hand, if there is one.
    fn end_record(&mut self, out: &mut String) {
        let Some(record) = self.record.take() else {
            return;
        };
        out.push('\n');
        if self.known.in_old_admin {
            let to_do = record.to_do(self.resource, self.origin, self.known.caution);
            let _ = writeln!(out, "{to_do}");
        }
    }
}

/// The end of the summary: what was counted and not listed, and a last line
/// that says how many entries the list has.
///
/// - `counted`: every kind that is not listed.
/// - `totals`: the numbers of the whole report.
#[must_use]
pub fn render_end(counted: &[Counted], totals: Totals) -> String {
    let mut out = "\n## Counted, not listed\n\n".to_owned();
    if counted.is_empty() {
        out.push_str("Nothing.\n");
    } else {
        out.push_str(
            "The importer's and the system's entries, and what people did about sign-in and \
             accounts. A `create` of `users` by the system is an account that an operator made \
             with `create_account`; a `media_purge` by the system deleted a file for good 30 days \
             after its delete.\n\n\
             | Who | Resource | Action | Entries |\n|---|---|---|---|\n",
        );
        for kind in counted {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                kind.actor_kind,
                kind.entity_type.as_deref().unwrap_or("-"),
                kind.action,
                kind.entries
            );
        }
    }
    let _ = write!(out, "\nEnd of the list: {} entries.\n", totals.listed);
    out
}

/// `text` as a Markdown code span, which shows every character as it is. A
/// file name may hold a backtick, so the span's fence is longer than any run
/// of them in it.
///
/// - `text`: one line of text; a control character is shown as its escape.
fn code(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') {
            shown.extend(character.escape_default());
        } else {
            shown.push(character);
        }
    }
    let longest = shown
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    if longest == 0 && !shown.starts_with(' ') && !shown.ends_with(' ') {
        return format!("{fence}{shown}{fence}");
    }
    // CommonMark drops one space at each end when both ends have one.
    format!("{fence} {shown} {fence}")
}

/// What a finished run prints: where the report is and how many entries it
/// has, and never anything of an entry.
///
/// - `dir`: the directory of the report.
/// - `totals`: its numbers.
#[must_use]
pub fn render_done(dir: &Path, totals: Totals) -> String {
    format!(
        "{TASK_NAME}: listed {} entries in {:?} ({SUMMARY_FILE} says what to redo, {CHANGES_FILE} \
         has one line for each). Counted and not listed: {} of the importer, {} of the system, {} \
         of sign-in and accounts. The report names accounts and files: remove it after use.\n",
        totals.listed,
        dir.to_string_lossy(),
        totals.import,
        totals.system,
        totals.account
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::domain::{
        activity::{changed_fields_details, media_details},
        authz::{AccessAction, RESOURCE_ACCESS},
        menu::move_entry_details,
    };

    /// Text that no output may hold, wherever it stands.
    const MARKER: &str = "Titkos-Cím-7f3a";
    /// The origin of the admin in the tests.
    const ORIGIN: &str = "https://admin.example.test";

    /// The instant of an RFC 3339 text.
    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("an instant")
            .to_utc()
    }

    /// The clock of the tests: a winter night after the go-live.
    fn now() -> DateTime<Utc> {
        at("2027-01-18T02:05:11+01:00")
    }

    /// The options that the arguments `tokens` give, as Loco reads them.
    fn read(tokens: &[&str]) -> Result<ExportOptions, ArgumentError> {
        let given: Vec<String> = tokens.iter().map(|&token| token.to_owned()).collect();
        let arguments = given
            .iter()
            .filter_map(|token| token.split_once(':'))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        ExportOptions::from_arguments(&arguments, &given, now())
    }

    /// An entry of account 7 about record 12 of `resource`, in a request of
    /// its own.
    fn change(entry: i64, action: Action, resource: &str) -> Change {
        Change {
            entry,
            occurred_at: at("2027-01-16T08:12:03+01:00"),
            actor: 7,
            action,
            entity_type: Some(resource.to_owned()),
            entity_id: Some(12),
            request_id: Some(format!("request-{entry}")),
            details: None,
            next_step: None,
        }
    }

    /// A save of a post that changed `fields`.
    fn save(entry: i64, action: Action, fields: &[&str]) -> Change {
        let names: Vec<String> = fields.iter().map(|&name| name.to_owned()).collect();
        Change {
            details: Some(Value::Object(changed_fields_details(&names))),
            ..change(entry, action, "posts")
        }
    }

    /// A media operation without a record.
    fn media(entry: i64, action: Action, old: Option<&str>, new: Option<&str>) -> Change {
        Change {
            entity_type: None,
            entity_id: None,
            details: Some(Value::Object(media_details(old, new, Some(3)))),
            ..change(entry, action, "media")
        }
    }

    /// The section of `resource` with `changes`.
    fn section(resource: &str, changes: &[Change]) -> String {
        let mut out = String::new();
        let mut section = RecordSection::begin(&mut out, resource, ORIGIN);
        for change in changes {
            section.push(&mut out, change);
        }
        section.end(&mut out);
        out
    }

    /// What the list says to do about a record of `resource` with the entries
    /// `changes`.
    fn to_do(resource: &str, changes: &[Change]) -> String {
        let section = section(resource, changes);
        section.lines().next_back().expect("a line").to_owned()
    }

    /// The lines of the media section for `changes`, the newest first,
    /// without their time and account.
    fn media_lines(changes: &[Change]) -> Vec<String> {
        let mut out = String::new();
        let mut section = MediaSection::default();
        for change in changes {
            section.push(&mut out, change);
        }
        out.lines()
            .map(|line| line.replace("2027-01-16 08:12:03 +01:00, account 7: ", ""))
            .collect()
    }

    #[test]
    fn an_instant_and_a_directory_are_the_arguments() {
        for (value, instant) in [
            ("2027-01-15T21:30:00+01:00", "2027-01-15T20:30:00Z"),
            ("2027-01-15T20:30:00Z", "2027-01-15T20:30:00Z"),
            ("2027-01-15T20:30:00.25Z", "2027-01-15T20:30:00.25Z"),
        ] {
            assert_eq!(
                read(&[&format!("since:{value}"), "report:/data/run-1"]),
                Ok(ExportOptions {
                    since: at(instant),
                    report: PathBuf::from("/data/run-1"),
                })
            );
        }
        // The clock's own instant is not in the future.
        assert!(read(&["since:2027-01-18T02:05:11+01:00", "report:/r"]).is_ok());
    }

    #[test]
    fn every_other_argument_is_refused_by_its_name() {
        const SINCE: &str = "since:2027-01-15T21:30:00+01:00";
        for (tokens, words) in [
            (
                &[SINCE, "report:/r", "dir:/r"][..],
                "it takes no argument \"dir\"",
            ),
            (
                &[SINCE, SINCE, "report:/r"],
                "the argument `since` is given more than once",
            ),
            (
                &[SINCE, "report:/r", "report:/s"],
                "the argument `report` is given more than once",
            ),
            (&["report:/r"], "the argument `since` is missing or empty"),
            (
                &["since:", "report:/r"],
                "the argument `since` is missing or empty",
            ),
            (
                &["since:2027-01-15T21:30:00", "report:/r"],
                "the argument `since` has no time zone: \"2027-01-15T21:30:00\"",
            ),
            (
                &["since:2027-01-15 21:30:00", "report:/r"],
                "the argument `since` has no time zone",
            ),
            (
                &["since:2027-01-15", "report:/r"],
                "the argument `since` is not an RFC 3339 instant: \"2027-01-15\"",
            ),
            (
                &["since:2027-02-30T21:30:00Z", "report:/r"],
                "the argument `since` is not an RFC 3339 instant",
            ),
            (
                &["since:2026-12-31T23:59:60Z", "report:/r"],
                "the argument `since` is not an RFC 3339 instant",
            ),
            (&[SINCE], "the argument `report` is missing or empty"),
            (
                &[SINCE, "report:"],
                "the argument `report` is missing or empty",
            ),
            (
                &[SINCE, "report:run-1"],
                "the argument `report` must be an absolute path",
            ),
            (
                &[SINCE, "report:/data/../media"],
                "without `..` components, not \"/data/../media\"",
            ),
        ] {
            let message = read(tokens).expect_err("refused").to_string();
            assert!(message.contains(words), "{tokens:?}: {message}");
            assert!(
                message.contains(&format!("Usage: {USAGE}.")),
                "{tokens:?}: {message}"
            );
            assert!(
                message.ends_with("Nothing was written."),
                "{tokens:?}: {message}"
            );
        }
    }

    #[test]
    fn an_instant_in_the_future_is_refused_with_both_instants() {
        // 02:05:12 in Budapest, a second after the clock. Read as UTC by
        // mistake, a Budapest time is an hour in the future.
        let message = read(&["since:2027-01-18T01:05:12Z", "report:/r"])
            .expect_err("refused")
            .to_string();
        for words in [
            "the argument `since` is in the future: 2027-01-18 02:05:12 +01:00",
            "now is 2027-01-18 02:05:11 +01:00",
            "Nothing was written.",
        ] {
            assert!(message.contains(words), "{message}");
        }
    }

    #[test]
    fn the_log_must_go_back_to_the_instant() {
        let first = at("2027-01-15T20:00:00.000001Z");
        assert_eq!(check_reaches(first, Some(first)), Ok(()));
        assert_eq!(check_reaches(now(), Some(first)), Ok(()));
        let message = check_reaches(at("2027-01-15T20:00:00Z"), Some(first))
            .expect_err("before the first entry")
            .to_string();
        for words in [
            "the argument `since` is 2027-01-15 21:00:00 +01:00, before the first entry",
            // Can be given back as it stands.
            "which is of 2027-01-15T21:00:00.000001+01:00",
            "Nothing was written.",
        ] {
            assert!(message.contains(words), "{message}");
        }
        let message = check_reaches(now(), None)
            .expect_err("an empty log")
            .to_string();
        assert!(message.contains("has no entry"), "{message}");
        assert!(message.contains("argument `since`"), "{message}");
    }

    #[test]
    fn a_directory_inside_the_media_root_is_refused_and_a_sibling_is_not() {
        let root = Path::new("/data/app/public");
        for dir in ["/data/app/public", "/data/app/public/uploads/x"] {
            let message = check_dir_outside_media_root(Path::new(dir), root)
                .expect_err("refused")
                .to_string();
            assert!(
                message.contains(&format!("the argument `report` is {dir:?}, inside")),
                "{message}"
            );
        }
        for dir in ["/data/app/public-report", "/data/app", "/report"] {
            assert_eq!(check_dir_outside_media_root(Path::new(dir), root), Ok(()));
        }
    }

    /// ADR 0010: the wall time of the autumn hour stands for two instants, so
    /// every time has its offset.
    #[test]
    fn a_time_is_budapest_s_with_its_offset() {
        for (instant, shown) in [
            ("2027-01-16T07:12:03Z", "2027-01-16 08:12:03 +01:00"),
            ("2027-07-16T07:12:03Z", "2027-07-16 09:12:03 +02:00"),
            ("2026-10-25T00:30:00Z", "2026-10-25 02:30:00 +02:00"),
            ("2026-10-25T01:30:00Z", "2026-10-25 02:30:00 +01:00"),
        ] {
            assert_eq!(in_budapest(at(instant)), shown);
        }
        let summer = Change {
            occurred_at: at("2026-10-25T00:30:00.5Z"),
            ..save(1, Action::Update, &["title"])
        };
        let line = serde_json::to_value(Line::of(&summer)).expect("JSON");
        assert_eq!(line["at_utc"], "2026-10-25T00:30:00.500000Z");
        assert_eq!(line["at_budapest"], "2026-10-25T02:30:00.500000+02:00");
    }

    #[test]
    fn a_line_has_what_its_entry_holds_and_nothing_else() {
        let line = |change: &Change| {
            let mut lines = Vec::new();
            push_change_line(&mut lines, change).expect("a Vec takes every line");
            String::from_utf8(lines).expect("UTF-8")
        };
        assert_eq!(
            line(&save(5, Action::Update, &["published", "title"])),
            "{\"entry\":5,\"resource\":\"posts\",\"id\":12,\"action\":\"update\",\"actor\":7,\
             \"at_utc\":\"2027-01-16T07:12:03.000000Z\",\
             \"at_budapest\":\"2027-01-16T08:12:03.000000+01:00\",\"request\":\"request-5\",\
             \"changed_fields\":[\"published\",\"title\"]}\n"
        );
        let value = |change: &Change| -> Value {
            serde_json::from_str(&line(change)).expect("one JSON value")
        };
        let moved = Change {
            details: move_entry_details(Some(3), None).map(Value::Object),
            ..change(6, Action::Reorder, "menu_items")
        };
        assert_eq!(
            value(&moved)["moved"],
            json!({"old_parent_id": 3, "new_parent_id": null})
        );
        assert_eq!(
            value(&change(6, Action::Reorder, "menu_items"))["moved"],
            Value::Null
        );
        let copied = Change {
            details: Some(json!({CLONE_SOURCE_KEY: 4})),
            ..change(7, Action::Create, "pages")
        };
        assert_eq!(value(&copied)["copy_of"], 4);
        let reverted = Change {
            details: Some(json!({CHANGED_FIELDS_KEY: ["title"], REVERT_OF_KEY: 2})),
            ..change(8, Action::Revert, "posts")
        };
        assert_eq!(value(&reverted)["revert_of"], 2);
        let renamed = value(&media(
            9,
            Action::MediaRename,
            Some("uploads/a.pdf"),
            Some("uploads/b.pdf"),
        ));
        assert_eq!(renamed["resource"], "media");
        assert_eq!(renamed["id"], Value::Null);
        assert_eq!(
            renamed["media"],
            json!({"old_path": "uploads/a.pdf", "new_path": "uploads/b.pdf"})
        );
    }

    /// The content rule: whatever else stands in the stored `details`, also
    /// under a known name in another shape, neither file repeats it.
    #[test]
    fn nothing_else_of_the_details_is_repeated() {
        for action in listed_actions() {
            for details in [
                json!({"title": MARKER, "label": {"name": MARKER}}),
                json!({CHANGED_FIELDS_KEY: [MARKER, "title", {"a": MARKER}]}),
                json!({CHANGED_FIELDS_KEY: MARKER, REVERT_OF_KEY: MARKER}),
                json!({CLONE_SOURCE_KEY: MARKER, "old_parent_id": MARKER, "new_parent_id": 1}),
                json!({"old_path": {"a": MARKER}, "new_path": [MARKER]}),
                json!([MARKER]),
                json!(MARKER),
            ] {
                let entry = Change {
                    details: Some(details),
                    ..change(1, action, "menu_items")
                };
                let mut lines = Vec::new();
                push_change_line(&mut lines, &entry).expect("a Vec takes every line");
                let lines = String::from_utf8(lines).expect("UTF-8");
                let mut summary = section("menu_items", std::slice::from_ref(&entry));
                MediaSection::default().push(&mut summary, &entry);
                for output in [lines, summary] {
                    assert!(!output.contains(MARKER), "{output}");
                }
            }
        }
    }

    #[test]
    fn the_accounts_entries_are_the_only_ones_that_are_never_listed() {
        let listed: Vec<Action> = listed_actions().collect();
        for action in Action::ALL {
            assert_eq!(
                listed.contains(action),
                action.group() != ActionGroup::Account,
                "{action}"
            );
        }
    }

    #[test]
    fn a_record_has_its_entries_by_time_and_then_what_to_do() {
        let publish = Change {
            request_id: Some("request-2".to_owned()),
            ..change(3, Action::Publish, "posts")
        };
        let other = Change {
            entity_id: Some(13),
            actor: 8,
            ..change(4, Action::Delete, "posts")
        };
        assert_eq!(
            section(
                "posts",
                &[
                    save(1, Action::Update, &["title"]),
                    save(2, Action::Update, &["content", "published"]),
                    publish,
                    other,
                ]
            ),
            "\n## posts\n\
             \n### posts 12\n\n\
             - 2027-01-16 08:12:03 +01:00, account 7: `update` (title)\n\
             - 2027-01-16 08:12:03 +01:00, account 7: `update` (content, published), `publish`\n\
             - [ ] Set `content`, `published`, `title` as \
             <https://admin.example.test/admin/posts/12> shows it now.\n\
             \n### posts 13\n\n\
             - 2027-01-16 08:12:03 +01:00, account 8: `delete`\n\
             - [ ] Delete it in the old admin.\n"
        );
    }

    #[test]
    fn what_to_do_is_what_all_entries_of_a_record_come_to() {
        use Action::{
            Create, Delete, PreviewLinkRegenerated, Publish, Purge, Reorder, Restore, Revert,
            Unpublish, Update,
        };
        const NEW: &str = "- [ ] Enter it as a new record, as \
                           <https://admin.example.test/admin/posts/12> shows it now.";
        const DELETE: &str = "- [ ] Delete it in the old admin.";
        const NEVER_WAS: &str = "- Nothing to do: it was created and deleted since.";
        const AS_BEFORE: &str = "- Nothing to do: it holds what it held before.";
        let plain = |action| change(1, action, "posts");
        let update = || save(1, Update, &["title"]);
        for (changes, expected) in [
            (vec![plain(Create)], NEW),
            (vec![plain(Create), update()], NEW),
            (vec![plain(Create), plain(Delete), plain(Restore)], NEW),
            (vec![plain(Create), plain(Delete)], NEVER_WAS),
            (
                vec![plain(Create), update(), plain(Delete), plain(Purge)],
                NEVER_WAS,
            ),
            (vec![update(), plain(Delete)], DELETE),
            (vec![plain(Delete), plain(Purge)], DELETE),
            (vec![plain(Delete), plain(Restore)], AS_BEFORE),
            (
                vec![plain(Delete), plain(Restore), plain(Delete), plain(Purge)],
                DELETE,
            ),
            (vec![plain(PreviewLinkRegenerated)], AS_BEFORE),
            // A save that changed nothing says so.
            (vec![save(1, Update, &[])], AS_BEFORE),
        ] {
            assert_eq!(to_do("posts", &changes), expected, "{changes:?}");
        }
        let set = |what: &str| {
            format!("- [ ] Set {what} as <https://admin.example.test/admin/posts/12> shows it now.")
        };
        for (changes, expected) in [
            (vec![plain(Delete), plain(Restore), update()], "`title`"),
            (
                vec![save(1, Revert, &["color"]), update()],
                "`color`, `title`",
            ),
            (vec![plain(Publish)], "`published`"),
            (vec![plain(Publish), plain(Unpublish)], "`published`"),
            (vec![plain(Reorder)], "its place among the others"),
            (
                vec![plain(Reorder), update()],
                "`title`, its place among the others",
            ),
            // A save that does not say what it changed.
            (vec![update(), plain(Update)], "every field"),
        ] {
            assert_eq!(to_do("posts", &changes), set(expected), "{changes:?}");
        }
    }

    /// What is restored or deleted for good without a listed delete before it
    /// was in the trash at the instant, so the old admin, as it was then, does
    /// not have it. The list of the go-live has no such record, because the
    /// import brings none in the trash; one from a later instant may.
    #[test]
    fn a_record_that_was_in_the_trash_at_the_instant_may_be_missing_in_the_old_admin() {
        use Action::{Create, Delete, Purge, Reorder, Restore, Update};
        const RESTORED: &str = "- [ ] It was in backend3's trash before this list begins, and was \
                                restored. If the old admin does not have it, enter it as a new \
                                record, as <https://admin.example.test/admin/posts/12> shows it \
                                now.";
        const DELETED: &str = "- [ ] Delete it in the old admin, if it is still there: it was in \
                               backend3's trash before this list begins.";
        let plain = |action| change(1, action, "posts");
        let update = || save(1, Update, &["title"]);
        for (changes, expected) in [
            (vec![plain(Restore)], RESTORED.to_owned()),
            (
                vec![plain(Restore), update()],
                format!("{RESTORED} If it has it, set `title` from the same address."),
            ),
            (
                vec![plain(Restore), plain(Reorder), update()],
                format!(
                    "{RESTORED} If it has it, set `title`, its place among the others from the \
                     same address."
                ),
            ),
            (
                vec![plain(Restore), plain(Delete), plain(Restore)],
                RESTORED.to_owned(),
            ),
            (vec![plain(Restore), plain(Delete)], DELETED.to_owned()),
            (
                vec![plain(Restore), update(), plain(Delete), plain(Purge)],
                DELETED.to_owned(),
            ),
            (vec![plain(Purge)], DELETED.to_owned()),
        ] {
            assert_eq!(to_do("posts", &changes), expected, "{changes:?}");
        }
        // What was made since is new, whatever happened to it.
        assert_eq!(
            to_do("posts", &[plain(Create), plain(Restore)]),
            "- [ ] Enter it as a new record, as <https://admin.example.test/admin/posts/12> \
             shows it now."
        );
    }

    /// ADR 0099 §2: a restored menu item comes last in its list, and only its
    /// `restore` entry tells of it. No other record of the old admin has a
    /// place that a restore changes.
    #[test]
    fn a_restored_menu_item_has_another_place() {
        use Action::{Create, Delete, Restore, Update};
        let entry = |action| change(1, action, "menu_items");
        let renamed = Change {
            entity_type: Some("menu_items".to_owned()),
            ..save(1, Update, &["name"])
        };
        let shown = "as <https://admin.example.test/admin/menu_items/12> shows it now.";
        for (changes, expected) in [
            (
                vec![entry(Delete), entry(Restore)],
                format!("- [ ] Set its place among the others {shown}"),
            ),
            (
                vec![entry(Delete), entry(Restore), renamed],
                format!("- [ ] Set `name`, its place among the others {shown}"),
            ),
            (
                vec![entry(Create), entry(Delete), entry(Restore)],
                format!("- [ ] Enter it as a new record, {shown}"),
            ),
            (
                vec![entry(Restore)],
                format!(
                    "- [ ] It was in backend3's trash before this list begins, and was restored. \
                     If the old admin does not have it, enter it as a new record, {shown} If it \
                     has it, set its place among the others from the same address."
                ),
            ),
        ] {
            assert_eq!(to_do("menu_items", &changes), expected, "{changes:?}");
        }
        let restored_last: Vec<&str> = REDO_ORDER
            .iter()
            .filter(|known| known.restored_last)
            .map(|known| known.entity_type)
            .collect();
        assert_eq!(restored_last, ["menu_items"]);
    }

    /// ADR 0018 §2.2: backend3 has hidden pages, the old admin has none, so to
    /// enter a hidden page there would publish it. An account that is turned
    /// off is the same case.
    #[test]
    fn every_box_of_a_page_or_an_account_says_what_the_old_admin_cannot_hide() {
        use Action::{Create, Delete, Restore, Update};
        let text = section("pages", &[change(1, Create, "pages")]);
        for words in [
            "\n## pages\n\nThe old admin has no hidden pages (`published`): everything that is \
             entered there is public at once.",
            "do not enter a page that is hidden in backend3, and delete a page there that was \
             hidden since",
            "Give a new page the same slug as here",
            "where it is empty, the name is the title.\n",
        ] {
            assert!(text.contains(words), "{words}: {text}");
        }
        for (resource, caution) in [
            (
                "pages",
                " If the page is hidden in backend3, the old admin must not have it.",
            ),
            (
                "users",
                " If the account is turned off in backend3, the old admin must not have it.",
            ),
            ("posts", ""),
        ] {
            let entry = |action| Change {
                entity_type: Some(resource.to_owned()),
                ..save(1, action, &["published"])
            };
            let address = format!("<https://admin.example.test/admin/{resource}/12>");
            for (changes, expected) in [
                (
                    vec![entry(Create)],
                    format!("Enter it as a new record, as {address} shows it now."),
                ),
                (
                    vec![entry(Update)],
                    format!("Set `published` as {address} shows it now."),
                ),
                (
                    vec![entry(Restore)],
                    format!(
                        "It was in backend3's trash before this list begins, and was restored. If \
                         the old admin does not have it, enter it as a new record, as {address} \
                         shows it now. If it has it, set `published` from the same address."
                    ),
                ),
            ] {
                assert_eq!(
                    to_do(resource, &changes),
                    format!("- [ ] {expected}{caution}"),
                    "{changes:?}"
                );
            }
            // Nothing to enter, so nothing to hide.
            assert_eq!(
                to_do(resource, &[entry(Delete)]),
                "- [ ] Delete it in the old admin."
            );
        }
    }

    /// The sidebar of the old admin calls the dishes "Menus" and the menu
    /// "Menu", and the import did not keep every id (data-migration.md §8.1:
    /// D2, D6, D8).
    #[test]
    fn the_notes_name_the_old_screens_and_the_ids_that_differ() {
        for (resource, words) in [
            ("dishes", "The old admin calls these \"Menus\"."),
            ("canteen_days", "The old admin calls these \"Canteens\"."),
            (
                "canteen_days",
                "delete the one whose id backend3 does not have",
            ),
            ("menu_items", "The old admin calls these \"Menu\"."),
            (
                "labels",
                "The old admin still has each of them, under the ids that the import's report \
                 lists",
            ),
            (
                "authors",
                "The old admin does not have that author, and the same id may be another \
                 author's there",
            ),
        ] {
            let text = section(resource, &[change(1, Action::Update, resource)]);
            assert!(
                text.starts_with(&format!("\n## {resource}\n\n")) && text.contains(words),
                "{words}: {text}"
            );
        }
    }

    #[test]
    fn a_copy_and_a_move_say_where_from() {
        let copied = Change {
            details: Some(json!({CLONE_SOURCE_KEY: 4})),
            ..change(1, Action::Create, "pages")
        };
        assert!(section("pages", &[copied]).contains(": `create` (a copy of pages 4)\n"));
        let moved = Change {
            details: move_entry_details(Some(3), None).map(Value::Object),
            ..change(1, Action::Reorder, "menu_items")
        };
        assert!(
            section("menu_items", &[moved])
                .contains(": `reorder` (parent: from 3 to the top level)\n")
        );
    }

    #[test]
    fn a_resource_that_the_old_admin_does_not_have_has_nothing_to_do() {
        let text = section("banners", &[change(1, Action::Create, "banners")]);
        assert!(
            text.contains("The old admin does not have these, so there is nothing to redo."),
            "{text}"
        );
        assert!(text.contains("### banners 12"), "{text}");
        assert!(!text.contains("[ ]"), "{text}");
        // One that this list does not know is said to be so, with its boxes.
        let text = section("surveys", &[change(1, Action::Create, "surveys")]);
        assert!(text.contains("does not know this kind of record"), "{text}");
        assert!(text.contains("- [ ] Enter it as a new record"), "{text}");
    }

    #[test]
    fn a_media_operation_says_how_it_is_undone() {
        let (a, b) = (Some("uploads/a.pdf"), Some("uploads/b.pdf"));
        let item = |entry, action, old, new, next_step| Change {
            entity_type: Some(TRASH_ENTITY_TYPE.to_owned()),
            entity_id: Some(991),
            next_step,
            ..media(entry, action, old, new)
        };
        assert_eq!(
            media_lines(&[
                media(9, Action::MediaMove, a, b),
                media(8, Action::MediaRename, b, a),
                item(7, Action::MediaDelete, a, None, None),
                item(6, Action::MediaPurge, a, None, None),
                item(5, Action::MediaDelete, a, None, Some(Action::MediaPurge)),
                item(4, Action::MediaRestore, None, a, None),
                item(3, Action::MediaDelete, a, None, Some(Action::MediaRestore)),
                media(2, Action::MediaUpload, None, a),
                media(1, Action::MediaFolderCreate, None, Some("uploads/x")),
            ]),
            [
                "- [ ] `media_move`. Move `uploads/b.pdf` back to `uploads/a.pdf`.",
                "- [ ] `media_rename`. Move `uploads/a.pdf` back to `uploads/b.pdf`.",
                "- [ ] `media_delete`. Move item 991 of the media trash back to `uploads/a.pdf`.",
                "- `media_purge`. Nothing to do here: what there is to do about `uploads/a.pdf` \
                 stands at its `media_delete` below, unless that is older than this list.",
                "- [ ] `media_delete`. `uploads/a.pdf` was deleted for good later. If a record of \
                 the old admin links to it, take it from the backup.",
                "- `media_restore`. Nothing to do: it brought `uploads/a.pdf` back.",
                "- `media_delete`. Nothing to do: `uploads/a.pdf` was restored later.",
                "- `media_upload`. Nothing to do: the new file `uploads/a.pdf` stays.",
                "- `media_folder_create`. Nothing to do: the new folder `uploads/x` stays.",
            ]
        );
    }

    /// „Csere” writes the old file's `media_delete` and then the
    /// `media_upload`, in one request: the new file has the path, so putting
    /// the old one back would take the change away.
    #[test]
    fn a_replaced_file_stays_in_the_trash_and_only_that_one() {
        let path = Some("uploads/a.pdf");
        let upload = |entry, request: &str| Change {
            request_id: Some(request.to_owned()),
            ..media(entry, Action::MediaUpload, path, path)
        };
        let delete = |entry, request: &str| Change {
            entity_type: Some(TRASH_ENTITY_TYPE.to_owned()),
            entity_id: Some(991),
            request_id: Some(request.to_owned()),
            ..media(entry, Action::MediaDelete, path, None)
        };
        let replaced = "- `media_delete`. Nothing to do: the new file above took the place of \
                        `uploads/a.pdf`.";
        let deleted =
            "- [ ] `media_delete`. Move item 991 of the media trash back to `uploads/a.pdf`.";
        assert_eq!(media_lines(&[upload(2, "x"), delete(1, "x")])[1], replaced);
        // The delete of another request, and one behind it.
        assert_eq!(media_lines(&[upload(2, "x"), delete(1, "y")])[1], deleted);
        assert_eq!(
            media_lines(&[upload(3, "x"), delete(2, "x"), delete(1, "x")])[2],
            deleted
        );
    }

    #[test]
    fn a_path_is_shown_as_it_is() {
        for (path, shown) in [
            ("uploads/a b.pdf", "`uploads/a b.pdf`"),
            ("uploads/*Ő*_x_.pdf", "`uploads/*Ő*_x_.pdf`"),
            ("a`b", "`` a`b ``"),
            ("``", "``` `` ```"),
            (" a", "`  a `"),
            ("a\nb\u{2028}", "`a\\nb\\u{2028}`"),
        ] {
            assert_eq!(code(path), shown);
        }
    }

    #[test]
    fn the_order_names_every_resource_with_a_history_once() {
        let names: BTreeSet<&str> = REDO_ORDER.iter().map(|known| known.entity_type).collect();
        assert_eq!(names.len(), REDO_ORDER.len());
        let with_history: BTreeSet<&str> = RESOURCE_ACCESS
            .iter()
            .filter(|access| {
                access
                    .rules
                    .iter()
                    .any(|rule| rule.action == AccessAction::History)
            })
            .map(|access| access.resource)
            .collect();
        assert_eq!(names, with_history);
    }

    #[test]
    fn a_resource_stands_after_those_that_it_points_at() {
        let found = REDO_ORDER
            .iter()
            .map(|known| known.entity_type.to_owned())
            .chain(["zebras".to_owned(), "apples".to_owned()])
            .collect();
        let order = in_redo_order(&found);
        let place = |name: &str| order.iter().position(|known| *known == name).expect(name);
        for (first, then) in [
            ("labels", "posts"),
            ("authors", "posts"),
            ("pages", "menu_items"),
            ("dishes", "canteen_days"),
            // What the old admin has comes before what it does not have, and
            // a resource that this list does not know comes last.
            ("posts", "notices"),
            ("site_settings", "apples"),
            ("apples", "zebras"),
        ] {
            assert!(place(first) < place(then), "{first} before {then}");
        }
        assert_eq!(order.len(), REDO_ORDER.len() + 2);
    }

    #[test]
    fn the_head_says_whether_a_change_may_be_missing() {
        let head = |database_takes_writes| {
            render_head(&Head {
                since: at("2027-01-15T21:30:00+01:00"),
                made_at: now(),
                database_takes_writes,
                totals: Totals {
                    listed: 3,
                    ..Totals::default()
                },
                origin: ORIGIN,
            })
        };
        let closed = head(false);
        for words in [
            "# Changes to redo in the old admin\n",
            "since 2027-01-15 21:30:00 +01:00 (that instant included)",
            "on 2027-01-18 02:05:11 +01:00: 3 entries",
            "When this list was made, a new session of the database could not write. If backend3 \
             was restarted after the database was made read-only (cutover.md §9.2, step 1), no \
             change is missing from this list.",
            "has the same id there; the notes below name the few exceptions.",
            "`https://admin.example.test/admin/users/<id>/show`",
        ] {
            assert!(closed.contains(words), "{words}: {closed}");
        }
        let open = head(true);
        assert!(open.contains("still took writes"), "{open}");
        assert!(!open.contains("no change is missing"), "{open}");
    }

    #[test]
    fn the_end_counts_what_is_not_listed() {
        let kind = |actor_kind: &str, entity_type: Option<&str>, action: &str, entries| Counted {
            actor_kind: actor_kind.to_owned(),
            entity_type: entity_type.map(str::to_owned),
            action: action.to_owned(),
            entries,
        };
        let counted = [
            kind("import", Some("posts"), "import", 1),
            kind("system", Some("media"), "media_purge", 2),
            kind("user", Some("users"), "login", 3),
            kind("user", None, "logout", 4),
        ];
        let totals = Totals {
            listed: 5,
            ..Totals::of(&counted)
        };
        assert_eq!(
            totals,
            Totals {
                listed: 5,
                import: 1,
                system: 2,
                account: 7
            }
        );
        let end = render_end(&counted, totals);
        assert!(
            end.ends_with(
                "| Who | Resource | Action | Entries |\n|---|---|---|---|\n\
                 | import | posts | import | 1 |\n| system | media | media_purge | 2 |\n\
                 | user | users | login | 3 |\n| user | - | logout | 4 |\n\n\
                 End of the list: 5 entries.\n"
            ),
            "{end}"
        );
        assert_eq!(
            render_end(&[], Totals::default()),
            "\n## Counted, not listed\n\nNothing.\n\nEnd of the list: 0 entries.\n"
        );
        let mut line = Vec::new();
        push_end_line(&mut line, totals).expect("a Vec takes every line");
        assert_eq!(
            line,
            b"{\"end\":{\"listed\":5,\"import\":1,\"system\":2,\"account\":7}}\n"
        );
        assert_eq!(
            render_done(Path::new("/data/run-1"), totals),
            "export_activity: listed 5 entries in \"/data/run-1\" (summary.md says what to redo, \
             changes.jsonl has one line for each). Counted and not listed: 1 of the importer, 2 \
             of the system, 7 of sign-in and accounts. The report names accounts and files: \
             remove it after use.\n"
        );
    }

    #[test]
    fn the_heading_of_the_media_library_says_where_the_files_are() {
        let heading = MediaSection::heading(Path::new("/data/public"), Path::new("/data/trash"));
        assert!(heading.contains("below `/data/public`"), "{heading}");
        assert!(
            heading.contains("is `/data/trash/` followed by its id"),
            "{heading}"
        );
    }

    /// Any action that can be listed.
    fn any_action() -> impl Strategy<Value = Action> {
        prop::sample::select(listed_actions().collect::<Vec<_>>())
    }

    proptest! {
        /// Whatever a path holds, its line of JSON is one line that reads back
        /// as the path.
        #[test]
        fn a_line_ends_once_and_reads_back_as_its_paths(
            action in any_action(),
            old in prop::option::of(any::<String>()),
            new in prop::option::of(any::<String>()),
            id in prop::option::of(any::<i64>()),
        ) {
            let entry = Change {
                entity_id: id,
                ..media(1, action, old.as_deref(), new.as_deref())
            };
            let mut lines = Vec::new();
            push_change_line(&mut lines, &entry).expect("a Vec takes every line");
            prop_assert_eq!(
                lines.iter().position(|&byte| byte == b'\n'),
                Some(lines.len() - 1)
            );
            let read: Value = serde_json::from_slice(&lines).expect("one JSON value");
            let paths = if action.group() == ActionGroup::Media {
                json!({"old_path": old, "new_path": new})
            } else {
                Value::Null
            };
            prop_assert_eq!(&read["media"], &paths);
            prop_assert_eq!(&read["id"], &json!(id));
            prop_assert_eq!(&read["action"], action.as_str());
        }

        /// A code span has no line end, and its fence stands nowhere inside,
        /// so it ends where it should.
        #[test]
        fn a_code_span_cannot_be_left(text in "[a`\n\r\t é]{0,12}") {
            let span = code(&text);
            let fence = span.len() - span.trim_start_matches('`').len();
            prop_assert!(!span.contains(char::is_control), "{}", span);
            if let Some(inner) = span
                .strip_prefix(&"`".repeat(fence))
                .and_then(|rest| rest.strip_suffix(&"`".repeat(fence)))
            {
                prop_assert!(
                    inner.split(|c| c != '`').all(|run| run.len() != fence),
                    "{}", span
                );
            }
        }

        /// Every record gets its heading, a line for each of its requests and
        /// one line of what to do, whatever happened to it and however many
        /// records there are.
        #[test]
        fn every_record_ends_with_one_line_of_what_to_do(
            records in prop::collection::vec(
                prop::collection::vec(any_action(), 1..5),
                0..5,
            ),
        ) {
            let mut entry = 0;
            let mut changes = Vec::new();
            for (id, actions) in records.iter().enumerate() {
                for action in actions {
                    entry += 1;
                    changes.push(Change {
                        entity_id: i64::try_from(id).ok(),
                        ..change(entry, *action, "posts")
                    });
                }
            }
            let text = section("posts", &changes);
            let count = |start: &str| text.lines().filter(|line| line.starts_with(start)).count();
            prop_assert_eq!(count("### posts "), records.len());
            prop_assert_eq!(count("- 2027-"), changes.len());
            prop_assert_eq!(count("- [ ] ") + count("- Nothing to do"), records.len());
        }

        /// The totals are the sum of the kinds, whoever wrote them.
        #[test]
        fn the_totals_add_up(kinds in prop::collection::vec(
            (prop::sample::select(vec!["user", "system", "import"]), 0_i64..1000),
            0..12,
        )) {
            let counted: Vec<Counted> = kinds
                .iter()
                .map(|(actor_kind, entries)| Counted {
                    actor_kind: (*actor_kind).to_owned(),
                    entity_type: None,
                    action: "login".to_owned(),
                    entries: *entries,
                })
                .collect();
            let totals = Totals::of(&counted);
            let sum: i64 = kinds.iter().map(|(_, entries)| entries).sum();
            prop_assert_eq!(totals.listed, 0);
            prop_assert_eq!(
                i64::try_from(totals.import + totals.system + totals.account).ok(),
                Some(sum)
            );
        }

        /// Whatever the value of `since`, it is taken as the instant that it
        /// names or refused with a message that names the argument.
        #[test]
        fn a_value_of_since_is_an_instant_or_refused(
            value in prop_oneof![
                any::<String>(),
                "2027-01-[01][0-9]T[0-2][0-9]:[0-5][0-9]:[0-6][0-9](Z|[+-]0[0-9]:00)?",
            ],
        ) {
            match read(&[&format!("since:{value}"), "report:/r"]) {
                Ok(options) => prop_assert_eq!(
                    DateTime::parse_from_rfc3339(&value).map(|instant| instant.to_utc()).ok(),
                    Some(options.since)
                ),
                Err(refusal) => {
                    prop_assert!(refusal.to_string().contains("argument `since`"));
                }
            }
        }
    }
}
