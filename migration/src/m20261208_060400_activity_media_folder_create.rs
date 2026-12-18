//! Adds the media action `media_folder_create` to the activity log: a folder
//! was created in the media library (ADR 0053, which amends ADR 0011 §5).
//!
//! The CHECK that lists every action is dropped and added again with the
//! whole list (ADR 0009, "Column types"; recipe 8 step 4 of the project
//! skill). The two CHECKs on personal data list only account actions, so they
//! stay as `m20261208_000100_activity_account_locked` left them.
//! `Action::ALL` in `src/domain/activity.rs` lists the same actions in the
//! same order, and `tests/models/activity_log.rs` compares the two.

use sea_orm_migration::prelude::*;

/// Replaces the CHECK that lists every action.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The action that this migration adds.
const ADDED: &str = "media_folder_create";

/// Every action, in the order of ADR 0011 §5's table as ADR 0050 and ADR 0053
/// amend it.
const ACTIONS: &[&str] = &[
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
    "account_locked",
    "account_unlocked",
    "user_activated",
    "user_deactivated",
    "roles_changed",
    "grants_changed",
    ADDED,
    "media_upload",
    "media_rename",
    "media_move",
    "media_delete",
    "media_restore",
    "media_purge",
];

/// One statement that replaces the CHECK.
///
/// - `actions`: the actions to allow.
fn replace_check(actions: &[&str]) -> String {
    format!(
        "ALTER TABLE activity_log \
         DROP CONSTRAINT activity_log_action_known, \
         ADD CONSTRAINT activity_log_action_known CHECK (action IN ('{}'))",
        actions.join("', '")
    )
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(&replace_check(ACTIONS))
            .await?;
        Ok(())
    }

    /// Puts the former CHECK back. PostgreSQL refuses this once a
    /// `media_folder_create` entry exists, and no entry can be deleted
    /// (ADR 0011 §5): the schema then stays as it is, which the code before
    /// this migration also runs on.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let former: Vec<&str> = ACTIONS
            .iter()
            .copied()
            .filter(|action| *action != ADDED)
            .collect();
        m.get_connection()
            .execute_unprepared(&replace_check(&former))
            .await?;
        Ok(())
    }
}
