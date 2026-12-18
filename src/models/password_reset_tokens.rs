//! The one-time reset links issued for the accounts (ADR 0006 §5, §7), on top
//! of the generated `password_reset_tokens` entity. Only the SHA-256 of a
//! link's token is stored (`crate::domain::credentials`).
//!
//! An account has at most one unused link: issuing a credential voids the
//! account's unused ones first ([`Model::void_unused`]). The rows are written
//! with the account event that issues the link
//! (`users::ActiveModel::issue_reset_link`) or uses it
//! (`users::Model::redeem_reset_link`), which also ends the account's sessions
//! and writes the entry. They have no revisions (ADR 0011 §4).
//!
//! A link is open while it is unused and its `expires_at` is after "now" on
//! the app clock. An unknown, a voided, a used and an expired link are the
//! same to every caller: no open link.

use chrono::{DateTime, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{ActiveValue, Condition, DatabaseTransaction, entity::prelude::*};

pub use super::_entities::password_reset_tokens::{ActiveModel, Column, Entity, Model};
use crate::domain::activity::Actor;

/// The `password_reset_tokens` entity, under the name Loco's generated models
/// use.
pub type PasswordResetTokens = Entity;

/// What a row of an open link meets (the module documentation says what that
/// is).
///
/// - `now`: the app clock's instant.
fn open(now: DateTime<Utc>) -> Condition {
    Condition::all()
        .add(Column::UsedAt.is_null())
        .add(Column::ExpiresAt.gt(now))
}

impl Model {
    /// The open link with the token hash `token_sha256`, if there is one.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `token_sha256`: `crate::domain::credentials::reset_token_sha256` of
    ///   the token as sent.
    /// - `now`: the app clock's instant.
    ///
    /// It locks nothing, so only [`Model::mark_used`] decides whether the link
    /// may be used.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the query fails.
    pub async fn find_open<C>(
        db: &C,
        token_sha256: [u8; 32],
        now: DateTime<Utc>,
    ) -> ModelResult<Option<Self>>
    where
        C: ConnectionTrait,
    {
        let link = Entity::find()
            .filter(Column::TokenSha256.eq(token_sha256.to_vec()))
            .filter(open(now))
            .one(db)
            .await?;
        Ok(link)
    }

    /// Marks this link as used, and returns whether it was still open: `false`
    /// when another request used or voided it meanwhile.
    ///
    /// - `txn`: the transaction of the account event that uses the link, which
    ///   holds the account's row lock. An issue takes that lock before it
    ///   voids the links, so the other order could deadlock with one.
    /// - `now`: the app clock's instant, for the expiry. `used_at` is the
    ///   database's.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the statement fails.
    pub async fn mark_used(
        &self,
        txn: &DatabaseTransaction,
        now: DateTime<Utc>,
    ) -> ModelResult<bool> {
        let updated = Entity::update_many()
            .col_expr(Column::UsedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(self.id))
            .filter(open(now))
            .exec(txn)
            .await?;
        Ok(updated.rows_affected == 1)
    }

    /// Voids the unused links of an account by deleting them, and returns how
    /// many there were. A used link stays, as the record of its use.
    ///
    /// - `txn`: the transaction of the account event that voids them, which
    ///   holds the account's row lock, so that no link is issued in between.
    /// - `user_id`: the account.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the statement fails.
    pub async fn void_unused(txn: &DatabaseTransaction, user_id: i64) -> ModelResult<u64> {
        let deleted = Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::UsedAt.is_null())
            .exec(txn)
            .await?;
        Ok(deleted.rows_affected)
    }

    /// Deletes every link of an account, used or not, and returns how many
    /// there were: the anonymisation's (ADR 0006 §7, "Anonymisation deletes
    /// the account's rows in both tables"; `users::ActiveModel::anonymise`).
    /// The links that the account issued for others keep their `issued_by`,
    /// as every other reference to an anonymised account does (ADR 0011 §6);
    /// their use asks whether the issuer is live (ADR 0062 §2), so none of
    /// them works any more.
    ///
    /// - `txn`: the anonymisation's transaction, which holds the account's
    ///   row lock, so that no link is issued or used in between.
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

    /// Stores a new link and returns its row. It voids nothing.
    ///
    /// - `txn`: the transaction of the account event that issues it.
    /// - `issuer`: who issues it; `issued_by` is NULL for [`Actor::System`].
    /// - `user_id`: the account that the link is for.
    /// - `token_sha256`: the SHA-256 of the link's token
    ///   (`crate::domain::credentials::ResetToken::sha256`).
    /// - `expires_at`: when the link stops working, from the app clock.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::DbErr`] when the insert fails.
    pub async fn store(
        txn: &DatabaseTransaction,
        issuer: Actor,
        user_id: i64,
        token_sha256: [u8; 32],
        expires_at: DateTime<Utc>,
    ) -> ModelResult<Self> {
        let token = ActiveModel {
            user_id: ActiveValue::Set(user_id),
            token_sha256: ActiveValue::Set(token_sha256.to_vec()),
            expires_at: ActiveValue::Set(expires_at.into()),
            issued_by: ActiveValue::Set(issuer.user_id()),
            // The database gives the id and `created_at`.
            ..Default::default()
        }
        .insert(txn)
        .await?;
        Ok(token)
    }
}

/// No save hooks: the database fills what [`Model::store`] leaves unset.
impl ActiveModelBehavior for ActiveModel {}
