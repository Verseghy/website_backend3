//! Authors, „szerzők”, the by-lines of posts (parity AUT-01), on top of the
//! generated `authors` entity: the live-row finders that every read of
//! authors goes through (ADR 0011 §3).
//!
//! An author in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live authors can forget the filter. The word
//! `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! The writes under the safety net (ADR 0011 §7) come with the author forms.
//! [`Model::seed_authors`] is the one write so far: the invented authors of
//! the development, test and E2E seed, which, like the seed's labels, carry
//! no revision and no activity entry, because only local databases ever hold
//! them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): an author goes out only through
//! `crate::dtos::admin::authors::AuthorResponse`.

use loco_rs::prelude::*;
use sea_orm::{DatabaseConnection, PaginatorTrait, Select, TransactionSession};

pub use super::_entities::authors::{ActiveModel, Column, Entity, Model};
use super::list_page::{self, Page};
use crate::domain::{list_query::ListQuery, seed::SeedAuthor};

/// The `authors` entity, under the name Loco's generated models use.
pub type Authors = Entity;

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
    /// The select of every live author, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of authors
    /// starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live author with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the author's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no author has the id or it is in
    /// the trash, so a trashed author reads like a missing one; a database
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

    /// One page of the live authors and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::authors::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<Self>> {
        list_page::fetch(db, Self::find_live(), query).await
    }

    /// Creates the seed's authors that no live author names yet: the
    /// invented authors of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_AUTHORS`), which `Hooks::seed` passes
    /// after it has checked the environment.
    ///
    /// - `db`: the connection to write with; the authors are written in one
    ///   transaction of their own.
    /// - `authors`: the authors to create, in order, so their ids grow in
    ///   that order.
    ///
    /// An author whose name a live author already has is left out, and the
    /// live author stays as it is, so seeding twice gives the result of
    /// seeding once. No index enforces that (authors may share a name), so
    /// two seeds that run at the same time may both write. `created_by` and
    /// `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many authors it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_authors<C>(db: &C, authors: &[SeedAuthor]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for author in authors {
            let same_name = Self::find_live().filter(Column::Name.eq(author.name));
            if same_name.count(&txn).await? > 0 {
                continue;
            }
            ActiveModel {
                name: ActiveValue::Set(author.name.to_owned()),
                description: ActiveValue::Set(author.description.map(str::to_owned)),
                image: ActiveValue::Set(author.image.map(str::to_owned)),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }
}
