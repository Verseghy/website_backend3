//! The recovery codes of the accounts' two-factor sign-in, „Helyreállító
//! kódok” (ADR 0006 §6, §7), on top of the generated `user_recovery_codes`
//! entity. Only the Argon2id hash of a code is stored
//! (`crate::domain::recovery_codes`).
//!
//! An account has one set at a time: turning two-factor on and asking for new
//! codes store a new set in place of every row the account had
//! ([`Model::replace_set`]), and turning two-factor off deletes them
//! ([`Model::delete_all`]). A code is open while it is unused; using it marks
//! it ([`Model::mark_used`]), and the row stays until the set is replaced, as
//! the record that the code is spent.
//!
//! The rows are written by the account events of `users::Model` that change
//! two-factor sign-in, on their transaction and under the account's row lock,
//! which also write the entries. They have no revisions (ADR 0011 §4).
//!
//! Comparing a typed code with the hashes hashes, so it is no query here:
//! `users::Model::find_recovery_code` and its kin compare inside
//! `PasswordHashing::run_with` what [`Model::open_of`] read.

use loco_rs::model::ModelResult;
use sea_orm::{ActiveValue, DatabaseTransaction, QueryOrder, entity::prelude::*};

pub use super::_entities::user_recovery_codes::{ActiveModel, Column, Entity, Model};

/// The `user_recovery_codes` entity, under the name Loco's generated models
/// use.
pub type UserRecoveryCodes = Entity;

/// An open recovery code of an account: what a typed code is compared with.
// No `Debug`: the hash is a credential's, which no log should hold.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenCode {
    /// The row's id, which [`Model::mark_used`] takes.
    pub id: i64,
    /// The code's Argon2id PHC string.
    pub code_hash: String,
}

impl Model {
    /// The account's open recovery codes, in the order they were stored.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `user_id`: the account.
    ///
    /// It locks nothing, so only [`Model::mark_used`] decides whether a code
    /// that matched may be used.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the query fails.
    pub async fn open_of<C>(db: &C, user_id: i64) -> ModelResult<Vec<OpenCode>>
    where
        C: ConnectionTrait,
    {
        let rows = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::UsedAt.is_null())
            .order_by_asc(Column::Id)
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| OpenCode {
                id: row.id,
                code_hash: row.code_hash,
            })
            .collect())
    }

    /// Marks the account's code `id` as used, and returns whether it was still
    /// open: `false` when another request used it, or the set was replaced or
    /// deleted, meanwhile.
    ///
    /// - `txn`: the transaction of the account event that uses the code, which
    ///   holds the account's row lock, as every write of these rows does, so
    ///   that the codes cannot change under it.
    /// - `user_id`: the account; a row of another account never matches.
    /// - `id`: the row of the code that matched.
    ///
    /// `used_at` comes from PostgreSQL's clock, as every audit instant does.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the statement fails.
    pub async fn mark_used(txn: &DatabaseTransaction, user_id: i64, id: i64) -> ModelResult<bool> {
        let updated = Entity::update_many()
            .col_expr(Column::UsedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::UsedAt.is_null())
            .exec(txn)
            .await?;
        Ok(updated.rows_affected == 1)
    }

    /// Deletes every recovery code of the account, used or not, and returns
    /// how many there were.
    ///
    /// - `txn`: the transaction of the account event, which holds the
    ///   account's row lock.
    /// - `user_id`: the account.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the statement fails.
    pub async fn delete_all(txn: &DatabaseTransaction, user_id: i64) -> ModelResult<u64> {
        let deleted = Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .exec(txn)
            .await?;
        Ok(deleted.rows_affected)
    }

    /// Stores a new set of recovery codes for the account in place of every
    /// code it had (ADR 0006 §7: "Generating a new recovery-code set deletes
    /// the old rows").
    ///
    /// - `txn`: the transaction of the account event, which holds the
    ///   account's row lock.
    /// - `user_id`: the account.
    /// - `code_hashes`: the Argon2id hashes of the new codes, one row each.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when a statement fails, the CHECK
    /// of a value that is no Argon2id PHC string included.
    pub async fn replace_set(
        txn: &DatabaseTransaction,
        user_id: i64,
        code_hashes: &[String],
    ) -> ModelResult<()> {
        Self::delete_all(txn, user_id).await?;
        if code_hashes.is_empty() {
            return Ok(());
        }
        let rows = code_hashes.iter().map(|code_hash| ActiveModel {
            user_id: ActiveValue::Set(user_id),
            code_hash: ActiveValue::Set(code_hash.clone()),
            // The database gives the id and `created_at`.
            ..Default::default()
        });
        Entity::insert_many(rows).exec(txn).await?;
        Ok(())
    }
}

/// No save hooks: the database fills what [`Model::replace_set`] leaves
/// unset.
impl ActiveModelBehavior for ActiveModel {}
