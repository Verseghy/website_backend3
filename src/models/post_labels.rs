//! The labels on each post (parity POS-H11) on top of the generated
//! `post_labels` entity: one row per post and label, `(post_id, label_id)`.
//!
//! The rows are written with their post, in its save's transaction
//! (`super::posts`, parity SHR-11). A change of a post's labels is
//! recorded in the post's revision and activity log, never as a history of
//! its own (ADR 0011 §1, the join-table row).
//!
//! A link stays while its post or its label is in the trash, so a restore
//! brings it back (ADR 0011 §3, parity LBL-04). A public read of a post's
//! labels therefore takes them through `labels::Model::find_live_of_posts`,
//! which leaves the labels in the trash out. Only
//! an editor who takes the label off the post, or a permanent delete of the
//! post or the label, removes the link, the latter through `ON DELETE
//! CASCADE`. The admin reads and writes the links as they are stored, without
//! that filter: [`Model::label_ids`], which the post's revision holds too,
//! and the ids of `super::posts::PostRow`. A form that did not know the link
//! of a trashed label would drop it with its next save.

use std::collections::BTreeSet;

use loco_rs::model::ModelResult;
use sea_orm::{ActiveValue, DatabaseTransaction, QueryOrder, QuerySelect, entity::prelude::*};

pub use super::_entities::post_labels::{ActiveModel, Column, Entity, Model};

/// The `post_labels` entity, under the name Loco's generated models use.
pub type PostLabels = Entity;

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

impl Model {
    /// The ids of the labels on the post `post_id`, ascending, those of
    /// trashed labels included: what a revision of the post holds (ADR 0011
    /// §4).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `post_id`: the post's id.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn label_ids<C>(db: &C, post_id: i64) -> ModelResult<Vec<i64>>
    where
        C: ConnectionTrait,
    {
        Ok(Entity::find()
            .select_only()
            .column(Column::LabelId)
            .filter(Column::PostId.eq(post_id))
            .order_by_asc(Column::LabelId)
            .into_tuple()
            .all(db)
            .await?)
    }

    /// Takes the links of `post_id` from `stored` to `label_ids`: deletes the
    /// ones that are gone and inserts the new ones. A link that stays is not
    /// written.
    ///
    /// - `txn`: the transaction of the post's save, which holds the post's
    ///   row locked, so no other save changes the links meanwhile.
    /// - `post_id`: the post's id.
    /// - `stored`: the ids of its labels before the save; none for a new post.
    /// - `label_ids`: the ids of its labels after the save. The caller has
    ///   checked the new ones.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn replace_label_ids(
        txn: &DatabaseTransaction,
        post_id: i64,
        stored: &BTreeSet<i64>,
        label_ids: &BTreeSet<i64>,
    ) -> ModelResult<()> {
        Entity::delete_many()
            .filter(Column::PostId.eq(post_id))
            .filter(Column::LabelId.eq_any(stored.difference(label_ids).copied()))
            .exec(txn)
            .await?;
        let added = label_ids.difference(stored).map(|&label_id| ActiveModel {
            post_id: ActiveValue::Set(post_id),
            label_id: ActiveValue::Set(label_id),
        });
        // sea-orm sends nothing for an empty list.
        Entity::insert_many(added)
            .exec_without_returning(txn)
            .await?;
        Ok(())
    }
}
