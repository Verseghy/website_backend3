//! The pure parts of a record's history, „Előzmények”, and of the activity log
//! of all records, „Tevékenységnapló” (parity NEW-06, NEW-07; ADR 0011 §4, §5,
//! §8): what their lists accept, the number in a revision's path, who to show
//! as a revision's author, a snapshot's fields in the order an editor knows
//! them, a stored instant as the Budapest wall time that the editor typed
//! ([`wall_time_value`]), the legacy body that the raw download of an
//! `import_original` revision holds and the name of its file
//! ([`original_body`], [`raw_file_name`]), where the record of an entry is
//! now, and the named parents of a menu item's move to another parent
//! ([`parent_change`]).
//!
//! The revisions themselves are `super::revision`'s and the activity entries
//! `super::activity`'s; this module only prepares them for the screens. The
//! reads are in `models::history`, the routes in `controllers::admin::history`
//! and `controllers::admin::activity`.

use std::collections::BTreeMap;

use chrono::DateTime;
use serde_json::Value;

use super::{
    activity::{Action, Actor, CHANGED_FIELDS_KEY},
    budapest, date_text,
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    menu::MovedParents,
    revision::{Reason, RevisionSnapshot, SnapshotObject},
    v1_params,
};

/// What the revision list of one record accepts (the shared admin list
/// contract, [`super::list_query`]): paging, newest first by default. It has
/// no filter. `id` is there because the contract asks every spec for it.
pub const REVISIONS: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::plain("revision_no", "revision_no"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "revision_no",
    default_direction: Direction::Desc,
    filters: &[],
};

/// What the list of one record's activity entries accepts, as [`REVISIONS`]
/// does: paging, newest first by default, no filter.
pub const ACTIVITY: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::plain("occurred_at", "occurred_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "occurred_at",
    default_direction: Direction::Desc,
    filters: &[],
};

/// What the activity log of all records accepts: as [`ACTIVITY`], with the
/// filters of ADR 0011 §8 (who, what type of record, what was done, and the
/// first and the last day), and the id of one record, which means something
/// only beside its type. It has no search.
pub const LOG: ListSpec = ListSpec {
    filters: &[
        FilterKey::actor("actor"),
        FilterKey::type_name("entity_type", "entity_type"),
        FilterKey::ids("entity_id", "entity_id"),
        FilterKey::action("action", "action"),
        FilterKey::from_day("occurred_from", "occurred_at"),
        FilterKey::through_day("occurred_until", "occurred_at"),
    ],
    ..ACTIVITY
};

/// Where the record of an activity entry is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecordState {
    /// On its own list.
    Live,
    /// In the trash.
    Trashed,
    /// Deleted for good: only the entries about it are left.
    Purged,
}

impl RecordState {
    /// The actions that move a record in or out of the trash: every one is
    /// logged (ADR 0011 §5), so the last of them says where the record is.
    /// An item of the media trash is a record of its own, named by its trash
    /// id, with the media library's three steps (ADR 0111 §2).
    pub const STEPS: [Action; 6] = [
        Action::Delete,
        Action::Restore,
        Action::Purge,
        Action::MediaDelete,
        Action::MediaRestore,
        Action::MediaPurge,
    ];

    /// The state after a record's last step.
    ///
    /// - `last_step`: the last of [`RecordState::STEPS`] about the record, or
    ///   `None` when there is none.
    #[must_use]
    pub const fn after(last_step: Option<Action>) -> Self {
        match last_step {
            Some(Action::Delete | Action::MediaDelete) => Self::Trashed,
            Some(Action::Purge | Action::MediaPurge) => Self::Purged,
            _ => Self::Live,
        }
    }
}

/// The revision number in a path, or `None` when it can name no revision.
///
/// - `raw`: the path segment as axum decoded it. It follows the rule of a
///   path id ([`v1_params::id`]) and fits the `integer` column.
#[must_use]
pub fn revision_no(raw: &str) -> Option<i32> {
    v1_params::id(raw)
        .ok()
        .and_then(|number| i32::try_from(number).ok())
}

/// Who wrote a revision. A revision stores only `created_by` (ADR 0011 §4),
/// which is NULL for the system and for the importer; its reason tells the
/// two apart, because only the importer writes the import reasons.
///
/// - `reason`: the revision's reason.
/// - `created_by`: its stored account id.
#[must_use]
pub const fn revision_actor(reason: Reason, created_by: Option<i64>) -> Actor {
    match created_by {
        Some(id) => Actor::User(id),
        None if reason.is_import() => Actor::Import,
        None => Actor::System,
    }
}

/// Who acted, as the history shows it: never more of an account than its
/// name and whether it is still in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShownActor {
    /// An account.
    User {
        /// Its name, also after it was deactivated or moved to the trash
        /// (ADR 0006 §7); an anonymised account's name says that it was
        /// deleted.
        name: String,
        /// Whether the account is active and not in the trash.
        active: bool,
    },
    /// backend3 itself.
    System,
    /// The legacy importer.
    Import,
}

/// A menu item that an activity entry names as a parent, as the history shows
/// it (ADR 0098).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownParent {
    /// The item's id, as the entry stores it.
    pub id: i64,
    /// The last name stored for it: the row's, live or in the trash, or, once
    /// the item is deleted for good, the label of the newest labelled entry
    /// about it, as the log goes on naming a purged record (ADR 0011 §5);
    /// `None` when neither holds one.
    pub name: Option<String>,
}

/// Where a menu item's move to another parent took it, as the history shows
/// it: each parent named, `None` for the top level (ADR 0090 §2, ADR 0098).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentChange {
    /// The parent that the item left.
    pub old_parent: Option<ShownParent>,
    /// The parent that the item joined.
    pub new_parent: Option<ShownParent>,
}

/// The parents of a move, each with its name.
///
/// - `moved`: the parents that the entry stores
///   ([`super::menu::moved_parents`]).
/// - `names`: the last stored name of each parent that has one, by its id.
///   An id that it lacks is shown without a name.
#[must_use]
pub fn parent_change(moved: MovedParents, names: &BTreeMap<i64, String>) -> ParentChange {
    let shown = |parent: Option<i64>| {
        parent.map(|id| ShownParent {
            id,
            name: names.get(&id).cloned(),
        })
    };
    ParentChange {
        old_parent: shown(moved.old_parent),
        new_parent: shown(moved.new_parent),
    }
}

/// The field names that an activity entry says were changed, in their stored
/// order.
///
/// - `details`: the entry's stored `details`.
///
/// Empty for an entry without the list. Nothing else of `details` is read,
/// so nothing else of it can reach the panel.
#[must_use]
pub fn changed_fields(details: Option<&Value>) -> Vec<String> {
    details
        .and_then(|details| details.get(CHANGED_FIELDS_KEY))
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A snapshot's fields in the order that `S` declares them
/// ([`RevisionSnapshot::FIELDS`]), the order of the edit form, which `jsonb`
/// does not keep.
///
/// - `snapshot`: the snapshot, in the shape of `S`
///   (`super::revision::comparable_snapshot`).
///
/// The list is the allow-list that the snapshot was written under. Only a
/// snapshot of a newer release, which this one was rolled back from, can hold
/// another field or lack one: such a field is left out, so nothing that this
/// release has not listed is ever sent.
///
/// The rich-text fields ([`RevisionSnapshot::RICH_TEXT_FIELDS`]) come apart
/// from the others, as [`OrderedField::RichText`], with their stored HTML:
/// the panel may show only the server's sanitised display copy of them
/// (ADR 0011 §4; `docs/design/editor.md` §12.3), which the caller makes in
/// their place (`models::content_serve::ContentServing::display_copy`), so
/// the panel never gets the stored bytes. Only the raw download of an
/// `import_original` revision has them, as a file ([`original_body`]).
///
/// # Errors
///
/// [`RichTextValueError`] for a rich-text field that is neither text nor
/// `null`, which no write path stores: a defect in the revision.
pub fn ordered_fields<S: RevisionSnapshot>(
    mut snapshot: SnapshotObject,
) -> Result<Vec<OrderedField>, RichTextValueError> {
    S::FIELDS
        .iter()
        .filter_map(|&name| snapshot.remove(name).map(|value| (name, value)))
        .map(|(name, value)| {
            if !S::RICH_TEXT_FIELDS.contains(&name) {
                return Ok(OrderedField::Plain { name, value });
            }
            let stored = match value {
                Value::Null => None,
                Value::String(html) => Some(html),
                _ => return Err(RichTextValueError { field: name }),
            };
            Ok(OrderedField::RichText { name, stored })
        })
        .collect()
}

/// A field of a snapshot, as [`ordered_fields`] prepares it for the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderedField {
    /// A field that the panel compares and a revert loads as it is stored,
    /// once the caller has put an image or a wall time into the record
    /// route's form.
    Plain {
        /// The field's name, one of the snapshot type's `FIELDS`.
        name: &'static str,
        /// Its value in the snapshot type's current shape.
        value: Value,
    },
    /// A rich-text field ([`RevisionSnapshot::RICH_TEXT_FIELDS`]) with its
    /// stored HTML, which is never sent: the history sends its display copy.
    RichText {
        /// The field's name, one of the snapshot type's `RICH_TEXT_FIELDS`.
        name: &'static str,
        /// The stored HTML; `None` for `null`.
        stored: Option<String>,
    },
}

/// Why a rich-text field of a snapshot has no display copy: its value is
/// neither text nor `null`. A defect in the stored revision, never in a
/// request, so the history answers it as a server error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the revision's {field} is a rich-text field, but its value is neither null nor text")]
pub struct RichTextValueError {
    /// The field, as the snapshot type names it.
    pub field: &'static str,
}

/// The one rich-text field of a snapshot type, whose stored text the raw
/// download of an `import_original` revision holds (editor.md §12.3).
///
/// - `rich_text_fields`: the type's [`RevisionSnapshot::RICH_TEXT_FIELDS`].
///
/// The download is one body, byte for byte as it is stored. Two bodies in one
/// file would need something between them that nobody stored, and a reader
/// could not tell it from the bodies. So a type with several rich-text
/// fields has no raw route until the route's path names the field, and one
/// without any has nothing to download.
///
/// # Panics
///
/// For any other number of fields than one. [`original_body`] calls it in a
/// constant, so a raw route of such a type does not compile.
#[must_use]
pub const fn raw_field(rich_text_fields: &'static [&'static str]) -> &'static str {
    match rich_text_fields {
        [field] => field,
        _ => panic!("the raw download holds one body, so its type needs one rich-text field"),
    }
}

/// The body of an `import_original` revision as it is stored, for the raw
/// download (editor.md §12.3): the legacy text, which no sanitiser has seen.
/// It may leave the server only as a file, never as HTML.
///
/// - `snapshot`: the revision's snapshot, in the shape of `S`
///   (`super::revision::comparable_snapshot`). That its revision is an
///   `import_original` one is the caller's to check.
///
/// `None` for a snapshot without a body: `null`, or no such field.
///
/// # Errors
///
/// [`RichTextValueError`] for a body that is neither text nor `null`, as
/// [`ordered_fields`] reports it.
pub fn original_body<S: RevisionSnapshot>(
    mut snapshot: SnapshotObject,
) -> Result<Option<String>, RichTextValueError> {
    let field = const { raw_field(S::RICH_TEXT_FIELDS) };
    match snapshot.remove(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(stored)) => Ok(Some(stored)),
        Some(_) => Err(RichTextValueError { field }),
    }
}

/// The name of the file that the raw download of an `import_original`
/// revision is saved as, such as `posts-12-revision-1.txt`.
///
/// - `entity_type`: the record's table, [`RevisionSnapshot::ENTITY_TYPE`],
///   which `super::revision::check_snapshot_type` holds to lower-case ASCII
///   letters, digits and underscores.
/// - `entity_id`: the record's id.
/// - `revision_no`: the revision's number.
///
/// So the name is plain ASCII, without a character that a header, a file
/// system or a shell reads as anything else, and it ends in `.txt`, so that
/// no program opens the legacy HTML as a page.
#[must_use]
pub fn raw_file_name(entity_type: &str, entity_id: i64, revision_no: i32) -> String {
    format!("{entity_type}-{entity_id}-revision-{revision_no}.txt")
}

/// Why a snapshot field that [`RevisionSnapshot::WALL_TIME_FIELDS`] names
/// cannot go out as a wall time. A defect in the stored revision, never in a
/// request, so the history answers it as a server error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the revision's {field} is neither null nor an RFC 3339 instant with a Europe/Budapest wall \
     time of whole seconds in the years 0001 to 9999"
)]
pub struct WallTimeValueError {
    /// The field, as the snapshot type names it.
    pub field: &'static str,
}

/// A snapshot field that holds an instant ([`RevisionSnapshot::WALL_TIME_FIELDS`]),
/// as the record's own route sends it: the Europe/Budapest wall time
/// `YYYY-MM-DD HH:MM:SS` (ADR 0010, "Wire formats"; `dtos::shared::EventWallTime`).
///
/// - `field`: the field's name, for the error.
/// - `value`: the field's value as the snapshot stores it, the RFC 3339 text
///   that serde writes for an instant, such as `2026-09-28T06:00:00Z`.
///
/// The panel compares the record with its revisions, and a revert loads a
/// revision into the form, whose input holds the wall time: so the history
/// sends what the record route sends. Both instants of the repeated autumn
/// hour show the same wall time, as they do there. `null` stays `null`.
///
/// # Errors
///
/// [`WallTimeValueError`] for a value that is neither `null` nor such a
/// text, and for an instant whose wall time the form cannot write (a
/// fraction of a second, which no write path stores, or a year outside 0001
/// to 9999): reported, never rounded, as `EventWallTime::from_instant`
/// reports it.
pub fn wall_time_value(field: &'static str, value: &Value) -> Result<Value, WallTimeValueError> {
    let refused = WallTimeValueError { field };
    let text = match value {
        Value::Null => return Ok(Value::Null),
        Value::String(text) => text,
        _ => return Err(refused),
    };
    let instant = DateTime::parse_from_rfc3339(text)
        .map_err(|_| refused)?
        .to_utc();
    budapest::instant_to_wall(instant)
        .ok()
        .and_then(|wall| date_text::check_wall_time(wall).ok())
        .map(|wall| Value::String(date_text::format_wall_time(wall)))
        .ok_or(refused)
}

/// The ids that a snapshot field holds ([`super::revision::Reference`]): one
/// id, `null` or a list of ids, in the stored order.
///
/// - `value`: the field's value.
///
/// A value of another shape, which only a newer release can have written,
/// holds none.
#[must_use]
pub fn reference_ids(value: &Value) -> Vec<i64> {
    match value {
        Value::Array(ids) => ids.iter().filter_map(Value::as_i64).collect(),
        id => id.as_i64().into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::*;
    use crate::domain::{
        activity::changed_fields_details,
        revision::{Reference, check_snapshot_type},
    };

    /// A snapshot type whose fields are not in alphabetical order.
    #[derive(Serialize, Deserialize)]
    struct Note {
        title: String,
        body: Option<String>,
        label_ids: Vec<i64>,
    }

    impl RevisionSnapshot for Note {
        const ENTITY_TYPE: &'static str = "notes";
        const SCHEMA_VERSION: i32 = 1;
        const FIELDS: &'static [&'static str] = &["title", "body", "label_ids"];
        const REFERENCES: &'static [Reference] = &[Reference {
            field: "label_ids",
            table: "labels",
        }];
    }

    /// A snapshot type with rich text between its plain fields.
    #[derive(Serialize, Deserialize)]
    struct Article {
        title: String,
        content: String,
        color: String,
    }

    impl RevisionSnapshot for Article {
        const ENTITY_TYPE: &'static str = "articles";
        const SCHEMA_VERSION: i32 = 1;
        const FIELDS: &'static [&'static str] = &["title", "content", "color"];
        const RICH_TEXT_FIELDS: &'static [&'static str] = &["content"];
    }

    /// The object of a JSON literal.
    fn object(value: Value) -> SnapshotObject {
        match value {
            Value::Object(object) => object,
            other => panic!("not an object: {other}"),
        }
    }

    #[test]
    fn the_raw_download_holds_the_one_rich_text_field_as_it_is_stored() {
        assert_eq!(raw_field(Article::RICH_TEXT_FIELDS), "content");
        // What a sanitiser would change, and what looks like a mistake and
        // is legal text: the download changes none of it.
        for stored in [
            "",
            "<center>Ünnepség</center><script>alert(1)</script>",
            "\u{feff}egy\r\nkettő\rhárom\n\u{fffd}\u{1}\u{2028} &nbsp;&#0;\u{1f600}",
        ] {
            let snapshot = object(json!({"title": "Hír", "content": stored, "color": "#123456"}));
            assert_eq!(
                original_body::<Article>(snapshot),
                Ok(Some(stored.to_owned())),
                "{stored:?}"
            );
        }
    }

    #[test]
    fn a_snapshot_without_a_body_has_nothing_to_download() {
        for snapshot in [
            json!({"title": "Hír", "content": null}),
            json!({"title": "Hír"}),
        ] {
            assert_eq!(original_body::<Article>(object(snapshot)), Ok(None));
        }
        assert_eq!(
            original_body::<Article>(object(json!({"content": 5}))),
            Err(RichTextValueError { field: "content" })
        );
    }

    #[test]
    #[should_panic(expected = "the raw download holds one body")]
    fn a_type_with_two_rich_text_fields_has_no_raw_download() {
        let _ = raw_field(&["content", "body"]);
    }

    #[test]
    #[should_panic(expected = "the raw download holds one body")]
    fn a_type_without_rich_text_has_no_raw_download() {
        let _ = raw_field(Note::RICH_TEXT_FIELDS);
    }

    #[test]
    fn the_raw_download_s_file_is_named_after_the_revision() {
        assert_eq!(raw_file_name("posts", 12, 1), "posts-12-revision-1.txt");
        assert_eq!(raw_file_name("pages", 3, 20), "pages-3-revision-20.txt");
    }

    #[test]
    fn both_lists_meet_the_list_contract_and_start_with_the_newest() {
        for spec in [REVISIONS, ACTIVITY] {
            assert_eq!(spec.problems(), Vec::<String>::new());
            assert_eq!(spec.default_direction, Direction::Desc);
            assert_eq!(spec.filters, []);
        }
    }

    #[test]
    fn the_log_takes_the_filters_of_its_screen_and_has_no_search() {
        assert_eq!(LOG.problems(), Vec::<String>::new());
        assert_eq!(LOG.sort_keys, ACTIVITY.sort_keys);
        assert_eq!(
            (LOG.default_sort, LOG.default_direction),
            ("occurred_at", Direction::Desc)
        );
        let params: Vec<_> = LOG.filters.iter().map(|key| key.param).collect();
        assert_eq!(
            params,
            [
                "actor",
                "entity_type",
                "entity_id",
                "action",
                "occurred_from",
                "occurred_until"
            ]
        );
    }

    #[test]
    fn the_last_step_of_the_trash_says_where_a_record_is() {
        assert_eq!(RecordState::after(None), RecordState::Live);
        for action in Action::ALL {
            let expected = match action {
                Action::Delete | Action::MediaDelete => RecordState::Trashed,
                Action::Purge | Action::MediaPurge => RecordState::Purged,
                _ => RecordState::Live,
            };
            assert_eq!(RecordState::after(Some(*action)), expected, "{action:?}");
        }
        assert_eq!(
            RecordState::STEPS,
            [
                Action::Delete,
                Action::Restore,
                Action::Purge,
                Action::MediaDelete,
                Action::MediaRestore,
                Action::MediaPurge
            ]
        );
    }

    #[test]
    fn a_path_names_a_revision_by_a_positive_integer() {
        for (raw, expected) in [
            ("1", Some(1)),
            ("07", Some(7)),
            ("2147483647", Some(i32::MAX)),
            ("2147483648", None),
            ("0", None),
            ("-1", None),
            ("+1", None),
            ("1.0", None),
            ("", None),
            ("raw", None),
        ] {
            assert_eq!(revision_no(raw), expected, "{raw:?}");
        }
    }

    #[test]
    fn a_revision_without_an_account_is_the_importers_only_for_an_import() {
        for reason in Reason::ALL {
            assert_eq!(revision_actor(reason, Some(4)), Actor::User(4), "{reason}");
            let expected = if matches!(reason, Reason::Import | Reason::ImportOriginal) {
                Actor::Import
            } else {
                Actor::System
            };
            assert_eq!(revision_actor(reason, None), expected, "{reason}");
        }
    }

    #[test]
    fn details_without_a_list_of_names_name_no_field() {
        for details in [
            None,
            Some(json!(null)),
            Some(json!({})),
            Some(json!({"source_page_id": 3})),
            Some(json!({"changed_fields": "name"})),
            Some(json!(["name"])),
        ] {
            assert_eq!(
                changed_fields(details.as_ref()),
                Vec::<String>::new(),
                "{details:?}"
            );
        }
        // Only the names are read.
        let details = json!({"changed_fields": ["name", 3, null, "color"], "note": "x"});
        assert_eq!(changed_fields(Some(&details)), ["name", "color"]);
    }

    #[test]
    fn a_moves_parents_are_named_and_the_top_level_is_none() {
        let names = BTreeMap::from([(4, "Rólunk".to_owned()), (7, "Hírek".to_owned())]);
        let shown = |id: i64, name: Option<&str>| ShownParent {
            id,
            name: name.map(str::to_owned),
        };
        let moved = |old_parent, new_parent| MovedParents {
            old_parent,
            new_parent,
        };
        // Out of a menücsoport onto the top level, and back.
        assert_eq!(
            parent_change(moved(Some(4), None), &names),
            ParentChange {
                old_parent: Some(shown(4, Some("Rólunk"))),
                new_parent: None,
            }
        );
        assert_eq!(
            parent_change(moved(None, Some(4)), &names),
            ParentChange {
                old_parent: None,
                new_parent: Some(shown(4, Some("Rólunk"))),
            }
        );
        // From one to another; a parent that no name was found for keeps its
        // id.
        assert_eq!(
            parent_change(moved(Some(7), Some(9)), &names),
            ParentChange {
                old_parent: Some(shown(7, Some("Hírek"))),
                new_parent: Some(shown(9, None)),
            }
        );
    }

    /// A plain field of [`ordered_fields`].
    fn plain(name: &'static str, value: Value) -> OrderedField {
        OrderedField::Plain { name, value }
    }

    #[test]
    fn the_fields_come_in_the_declared_order_and_no_other_is_sent() {
        let snapshot = object(json!({
            "body": null, "label_ids": [2, 1], "title": "Ünnepség",
        }));
        assert_eq!(
            ordered_fields::<Note>(snapshot),
            Ok(vec![
                plain("title", json!("Ünnepség")),
                plain("body", Value::Null),
                plain("label_ids", json!([2, 1])),
            ])
        );
        // A newer release renamed `body`: neither name is sent.
        let newer = object(json!({"title": "Ünnepség", "content": "x", "label_ids": []}));
        assert_eq!(
            ordered_fields::<Note>(newer),
            Ok(vec![
                plain("title", json!("Ünnepség")),
                plain("label_ids", json!([])),
            ])
        );
    }

    #[test]
    fn stored_rich_text_comes_apart_from_the_plain_fields() {
        assert_eq!(check_snapshot_type::<Article>(), Ok(()));
        let snapshot = object(json!({
            "title": "Ünnepség", "content": "<script>alert(1)</script>", "color": "#123456",
        }));
        assert_eq!(
            ordered_fields::<Article>(snapshot),
            Ok(vec![
                plain("title", json!("Ünnepség")),
                OrderedField::RichText {
                    name: "content",
                    stored: Some("<script>alert(1)</script>".to_owned()),
                },
                plain("color", json!("#123456")),
            ])
        );
        let empty = object(json!({"title": "Ünnepség", "content": null, "color": "#123456"}));
        assert_eq!(
            ordered_fields::<Article>(empty).map(|fields| fields[1].clone()),
            Ok(OrderedField::RichText {
                name: "content",
                stored: None,
            })
        );
        // No write path stores another value there: a defect, named.
        for value in [
            json!(1),
            json!(["<p>a</p>"]),
            json!({"html": "<p>a</p>"}),
            json!(true),
        ] {
            let defect = object(json!({"title": "Ünnepség", "content": value, "color": "#123456"}));
            let error = ordered_fields::<Article>(defect).expect_err("not text");
            assert_eq!(error, RichTextValueError { field: "content" });
            assert!(error.to_string().contains("content"), "{error}");
        }
    }

    #[test]
    fn a_reference_holds_one_id_none_or_a_list() {
        for (value, expected) in [
            (json!(4), vec![4]),
            (json!(null), vec![]),
            (json!([]), vec![]),
            (json!([3, 1, 3]), vec![3, 1, 3]),
            // Shapes that no snapshot type of this release has.
            (json!("4"), vec![]),
            (json!({"id": 4}), vec![]),
            (json!([{"id": 4}, 5, 1.5]), vec![5]),
        ] {
            assert_eq!(reference_ids(&value), expected, "{value}");
        }
    }

    #[test]
    fn a_stored_instant_goes_out_as_its_budapest_wall_time() {
        for (stored, wall) in [
            ("2026-07-01T06:00:00Z", "2026-07-01 08:00:00"),
            ("2026-12-01T07:00:00Z", "2026-12-01 08:00:00"),
            // A whole-day event's end, and a legacy picker second.
            ("2026-12-31T22:59:00Z", "2026-12-31 23:59:00"),
            ("2026-09-01T06:00:52Z", "2026-09-01 08:00:52"),
            // Both instants of the repeated autumn hour.
            ("2026-10-25T00:30:00Z", "2026-10-25 02:30:00"),
            ("2026-10-25T01:30:00Z", "2026-10-25 02:30:00"),
            // An offset other than UTC's names the same instant.
            ("2026-07-01T08:00:00+02:00", "2026-07-01 08:00:00"),
        ] {
            assert_eq!(
                wall_time_value("starts_at", &json!(stored)),
                Ok(json!(wall)),
                "{stored}"
            );
        }
        assert_eq!(wall_time_value("ends_at", &Value::Null), Ok(Value::Null));
    }

    #[test]
    fn a_stored_value_that_is_no_whole_second_instant_is_refused() {
        let refused = Err(WallTimeValueError { field: "starts_at" });
        for stored in [
            json!("2026-07-01 08:00:00"),
            json!("2026-07-01T06:00:00.5Z"),
            json!("10000-01-01T00:00:00Z"),
            json!(""),
            json!(1_782_885_600),
            json!(true),
            json!(["2026-07-01T06:00:00Z"]),
            json!({"at": "2026-07-01T06:00:00Z"}),
        ] {
            assert_eq!(wall_time_value("starts_at", &stored), refused, "{stored}");
        }
        assert_eq!(
            WallTimeValueError { field: "ends_at" }.to_string(),
            "the revision's ends_at is neither null nor an RFC 3339 instant with a \
             Europe/Budapest wall time of whole seconds in the years 0001 to 9999"
        );
    }

    proptest! {
        #[test]
        fn each_parent_keeps_its_id_and_takes_its_own_name(
            old_parent in proptest::option::of(0i64..20),
            new_parent in proptest::option::of(0i64..20),
            names in proptest::collection::btree_map(
                0i64..20,
                "[A-Za-zÁÉÍÓÖŐÚÜŰáéíóöőúüű ]{0,12}",
                0..20,
            ),
        ) {
            // Ids from a small range, so that a name is found about half the
            // time.
            let change = parent_change(MovedParents { old_parent, new_parent }, &names);
            let pairs = [(old_parent, change.old_parent), (new_parent, change.new_parent)];
            for (stored, shown) in pairs {
                prop_assert_eq!(shown.as_ref().map(|parent| parent.id), stored);
                prop_assert_eq!(
                    shown.and_then(|parent| parent.name),
                    stored.and_then(|id| names.get(&id).cloned())
                );
            }
        }

        #[test]
        fn a_stored_instant_goes_out_as_the_wall_time_that_converts_back_to_it(
            seconds in -62_135_000_000i64..253_402_200_000,
        ) {
            let instant = DateTime::from_timestamp(seconds, 0).expect("an instant");
            let wall = budapest::instant_to_wall(instant).expect("a wall time");
            let sent = wall_time_value("starts_at", &json!(instant)).expect("sent");
            prop_assert_eq!(&sent, &json!(date_text::format_wall_time(wall)));
            // The text is the wire's form, and it names the instant again,
            // or, where the clocks went back (the autumn hour, the end of
            // local mean time), the earlier instant of the same wall time.
            let read = date_text::parse_wall_time(sent.as_str().expect("a text"))
                .expect("the wire's form");
            let back = budapest::wall_to_instant(read).expect("an instant");
            prop_assert!(back <= instant);
            prop_assert_eq!(budapest::instant_to_wall(back), Ok(read));
        }

        #[test]
        fn every_id_of_a_list_is_read_in_its_order(
            ids in proptest::collection::vec(any::<i64>(), 0..8)
        ) {
            prop_assert_eq!(reference_ids(&json!(ids)), ids);
        }

        #[test]
        fn every_revision_number_is_read_back(number in 1..=i32::MAX) {
            prop_assert_eq!(revision_no(&number.to_string()), Some(number));
        }

        #[test]
        fn the_raw_download_changes_no_character(
            stored in proptest::collection::vec(any::<char>(), 0..200)
        ) {
            let stored: String = stored.into_iter().collect();
            let snapshot = object(json!({"title": "Hír", "content": &stored}));
            prop_assert_eq!(original_body::<Article>(snapshot), Ok(Some(stored)));
        }

        #[test]
        fn a_raw_file_name_is_plain_ascii_that_a_header_can_quote(
            entity_type in "[a-z][a-z0-9_]{0,30}",
            entity_id in 1..=i64::MAX,
            number in 1..=i32::MAX,
        ) {
            let name = raw_file_name(&entity_type, entity_id, number);
            prop_assert!(
                name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte)),
                "{}", name
            );
            // The name says which revision it is, and nothing else has it.
            prop_assert_eq!(name, format!("{entity_type}-{entity_id}-revision-{number}.txt"));
        }

        #[test]
        fn no_text_names_a_revision_below_one(raw in ".{0,12}") {
            prop_assert!(revision_no(&raw).is_none_or(|number| number >= 1));
        }

        #[test]
        fn the_changed_fields_of_an_entry_are_read_back(
            names in proptest::collection::vec("[a-z][a-z_]{0,8}", 0..6)
        ) {
            let details = Value::Object(changed_fields_details(&names));
            prop_assert_eq!(changed_fields(Some(&details)), names);
        }

        #[test]
        fn only_declared_fields_are_sent_each_once_with_its_value(
            keys in proptest::collection::btree_map("title|body|label_ids|[a-z]{1,6}", any::<i64>(), 0..8)
        ) {
            let snapshot: SnapshotObject = keys
                .iter()
                .map(|(key, value)| (key.clone(), Value::from(*value)))
                .collect();
            let expected: Vec<OrderedField> = Note::FIELDS
                .iter()
                .filter_map(|field| keys.get(*field).map(|value| plain(field, Value::from(*value))))
                .collect();
            prop_assert_eq!(ordered_fields::<Note>(snapshot), Ok(expected));
        }

        #[test]
        fn a_rich_text_field_carries_its_text_and_nothing_else_does(
            title in "\\PC{0,20}",
            content in proptest::option::of("\\PC{0,200}"),
        ) {
            let snapshot = object(json!({"title": title, "content": content, "color": "#123456"}));
            let fields = ordered_fields::<Article>(snapshot).expect("text or null");
            prop_assert_eq!(
                fields,
                vec![
                    plain("title", json!(title)),
                    OrderedField::RichText { name: "content", stored: content },
                    plain("color", json!("#123456")),
                ]
            );
        }
    }
}
