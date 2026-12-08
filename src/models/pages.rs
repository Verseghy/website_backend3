//! Information pages, „oldalak” (ADR 0018 §2; parity PAGE-01), on top of the
//! generated `pages` entity: the live-row finders that every read of pages
//! goes through (ADR 0011 §3), and the slug of a new page.
//!
//! A page in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every live finder starts from it.
//! Live is not public: a live page may be hidden, so a public read also asks
//! for `published` (ADR 0018 §2.2).
//!
//! The admin list reads [`PageRow`], which leaves the body out. The writes
//! under the safety net (ADR 0011 §7) come with the page forms; until then
//! [`Model::seed_pages`], the invented pages of the development, test and E2E
//! seed, is the one write, without a revision or an activity entry, as for
//! the authors (ADR 0040).

use std::collections::BTreeSet;

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, FromQueryResult, PaginatorTrait, QuerySelect, Select, TransactionSession,
};

pub use super::_entities::pages::{ActiveModel, Column, Entity, Model};
use super::list_page::{self, Page};
use crate::domain::{list_query::ListQuery, seed::SeedPage, slug};

/// The `pages` entity, under the name Loco's generated models use.
pub type Pages = Entity;

/// A page as the admin list shows it (ADR 0018 §2.5): never its body, which
/// may be long and which no list shows.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct PageRow {
    /// `pages.id`.
    pub id: i64,
    /// `pages.title`.
    pub title: String,
    /// `pages.slug`.
    pub slug: String,
    /// `pages.published`; `false` for a hidden page.
    pub published: bool,
    /// `pages.updated_at`.
    pub updated_at: DateTimeWithTimeZone,
}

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
    /// The select of every live page, hidden ones included: the live-row
    /// helper of ADR 0011 §3, which every other live finder of pages starts
    /// from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The select of every live page as a [`PageRow`]: the columns of the row
    /// alone.
    fn find_live_rows() -> Select<Entity> {
        Self::find_live().select_only().columns([
            Column::Id,
            Column::Title,
            Column::Slug,
            Column::Published,
            Column::UpdatedAt,
        ])
    }

    /// One page of the live pages, hidden ones included, and their total, as
    /// a checked list request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::pages::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<PageRow>> {
        list_page::fetch_rows(db, Self::find_live_rows(), query).await
    }

    /// The live page with `id`, a published or a hidden one, as the list
    /// shows it.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the page's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no page has the id or it is in the
    /// trash, so a trashed page reads like a missing one; a database error
    /// otherwise.
    pub async fn find_live_row_by_id<C>(db: &C, id: i64) -> ModelResult<PageRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_rows()
            .filter(Column::Id.eq(id))
            .into_model::<PageRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The slug of a new page: the one that `title` gives, with a number
    /// where a page, live or in the trash, already has it
    /// ([`slug::generate`], ADR 0018 §2.3).
    ///
    /// - `db`: the transaction that will insert the page.
    /// - `title`: the new page's title.
    ///
    /// Two transactions may get the same slug; the unique index then refuses
    /// the second insert.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn generate_slug<C>(db: &C, title: &str) -> ModelResult<String>
    where
        C: ConnectionTrait,
    {
        let taken: Vec<String> = Entity::find()
            .select_only()
            .column(Column::Slug)
            .into_tuple()
            .all(db)
            .await?;
        Ok(slug::generate(title, &BTreeSet::from_iter(taken)))
    }

    /// Creates the seed's pages that no live page names yet: the invented
    /// pages of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_PAGES`), which `Hooks::seed` passes after
    /// it has checked the environment.
    ///
    /// - `db`: the connection to write with; the pages are written in one
    ///   transaction of their own.
    /// - `pages`: the pages to create, in order, so their ids grow in that
    ///   order.
    ///
    /// A page whose title a live page already has is left out, as
    /// [`super::authors::Model::seed_authors`] leaves out a name. Each page
    /// gets the slug that its title gives ([`Model::generate_slug`]).
    ///
    /// Returns how many pages it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_pages<C>(db: &C, pages: &[SeedPage]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for page in pages {
            let same_title = Self::find_live().filter(Column::Title.eq(page.title));
            if same_title.count(&txn).await? > 0 {
                continue;
            }
            ActiveModel {
                title: ActiveValue::Set(page.title.to_owned()),
                slug: ActiveValue::Set(Self::generate_slug(&txn, page.title).await?),
                internal_note: ActiveValue::Set(page.internal_note.map(str::to_owned)),
                published: ActiveValue::Set(page.published),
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
