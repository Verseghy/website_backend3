//! The school calendar's events, „események” (parity EVT-01), on top of the
//! generated `events` entity: the live-row finders that every read of events
//! goes through (ADR 0011 §3).
//!
//! An event in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live events can forget the filter. The word `live`
//! in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! The start and the end are stored as instants (ADR 0010). This module
//! reads and writes them only as instants: the wall times of the API are
//! `crate::dtos::shared::EventWallTime`'s, and the seed's are converted by
//! `crate::domain::budapest`, the one conversion module (ADR 0010 point 5).
//!
//! The writes under the safety net (ADR 0011 §7) come with the event forms.
//! [`Model::seed_events`] is the one write so far: the invented events of the
//! development, test and E2E seed, which, like the seed's labels and
//! authors, carry no revision and no activity entry, because only local
//! databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): an event goes out only through
//! `crate::dtos::admin::events::EventResponse`.

use loco_rs::prelude::*;
use sea_orm::{DatabaseConnection, PaginatorTrait, Select, TransactionSession};

pub use super::_entities::events::{ActiveModel, Column, Entity, Model};
use super::list_page::{self, Page};
use crate::domain::{budapest, list_query::ListQuery, seed::SeedEvent};

/// The `events` entity, under the name Loco's generated models use.
pub type Events = Entity;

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
    /// The select of every live event, those not in the trash: the live-row
    /// helper of ADR 0011 §3, which every other finder of events starts
    /// from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live event with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the event's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no event has the id or it is in
    /// the trash, so a trashed event reads like a missing one; a database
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

    /// One page of the live events and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::events::LIST`).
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

    /// Creates the seed's events that no live event names yet: the invented
    /// events of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_EVENTS`), which `Hooks::seed` passes after
    /// it has checked the environment.
    ///
    /// - `db`: the connection to write with; the events are written in one
    ///   transaction of their own.
    /// - `events`: the events to create, in order, so their ids grow in that
    ///   order.
    ///
    /// An event whose title a live event already has is left out, and the
    /// live event stays as it is, so seeding twice gives the result of
    /// seeding once. No index enforces that (events may share a title), so
    /// two seeds that run at the same time may both write. Each wall time
    /// becomes its instant through `budapest::wall_to_instant`, the earlier
    /// one in the repeated autumn hour (ADR 0010 point 6). `created_by` and
    /// `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many events it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::Message`] when a wall time has no instant (one that the
    /// spring change skips), and [`ModelError::DbErr`] when a query fails,
    /// the table's checks included. Nothing is written then.
    pub async fn seed_events<C>(db: &C, events: &[SeedEvent]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for event in events {
            let same_title = Self::find_live().filter(Column::Title.eq(event.title));
            if same_title.count(&txn).await? > 0 {
                continue;
            }
            let instant = |wall| {
                budapest::wall_to_instant(wall).map_err(|error| {
                    ModelError::Message(format!(
                        "a wall time of the seed event {:?}: {error}",
                        event.title
                    ))
                })
            };
            ActiveModel {
                title: ActiveValue::Set(event.title.to_owned()),
                description: ActiveValue::Set(event.description.map(str::to_owned)),
                color: ActiveValue::Set(event.color.to_owned()),
                starts_at: ActiveValue::Set(instant(event.starts_at)?.into()),
                ends_at: ActiveValue::Set(instant(event.ends_at)?.into()),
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
