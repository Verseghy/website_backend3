//! The school calendar's events, „események” (parity EVT-01 to EVT-03), on
//! top of the generated `events` entity: the live-row finders that every read
//! of events goes through (ADR 0011 §3), and the create and the edit, which
//! write an event under the safety net (ADR 0011 §7).
//!
//! An event in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live events can forget the filter. The word `live`
//! in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! The start and the end are stored as instants (ADR 0010). This module
//! reads and writes them only as instants: the wall times of the API are
//! `crate::dtos::shared::EventWallTime`'s, a save's are converted by
//! `crate::domain::events::EventInput::check`, and the seed's by
//! `crate::domain::budapest`, the one conversion module (ADR 0010 point 5).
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
//! **The trash.** Events have no trash route yet: the trash of events comes
//! with its own slice. [`Trashable`] is implemented already, because the
//! history routes read through it (recipe 14), and the edit matches a live
//! row only, so an event that something moves to the trash meanwhile is a
//! missing one.
//!
//! **The seed's events** come from [`Model::seed_events`], the one write
//! outside the safety net: the invented events of the development, test and
//! E2E seed, which, like the seed's labels and authors, carry no revision and
//! no activity entry, because only local databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): an event goes out only through
//! `crate::dtos::admin::events::EventResponse`.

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
    trash::Trashable,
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

/// The history of an event reads like any other's (`controllers::admin::history`,
/// recipe 14). Events have no trash route yet, and none is in the global
/// trash (`controllers::admin::trash::REGISTRY`): the trash comes with its own
/// slice.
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
