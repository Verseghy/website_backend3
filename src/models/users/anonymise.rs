//! The permanent delete of an account, „Végleges törlés”, which anonymises it
//! instead of deleting its row (ADR 0011 §6, ADR 0006 §7; parity RBAC-02).
//!
//! Every other entity's permanent delete removes the row
//! (`super::super::trash::purge`). An account's row stays, with its id, so
//! that every reference to it stays valid: the `created_by`, `updated_by` and
//! `deleted_by` of other records, the revisions it wrote, the activity
//! entries whose actor it is, and the issuer of a credential it gave another
//! account. What stays of the person is that id and the name that says so,
//! „Törölt felhasználó #<id>” (`crate::domain::users::anonymised_name`).
//!
//! [`ActiveModel::anonymise`] does it in the permanent-delete transaction, in
//! this order:
//!
//! 1. sets the transaction's permanent-delete flag, which the two history
//!    tables' triggers read (ADR 0011 §5);
//! 2. one `UPDATE` of the account, on the condition that it is in the trash
//!    and not yet anonymised: the new name, no e-mail address, no password
//!    hash, no pending temporary password (its expiry, its issuer and
//!    `must_change_password`: a write that ends the temporary password clears
//!    its expiry and its issuer together, ADR 0070 §1, and without a hash
//!    there is no password to change), no two-factor sign-in (the secret,
//!    the instant it was turned on and the last used step), `active` false
//!    and `anonymised_at`, from PostgreSQL's clock (research: DECISIONS R15,
//!    D90). `deleted_at` and `deleted_by` stay, as the CHECK
//!    `users_anonymised_shape` asks;
//! 3. deletes the account's roles, extra grants, recovery codes and reset
//!    links, used ones included;
//! 4. deletes the revisions of the account record itself, which held its name
//!    and e-mail address (`revisions::delete_for_record`), and no other;
//! 5. clears the client address of the account's own sign-in and account
//!    entries: those whose actor it is, and the `login_failed` and
//!    `account_locked` entries about it, whose actor is the system
//!    (`ADDRESS_CLEARED_SYSTEM_ACTIONS`, ADR 0050 §4). The trigger lets
//!    through, under the flag, only an `UPDATE` that sets `ip` to NULL;
//! 6. writes the one `purge` entry, about the account and without a label, so
//!    with its id only (ADR 0011 §5, §6).
//!
//! **What it leaves, and why.**
//!
//! - Every revision and activity entry that the account wrote about another
//!   record, and every entry about it that another account wrote, with that
//!   account's client address (the admin who issued it a reset link, for
//!   example): ADR 0011 §6 keeps them "unchanged".
//! - The other accounts' credentials that it issued: a reset link's
//!   `issued_by` and a temporary password's `temp_password_issued_by` keep
//!   naming it, as ADR 0070 §1 says ("accounts are anonymised, never deleted,
//!   so the reference always holds"). Their use asks whether the issuer is
//!   live and active (ADR 0062 §2, ADR 0070 §2), which an anonymised account
//!   never is again, so none of them works any more; the account in the
//!   trash already stopped them.
//! - `pid`, `token_version`, `last_login_at`, `created_*` and `updated_*`:
//!   none is named by ADR 0011 §6. `pid` and the id are random or serial
//!   identifiers. The sessions already ended at the delete, and the session
//!   check refuses an anonymised account first (`crate::domain::session`).
//!   `last_login_at` is the instant of the newest `login` entry, which stays.
//!   The anonymisation changes no content of the account that a revision
//!   could hold, since those go with it, so `updated_*` keep the last save's.
//! - The sign-in throttle's counter of the account's former e-mail address
//!   (`super::super::login_throttle`). It holds no address, only the SHA-256
//!   of the folded one, no account id, and it goes by itself with the daily
//!   purge once its failures no longer count. Since the account went to the
//!   trash, that address has been throttled like one without an account
//!   (ADR 0023 §3, "Unknown accounts: counted and locked exactly like known
//!   ones"; research: DECISIONS R32 (D149)), and removing its counter here
//!   would end a running lock that nobody may clear for an unknown address.
//!
//! The caller has locked the account in the trash, checked who may do it,
//! and commits the transaction, or rolls it back on any error: the account,
//! its side rows, its revisions, the addresses and the entry go together or
//! not at all.

use loco_rs::prelude::*;
use sea_orm::{Condition, DatabaseTransaction, sea_query::Expr};

use super::{ActiveModel, Column, ENTITY_TYPE, Entity, Model};
use crate::{
    domain::{
        activity::{Action, Actor},
        users::{ADDRESS_CLEARED_SYSTEM_ACTIONS, UserRevision, anonymised_name},
    },
    models::{
        activity_log::{self, EntityRef, Entry},
        password_reset_tokens, revisions, trash, user_permissions, user_recovery_codes, user_roles,
    },
};

impl ActiveModel {
    /// Anonymises this account in the trash for good as `actor`, its
    /// permanent delete, writes the `purge` entry, and returns the stored
    /// row (ADR 0011 §6; the module documentation lists each step).
    ///
    /// - `self`: the account, from a stored row. Only its `id` is read.
    /// - `txn`: the **outermost** transaction of the permanent delete, never
    ///   a nested one: this sets the permanent-delete flag on it
    ///   (`activity_log::with_permanent_delete_flag` says why). It holds the
    ///   account locked (`Model::lock_trashed_by_id`); the caller commits it,
    ///   or rolls it back on any error.
    /// - `actor`: who deletes it. The admin API lets only the `admin` role do
    ///   so (ADR 0007 §2), which its route checks, not this function.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with `trash::TrashError::NoId` when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no account in the trash has the
    ///   id: a live account, an anonymised one and a missing one alike;
    /// - every error of `revisions::delete_for_record` and
    ///   `activity_log::record`;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn anonymise(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = trash::record_id::<Entity>(&self)?;
        activity_log::with_permanent_delete_flag(txn).await?;
        // `Expr::null()` is the keyword, not a bound value: a bound NULL has
        // a type, and the cleared columns differ in theirs.
        let row = Entity::update_many()
            .col_expr(Column::Name, Expr::value(anonymised_name(id)))
            .col_expr(Column::Email, Expr::null())
            .col_expr(Column::PasswordHash, Expr::null())
            .col_expr(Column::MustChangePassword, Expr::value(false))
            .col_expr(Column::TempPasswordExpiresAt, Expr::null())
            .col_expr(Column::TempPasswordIssuedBy, Expr::null())
            .col_expr(Column::TotpSecretEncrypted, Expr::null())
            .col_expr(Column::TotpEnabledAt, Expr::null())
            .col_expr(Column::TotpLastStep, Expr::null())
            .col_expr(Column::Active, Expr::value(false))
            .col_expr(Column::AnonymisedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            // In the trash, which leaves out an anonymised account
            // (`Trashable::trash_condition`), so a second permanent delete
            // finds nothing.
            .filter(trash::in_trash::<Entity>()?)
            .exec_with_returning(txn)
            .await?
            .pop()
            .ok_or(ModelError::EntityNotFound)?;
        user_roles::Model::delete_all(txn, id).await?;
        user_permissions::Model::delete_all(txn, id).await?;
        user_recovery_codes::Model::delete_all(txn, id).await?;
        password_reset_tokens::Model::delete_all(txn, id).await?;
        revisions::delete_for_record::<UserRevision>(txn, id).await?;
        clear_addresses(txn, id).await?;
        let entry = Entry {
            entity: Some(EntityRef::record(ENTITY_TYPE, id)),
            request_id,
            ..Entry::new(Action::Purge)
        };
        activity_log::record(txn, actor, entry).await?;
        Ok(row)
    }
}

/// Sets the client address to NULL on account `id`'s own sign-in and account
/// entries, and returns how many entries held one: those whose actor it is,
/// and those about it whose action is one of
/// `ADDRESS_CLEARED_SYSTEM_ACTIONS` (ADR 0011 §6, ADR 0050 §4).
///
/// - `txn`: the permanent-delete transaction, which has set the flag; without
///   it the trigger refuses the statement.
/// - `id`: the account's id.
///
/// Only an entry that holds an address is written, so the trigger compares
/// only rows that change. Every other column stays, as the row trigger
/// demands.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the statement fails.
async fn clear_addresses(txn: &DatabaseTransaction, id: i64) -> ModelResult<u64> {
    use activity_log::Column as Log;
    let system_entries_about_it = Condition::all()
        .add(Log::EntityType.eq(ENTITY_TYPE))
        .add(Log::EntityId.eq(id))
        .add(Log::Action.is_in(ADDRESS_CLEARED_SYSTEM_ACTIONS.map(Action::as_str)));
    let updated = activity_log::Entity::update_many()
        .col_expr(Log::Ip, Expr::null())
        .filter(Log::Ip.is_not_null())
        .filter(
            Condition::any()
                .add(Log::ActorId.eq(id))
                .add(system_entries_about_it),
        )
        .exec(txn)
        .await?;
    Ok(updated.rows_affected)
}
