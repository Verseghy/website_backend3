//! Adds the account action `account_locked` to the activity log: failed
//! sign-ins locked a live account (ADR 0050, which amends ADR 0011 §5).
//!
//! The three CHECKs of `activity_log` that list actions are dropped and added
//! again with the whole list (ADR 0009, "Column types"; recipe 8 step 4 of
//! the project skill). `m20261031_223930_activity_log` says what each one is
//! for. `Action::ALL` in `src/domain/activity.rs` lists the same actions in
//! the same order, and `tests/models/activity_log.rs` compares the two.

use sea_orm_migration::prelude::*;

/// Replaces the CHECKs that list actions.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The action that this migration adds.
const ADDED: &str = "account_locked";

/// The content actions, in the order of ADR 0011 §5's table.
const CONTENT_ACTIONS: &[&str] = &[
    "create",
    "update",
    "revert",
    "delete",
    "restore",
    "purge",
    "publish",
    "unpublish",
    "reorder",
    "preview_link_regenerated",
    "import",
];

/// The sign-in and account actions, in the order of ADR 0011 §5's table, with
/// [`ADDED`] before `account_unlocked`.
const ACCOUNT_ACTIONS: &[&str] = &[
    "login",
    "login_failed",
    "logout",
    "password_changed",
    "reset_link_issued",
    "temporary_password_issued",
    "totp_enabled",
    "totp_disabled",
    "totp_reset",
    "recovery_code_used",
    "recovery_codes_regenerated",
    ADDED,
    "account_unlocked",
    "user_activated",
    "user_deactivated",
    "roles_changed",
    "grants_changed",
];

/// The media-library actions, in the order of ADR 0011 §5's table.
const MEDIA_ACTIONS: &[&str] = &[
    "media_upload",
    "media_rename",
    "media_move",
    "media_delete",
    "media_restore",
    "media_purge",
];

/// One statement that replaces the three CHECKs.
///
/// - `account_actions`: the sign-in and account actions to allow.
fn replace_checks(account_actions: &[&str]) -> String {
    let list = |actions: &[&str]| format!("('{}')", actions.join("', '"));
    let every_action = list(&[CONTENT_ACTIONS, account_actions, MEDIA_ACTIONS].concat());
    let account = list(account_actions);
    format!(
        "ALTER TABLE activity_log \
         DROP CONSTRAINT activity_log_action_known, \
         DROP CONSTRAINT activity_log_ip_account_only, \
         DROP CONSTRAINT activity_log_label_content_only, \
         ADD CONSTRAINT activity_log_action_known CHECK (action IN {every_action}), \
         ADD CONSTRAINT activity_log_ip_account_only \
         CHECK (ip IS NULL OR action IN {account}), \
         ADD CONSTRAINT activity_log_label_content_only \
         CHECK (label IS NULL OR (entity_type IS NOT NULL \
         AND entity_type NOT IN ('users', 'authors', 'colleagues') \
         AND action NOT IN {account}))"
    )
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(&replace_checks(ACCOUNT_ACTIONS))
            .await?;
        Ok(())
    }

    /// Puts the former CHECKs back. PostgreSQL refuses this once an
    /// `account_locked` entry exists, and no entry can be deleted (ADR 0011
    /// §5): the schema then stays as it is, which the code before this
    /// migration also runs on.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let former: Vec<&str> = ACCOUNT_ACTIONS
            .iter()
            .copied()
            .filter(|action| *action != ADDED)
            .collect();
        m.get_connection()
            .execute_unprepared(&replace_checks(&former))
            .await?;
        Ok(())
    }
}
