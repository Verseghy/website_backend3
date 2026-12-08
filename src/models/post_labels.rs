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
//! `ON DELETE CASCADE`.

use sea_orm::entity::prelude::*;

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
