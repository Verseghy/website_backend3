//! The labels on each post (parity POS-H11) on top of the generated
//! `post_labels` entity: one row per post and label, `(post_id, label_id)`.
//!
//! The rows are written with their post. A change of a post's labels is
//! recorded in the post's revision and activity log, never as a history of
//! its own (ADR 0011 §1, the join-table row).
//!
//! A link stays while its post or its label is in the trash, so a restore
//! brings it back (ADR 0011 §3). A read of a post's labels therefore also
//! filters the labels with `labels::Model::find_live`'s condition. Only a
//! permanent delete of the post or the label removes the link, through
//! `ON DELETE CASCADE`. [`Model::label_ids`], for the post's revision, is the
//! one read without that filter: the revision holds what is stored.

use loco_rs::model::ModelResult;
use sea_orm::{QueryOrder, QuerySelect, entity::prelude::*};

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
}
