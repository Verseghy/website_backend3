//! Colleagues, „munkatársak”, the school's staff directory (parity COL-01,
//! COL-06), on top of the generated `colleagues` entity: the live-row
//! finders that every read of colleagues goes through (ADR 0011 §3).
//!
//! A colleague in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live colleagues can forget the filter. The word
//! `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! The list's name order leaves a leading `Dr. ` out
//! (`crate::domain::colleagues::LIST`, ADR 0020 §4); `super::list_page`
//! writes it into the SQL, so this module only passes the checked query on.
//!
//! The writes under the safety net (ADR 0011 §7) come with the colleague
//! forms. [`Model::seed_colleagues`] is the one write so far: the invented
//! colleagues of the development, test and E2E seed, which, like the seed's
//! labels and authors, carry no revision and no activity entry, because only
//! local databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): a colleague goes out only through
//! `crate::dtos::admin::colleagues::ColleagueResponse`.

use loco_rs::prelude::*;
use sea_orm::{DatabaseConnection, PaginatorTrait, Select, TransactionSession};

pub use super::_entities::colleagues::{ActiveModel, Column, Entity, Model};
use super::list_page::{self, Page};
use crate::domain::{list_query::ListQuery, seed::SeedColleague};

/// The `colleagues` entity, under the name Loco's generated models use.
pub type Colleagues = Entity;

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
    /// The select of every live colleague, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of
    /// colleagues starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live colleague with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the colleague's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no colleague has the id or it is
    /// in the trash, so a trashed colleague reads like a missing one; a
    /// database error otherwise.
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

    /// One page of the live colleagues and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::colleagues::LIST`).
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

    /// Creates the seed's colleagues that no live colleague names yet: the
    /// invented colleagues of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_COLLEAGUES`), which `Hooks::seed` passes
    /// after it has checked the environment.
    ///
    /// - `db`: the connection to write with; the colleagues are written in
    ///   one transaction of their own.
    /// - `colleagues`: the colleagues to create, in order, so their ids grow
    ///   in that order.
    ///
    /// A colleague whose name a live colleague already has is left out, and
    /// the live colleague stays as it is, so seeding twice gives the result
    /// of seeding once. No index enforces that (colleagues may share a
    /// name), so two seeds that run at the same time may both write.
    /// `created_by` and `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many colleagues it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_colleagues<C>(db: &C, colleagues: &[SeedColleague]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for colleague in colleagues {
            let same_name = Self::find_live().filter(Column::Name.eq(colleague.name));
            if same_name.count(&txn).await? > 0 {
                continue;
            }
            ActiveModel {
                name: ActiveValue::Set(colleague.name.to_owned()),
                jobs: ActiveValue::Set(colleague.jobs.map(str::to_owned)),
                image: ActiveValue::Set(colleague.image.map(str::to_owned)),
                category: ActiveValue::Set(colleague.category.code()),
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
