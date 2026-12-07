//! The extra grants of each account, „Egyéni jogosultságok” (ADR 0007 §3),
//! on top of the generated `user_permissions` entity: one row per account
//! and permission, `(user_id, permission)`.
//!
//! `permission` holds a permission identifier, such as `edit events`; the
//! table's CHECK `user_permissions_permission_known` admits only the sixteen
//! names of `crate::domain::authz::Permission`. The rows are read together
//! with the account's roles by `users::Model::grants`, on every admin request
//! (ADR 0007 §5, "Fresh data"), counted per permission for the
//! „Jogosultságok” list by [`Model::count_live_users`], and written by the
//! user editor and the importer in later slices. A grant change is recorded
//! in the account's revision and activity log (ADR 0011 §1, the join-table
//! row).

use std::collections::BTreeMap;

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{QuerySelect, entity::prelude::*};

pub use super::_entities::user_permissions::{ActiveModel, Column, Entity, Model};
use super::users;
use crate::domain::authz::{Permission, StoredGrantError};

/// The `user_permissions` entity, under the name Loco's generated models
/// use.
pub type UserPermissions = Entity;

impl Model {
    /// How many live accounts hold each permission as an extra grant, for
    /// the „Jogosultságok” list (parity RBAC-04).
    ///
    /// - `db`: the connection or transaction to read on.
    ///
    /// "Live" is what `users::Model::find_live_by_email` means by it: not in
    /// the trash and not anonymised. A deactivated account is live, and is
    /// counted. An account is counted for its extra grant also when one of
    /// its roles gives the same permission, and never for what only its
    /// roles give. A permission that no live account holds as an extra grant
    /// is absent.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails, and [`ModelError::Any`]
    /// with a [`StoredGrantError`] for a name that [`Permission`] does not
    /// define, as `users::Model::grants` answers it.
    pub async fn count_live_users<C>(db: &C) -> ModelResult<BTreeMap<Permission, u64>>
    where
        C: ConnectionTrait,
    {
        let counts: Vec<(String, i64)> = Entity::find()
            .select_only()
            .column(Column::Permission)
            // The primary key is (user_id, permission), so a permission's
            // rows are its accounts, each once.
            .column_as(Column::UserId.count(), "user_count")
            .inner_join(users::Entity)
            .filter(users::Column::DeletedAt.is_null())
            .filter(users::Column::AnonymisedAt.is_null())
            .group_by(Column::Permission)
            .into_tuple()
            .all(db)
            .await?;
        counts
            .into_iter()
            .map(|(name, count)| {
                let permission = Permission::from_name(&name)
                    .ok_or_else(|| ModelError::wrap(StoredGrantError::UnknownPermission(name)))?;
                Ok((permission, u64::try_from(count).map_err(ModelError::wrap)?))
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Saves the row unchanged: a grant has no columns for a hook to fill.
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
