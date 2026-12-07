//! The roles each account holds (ADR 0007 §3) on top of the generated
//! `user_roles` entity: one row per account and role, `(user_id, role_id)`.
//!
//! The rows are read together with the account's extra grants by
//! `users::Model::grants`, on every admin request (ADR 0007 §5, "Fresh
//! data"), and counted per role for the „Szerepkörök” list by
//! [`Model::count_live_users`]. They are written with the account: the
//! development seed gives its account the `admin` role
//! (`users::Model::seed_account`), and the user editor and the importer write
//! them in later slices. A role change is recorded in the account's revision
//! and activity log, never as a history of its own (ADR 0011 §1, the
//! join-table row).

use std::collections::BTreeMap;

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{QuerySelect, entity::prelude::*};

pub use super::_entities::user_roles::{ActiveModel, Column, Entity, Model};
use super::users;
use crate::domain::authz::{Role, StoredGrantError};

/// The `user_roles` entity, under the name Loco's generated models use.
pub type UserRoles = Entity;

impl Model {
    /// How many live accounts hold each role, for the „Szerepkörök” list
    /// (parity RBAC-03).
    ///
    /// - `db`: the connection or transaction to read on.
    ///
    /// "Live" is what `users::Model::find_live_by_email` means by it: not in
    /// the trash and not anonymised. A deactivated account is live, and is
    /// counted. A role that no live account holds is absent.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails, and [`ModelError::Any`]
    /// with a [`StoredGrantError`] for a role id that [`Role`] does not
    /// define, as `users::Model::grants` answers it.
    pub async fn count_live_users<C>(db: &C) -> ModelResult<BTreeMap<Role, u64>>
    where
        C: ConnectionTrait,
    {
        let counts: Vec<(i64, i64)> = Entity::find()
            .select_only()
            .column(Column::RoleId)
            // The primary key is (user_id, role_id), so a role's rows are
            // its accounts, each once.
            .column_as(Column::UserId.count(), "user_count")
            .inner_join(users::Entity)
            .filter(users::Column::DeletedAt.is_null())
            .filter(users::Column::AnonymisedAt.is_null())
            .group_by(Column::RoleId)
            .into_tuple()
            .all(db)
            .await?;
        counts
            .into_iter()
            .map(|(id, count)| {
                let role = Role::from_id(id)
                    .ok_or_else(|| ModelError::wrap(StoredGrantError::UnknownRoleId(id)))?;
                Ok((role, u64::try_from(count).map_err(ModelError::wrap)?))
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Saves the row unchanged: a link has no columns for a hook to fill.
    ///
    /// - `_db`: unused.
    /// - `_insert`: unused.
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}
