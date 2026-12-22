//! The pure rules of the media trash (ADR 0015 §5, "Delete", as ADR 0111
//! amends it; parity FILE-01, NEW-05).
//!
//! A deleted file or folder of the media library leaves `uploads/` for
//! `media.trash_dir`, where it waits under a name of its own: its **trash
//! id**, a positive integer that the activity log, the global trash and the
//! media library's „Lomtár” view name it by (ADR 0111 §2).
//!
//! - **The id is random** ([`trash_id`]), drawn by the caller from the
//!   operating system's source, below 2^53 so that the admin's JavaScript
//!   reads it exactly. A table of its own or a sequence would add a schema
//!   object for a number that only has to be unique among the items that
//!   wait in the trash at the same time, which the volume decides: the item
//!   is renamed to its id without replacing anything, and a taken one draws
//!   again. An id that an item had before, restored or purged since, may come
//!   again, since the log reads only the latest step about an id.
//! - **The trash name is the id**, in decimal ([`trash_name`]); an item that
//!   a purge takes out of reach first has [`purging_name`].
//! - **The log is the record** (ADR 0011 §8): each step of an item writes an
//!   entry about it, `media_delete`, `media_restore` or `media_purge`, with
//!   the entity type [`TRASH_ENTITY_TYPE`] and its id. An item is in the trash
//!   while its latest entry is the `media_delete`, whose details hold its
//!   former path and its size ([`trashed_path`]), and whose time and actor
//!   are the „Törölve” and „Törölte” of both trash views.
//!
//! The rules of the 30-day clean-up (ADR 0015 §5, ADR 0111;
//! `models::media_library::trash::clean_up`) are here too:
//!
//! - **What is due** ([`is_due`]): an item that has waited longer than
//!   [`KEPT_FOR`]. An item exactly that old waits for the next run.
//! - **What a name in the trash folder is** ([`TrashFile::parse`]): an item,
//!   an item that a purge took out of reach, or neither, which the clean-up
//!   never touches.
//! - **What becomes of a leftover** ([`leftover_step`]): of an item that no
//!   entry lists and of one that kept its purging name, by what the log says
//!   of its id and, where that is not enough, by how long it has been left
//!   alone ([`left_alone_since`]).

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;

use super::{activity::Action, history::RecordState, media_paths::UploadsPath, orphan_sweep};

/// The entity type of the entries about an item of the media trash: the
/// name of the media library's resource, under which the global trash lists
/// it (ADR 0111 §2).
pub const TRASH_ENTITY_TYPE: &str = "media";

/// The largest trash id: 2^53 - 1, the largest integer that a JavaScript
/// number holds exactly, so the admin reads every id as it was sent.
pub const MAX_TRASH_ID: i64 = (1 << 53) - 1;

/// What [`purging_name`] adds to an item's trash name.
const PURGING_SUFFIX: &str = ".purge";

/// The actions that move an item of the media library in or out of the
/// trash, in the order of its life: the latest of them about an id says
/// where the item is.
pub const TRASH_STEPS: [Action; 3] = [
    Action::MediaDelete,
    Action::MediaRestore,
    Action::MediaPurge,
];

/// How long the media trash keeps a deleted file or folder: 30 days (ADR 0015
/// §5), as a duration, whatever the clocks of Budapest did meanwhile.
pub const KEPT_FOR: TimeDelta = TimeDelta::days(30);

/// How long the clean-up leaves alone what a step of the trash may still be
/// working on: the 24 hours that the orphan sweep gives a young file, for the
/// same reason (`orphan_sweep::MIN_AGE`). A step renames its item first and
/// commits its entry after, so for a moment the volume and the log of a
/// healthy step look like those that a crash left.
pub const LEFTOVER_GRACE: TimeDelta = orphan_sweep::MIN_AGE;

/// The key of the transaction-level advisory lock under which the clean-up
/// writes the `media_purge` entry of an item that no entry lists: the two
/// `int4` of `pg_advisory_xact_lock(int4, int4)`, the first being the ASCII
/// bytes of `tras`, a class of its own beside
/// `dish_picker::INLINE_CREATE_LOCK_CLASS`.
///
/// Such an item keeps its purging name until its entry stands
/// ([`leftover_step`]), so two runs at once can both find it there, and no
/// rename decides between them. One lock for all of these items is enough:
/// they are rare, and it is held for one insert.
pub const UNLISTED_PURGE_LOCK: (i32, i32) = (i32::from_be_bytes(*b"tras"), 0);

/// How many items one run of the clean-up may settle: delete, clear, put
/// back or fail on. The rest waits for the next run, a day later, so that a
/// trash of any size keeps a run short. An item that a record still needs
/// does not count: it is due again on every run, and a thousand of them
/// would otherwise keep every later item from its turn.
pub const MAX_ITEMS_PER_RUN: usize = 1000;

/// The trash id that `random` gives: from 1 to [`MAX_TRASH_ID`].
///
/// - `random`: eight bytes from the operating system's random source.
#[must_use]
pub fn trash_id(random: [u8; 8]) -> i64 {
    // The low 53 bits, with 0 standing for the largest id, which they never
    // give otherwise: every id is equally likely.
    let low = i64::from_le_bytes(random) & MAX_TRASH_ID;
    if low == 0 { MAX_TRASH_ID } else { low }
}

/// Whether `id` can name an item of the media trash: from 1 to
/// [`MAX_TRASH_ID`]. Any other id names none, so a step answers it like one
/// that is not in the trash.
///
/// - `id`: an id from a request.
#[must_use]
pub const fn is_trash_id(id: i64) -> bool {
    id >= 1 && id <= MAX_TRASH_ID
}

/// The name of the item with the trash id `id` in `media.trash_dir`.
///
/// - `id`: the item's trash id.
#[must_use]
pub fn trash_name(id: i64) -> String {
    id.to_string()
}

/// The name that a purge gives the item with the trash id `id` before its
/// entry commits: a restore no longer finds it there, so of a purge and a
/// restore at the same time exactly one gets the item.
///
/// - `id`: the item's trash id.
#[must_use]
pub fn purging_name(id: i64) -> String {
    format!("{id}{PURGING_SUFFIX}")
}

/// What a name in `media.trash_dir` stands for, when backend3 gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrashFile {
    /// The item with this trash id ([`trash_name`]).
    Item(i64),
    /// The item with this trash id, out of a restore's reach
    /// ([`purging_name`]).
    Purging(i64),
}

impl TrashFile {
    /// Reads a name of the trash folder: exactly the names that
    /// [`trash_name`] and [`purging_name`] write, so that `7` is an item and
    /// `07`, `+7`, `7.pdf` or `7.purge.purge` is none. The clean-up deletes
    /// by these names, so nothing that merely looks like one counts.
    ///
    /// - `name`: the entry's name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let digits = name.strip_suffix(PURGING_SUFFIX).unwrap_or(name);
        let id = digits.parse().ok().filter(|id| is_trash_id(*id))?;
        [Self::Item(id), Self::Purging(id)]
            .into_iter()
            .find(|file| file.name() == name)
    }

    /// The trash id of the item.
    #[must_use]
    pub const fn id(self) -> i64 {
        match self {
            Self::Item(id) | Self::Purging(id) => id,
        }
    }

    /// The name in the trash folder.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Item(id) => trash_name(id),
            Self::Purging(id) => purging_name(id),
        }
    }
}

/// Whether an item has waited in the trash longer than [`KEPT_FOR`]: one
/// that is exactly that old has not.
///
/// - `since`: when it came to the trash.
/// - `now`: the instant of the run, from the app clock. An item from after
///   it, by a clock that was wrong, is not due.
#[must_use]
pub fn is_due(since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now.signed_duration_since(since) > KEPT_FOR
}

/// The instant before which an item must have come to the trash to be due
/// ([`is_due`]), for a query. The earliest instant there is, before which
/// nothing is, for a `now` too early to have one.
///
/// - `now`: the instant of the run, from the app clock.
#[must_use]
pub fn due_before(now: DateTime<Utc>) -> DateTime<Utc> {
    now.checked_sub_signed(KEPT_FOR)
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// Since when nothing has changed an entry of the volume: the later of its
/// two times, or `None` when one of them is no instant, so that its age
/// cannot be told. A rename sets the status-change time and keeps the
/// modification time, so this is at the earliest when a step of the trash
/// moved the entry, whatever the age of its content.
///
/// - `modified`: its modification time.
/// - `changed`: its status-change time.
#[must_use]
pub fn left_alone_since(
    modified: Option<DateTime<Utc>>,
    changed: Option<DateTime<Utc>>,
) -> Option<DateTime<Utc>> {
    Some(modified?.max(changed?))
}

/// Whether an entry has been left alone for [`LEFTOVER_GRACE`], so that no
/// step of the trash is still working on it. Not so for one whose age cannot
/// be told.
///
/// - `since`: [`left_alone_since`].
/// - `now`: the instant of the run, from the app clock.
#[must_use]
pub fn is_settled(since: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    since.is_some_and(|since| now.signed_duration_since(since) >= LEFTOVER_GRACE)
}

/// What the clean-up does with an item that it finds in the trash folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftoverStep {
    /// Nothing: the item is listed in the trash, and is due by the time of
    /// its `media_delete` entry, not by its own.
    Listed,
    /// Nothing yet: a step may be working on it, or it has not waited as
    /// long as a deleted file does, or the import has not run.
    Wait,
    /// Rename it back to its trash name: it is still listed there, and its
    /// purge stopped before its entry.
    PutBack,
    /// Remove it: its `media_purge` entry stands, and only the removal is
    /// missing.
    Remove,
    /// Delete it for good, with an entry: no entry lists it. Under its
    /// purging name already, from there on.
    Purge,
}

/// Decides what the clean-up does with an item in the trash folder
/// (ADR 0111 §2, "What a crash leaves", and its Follow-up work).
///
/// - `file`: what its name stands for.
/// - `state`: where the log says that the item is
///   (`RecordState::after` its last step): in the trash, deleted for good, or
///   live, which is also the state of an id that no entry names.
/// - `since`: [`left_alone_since`].
/// - `imported`: whether the activity log holds an `import` entry
///   (`models::activity_log::has_import_entry`).
/// - `now`: the instant of the run, from the app clock.
///
/// - **A purging name with its `media_purge` entry** has only its removal
///   left, which may be done at once and by two purges together, so it waits
///   for nothing: a failed removal is tried again by the very next run.
/// - **A purging name that the log lists** in the trash is that of a purge
///   that is under way or was cut off, and nothing tells which but its age.
///   After [`LEFTOVER_GRACE`] the rename is undone, as the purge itself would
///   have undone it, since an item is never removed without an entry.
/// - **A purging name that the log does not list** is one that the clean-up
///   itself gave to an item that was due by the next rule. Its purge is not
///   undone but taken up again, at once: [`UNLISTED_PURGE_LOCK`] keeps two
///   runs from writing two entries.
/// - **A trash name that the log does not list** waits [`KEPT_FOR`] from its
///   move, like every deleted file. Its delete or its restore was cut off or
///   failed, so it may be a file that somebody misses, and no view shows it.
/// - **Neither goes before the cut-over import**, whatever its age, for two
///   reasons.
///   Its entry would be the first of a new database, and the import refuses a
///   database whose activity log holds one (`AGENTS.md`, "The pre-import
///   invariant"). And beside a database that was only just made, every item
///   of the volume looks unlisted, and no record that needs one is there yet
///   to say so. The other steps need no guard: a listed item has an entry
///   already, and the rename back writes none.
#[must_use]
pub fn leftover_step(
    file: TrashFile,
    state: RecordState,
    since: Option<DateTime<Utc>>,
    imported: bool,
    now: DateTime<Utc>,
) -> LeftoverStep {
    match (file, state) {
        (TrashFile::Item(_), RecordState::Trashed) => LeftoverStep::Listed,
        (TrashFile::Purging(_), RecordState::Purged) => LeftoverStep::Remove,
        (TrashFile::Purging(_), RecordState::Trashed) if is_settled(since, now) => {
            LeftoverStep::PutBack
        }
        (TrashFile::Purging(_), RecordState::Live) if imported => LeftoverStep::Purge,
        (TrashFile::Item(_), RecordState::Live | RecordState::Purged)
            if imported && since.is_some_and(|since| is_due(since, now)) =>
        {
            LeftoverStep::Purge
        }
        _ => LeftoverStep::Wait,
    }
}

/// Where an item of the trash was in the media library, and its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedPath {
    /// Its former path, below `uploads/`, byte for byte as it was.
    pub path: UploadsPath,
    /// A file's size in bytes; `None` for a folder.
    pub size: Option<u64>,
}

/// Reads the former path and the size of a trashed item from the `details`
/// of its `media_delete` entry, as `activity::media_details` wrote them:
/// `old_path` is the former path and `size` the size, `null` for a folder.
///
/// - `action`: the entry's action.
/// - `details`: its stored `details`.
///
/// Returns `None` for an entry of any other action, and for details that
/// hold no path of the library (never so for an entry that backend3 wrote).
#[must_use]
pub fn trashed_path(action: Action, details: Option<&Value>) -> Option<TrashedPath> {
    if action != Action::MediaDelete {
        return None;
    }
    let details = details?;
    let path = UploadsPath::parse(details.get("old_path")?.as_str()?).ok()?;
    let size = match details.get("size")? {
        Value::Null => None,
        size => Some(size.as_u64()?),
    };
    Some(TrashedPath { path, size })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::domain::activity::media_details;

    #[test]
    fn an_id_is_positive_and_fits_a_javascript_number() {
        assert_eq!(trash_id([0; 8]), MAX_TRASH_ID);
        assert_eq!(trash_id([1, 0, 0, 0, 0, 0, 0, 0]), 1);
        assert_eq!(trash_id([0xff; 8]), MAX_TRASH_ID);
        // The bits above the 53rd are dropped.
        assert_eq!(trash_id([0, 0, 0, 0, 0, 0, 0x20, 0x80]), MAX_TRASH_ID);
        assert_eq!(MAX_TRASH_ID, 9_007_199_254_740_991);
        for (id, named) in [
            (0, false),
            (-1, false),
            (1, true),
            (MAX_TRASH_ID, true),
            (MAX_TRASH_ID + 1, false),
            (i64::MAX, false),
            (i64::MIN, false),
        ] {
            assert_eq!(is_trash_id(id), named, "{id}");
        }
    }

    #[test]
    fn an_item_is_named_by_its_id() {
        assert_eq!(trash_name(42), "42");
        assert_eq!(purging_name(42), "42.purge");
        assert_eq!(trash_name(MAX_TRASH_ID), "9007199254740991");
    }

    #[test]
    fn a_delete_entry_gives_the_former_path_and_the_size() {
        let file = Value::Object(media_details(Some("uploads/a b.pdf"), None, Some(12)));
        let folder = Value::Object(media_details(Some("uploads/docs"), None, None));
        assert_eq!(
            trashed_path(Action::MediaDelete, Some(&file)),
            Some(TrashedPath {
                path: UploadsPath::parse("uploads/a b.pdf").expect("a path"),
                size: Some(12),
            })
        );
        assert_eq!(
            trashed_path(Action::MediaDelete, Some(&folder)),
            Some(TrashedPath {
                path: UploadsPath::parse("uploads/docs").expect("a path"),
                size: None,
            })
        );
        for action in Action::ALL
            .iter()
            .filter(|action| **action != Action::MediaDelete)
        {
            assert_eq!(trashed_path(*action, Some(&file)), None, "{action:?}");
        }
        for details in [
            None,
            Some(json!({"old_path": null, "new_path": "uploads/a.pdf", "size": 1})),
            Some(json!({"old_path": "posts_images/a.jpg", "new_path": null, "size": 1})),
            Some(json!({"old_path": "uploads/../a.pdf", "new_path": null, "size": 1})),
            Some(json!({"old_path": "uploads/a.pdf", "new_path": null, "size": -1})),
            Some(json!({"old_path": "uploads/a.pdf", "new_path": null})),
            Some(json!({"old_path": 3, "size": 1})),
        ] {
            assert_eq!(
                trashed_path(Action::MediaDelete, details.as_ref()),
                None,
                "{details:?}"
            );
        }
    }

    #[test]
    fn the_steps_are_the_media_trash_actions() {
        assert_eq!(
            TRASH_STEPS.map(Action::as_str),
            ["media_delete", "media_restore", "media_purge"]
        );
    }

    /// The instant of every run in these tests.
    fn now() -> DateTime<Utc> {
        "2026-12-22T03:00:00Z".parse().expect("RFC 3339")
    }

    #[test]
    fn only_the_names_that_backend3_gives_are_items() {
        for (name, file) in [
            ("1", TrashFile::Item(1)),
            ("42", TrashFile::Item(42)),
            ("9007199254740991", TrashFile::Item(MAX_TRASH_ID)),
            ("42.purge", TrashFile::Purging(42)),
        ] {
            assert_eq!(TrashFile::parse(name), Some(file), "{name}");
            assert_eq!(file.name(), name);
        }
        for name in [
            "",
            ".purge",
            "0",
            "0.purge",
            "-1",
            "+7",
            "07",
            "07.purge",
            " 7",
            "7 ",
            "7.pdf",
            "7.PURGE",
            "7.purge.purge",
            "7.purge ",
            "9007199254740992",
            "99999999999999999999",
            "٧",
            "lost+found",
            ".nfs000000000000a1b200000001",
            "../7",
        ] {
            assert_eq!(TrashFile::parse(name), None, "{name:?}");
        }
    }

    #[test]
    fn an_item_is_due_only_once_it_is_older_than_thirty_days() {
        assert_eq!(KEPT_FOR, TimeDelta::hours(30 * 24));
        let least = TimeDelta::nanoseconds(1);
        for (age, due) in [
            (TimeDelta::zero(), false),
            (KEPT_FOR - least, false),
            (KEPT_FOR, false),
            (KEPT_FOR + least, true),
            (KEPT_FOR * 12, true),
            // Deleted after "now", by a clock that was wrong.
            (-KEPT_FOR * 2, false),
        ] {
            assert_eq!(is_due(now() - age, now()), due, "{age}");
        }
        assert_eq!(
            due_before(now()),
            "2026-11-22T03:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("RFC 3339")
        );
        assert_eq!(
            due_before(DateTime::<Utc>::MIN_UTC),
            DateTime::<Utc>::MIN_UTC
        );
    }

    /// Two locks of one key would make the clean-up wait for a dish.
    #[test]
    fn the_lock_of_an_unlisted_purge_is_its_own() {
        let (class, _) = UNLISTED_PURGE_LOCK;
        assert_eq!(class.to_be_bytes(), *b"tras");
        assert_ne!(class, crate::domain::dish_picker::INLINE_CREATE_LOCK_CLASS);
    }

    #[test]
    fn an_entry_is_settled_a_day_after_the_later_of_its_times() {
        assert_eq!(LEFTOVER_GRACE, TimeDelta::hours(24));
        let (old, new) = (now() - LEFTOVER_GRACE * 9, now() - LEFTOVER_GRACE);
        assert_eq!(left_alone_since(Some(old), Some(new)), Some(new));
        assert_eq!(left_alone_since(Some(new), Some(old)), Some(new));
        for unknown in [(None, Some(old)), (Some(old), None), (None, None)] {
            assert_eq!(left_alone_since(unknown.0, unknown.1), None);
        }
        let least = TimeDelta::nanoseconds(1);
        assert!(is_settled(Some(new), now()));
        assert!(!is_settled(Some(new + least), now()));
        assert!(!is_settled(Some(now() + LEFTOVER_GRACE), now()));
        assert!(!is_settled(None, now()));
    }

    /// The whole table of [`leftover_step`], at the instants around which
    /// its answers change.
    #[test]
    fn a_leftover_is_settled_by_the_log_and_by_its_age() {
        use LeftoverStep::{Listed, Purge, PutBack, Remove, Wait};
        use RecordState::{Live, Purged, Trashed};
        let least = TimeDelta::nanoseconds(1);
        let ages = [
            Some(TimeDelta::zero()),
            Some(LEFTOVER_GRACE - least),
            Some(LEFTOVER_GRACE),
            Some(KEPT_FOR),
            Some(KEPT_FOR + least),
            // Its age cannot be told.
            None,
        ];
        let (item, purging) = (TrashFile::Item(7), TrashFile::Purging(7));
        for (file, state, steps) in [
            (item, Trashed, [Listed; 6]),
            (item, Live, [Wait, Wait, Wait, Wait, Purge, Wait]),
            (item, Purged, [Wait, Wait, Wait, Wait, Purge, Wait]),
            (
                purging,
                Trashed,
                [Wait, Wait, PutBack, PutBack, PutBack, Wait],
            ),
            // Whatever their age, so that a run that follows a failed one at
            // once takes them up.
            (purging, Live, [Purge; 6]),
            (purging, Purged, [Remove; 6]),
        ] {
            for (age, step) in ages.into_iter().zip(steps) {
                let since = age.map(|age| now() - age);
                assert_eq!(
                    leftover_step(file, state, since, true, now()),
                    step,
                    "{file:?} {state:?} {age:?}"
                );
                // Before the import, only the new entry of an unlisted item
                // has to wait.
                let before_import = if step == Purge { Wait } else { step };
                assert_eq!(
                    leftover_step(file, state, since, false, now()),
                    before_import,
                    "{file:?} {state:?} {age:?}, before the import"
                );
            }
        }
    }

    proptest! {
        #[test]
        fn a_trash_file_reads_back_from_its_name(random in any::<[u8; 8]>()) {
            let id = trash_id(random);
            for file in [TrashFile::Item(id), TrashFile::Purging(id)] {
                prop_assert_eq!(TrashFile::parse(&file.name()), Some(file));
                prop_assert_eq!(file.id(), id);
            }
        }

        #[test]
        fn a_name_that_reads_as_a_trash_file_is_its_name(
            name in "[+ 0-9]{0,18}(\\.purge|\\.pdf|\\.)?|\\PC{0,12}",
        ) {
            if let Some(file) = TrashFile::parse(&name) {
                prop_assert!(is_trash_id(file.id()));
                prop_assert_eq!(file.name(), name);
            }
        }

        /// The query's bound and the rule are one, on whole microseconds,
        /// which is what PostgreSQL stores.
        #[test]
        fn the_bound_of_the_query_is_the_rule(age in -100_000_000_000_i64..10_000_000_000_000) {
            let since = now() - TimeDelta::microseconds(age);
            prop_assert_eq!(since < due_before(now()), is_due(since, now()));
        }

        /// Nothing without its entry is removed, nothing gets an entry before
        /// the import, a listed item is only ever put back, once no step can
        /// be working on it, and no item goes from its trash name before its
        /// 30 days.
        #[test]
        fn a_leftover_goes_only_by_its_entry_or_its_age(
            age in proptest::option::of(-10_000_i64..10_000),
            state in prop::sample::select(
                vec![RecordState::Live, RecordState::Trashed, RecordState::Purged],
            ),
            purging in any::<bool>(),
            imported in any::<bool>(),
        ) {
            let since = age.map(|hours| now() - TimeDelta::hours(hours));
            let file = if purging { TrashFile::Purging(7) } else { TrashFile::Item(7) };
            let step = leftover_step(file, state, since, imported, now());
            prop_assert_eq!(
                step == LeftoverStep::Remove,
                purging && state == RecordState::Purged
            );
            prop_assert_eq!(
                step == LeftoverStep::PutBack,
                purging && state == RecordState::Trashed && is_settled(since, now())
            );
            if step == LeftoverStep::Purge {
                prop_assert!(imported && state != RecordState::Trashed);
                prop_assert!(purging || since.is_some_and(|since| is_due(since, now())));
            }
        }
    }

    proptest! {
        #[test]
        fn every_draw_names_an_item(random in any::<[u8; 8]>()) {
            let id = trash_id(random);
            prop_assert!(is_trash_id(id));
            prop_assert_eq!(trash_name(id).parse::<i64>(), Ok(id));
            prop_assert!(purging_name(id).starts_with(&trash_name(id)));
            prop_assert_ne!(purging_name(id), trash_name(id));
        }

        #[test]
        fn only_ids_from_one_to_the_limit_name_an_item(id in any::<i64>()) {
            prop_assert_eq!(is_trash_id(id), (1..=MAX_TRASH_ID).contains(&id));
        }

        #[test]
        fn a_written_delete_entry_reads_back(
            path in "uploads(/[a-zA-Z0-9 éő()]{1,12}){1,3}",
            size in proptest::option::of(any::<u64>()),
        ) {
            let Ok(checked) = UploadsPath::parse(&path) else {
                return Ok(());
            };
            let details = Value::Object(media_details(Some(&path), None, size));
            prop_assert_eq!(
                trashed_path(Action::MediaDelete, Some(&details)),
                Some(TrashedPath { path: checked, size })
            );
        }
    }
}
