//! Posts, „bejegyzések”, the school's news (ADR 0018 §1), on top of the
//! generated `posts` entity: the live-row finders that every read of posts
//! goes through (ADR 0011 §3).
//!
//! A post in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every other finder starts from it.
//! Live is not public: a live post may be a draft, so a public read also asks
//! for `published` (public-api.md §3).
//!
//! The admin list, the writes under the safety net (ADR 0011 §7) and the
//! public reads come with their own slices. A post's labels are the rows of
//! [`super::post_labels`].
//!
//! Nothing here may use `publish_at`, which is reserved for scheduled
//! publishing (ADR 0018 §1.6); `tests/architecture/publish_at.rs` checks it.

use loco_rs::prelude::*;
use sea_orm::Select;

pub use super::_entities::posts::{ActiveModel, Column, Entity, Model};

/// The `posts` entity, under the name Loco's generated models use.
pub type Posts = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Saves the row unchanged.
    ///
    /// - `_db`: unused; the hook needs no query.
    /// - `_insert`: unused.
    ///
    /// Loco's generated hook stamps `updated_at` from the system time on an
    /// update. backend3 takes stored instants from PostgreSQL's clock
    /// (recipe 7 steps 5 and 6 of the project skill), and the write paths
    /// set the audit columns themselves (ADR 0011 §2, §7).
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// The select of every live post, drafts included: the live-row helper
    /// of ADR 0011 §3, which every other finder of posts starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live post with `id`, a draft or a published one.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no post has the id or it is in
    /// the trash, so a trashed post reads like a missing one; a database
    /// error otherwise.
    pub async fn find_live_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }
}
