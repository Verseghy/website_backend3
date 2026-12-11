//! The extra grants of each account, „Egyéni jogosultságok” (ADR 0007 §3),
//! on top of the generated `user_permissions` entity: one row per account
//! and permission, `(user_id, permission)`.
//!
//! `permission` holds a permission identifier, such as `edit events`; the
//! table's CHECK `user_permissions_permission_known` admits only the sixteen
//! names of `crate::domain::authz::Permission`. The rows are read together
//! with the account's roles by `users::Model::grants`, on every admin request
//! (ADR 0007 §5, "Fresh data"), counted per permission for the
//! „Jogosultságok” list by [`Model::count_live_users`], replaced by the user
//! editor's save ([`Model::replace_permissions`]), and written by the importer
//! (`tasks::import_mysql::accounts`). A grant change is recorded in the
//! account's revision and activity log (ADR 0011 §1, the join-table row).

use std::collections::{BTreeMap, BTreeSet};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ActiveValue, DatabaseTransaction, QuerySelect, entity::prelude::*};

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

    /// Takes the extra grants of the account `user_id` from `stored` to
    /// `permissions`, as `user_roles::Model::replace_roles` does its roles.
    ///
    /// - `txn`: the transaction of the account's save, which holds the
    ///   account's row locked.
    /// - `user_id`: the account's id.
    /// - `stored`: its extra grants before the save.
    /// - `permissions`: its extra grants after the save. The caller has
    ///   checked the change (`crate::domain::authz::check_grant_change`).
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn replace_permissions(
        txn: &DatabaseTransaction,
        user_id: i64,
        stored: &BTreeSet<Permission>,
        permissions: &BTreeSet<Permission>,
    ) -> ModelResult<()> {
        let gone = stored
            .difference(permissions)
            .map(|grant| grant.name().to_owned());
        Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Permission.eq_any(gone))
            .exec(txn)
            .await?;
        let added = permissions.difference(stored).map(|grant| ActiveModel {
            user_id: ActiveValue::Set(user_id),
            permission: ActiveValue::Set(grant.name().to_owned()),
        });
        // sea-orm sends nothing for an empty list.
        Entity::insert_many(added)
            .exec_without_returning(txn)
            .await?;
        Ok(())
    }

    /// Removes every extra grant of the account `user_id`, and returns how
    /// many there were: the anonymisation's (ADR 0011 §6,
    /// `users::ActiveModel::anonymise`), which records no grant change,
    /// because the account's revisions go with it.
    ///
    /// - `txn`: the anonymisation's transaction, which holds the account's
    ///   row locked, so no save gives it a grant meanwhile.
    /// - `user_id`: the account's id.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn delete_all(txn: &DatabaseTransaction, user_id: i64) -> ModelResult<u64> {
        let deleted = Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .exec(txn)
            .await?;
        Ok(deleted.rows_affected)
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
