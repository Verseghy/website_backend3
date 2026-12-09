//! The one-time reset links issued for the accounts (ADR 0006 §5, §7), on top
//! of the generated `password_reset_tokens` entity. Only the SHA-256 of a
//! link's token is stored (`crate::domain::credentials`).
//!
//! An account has at most one unused link: issuing a credential voids the
//! account's unused ones first ([`Model::void_unused`]). The rows are written
//! with the account event that issues the link
//! (`users::ActiveModel::issue_reset_link`), which also ends the account's
//! sessions and writes the entry. They have no revisions (ADR 0011 §4).

use chrono::{DateTime, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{ActiveValue, DatabaseTransaction, entity::prelude::*};

pub use super::_entities::password_reset_tokens::{ActiveModel, Column, Entity, Model};
use crate::domain::activity::Actor;

/// The `password_reset_tokens` entity, under the name Loco's generated models
/// use.
pub type PasswordResetTokens = Entity;

impl Model {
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
