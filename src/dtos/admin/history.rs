//! Wire types of a record's history, „Előzmények” (parity NEW-06, NEW-07;
//! ADR 0011 §4, §5, §8), the same for every resource with a history:
//!
//! - `GET /api/admin/<resource>/{id}/revisions` answers a
//!   `ListResponse<RevisionResponse>` (`super::list`);
//! - `GET /api/admin/<resource>/{id}/revisions/{no}` a
//!   [`RevisionFieldsResponse`];
//! - `GET /api/admin/<resource>/{id}/activity` a
//!   `ListResponse<ActivityEntryResponse>`.
//!
//! The activity log of all records, „Tevékenységnapló”, answers with the same
//! entries and what they are about: `GET /api/admin/activity` a
//! `ListResponse<LogEntryResponse>`, and `GET /api/admin/activity/actors` a
//! `ListResponse<LogActorResponse>`, the choices of its filter.
//!
//! The types are allow-lists: an entry's request id and `details` (but the
//! paths of a media entry, and the two parents of a menu item's move to
//! another parent, with their names: ADR 0098), and an account's e-mail
//! address, have no member here (ADR 0005). An entry's client address is a
//! member of [`LogEntryResponse`] only, never of a record's history
//! (research: DECISIONS R46 (D200)). An actor is named without its id.
//! The log's entries about an account hold the account's id, as those about
//! any record do, and so do the choices of its actor filter.
//!
//! The two enums mirror the domain's and convert with an exhaustive `match`,
//! as `super::authz` does: a new reason or action does not compile until it
//! has its wire variant, and the admin does not compile until `hu.ts` names
//! it.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use super::content::ContentRefusal;
use crate::domain::{activity, history, revision};

/// Why a revision was written (ADR 0011 §4).
// The doc comments here, on the variants and on the fields are exported into
// the TypeScript bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum RevisionReason {
    /// The record was created.
    Create,
    /// The record was changed.
    Update,
    /// The record was saved from an earlier revision.
    Revert,
    /// The record as the legacy import stored it.
    Import,
    /// The record as the old site stored it, before the import normalised
    /// it: the only kind that has not been through the sanitiser.
    ImportOriginal,
}

impl From<revision::Reason> for RevisionReason {
    /// The wire spelling of a domain reason.
    ///
    /// - `reason`: the domain value.
    fn from(reason: revision::Reason) -> Self {
        match reason {
            revision::Reason::Create => Self::Create,
            revision::Reason::Update => Self::Update,
            revision::Reason::Revert => Self::Revert,
            revision::Reason::Import => Self::Import,
            revision::Reason::ImportOriginal => Self::ImportOriginal,
        }
    }
}

/// What an activity entry records (ADR 0011 §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum ActivityAction {
    /// A record was created; a page Clone is a `create` with the source page id in `details`.
    Create,
    /// A record was changed; `details` names the changed fields.
    Update,
    /// A record was saved from an earlier revision.
    Revert,
    /// A record was moved to the trash.
    Delete,
    /// A record was restored from the trash.
    Restore,
    /// A record was deleted permanently.
    Purge,
    /// A record was published.
    Publish,
    /// A record was unpublished.
    Unpublish,
    /// Records were put in a new order; a menu item's move to another parent names the old and the new parent in `details`.
    Reorder,
    /// A draft's preview link was replaced.
    PreviewLinkRegenerated,
    /// The importer wrote a table; one entry per table per run, with counts.
    Import,
    /// A user signed in.
    Login,
    /// A sign-in of a known account failed.
    LoginFailed,
    /// A user signed out.
    Logout,
    /// A password was changed.
    PasswordChanged,
    /// An admin issued a password reset link.
    ResetLinkIssued,
    /// An admin, or the system for the account-creation task, issued a
    /// temporary password.
    TemporaryPasswordIssued,
    /// Two-factor sign-in was turned on.
    TotpEnabled,
    /// Two-factor sign-in was turned off.
    TotpDisabled,
    /// An admin reset an account's two-factor sign-in.
    TotpReset,
    /// A recovery code was used in place of the authenticator app's code: to
    /// sign in, or to turn two-factor sign-in off.
    RecoveryCodeUsed,
    /// A new set of recovery codes replaced the old one.
    RecoveryCodesRegenerated,
    /// Failed sign-ins locked a known account (ADR 0050).
    AccountLocked,
    /// An admin cleared an account's sign-in lock.
    AccountUnlocked,
    /// An account was activated.
    UserActivated,
    /// An account was deactivated.
    UserDeactivated,
    /// An account's roles were changed.
    RolesChanged,
    /// An account's extra grants were changed.
    GrantsChanged,
    /// A folder was created in the media library (ADR 0053).
    MediaFolderCreate,
    /// A file was uploaded to the media library.
    MediaUpload,
    /// A file or a folder of the media library was renamed.
    MediaRename,
    /// A file or a folder of the media library was moved to another folder.
    MediaMove,
    /// A media file was moved to the media trash.
    MediaDelete,
    /// A media file was restored from the media trash.
    MediaRestore,
    /// A media file was deleted permanently.
    MediaPurge,
}

impl From<activity::Action> for ActivityAction {
    /// The wire spelling of a domain action.
    ///
    /// - `action`: the domain value.
    fn from(action: activity::Action) -> Self {
        match action {
            activity::Action::Create => Self::Create,
            activity::Action::Update => Self::Update,
            activity::Action::Revert => Self::Revert,
            activity::Action::Delete => Self::Delete,
            activity::Action::Restore => Self::Restore,
            activity::Action::Purge => Self::Purge,
            activity::Action::Publish => Self::Publish,
            activity::Action::Unpublish => Self::Unpublish,
            activity::Action::Reorder => Self::Reorder,
            activity::Action::PreviewLinkRegenerated => Self::PreviewLinkRegenerated,
            activity::Action::Import => Self::Import,
            activity::Action::Login => Self::Login,
            activity::Action::LoginFailed => Self::LoginFailed,
            activity::Action::Logout => Self::Logout,
            activity::Action::PasswordChanged => Self::PasswordChanged,
            activity::Action::ResetLinkIssued => Self::ResetLinkIssued,
            activity::Action::TemporaryPasswordIssued => Self::TemporaryPasswordIssued,
            activity::Action::TotpEnabled => Self::TotpEnabled,
            activity::Action::TotpDisabled => Self::TotpDisabled,
            activity::Action::TotpReset => Self::TotpReset,
            activity::Action::RecoveryCodeUsed => Self::RecoveryCodeUsed,
            activity::Action::RecoveryCodesRegenerated => Self::RecoveryCodesRegenerated,
            activity::Action::AccountLocked => Self::AccountLocked,
            activity::Action::AccountUnlocked => Self::AccountUnlocked,
            activity::Action::UserActivated => Self::UserActivated,
            activity::Action::UserDeactivated => Self::UserDeactivated,
            activity::Action::RolesChanged => Self::RolesChanged,
            activity::Action::GrantsChanged => Self::GrantsChanged,
            activity::Action::MediaFolderCreate => Self::MediaFolderCreate,
            activity::Action::MediaUpload => Self::MediaUpload,
            activity::Action::MediaRename => Self::MediaRename,
            activity::Action::MediaMove => Self::MediaMove,
            activity::Action::MediaDelete => Self::MediaDelete,
            activity::Action::MediaRestore => Self::MediaRestore,
            activity::Action::MediaPurge => Self::MediaPurge,
        }
    }
}

/// Who wrote a revision or did what an entry records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum ActorResponse {
    /// An account.
    User {
        /// The person's name.
        name: String,
        /// `false` for an account that is deactivated or in the trash.
        active: bool,
    },
    /// backend3 itself.
    System,
    /// The legacy importer.
    Import,
}

impl From<history::ShownActor> for ActorResponse {
    /// The wire form of an actor.
    ///
    /// - `actor`: the domain value.
    fn from(actor: history::ShownActor) -> Self {
        match actor {
            history::ShownActor::User { name, active } => Self::User { name, active },
            history::ShownActor::System => Self::System,
            history::ShownActor::Import => Self::Import,
        }
    }
}

/// A revision, „változat”, as a record's history lists it, without the
/// record's fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RevisionResponse {
    /// The record's revision number, from 1.
    pub revision_no: i32,
    /// When it was written, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
    /// Why it was written.
    pub reason: RevisionReason,
    /// Who wrote it.
    pub actor: ActorResponse,
}

/// The fields that a record had at one of its revisions. A rich-text field
/// holds the server's sanitised display copy of the stored body, never the
/// stored bytes (ADR 0011 §4, editor.md §12.3).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RevisionFieldsResponse {
    /// The revision's number.
    pub revision_no: i32,
    /// The fields, in the order of the edit form.
    pub fields: Vec<RevisionFieldResponse>,
}

/// One field of a [`RevisionFieldsResponse`].
///
/// - `refusal`: only on a rich-text field whose stored body the sanitiser
///   (or, for an `import_original` revision, the normaliser) refused, and
///   then `value` is `""`: why it did. The panel marks such a version, and
///   its revert asks before it loads the empty body into the form.
// The doc comments here are exported into the TypeScript binding. `refusal`
// is the maintainer's answer to D327 ("Mark it and warn before a revert",
// research: DECISIONS R70): the same optional member as
// `super::content::ContentResponse::refusal` (D325), left out when there is
// none (ADR 0005 §3), so every other field keeps its three members.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RevisionFieldResponse {
    /// The field's name, as the record's own type spells it.
    pub name: String,
    /// Its value: any JSON value. For a rich-text field, such as a post's
    /// `content`, the display copy as text: `""` for a body that the
    /// sanitiser refused, with `refusal` beside it, and `null` for none.
    #[ts(type = "unknown")]
    pub value: Value,
    /// The ids in `value` whose rows were permanently deleted since, which a
    /// revert leaves out (ADR 0011 §4). Empty for a field that holds no ids.
    #[ts(type = "Array<number>")]
    pub purged_ids: Vec<i64>,
    /// Why the sanitiser refused the stored body of a rich-text field; left
    /// out when it did not, and on every other field.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub refusal: Option<ContentRefusal>,
}

/// An activity entry as a record's history lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ActivityEntryResponse {
    /// The entry's id.
    #[ts(type = "number")]
    pub id: i64,
    /// When it happened, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub occurred_at: DateTime<Utc>,
    /// What happened.
    pub action: ActivityAction,
    /// Who did it.
    pub actor: ActorResponse,
    /// The names of the fields that an update changed; empty for every other
    /// action.
    pub changed_fields: Vec<String>,
    /// The number of the revision that the action wrote; `null` when it wrote
    /// none.
    pub revision_no: Option<i32>,
    /// Where a menu item's move to another parent took it: the parent that it
    /// left and the one that it joined. `null` for every other entry, a move
    /// among the siblings included.
    pub parent_change: Option<ParentChangeResponse>,
}

/// The two parents of a menu item's move to another parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ParentChangeResponse {
    /// The parent that the item left; `null` for the top level.
    pub old_parent: Option<MenuParentResponse>,
    /// The parent that the item joined; `null` for the top level.
    pub new_parent: Option<MenuParentResponse>,
}

impl From<history::ParentChange> for ParentChangeResponse {
    /// The wire form of a move's parents.
    ///
    /// - `change`: the domain value.
    fn from(change: history::ParentChange) -> Self {
        Self {
            old_parent: change.old_parent.map(Into::into),
            new_parent: change.new_parent.map(Into::into),
        }
    }
}

/// A menu item that an entry names as a parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MenuParentResponse {
    /// The item's id.
    #[ts(type = "number")]
    pub id: i64,
    /// Its name now, or the last one it had: in the trash, its stored name;
    /// once it is deleted for good, the name that the log keeps of it. `null`
    /// when the log keeps none.
    pub name: Option<String>,
}

impl From<history::ShownParent> for MenuParentResponse {
    /// The wire form of a parent.
    ///
    /// - `parent`: the domain value.
    fn from(parent: history::ShownParent) -> Self {
        Self {
            id: parent.id,
            name: parent.name,
        }
    }
}

/// Where the record of an activity entry is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum RecordState {
    /// On its own list.
    Live,
    /// In the trash.
    Trashed,
    /// Deleted for good.
    Purged,
}

impl From<history::RecordState> for RecordState {
    /// The wire spelling of a domain state.
    ///
    /// - `state`: the domain value.
    fn from(state: history::RecordState) -> Self {
        match state {
            history::RecordState::Live => Self::Live,
            history::RecordState::Trashed => Self::Trashed,
            history::RecordState::Purged => Self::Purged,
        }
    }
}

/// An activity entry as the log of all records lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct LogEntryResponse {
    /// What the record's own history shows of it.
    #[serde(flatten)]
    pub entry: ActivityEntryResponse,
    /// The record's type by its table's name, such as `labels`, which is also
    /// the name of its ra-core resource, if it has one; `media` for an item
    /// of the media trash (ADR 0111 §2); `null` for another media entry.
    pub entity_type: Option<String>,
    /// The record's id, the trash id of an item of the media trash; `null`
    /// for another media entry and for an entry about a whole table.
    #[ts(type = "number | null")]
    pub entity_id: Option<i64>,
    /// The record's name or title at the time; `null` for people (users,
    /// authors, colleagues), who are shown by their id.
    pub label: Option<String>,
    /// Where the record is now; `null` without an `entity_id`.
    pub record_state: Option<RecordState>,
    /// Where the file of a media entry was; `null` for a new one, and for the
    /// permanent delete of an item of the media trash whose former path no
    /// entry tells (ADR 0111).
    pub old_path: Option<String>,
    /// Where the file of a media entry was put; `null` when it is gone.
    pub new_path: Option<String>,
    /// The IPv4 or IPv6 address that a sign-in or another account action came
    /// from; `null` for every other entry, and where none is stored, as after
    /// the account's anonymisation.
    pub client_address: Option<IpAddr>,
}

/// An account that the activity log names as an actor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct LogActorResponse {
    /// The account's id, which the log's `actor` filter takes.
    #[ts(type = "number")]
    pub id: i64,
    /// The person's name.
    pub name: String,
    /// `false` for an account that is deactivated or in the trash.
    pub active: bool,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::rich_text::serve::ReadRefusal;

    /// The instant of every example.
    fn at() -> DateTime<Utc> {
        "2026-10-24T12:05:00Z".parse().expect("RFC 3339")
    }

    #[test]
    fn every_reason_and_action_is_sent_as_it_is_stored() {
        for reason in revision::Reason::ALL {
            assert_eq!(
                serde_json::to_value(RevisionReason::from(reason)).expect("serializes"),
                json!(reason.as_str())
            );
        }
        for action in activity::Action::ALL {
            assert_eq!(
                serde_json::to_value(ActivityAction::from(*action)).expect("serializes"),
                json!(action.as_str())
            );
        }
    }

    #[test]
    fn a_revision_names_its_author_and_its_reason() {
        let revision = RevisionResponse {
            revision_no: 2,
            created_at: at(),
            reason: RevisionReason::Update,
            actor: history::ShownActor::User {
                name: "Próba Szerkesztő".to_owned(),
                active: false,
            }
            .into(),
        };
        assert_eq!(
            serde_json::to_value(revision).expect("serializes"),
            json!({
                "revision_no": 2,
                "created_at": "2026-10-24T12:05:00Z",
                "reason": "update",
                "actor": {"kind": "user", "name": "Próba Szerkesztő", "active": false},
            })
        );
    }

    #[test]
    fn the_system_and_the_importer_are_sent_without_an_account() {
        for (actor, kind) in [
            (history::ShownActor::System, "system"),
            (history::ShownActor::Import, "import"),
        ] {
            assert_eq!(
                serde_json::to_value(ActorResponse::from(actor)).expect("serializes"),
                json!({"kind": kind})
            );
        }
    }

    #[test]
    fn the_fields_of_a_revision_keep_their_order() {
        let fields = RevisionFieldsResponse {
            revision_no: 1,
            fields: vec![
                RevisionFieldResponse {
                    name: "name".to_owned(),
                    value: json!("Ünnepség"),
                    purged_ids: vec![],
                    refusal: None,
                },
                RevisionFieldResponse {
                    name: "label_ids".to_owned(),
                    value: json!([3, 1]),
                    purged_ids: vec![1],
                    refusal: None,
                },
            ],
        };
        assert_eq!(
            serde_json::to_value(fields).expect("serializes"),
            json!({
                "revision_no": 1,
                "fields": [
                    {"name": "name", "value": "Ünnepség", "purged_ids": []},
                    {"name": "label_ids", "value": [3, 1], "purged_ids": [1]},
                ],
            })
        );
    }

    #[test]
    fn a_refused_body_names_its_reason_and_any_other_field_has_no_refusal() {
        // A rich-text field that the sanitiser refused: the empty copy with
        // every reason by the name that the editor's read sends (D325),
        // which the panel marks (research: DECISIONS R70 (D327)).
        for reason in ReadRefusal::ALL {
            let field = RevisionFieldResponse {
                name: "content".to_owned(),
                value: json!(""),
                purged_ids: Vec::new(),
                refusal: Some(reason.into()),
            };
            assert_eq!(
                serde_json::to_value(field).expect("serializes"),
                json!({
                    "name": "content",
                    "value": "",
                    "purged_ids": [],
                    "refusal": reason.as_str(),
                }),
                "{reason:?}"
            );
        }
        // A copy that was made, an empty one and none keep three members.
        for value in [json!("<p>Szöveg</p>"), json!(""), Value::Null] {
            let field = RevisionFieldResponse {
                name: "content".to_owned(),
                value: value.clone(),
                purged_ids: Vec::new(),
                refusal: None,
            };
            assert_eq!(
                serde_json::to_value(field).expect("serializes"),
                json!({"name": "content", "value": value, "purged_ids": []})
            );
        }
        let declaration = RevisionFieldResponse::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("refusal?: ContentRefusal"),
            "{declaration}"
        );
    }

    #[test]
    fn an_entry_serializes_its_allow_listed_members_only() {
        let entry = ActivityEntryResponse {
            id: 9,
            occurred_at: at(),
            action: ActivityAction::Delete,
            actor: ActorResponse::System,
            changed_fields: Vec::new(),
            revision_no: None,
            parent_change: None,
        };
        assert_eq!(
            serde_json::to_value(entry).expect("serializes"),
            json!({
                "id": 9,
                "occurred_at": "2026-10-24T12:05:00Z",
                "action": "delete",
                "actor": {"kind": "system"},
                "changed_fields": [],
                "revision_no": null,
                "parent_change": null,
            })
        );
    }

    #[test]
    fn a_moves_parents_are_sent_by_id_and_name_and_the_top_level_as_null() {
        let parent = |id, name: Option<&str>| history::ShownParent {
            id,
            name: name.map(str::to_owned),
        };
        let mut entry = ActivityEntryResponse {
            id: 9,
            occurred_at: at(),
            action: ActivityAction::Reorder,
            actor: ActorResponse::System,
            changed_fields: Vec::new(),
            revision_no: None,
            parent_change: Some(
                history::ParentChange {
                    old_parent: Some(parent(4, Some("Rólunk"))),
                    new_parent: None,
                }
                .into(),
            ),
        };
        assert_eq!(
            serde_json::to_value(&entry).expect("serializes"),
            json!({
                "id": 9,
                "occurred_at": "2026-10-24T12:05:00Z",
                "action": "reorder",
                "actor": {"kind": "system"},
                "changed_fields": [],
                "revision_no": null,
                "parent_change": {
                    "old_parent": {"id": 4, "name": "Rólunk"},
                    "new_parent": null,
                },
            })
        );
        // Into a menücsoport whose name nothing keeps any more.
        entry.parent_change = Some(
            history::ParentChange {
                old_parent: None,
                new_parent: Some(parent(7, None)),
            }
            .into(),
        );
        assert_eq!(
            serde_json::to_value(&entry).expect("serializes")["parent_change"],
            json!({"old_parent": null, "new_parent": {"id": 7, "name": null}})
        );
    }

    #[test]
    fn an_entry_of_the_log_adds_its_record_beside_the_members_of_the_history() {
        let mut entry = LogEntryResponse {
            entry: ActivityEntryResponse {
                id: 9,
                occurred_at: at(),
                action: ActivityAction::Update,
                actor: ActorResponse::Import,
                changed_fields: vec!["name".to_owned()],
                revision_no: Some(2),
                parent_change: None,
            },
            entity_type: Some("labels".to_owned()),
            entity_id: Some(7),
            label: Some("Ünnepség".to_owned()),
            record_state: Some(RecordState::Live),
            old_path: None,
            new_path: None,
            client_address: None,
        };
        assert_eq!(
            serde_json::to_value(&entry).expect("serializes"),
            json!({
                "id": 9,
                "occurred_at": "2026-10-24T12:05:00Z",
                "action": "update",
                "actor": {"kind": "import"},
                "changed_fields": ["name"],
                "revision_no": 2,
                "parent_change": null,
                "entity_type": "labels",
                "entity_id": 7,
                "label": "Ünnepség",
                "record_state": "live",
                "old_path": null,
                "new_path": null,
                "client_address": null,
            })
        );
        for address in ["192.0.2.7", "2001:db8::7"] {
            entry.client_address = Some(address.parse().expect("an address"));
            assert_eq!(
                serde_json::to_value(&entry).expect("serializes")["client_address"],
                json!(address)
            );
        }
        for (state, name) in [
            (history::RecordState::Live, "live"),
            (history::RecordState::Trashed, "trashed"),
            (history::RecordState::Purged, "purged"),
        ] {
            assert_eq!(
                serde_json::to_value(RecordState::from(state)).expect("serializes"),
                json!(name)
            );
        }
    }
}
