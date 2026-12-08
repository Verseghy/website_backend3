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
//! The types are allow-lists: an entry's client address, request id and
//! `details`, and an account's id and e-mail address, have no member here
//! (ADR 0005).
//!
//! The two enums mirror the domain's and convert with an exhaustive `match`,
//! as `super::authz` does: a new reason or action does not compile until it
//! has its wire variant, and the admin does not compile until `hu.ts` names
//! it.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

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
    /// Records were put in a new order.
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
    /// An admin issued a temporary password.
    TemporaryPasswordIssued,
    /// Two-factor sign-in was turned on.
    TotpEnabled,
    /// Two-factor sign-in was turned off.
    TotpDisabled,
    /// An admin reset an account's two-factor sign-in.
    TotpReset,
    /// A recovery code was used to sign in.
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
    /// A media file was renamed.
    MediaRename,
    /// A media file was moved to another folder.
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

/// The fields that a record had at one of its revisions, without its rich
/// text.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RevisionFieldsResponse {
    /// The revision's number.
    pub revision_no: i32,
    /// The fields, in the order of the edit form.
    pub fields: Vec<RevisionFieldResponse>,
}

/// One field of a [`RevisionFieldsResponse`].
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RevisionFieldResponse {
    /// The field's name, as the record's own type spells it.
    pub name: String,
    /// Its value: any JSON value.
    #[ts(type = "unknown")]
    pub value: Value,
    /// The ids in `value` whose rows were permanently deleted since, which a
    /// revert leaves out (ADR 0011 §4). Empty for a field that holds no ids.
    #[ts(type = "Array<number>")]
    pub purged_ids: Vec<i64>,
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
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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
                },
                RevisionFieldResponse {
                    name: "label_ids".to_owned(),
                    value: json!([3, 1]),
                    purged_ids: vec![1],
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
    fn an_entry_serializes_its_allow_listed_members_only() {
        let entry = ActivityEntryResponse {
            id: 9,
            occurred_at: at(),
            action: ActivityAction::Delete,
            actor: ActorResponse::System,
            changed_fields: Vec::new(),
            revision_no: None,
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
            })
        );
    }
}
