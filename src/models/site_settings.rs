//! The site settings, „Oldalbeállítások” (parity NEW-03; ADR 0019 §5), on
//! top of the generated `site_settings` entity: the read of the one record
//! and its save under the safety net (ADR 0011 §7).
//!
//! **One record, no trash.** The table holds at most the row
//! [`RECORD_ID`] (the CHECK `site_settings_single_row`), which cannot be
//! deleted (ADR 0007 §4, ADR 0011 §1), so it has no `deleted_at` and no
//! [`super::trash::Trashable`] impl. Its history routes find it through
//! [`HistoryOwner`], which answers for [`RECORD_ID`] alone.
//!
//! **Before the first save** the table is empty: no migration writes the
//! row, the release-1 seed does after the cut-over import (ADR 0019 §5,
//! ADR 0025), and the pre-import invariant keeps the seed's tables empty
//! until then (`AGENTS.md`). [`Model::find_record`] then finds nothing, and
//! the admin API answers the empty record, whose version is
//! [`NEVER_SAVED_VERSION`]. The public read API, `GET /api/v1/settings`,
//! reads the record through [`Model::find_live_record`], the table's
//! live-row finder, and answers the empty record too (research: DECISIONS
//! R59 (D266)).
//!
//! **The save** ([`Model::save`]) takes the transaction, the actor, a
//! checked [`SiteSettingsInput`], the only value it writes (parity SHR-10),
//! and the version the save is based on (ADR 0064). It locks the row and
//! compares the version, as every admin update does
//! (`super::stale_save::check_stored`), then writes the row, the next
//! revision ([`SiteSettingsRevision`], built from the stored row) and its
//! entry through `revisions::record_save`, in the caller's transaction:
//! an `update` (or `revert`) entry, or the `create` entry and revision 1 of
//! the save that inserts the row. The entries carry no label: the record has
//! no name, and the log names it by its type (ADR 0011 §5).
//!
//! **Two first saves at once** cannot both insert: the insert does nothing
//! on a row that another transaction inserted (`ON CONFLICT (id) DO
//! NOTHING`, which waits for that transaction to end), and the save then
//! compares its version with the row that the other one committed, so it is
//! refused as `409 record_changed` unless it overwrites on purpose, as a save
//! after any other save is. That needs `READ COMMITTED`, under which the
//! save's next statement sees the other one's row, so the save's transaction
//! begins with [`begin_save`], whatever the database's default level.
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: the
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an update sets `updated_at` to `Expr::current_timestamp()`,
//! so the row, its revision and its entry carry one instant, the start of
//! the transaction.

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, IsolationLevel, QuerySelect, TryInsertResult,
};

pub use super::_entities::site_settings::{ActiveModel, Column, Entity, Model, Relation};
use super::{
    history::HistoryOwner,
    revisions::{self, Save},
    stale_save::{BasedOn, check_stored},
};
use crate::domain::{
    activity::Actor,
    revision::{Reason, UnknownRevertOf},
    site_settings::{
        NEVER_SAVED_VERSION, Phone, RECORD_ID, SiteSettingsInput, SiteSettingsRevision, is_record,
    },
    stale_save::check,
};

/// The `site_settings` entity, under the name Loco's generated models use.
pub type SiteSettings = Entity;

/// The history of the settings record reads like any other's
/// (`controllers::admin::history`, recipe 14 of the project skill), with
/// one difference: the record has no trash, and it has a history to show
/// before its first save too, an empty one, as it has a record to show
/// (the empty record). So record [`RECORD_ID`] always shows its history,
/// and every other id is a record that cannot exist, `404 not_found`.
impl HistoryOwner for Entity {
    type Snapshot = SiteSettingsRevision;

    /// Whether `id` is [`RECORD_ID`]; no query runs.
    ///
    /// - `_db`: unused: the answer needs no row.
    /// - `id`: the id of the request's path.
    fn shows_history(
        _db: &DatabaseConnection,
        id: i64,
    ) -> impl Future<Output = ModelResult<bool>> + Send {
        std::future::ready(Ok(is_record(id)))
    }
}

/// A stored `phones` value that is not a list of phones: a defect in the
/// stored data, which the save never writes and the CHECK
/// `site_settings_phones_array` holds to an array.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the site settings' phones are not a list of {{\"number\", \"label\"}} objects: {reason}")]
pub struct UnreadablePhones {
    /// Why the value could not be read.
    pub reason: String,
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
    /// (recipe 7 steps 5 and 6 of the project skill), and the save sets the
    /// audit columns itself (ADR 0011 §2, §7).
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

/// The columns that the insert and the update both write from the checked
/// fields; the others stay unset.
///
/// - `actor`: who saves the record; its user id becomes `updated_by`.
/// - `input`: the checked fields.
fn saved_columns(actor: Actor, input: &SiteSettingsInput) -> ModelResult<ActiveModel> {
    Ok(ActiveModel {
        address: ActiveValue::Set(input.address().map(str::to_owned)),
        phones: ActiveValue::Set(serde_json::to_value(input.phones()).map_err(ModelError::wrap)?),
        contact_email: ActiveValue::Set(input.contact_email().map(str::to_owned)),
        footer_email: ActiveValue::Set(input.footer_email().map(str::to_owned)),
        om_identifier: ActiveValue::Set(input.om_identifier().map(str::to_owned)),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    })
}

/// Writes the revision and the entry of a stored save
/// (`revisions::record_save_or_seed`), without a label (ADR 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `record`: the record as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that the save was loaded from, if any.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// # Errors
///
/// [`UnreadablePhones`] inside [`ModelError::Any`] for a stored `phones`
/// value that is no list of phones, and every error of
/// `revisions::record_save_or_seed`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    record: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = record.revision_snapshot()?;
    revisions::record_save_or_seed(
        txn,
        actor,
        Save {
            revert_of,
            request_id,
            ..Save::new(record.id, reason, &snapshot)
        },
    )
    .await
}

/// Begins the transaction of a settings save ([`Model::save`]) under `READ
/// COMMITTED`, whatever the `default_transaction_isolation` of the server,
/// the database or the role.
///
/// - `db`: the application's pool.
///
/// A first save that met another one's row inserts nothing and then reads
/// the record again, to compare its version with the row that the other
/// save committed (the module documentation). Only under `READ COMMITTED`
/// does that read see it. Under `REPEATABLE READ` or `SERIALIZABLE` the
/// transaction keeps the snapshot of its first statement, from before the
/// other save committed, so PostgreSQL refuses the insert itself as a
/// serialization failure ("could not serialize access due to concurrent
/// update"), a `500` where the editor should see `409 record_changed`.
/// sea-orm sets the level right after `BEGIN`, before any query, as
/// PostgreSQL requires; `models::pages::begin_new_page` does the same for
/// a new page's made slug.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_save(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

impl Model {
    /// The settings record, or `None` before its first save.
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_record<C>(db: &C) -> ModelResult<Option<Self>>
    where
        C: ConnectionTrait,
    {
        Ok(Entity::find_by_id(RECORD_ID).one(db).await?)
    }

    /// The settings record as the public read API reads it,
    /// `GET /api/v1/settings` (public-api.md §7.16), or `None` before its
    /// first save: the live-row finder of the table (ADR 0011 §3).
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// The record has no trash (ADR 0011 §1, ADR 0019 §5: it cannot be
    /// deleted), so the table has no `deleted_at` and every row is live:
    /// there is nothing to filter, and the finder reads what
    /// [`Model::find_record`] reads. A public module still calls it under
    /// this name, because the architecture check of `tests/architecture.rs`
    /// lets a public module read rows only through a finder named `live`.
    /// That check lists `site_settings` among the tables without a trash,
    /// lets their live-row finders go without a trash filter only while
    /// they read their own table alone, and fails once the table has a
    /// `deleted_at`, which this finder would then have to filter.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_record<C>(db: &C) -> ModelResult<Option<Self>>
    where
        C: ConnectionTrait,
    {
        // The same read as `find_record`, written out rather than called:
        // the check sees in this body alone that only this table is read
        // (a call of another function through `Self::` is beyond it).
        Ok(Entity::find_by_id(RECORD_ID).one(db).await?)
    }

    /// The settings record, locked until `txn` ends (`FOR NO KEY UPDATE`,
    /// the lock of `revisions::record_save` and of every admin update), or
    /// `None` while the table is empty.
    ///
    /// - `txn`: the save's transaction.
    async fn lock_record(txn: &DatabaseTransaction) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(RECORD_ID)
            .lock(sea_orm::sea_query::LockType::NoKeyUpdate)
            .one(txn)
            .await?)
    }

    /// The stored phone numbers, in display order.
    ///
    /// # Errors
    ///
    /// [`UnreadablePhones`] inside [`ModelError::Any`] when the stored value
    /// is no list of `{number, label}` objects, which the save never writes.
    pub fn phones(&self) -> ModelResult<Vec<Phone>> {
        serde_json::from_value(self.phones.clone()).map_err(|error| {
            ModelError::wrap(UnreadablePhones {
                reason: error.to_string(),
            })
        })
    }

    /// The record's revision snapshot: its fields as stored (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// The error of [`Model::phones`].
    pub fn revision_snapshot(&self) -> ModelResult<SiteSettingsRevision> {
        Ok(SiteSettingsRevision {
            address: self.address.clone(),
            phones: self.phones()?,
            contact_email: self.contact_email.clone(),
            footer_email: self.footer_email.clone(),
            om_identifier: self.om_identifier.clone(),
        })
    }

    /// Saves `input` as the settings record as `actor`, based on the version
    /// `based_on`, and returns the stored row: an update of the record, with
    /// its next revision and an `update` entry (`revert` for a save that was
    /// loaded from an earlier revision), or, while the table is empty, its
    /// insert, with revision 1 and a `create` entry, all in `txn` (ADR 0011
    /// §4, §5, §7).
    ///
    /// - `txn`: the save's transaction, begun with [`begin_save`] so that a
    ///   first save that met another one sees its row; the caller commits
    ///   it, or rolls it back on any error.
    /// - `actor`: who saves it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes `updated_by` (and `created_by` on the insert), or
    ///   [`Actor::System`], which leaves them NULL (ADR 0011 §2). So does
    ///   [`Actor::Import`], the release-1 seed, whose first save writes an
    ///   `import` revision and no entry of its own (ADR 0142).
    /// - `input`: the checked fields.
    /// - `based_on`: the version that the save is based on: the stored
    ///   record's `updated_at`, or [`NEVER_SAVED_VERSION`] for the empty
    ///   record, and whether it overwrites a newer one on purpose (ADR 0064).
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert").
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// A save that changes nothing still writes a revision and an entry that
    /// lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] holding a `RecordChanged` when the record's
    ///   version is not `based_on`'s and the save does not overwrite, the
    ///   empty record's included, before anything is written;
    /// - [`ModelError::Any`] holding an [`UnknownRevertOf`] for a
    ///   `revert_of` that names no revision of the record, also before the
    ///   first save, which has none;
    /// - [`UnreadablePhones`] inside [`ModelError::Any`] for a stored value
    ///   that is no list of phones;
    /// - every other error of `revisions::record_save`, among them a refused
    ///   activity entry, and [`ModelError::DbErr`] when a statement fails.
    pub async fn save(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &SiteSettingsInput,
        based_on: BasedOn,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        if let Some(stored) = Self::lock_record(txn).await? {
            check_stored(stored.updated_at, based_on)?;
            return Self::update(txn, actor, input, revert_of, request_id).await;
        }
        check(NEVER_SAVED_VERSION, based_on).map_err(ModelError::wrap)?;
        // A record without revisions has none to revert to; record_save
        // checks a `revert_of` only on an update.
        if let Some(revert_of) = revert_of {
            return Err(ModelError::wrap(UnknownRevertOf { revert_of }));
        }
        // Another save may insert the row after the lock found none. The
        // insert then waits for that transaction: once it commits, the
        // conflict inserts nothing, and once it rolls back, this one inserts.
        // `exec`, not `exec_with_returning`: Sea-ORM 2.0.4 answers a conflict
        // of the latter with `RecordNotFound`, as if the row had gone, and only
        // the former with `Conflicted`.
        let inserted = Entity::insert(ActiveModel {
            id: ActiveValue::Set(RECORD_ID),
            created_by: ActiveValue::Set(actor.user_id()),
            ..saved_columns(actor, input)?
        })
        .on_conflict_do_nothing()
        .exec(txn)
        .await?;
        // A statement of its own sees the row that the other save committed;
        // the row that this one inserted is locked already.
        let stored = Self::lock_record(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        match inserted {
            TryInsertResult::Inserted(_) => {
                record_save(txn, actor, &stored, Reason::Create, None, request_id).await?;
                Ok(stored)
            }
            // The other save's row: this one compares with its version now.
            TryInsertResult::Conflicted | TryInsertResult::Empty => {
                check_stored(stored.updated_at, based_on)?;
                Self::update(txn, actor, input, None, request_id).await
            }
        }
    }

    /// Writes `input` over the stored, locked record, then its revision and
    /// entry; the caller has compared the version.
    ///
    /// - `txn`, `actor`, `input`, `revert_of`, `request_id`: those of
    ///   [`Model::save`].
    async fn update(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &SiteSettingsInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        // The id addresses the row and is never part of the `SET` list.
        let record = Entity::update_many()
            .set(saved_columns(actor, input)?)
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(RECORD_ID))
            .exec_with_returning(txn)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        record_save(
            txn,
            actor,
            &record,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(record)
    }
}
