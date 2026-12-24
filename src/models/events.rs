//! The school calendar's events, „események” (parity EVT-01 to EVT-04), on
//! top of the generated `events` entity: the live-row finders that every read
//! of events goes through (ADR 0011 §3), the create and the edit, which
//! write an event under the safety net (ADR 0011 §7), and the three steps of
//! the trash (ADR 0011 §6).
//!
//! An event in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder of live events
//! here starts from it, so no read of live events can forget the filter. The
//! word `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill). The
//! admin list reads live rows too, unless its trash filter asks for the
//! trash ([`Model::list_trashed_page`], ADR 0011 §8). [`Model::find_trashed`]
//! is the opposite select, for the restore and the purge.
//! [`Model::ending_from_with_trashed`] is the one finder that reads live and
//! trashed events together, and says so in its name; only the read-only
//! `events_tz_report` task calls it.
//!
//! The start and the end are stored as instants (ADR 0010). This module
//! reads and writes them only as instants: the wall times of the API are
//! `crate::dtos::shared::EventWallTime`'s, a save's are converted by
//! `crate::domain::events::EventInput::check`, and the seed's by
//! `crate::domain::budapest`, the one conversion module (ADR 0010 point 5).
//!
//! **The public calendar** reads the live events that touch a range of
//! instants ([`Model::find_live_touching`], public-api.md §7.10, parity
//! EVT-05), the range that `crate::domain::calendar_month` converts from a
//! month's grid. No SQL here works out a day, a week or a month.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::events::EventInput`], the only value they write, so a
//! save can set the title, the description, the colour, the start and the
//! end and nothing else (parity SHR-10). Each writes the row, then the
//! event's next revision ([`EventRevision`], built from the stored row) and
//! the `create` or `update` entry (`revert` for an edit that was loaded from
//! an earlier revision), labelled with the title, that names it and, for an
//! edit, its changed fields, through `revisions::record_save`, in the
//! caller's transaction (ADR 0011 §4, §5, §7): a failure of any part fails
//! the save, and the caller's rollback leaves nothing behind. Every update
//! states the version that it is based on ([`Versioned`], ADR 0064).
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are
//! the actor's user id, NULL for the system; the instants are PostgreSQL's
//! (research: DECISIONS R15, D90): an insert leaves `created_at` and
//! `updated_at` to their `CURRENT_TIMESTAMP` defaults, and an edit sets
//! `updated_at` to `Expr::current_timestamp()`. The hook below therefore
//! stamps nothing.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) is the shared convention of `super::trash`, with
//! nothing of the events' own (ADR 0011 §3, §6, EVT-04): an event is content,
//! so its `delete`, `restore` and `purge` entries carry its title; no other
//! row refers to an event, so nothing refuses its delete or its purge; no
//! unique index covers its columns, so nothing refuses its restore; and it
//! owns no file, so its purge deletes the row and its revisions and nothing
//! else. The edit matches a live row only, so an event that a delete moves
//! to the trash while a form is open is a missing one for that form's save.
//!
//! **The seed's events** come from [`Model::seed_events`], the one write
//! outside the safety net: the invented events of the development, test and
//! E2E seed, which, like the seed's labels and authors, carry no revision and
//! no activity entry, because only local databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): an event goes out only through
//! `crate::dtos::admin::events::EventResponse` and, publicly, through
//! `crate::dtos::v1::events::Event`.

use core::ops::Range;

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, IntoSimpleExpr, PaginatorTrait, Select,
    TransactionSession,
};

pub use super::_entities::events::{ActiveModel, Column, Entity, Model};
use super::{
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::Actor,
    budapest,
    events::{EventInput, EventRevision},
    list_query::ListQuery,
    revision::Reason,
    seed::SeedEvent,
};

/// The `events` entity, under the name Loco's generated models use.
pub type Events = Entity;

/// Events join the shared trash convention (`super::trash`, recipe 13): the
/// steps of [`ActiveModel`], the list of the trash, the global trash
/// (`controllers::admin::trash::REGISTRY`) and the history
/// (`controllers::admin::history`, recipe 14) read them through this.
impl Trashable for Entity {
    type Snapshot = EventRevision;

    /// The event's title: an event is content, not a person (ADR 0011 §5).
    ///
    /// - `record`: the stored event.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.title.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Title.into_simple_expr())
    }
}

/// Every update of an event states the version that it is based on (ADR
/// 0064).
impl Versioned for Entity {
    fn live_rows() -> Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

/// Why [`ActiveModel::edit`] refused an event before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditEventError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the event's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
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

    /// The live events that touch `instants`, the earliest start first, and
    /// of two that start at one instant the lower id first: what the public
    /// calendar shows on a month's grid (public-api.md §7.10, ADR 0010 point
    /// 8, parity EVT-05).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `instants`: the grid, from its first instant to the first one after
    ///   it (`CalendarMonth::grid_bounds`).
    ///
    /// An event touches the range when it ends at or after its start and
    /// starts before its end, so the start is inclusive for the event's end
    /// and the end is exclusive for its start (§7.10). An event that starts
    /// before the range and ends after it touches it too. Not paged and not
    /// capped (§10).
    ///
    /// One query, which compares the bare columns, so that the index
    /// `events_starts_at_ends_at_idx`, made for it, can serve it; PostgreSQL
    /// uses it where it saves reads, for the older months of a long
    /// calendar, and scans a table as small as the school's.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_touching<C>(
        db: &C,
        instants: Range<DateTime<Utc>>,
    ) -> ModelResult<Vec<Self>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live()
            .filter(Column::EndsAt.gte(instants.start.fixed_offset()))
            .filter(Column::StartsAt.lt(instants.end.fixed_offset()))
            .order_by_asc(Column::StartsAt)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// The select of every event in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The event with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the event's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no event has the id or it is
    /// live; a database error otherwise.
    pub async fn find_trashed_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_trashed()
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

    /// One page of the events in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request with the trash
    /// filter asks ([`trash::trashed_page`]): the live list's sorts and
    /// search, the latest start first by default.
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot.
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(Self, Deletion)>> {
        trash::trashed_page::<Entity>(db, query).await
    }

    /// Every event that ends at or after `from`, those in the trash
    /// included, by id: what the read-only task `events_tz_report` lists
    /// (ADR 0010, Consequences; ADR 0041 §3 step 5). A trashed event is read
    /// too, because its restore brings back its stored instants, whose wall
    /// times a tz-data bump moves like any other's; its `deleted_at` tells
    /// it apart. Which events count as the "future events" of those ADRs,
    /// these and the cut that the task passes as `from`, is the
    /// maintainer's reading (2026-12-18, DECISIONS R60, D275). Nothing
    /// that answers a request calls this.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `from`: the earliest end to list.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn ending_from_with_trashed<C>(db: &C, from: DateTime<Utc>) -> ModelResult<Vec<Self>>
    where
        C: ConnectionTrait,
    {
        Ok(Entity::find()
            .filter(Column::EndsAt.gte(from.fixed_offset()))
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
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

    /// Creates an event as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it: the signed-in account
    ///   ([`Actor::User`]), whose id becomes `created_by` and `updated_by`,
    ///   or [`Actor::System`], which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked fields, with the start and the end as the
    ///   instants to store.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`. The
    /// entry is labelled with the title, so the log stays readable after a
    /// purge (ADR 0011 §5).
    ///
    /// # Errors
    ///
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails, a CHECK of the
    ///   table included, which [`EventInput::check`] keeps from happening.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &EventInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let user_id = actor.user_id();
        let event = ActiveModel {
            created_by: ActiveValue::Set(user_id),
            // `id`, the instants of the audit and the trash columns stay
            // unset: the INSERT leaves them out, and the database fills them
            // in.
            ..fields_of(input, actor)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &event, Reason::Create, None, request_id).await?;
        Ok(event)
    }

    /// The event's revision snapshot: its editable fields as stored
    /// (ADR 0011 §4), the start and the end as the stored instants in UTC.
    #[must_use]
    pub fn revision_snapshot(&self) -> EventRevision {
        EventRevision {
            title: self.title.clone(),
            description: self.description.clone(),
            color: self.color.clone(),
            starts_at: self.starts_at.to_utc(),
            ends_at: self.ends_at.to_utc(),
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live event as `actor`: the row, then its
    /// next revision and the `update` entry (`revert` for a save that was
    /// loaded from an earlier revision) with the names of the fields that
    /// changed since the latest revision, in `txn` (ADR 0011 §7), and returns
    /// the stored row.
    ///
    /// - `self`: the event, from a stored row (`into_active_model`). Only
    ///   its `id` is read: the columns the edit writes come from `input`, so
    ///   a column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked fields.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// One `UPDATE ... WHERE id = $id AND deleted_at IS NULL RETURNING *`
    /// writes the row, with `updated_at` set to `CURRENT_TIMESTAMP`, the
    /// start of `txn`. An event that was moved to the trash after the caller
    /// read it matches nothing. A save that changes nothing still writes a
    /// revision and an entry that lists no field: ADR 0011 §4 writes one
    /// revision per update. The changed fields compare the stored instants,
    /// so a save that keeps the wall times lists neither time.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditEventError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live event has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the event
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &EventInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditEventError::NoId)),
        };
        // The id addresses the row and is never part of the `SET` list.
        let event = Entity::update_many()
            .set(fields_of(input, actor))
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        record_save(
            txn,
            actor,
            &event,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(event)
    }

    /// Moves this live event to the trash as `actor`, with a `delete` entry
    /// that carries its title ([`trash::move_to_trash`]), and returns the
    /// stored row. Every live finder leaves it out from then on, so the
    /// public calendar will not show it (ADR 0011 §3).
    ///
    /// - `self`: the event, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live event has the id, and
    /// every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed event back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row. Nothing refuses it:
    /// no unique index covers an event's columns, and an event depends on no
    /// content record (its audit columns name accounts, which the restore
    /// refusals of ADR 0011 §3 do not count).
    ///
    /// - `self`: the event, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed event has the id, and
    /// every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed event for good as `actor`, with its revisions
    /// and a `purge` entry that keeps its title ([`trash::purge`]), and
    /// returns the row as it was. An event owns no file and no other row
    /// refers to it, so the row and its revisions are all that go
    /// (ADR 0011 §6).
    ///
    /// - `self`: the event, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, which becomes a
    ///   permanent-delete transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed event has the id, and
    /// every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }
}

/// The columns that a save writes: the checked fields and `updated_by`, and
/// nothing else (parity SHR-10). The create adds `created_by`.
///
/// - `input`: the checked fields; the start and the end are already the
///   instants to store.
/// - `actor`: who saves; its user id, NULL for the system.
fn fields_of(input: &EventInput, actor: Actor) -> ActiveModel {
    ActiveModel {
        title: ActiveValue::Set(input.title().to_owned()),
        description: ActiveValue::Set(input.description().map(str::to_owned)),
        color: ActiveValue::Set(input.color().to_owned()),
        starts_at: ActiveValue::Set(input.starts_at().into()),
        ends_at: ActiveValue::Set(input.ends_at().into()),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes the revision of a save of `event` and its activity entry, labelled
/// with the title (ADR 0011 §4, §5): the second half of [`Model::create`] and
/// [`ActiveModel::edit`].
///
/// - `txn`: the save's transaction, which wrote `event`.
/// - `actor`: who saved it.
/// - `event`: the stored row after the write; the snapshot is built from
///   it, so the revision is the record as the database holds it.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    event: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = event.revision_snapshot();
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(event.title.clone()),
            request_id,
            ..Save::new(event.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}
