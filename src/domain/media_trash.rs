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

use serde_json::Value;

use super::{activity::Action, media_paths::UploadsPath};

/// The entity type of the entries about an item of the media trash: the
/// name of the media library's resource, under which the global trash lists
/// it (ADR 0111 §2).
pub const TRASH_ENTITY_TYPE: &str = "media";

/// The largest trash id: 2^53 - 1, the largest integer that a JavaScript
/// number holds exactly, so the admin reads every id as it was sent.
pub const MAX_TRASH_ID: i64 = (1 << 53) - 1;

/// The actions that move an item of the media library in or out of the
/// trash, in the order of its life: the latest of them about an id says
/// where the item is.
pub const TRASH_STEPS: [Action; 3] = [
    Action::MediaDelete,
    Action::MediaRestore,
    Action::MediaPurge,
];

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
    format!("{id}.purge")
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
