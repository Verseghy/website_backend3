//! The canteen's days, „menzanapok” (parity CAN-01, CAN-02, CAN-04; ADR
//! 0018 §4), on top of the generated `canteen_days` entity: the live-row
//! finders that every read of canteen days goes through (ADR 0011 §3), the
//! rows of the „Menzanapok” list, each day with its dishes, the days of one
//! week of the week view, „Heti étlap” ([`Model::live_rows_between`], ADR
//! 0018 §4.2), the create and the edit of the single-day form, which write a
//! day and its dishes under the safety net (ADR 0011 §7, ADR 0018 §4.5), the
//! week save of the week editor ([`week_save`], §4.4), and the three steps
//! of the trash.
//!
//! A day in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every other live finder here starts
//! from it, so no read of live days can forget the filter. The word `live`
//! in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill). The
//! history routes read a day's revisions and entries through its
//! [`Trashable`] impl (recipe 14 of the project skill).
//!
//! **The public API** reads one ISO week of live days, or this week and the
//! next, with [`Model::live_rows_with_live_dishes_between`] (public-api.md
//! §7.8, §7.9, parity CAN-05, PUB-08): the week view's days, each with its
//! live dishes only, so that neither a day nor a dish in the trash reaches
//! `/api/v1` (ADR 0011 §3).
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) follows `super::trash` (recipe 13 of the project
//! skill; parity CAN-01, CAN-04; ADR 0011 §3, §6, ADR 0018 §4.1). Nothing
//! depends on a day, so nothing refuses its delete or its purge.
//!
//! - **A delete frees the date.** [`LIVE_DATE_INDEX`] covers the live days
//!   only, so a new day may take the date of one in the trash (ADR 0018
//!   §4.1: "re-entering a deleted day is normal"). The day keeps its links
//!   to its dishes in the trash.
//! - **A restore brings the day back as it was deleted.** It is refused
//!   while another live day has the date, by the index, which aborts the
//!   transaction, and, before any write, while one of its dishes is in the
//!   trash (`crate::domain::canteen::check_restore`): a restore never brings
//!   back a day that depends on a row in the trash (ADR 0011 §3). It does
//!   not count the dishes: a legacy day that the import kept with fewer than
//!   2 (data-migration.md §8, D7) comes back with them, also through the
//!   undo of a delete and the global trash, and the rule of 2 or 3 meets it
//!   at its next save (research: DECISIONS R66 (D305); ADR 0018 §4.1's
//!   editorial note). Each refusal is a
//!   `crate::domain::canteen::RestoreRefusal` ([`restore_refusal`]); the
//!   date's names the date of the locked row.
//! - **A restore and a dish's delete run one after the other.** The restore
//!   locks the day's row, then its dishes `FOR SHARE` in either state
//!   (`super::dishes::Model::lock_by_ids`), the lock that a day save takes
//!   on them, which a dish's delete waits for and which waits for that
//!   delete: a restore that came second reads the dish in the trash and is
//!   refused, and a delete that came second reads the restored day among
//!   the live days that use the dish and is refused (`super::dishes`).
//! - **A purge removes the row, its links and its revisions** (ADR 0011 §6):
//!   the links go with the row through the foreign key's `ON DELETE
//!   CASCADE`, the dishes stay, and a dish that only this day held may then
//!   be deleted for good. Its `DELETE` matches only a day in the trash, and
//!   a restore locks the row first, so of a restore and a purge of one day
//!   only the first happens.
//! - Every step runs in a transaction from [`begin_trash_step`], under `READ
//!   COMMITTED`: a locking read that waited sees what was committed
//!   meanwhile only under that level.
//!
//! **The date** is stored as the instant of the day's Europe/Budapest
//! midnight (ADR 0010 point 2). This module reads and writes it only as an
//! instant: the calendar day of the API is `crate::dtos::shared::CalendarDate`'s,
//! a save's comes checked and converted from
//! `crate::domain::canteen::CanteenDayInput`, and the seed's and a
//! revision's are converted by `crate::domain::budapest`, the one conversion
//! module (ADR 0010 point 5). One live day per date is the rule of the unique
//! index [`LIVE_DATE_INDEX`] over the Budapest date, which a save's write
//! meets: its refusal is `ModelError::EntityAlreadyExists`, which the
//! handlers answer `409 canteen.date_taken`, never a lookup before the write
//! that a concurrent save could race (recipe 12 step 3).
//!
//! **The dishes of a listed day** ([`CanteenDayRow`]) come in the same
//! statement as the day, as three arrays over its `canteen_day_dishes` rows
//! in slot order: the ids, the names and the stored courses. A list reads its
//! page and its total in one snapshot (`super::list_page`), so a day and its
//! dishes are always read together, as one save left them;
//! `crate::domain::canteen::listed_dishes` then orders them by course. Each
//! array orders by `position`, which is unique per day
//! (`canteen_day_dishes_canteen_day_id_position_key`), so the three agree on
//! the order. The arrays list a day's links as stored, trashed dishes
//! included: the form shows such a link at its slot, marked, and a save
//! refuses it there, so the editor sees which dish to replace, where a form
//! that did not know the link would drop it unseen. A live day should never
//! hold a trashed dish: the dish trash refuses to trash a dish that a live
//! day uses (`super::dishes`), and the restore of a day refuses one whose
//! dish is in the trash (ADR 0011 §3); a link to one would still be
//! listed. A day in the trash lists its dishes in the same way, so the list
//! of the trash shows the dishes that a restore would bring back.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked `CanteenDayInput`, the only value
//! they write, so a save sets the date and the dishes and nothing else
//! (parity SHR-10). Each locks the live rows of all the save's dishes
//! `FOR SHARE` (`super::dishes::Model::lock_live_ids`), so none goes to the
//! trash before the save ends, and refuses one that is missing or in the
//! trash at its slot (`field_unavailable_record` on `dish_ids.<slot>`), also
//! one that the day had already: a live day holds 2 or 3 live dishes (ADR
//! 0018 §4.4, §4.5), as a post's author, which a live post depends on too,
//! is checked on every save (ADR 0011 §3; only a tag, a post's label, may
//! stay from the trash, research: DECISIONS R48 (D208)). Then it writes
//! the day's row, an `UPDATE` that also runs when only the dishes changed
//! (ADR 0011 §2: a relation's change updates the parent's audit columns),
//! then the day's links, deleted and inserted again in position order in the
//! same transaction (ADR 0018 §4.1, `super::canteen_day_dishes`), then the
//! day's next revision ([`CanteenDayRevision`], built from the stored rows)
//! and the `create` or `update` entry (`revert` for an edit that was loaded
//! from an earlier revision) that names it, through `revisions::record_save`
//! (ADR 0011 §4, §5, §7). The entries carry the day's calendar day,
//! `YYYY-MM-DD`: a canteen day is content (ADR 0011 §5), and its date is
//! what names it, in the entries of the trash too. The week editor's save
//! ([`week_save`], ADR 0018 §4.4) writes each day of a week through these
//! writes and the trash step, in one transaction.
//! [`Model::seed_canteen_days`] writes the invented days of the
//! development, test and E2E seed, which, like the seed's labels and
//! events, carry no revision and no activity entry, because only local
//! databases ever hold them (ADR 0040).
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: an
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an edit sets `updated_at` to `Expr::current_timestamp()`, so
//! the row, its revision and its entry carry one instant, the start of the
//! transaction.
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): a day goes out only through
//! `crate::dtos::admin::canteen_days::CanteenDayResponse`, and to the public
//! API through `crate::dtos::v1::canteen::CanteenDay`.

use chrono::NaiveDate;
use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, FromQueryResult, IsolationLevel, PaginatorTrait,
    QueryOrder, QuerySelect, Select, TransactionSession, TransactionTrait, sea_query::LockType,
};

pub use super::_entities::canteen_days::{ActiveModel, Column, Entity, Model};
use super::{
    canteen_day_dishes, dishes,
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
    unique_index,
};
use crate::domain::{
    activity::Actor,
    budapest,
    canteen::{
        self, CanteenDayInput, CanteenDayRevision, DayDish, RestoreRefusal, RestoredDish,
        StoredDishesError,
    },
    date_text,
    list_query::ListQuery,
    revision::Reason,
    seed::SeedCanteenDay,
};

pub mod week_save;

/// The `canteen_days` entity, under the name Loco's generated models use.
pub type CanteenDays = Entity;

/// The partial unique index that keeps one live day per Budapest date (ADR
/// 0018 §4.1): a day in the trash does not hold its date.
pub const LIVE_DATE_INDEX: &str = "canteen_days_live_date";

/// A day's calendar day in SQL, `YYYY-MM-DD`, over the stored midnight: the
/// SQL form of [`Trashable::entry_label`], for the global trash. `$1` binds
/// `budapest::ZONE_NAME` (ADR 0010 point 10: SQL names the school's zone).
const DAY_LABEL_SQL: &str = "to_char((canteen_days.date AT TIME ZONE $1), 'YYYY-MM-DD')";

/// The ids of a day's dishes in a select of `canteen_days`, in slot order:
/// an empty array for a day without links, never NULL.
const DISH_IDS_SQL: &str = "ARRAY(SELECT dishes.id FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     ORDER BY canteen_day_dishes.position)";

/// The names of a day's dishes, in the order of [`DISH_IDS_SQL`].
const DISH_NAMES_SQL: &str = "ARRAY(SELECT dishes.name FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     ORDER BY canteen_day_dishes.position)";

/// The stored courses of a day's dishes (`dishes.course`, 0 to 2), in the
/// order of [`DISH_IDS_SQL`].
const DISH_COURSES_SQL: &str = "ARRAY(SELECT dishes.course FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     ORDER BY canteen_day_dishes.position)";

/// The ids of a day's live dishes, those not in the trash, in slot order:
/// what the public API lists of a day ([`Model::live_rows_with_live_dishes_between`],
/// public-api.md §7.8). An empty array for a day without one, never NULL.
const LIVE_DISH_IDS_SQL: &str = "ARRAY(SELECT dishes.id FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     AND dishes.deleted_at IS NULL \
     ORDER BY canteen_day_dishes.position)";

/// The names of a day's live dishes, in the order of [`LIVE_DISH_IDS_SQL`].
const LIVE_DISH_NAMES_SQL: &str = "ARRAY(SELECT dishes.name FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     AND dishes.deleted_at IS NULL \
     ORDER BY canteen_day_dishes.position)";

/// The stored courses of a day's live dishes, in the order of
/// [`LIVE_DISH_IDS_SQL`].
const LIVE_DISH_COURSES_SQL: &str = "ARRAY(SELECT dishes.course FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     AND dishes.deleted_at IS NULL \
     ORDER BY canteen_day_dishes.position)";

/// The days whose Budapest calendar day is from `$1` to `$2`, both bound as
/// dates: the reads of one week, the week view's ([`Model::live_rows_between`]),
/// and of one week or two, the public API's
/// ([`Model::live_rows_with_live_dishes_between`]). The expression is the
/// one-live-day index's, [`LIVE_DATE_INDEX`], zone and all, so that PostgreSQL
/// can read a week's live days from that index; a bound zone would be a
/// different expression to the planner. Comparing the
/// calendar days, and not the stored instants with two converted midnights,
/// also takes a week whose first or last day has no Budapest midnight
/// (ADR 0010 point 2), which no stored day can have.
const DAYS_BETWEEN_SQL: &str =
    "((canteen_days.date AT TIME ZONE 'Europe/Budapest')::date) BETWEEN $1 AND $2";

/// A day's Budapest calendar day, by which [`DAYS_BETWEEN_SQL`] compares.
const DAY_SQL: &str = "(canteen_days.date AT TIME ZONE 'Europe/Budapest')::date";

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

/// The history and the trash of a canteen day read and write like any
/// other's (`controllers::admin::history`, recipe 14 of the project skill;
/// `super::trash`, recipe 13): the handlers find the record and its
/// revisions through this trait, and the global trash lists a day under its
/// calendar day (`controllers::admin::trash::REGISTRY`).
impl Trashable for Entity {
    type Snapshot = CanteenDayRevision;

    /// The day's calendar day, `YYYY-MM-DD`: a canteen day is content, not a
    /// person (ADR 0011 §5), and its date is what names it on every screen.
    /// `None` only for a stored date that is not a Budapest midnight, which
    /// the table's CHECK refuses.
    ///
    /// - `record`: the stored day.
    fn entry_label(record: &Model) -> Option<String> {
        record.day().ok().map(date_text::format_date)
    }

    fn label_expr() -> Option<Expr> {
        Some(Expr::cust_with_values(DAY_LABEL_SQL, [budapest::ZONE_NAME]))
    }
}

/// Every update of a canteen day states the version that it is based on
/// (ADR 0064).
impl Versioned for Entity {
    fn live_rows() -> sea_orm::Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

/// Why [`ActiveModel::edit`] refused a canteen day before it wrote anything.
/// A programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditCanteenDayError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the canteen day's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// The refusal of a restore by the day's date or by its dishes (ADR 0011
/// §3, ADR 0018 §4.1), for the caller's `409`
/// (`crate::dtos::admin::canteen_days::restore_refusal_envelope`).
///
/// - `error`: the error of [`ActiveModel::restore`].
///
/// `None` for every other error.
#[must_use]
pub fn restore_refusal(error: &ModelError) -> Option<&RestoreRefusal> {
    match error {
        ModelError::Any(source) => source.downcast_ref(),
        _ => None,
    }
}

/// Begins the transaction of a step of a canteen day's trash
/// ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
/// [`ActiveModel::purge`]) under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role.
///
/// - `db`: the application's pool.
///
/// A restore locks the day's dishes and reads them with the same statement.
/// When the lock waited for a dish's delete, `READ COMMITTED` reads the dish
/// as the delete left it, in the trash, and the restore is refused; a
/// stricter level fails with a serialization error instead, a `500`. A
/// restore and a purge that meet a step of the same day committed meanwhile
/// find the row on the other side of the trash (`404`) for the same reason,
/// as the dishes' steps do (`super::dishes::begin_trash_step`). sea-orm sets
/// the level right after `BEGIN`, before any query, as PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_trash_step(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// Locks the live rows of all the dishes of a save, and refuses the save
/// when one of them is missing or in the trash.
///
/// - `txn`: the save's transaction, which keeps the locks until it ends.
/// - `input`: the checked save.
///
/// A dish that the day had before the save is asked about too: a live day
/// holds 2 or 3 live dishes (ADR 0018 §4.4, §4.5; the module documentation
/// says why). The locks keep every dish of the day out of the trash until
/// the save ends, so the dish trash's check of the days that use a dish sees
/// the day as this save leaves it.
///
/// # Errors
///
/// A [`crate::domain::input::FieldError`] inside [`ModelError::Any`] with
/// `field_unavailable_record` on the slot of the first such dish
/// (`CanteenDayInput::unavailable_dish`), which `revisions::refused_field`
/// finds; a database error otherwise.
async fn check_dishes(txn: &DatabaseTransaction, input: &CanteenDayInput) -> ModelResult<()> {
    let live = dishes::Model::lock_live_ids(txn, &input.dish_id_set()).await?;
    match input.unavailable_dish(&live) {
        Some(refused) => Err(ModelError::wrap(refused)),
        None => Ok(()),
    }
}

/// Writes the revision and the entry of a stored canteen day save
/// (`revisions::record_save`), labelled with the day (ADR 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `day`: the day as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that an edit was loaded from, if any.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// The snapshot's dishes are read back from the stored links, in position
/// order, so the revision is the day as the database holds it.
///
/// # Errors
///
/// The errors of [`Model::revision_snapshot`] and of
/// `revisions::record_save`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    day: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = day.revision_snapshot(txn).await?;
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(date_text::format_date(snapshot.date)),
            request_id,
            ..Save::new(day.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}

/// A canteen day as its list and its record read it: the day and its
/// dishes, in one row.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct CanteenDayRow {
    /// `canteen_days.id`.
    pub id: i64,
    /// `canteen_days.date`, the instant of the day's Europe/Budapest
    /// midnight.
    pub date: DateTimeWithTimeZone,
    /// `canteen_days.updated_at`, the version that an edit states (ADR
    /// 0064).
    pub updated_at: DateTimeWithTimeZone,
    /// The ids of the day's dishes, in slot order.
    pub dish_ids: Vec<i64>,
    /// Their names, in the same order.
    pub dish_names: Vec<String>,
    /// Their stored courses, in the same order.
    pub dish_courses: Vec<i16>,
}

/// A canteen day in the trash as its list reads it: the [`CanteenDayRow`]
/// and the audit columns of the delete, which `trash::with_deletions` turns
/// into a [`Deletion`].
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
struct TrashedCanteenDayRow {
    /// The day's columns, read under their own names.
    #[sea_orm(nested)]
    day: CanteenDayRow,
    /// `canteen_days.deleted_at`, set for every day in the trash.
    deleted_at: DateTimeWithTimeZone,
    /// `canteen_days.deleted_by`; NULL for the system.
    deleted_by: Option<i64>,
}

impl CanteenDayRow {
    /// The day's dishes, by course, two of one course in slot order, as the
    /// list shows them (`crate::domain::canteen::listed_dishes`).
    ///
    /// # Errors
    ///
    /// A [`StoredDishesError`] for a stored course that is none of the three,
    /// or arrays of different lengths: a defect in the stored data or in the
    /// query, never the client's.
    pub fn listed_dishes(&self) -> Result<Vec<DayDish>, StoredDishesError> {
        canteen::listed_dishes(
            self.dish_ids.clone(),
            self.dish_names.clone(),
            self.dish_courses.clone(),
        )
    }
}

impl Model {
    /// The select of every live canteen day, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of canteen
    /// days starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The select of the live days as [`CanteenDayRow`]s: the day's id, date
    /// and version with the arrays of its dishes.
    #[must_use]
    pub fn find_live_rows() -> Select<Entity> {
        Self::rows_of(Self::find_live())
    }

    /// `days` as [`CanteenDayRow`]s: the day's id, date and version with the
    /// arrays of its dishes, in one row per day.
    ///
    /// - `days`: the days to read, the live ones or those in the trash.
    fn rows_of(days: Select<Entity>) -> Select<Entity> {
        days.select_only()
            .columns([Column::Id, Column::Date, Column::UpdatedAt])
            .expr_as(Expr::cust(DISH_IDS_SQL), "dish_ids")
            .expr_as(Expr::cust(DISH_NAMES_SQL), "dish_names")
            .expr_as(Expr::cust(DISH_COURSES_SQL), "dish_courses")
    }

    /// The select of every canteen day in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The canteen day with `id` in the trash, as its row is stored.
    ///
    /// - `db`: the connection or transaction to read with; a step reads its
    ///   record in its own transaction.
    /// - `id`: the day's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no day has the id or it is live;
    /// a database error otherwise.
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

    /// The canteen day with `id` in the trash, with its dishes, as the list
    /// of the trash shows it: what a delete answers, read in its
    /// transaction.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the day's id.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_trashed_by_id`].
    pub async fn find_trashed_row_by_id<C>(db: &C, id: i64) -> ModelResult<CanteenDayRow>
    where
        C: ConnectionTrait,
    {
        Self::rows_of(Self::find_trashed())
            .filter(Column::Id.eq(id))
            .into_model::<CanteenDayRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// One page of the canteen days in the trash, with their dishes, and
    /// their total, each with when and by whom it was deleted, as a checked
    /// list request with the trash filter asks: the [`CanteenDayRow`] of the
    /// live list, so the trash shows the same columns, in the same order.
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]), the names of the accounts in a second
    ///   read (`trash::with_deletions`).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(CanteenDayRow, Deletion)>> {
        let select = Self::rows_of(Self::find_trashed())
            .column(Column::DeletedAt)
            .column(Column::DeletedBy);
        let page = list_page::fetch_rows::<Entity, TrashedCanteenDayRow>(db, select, query).await?;
        let rows = page
            .rows
            .into_iter()
            .map(|row| (row.day, row.deleted_at, row.deleted_by))
            .collect();
        Ok(Page {
            total: page.total,
            rows: trash::with_deletions(db, rows).await?,
        })
    }

    /// One page of the live canteen days with their dishes, and their total,
    /// as a checked list request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::canteen::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]), the days' dishes with them.
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<CanteenDayRow>> {
        list_page::fetch_rows(db, Self::find_live_rows(), query).await
    }

    /// The live canteen day with `id`, with its dishes.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the day's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no day has the id or it is in the
    /// trash, so a trashed day reads like a missing one; a database error
    /// otherwise.
    pub async fn find_live_row_by_id<C>(db: &C, id: i64) -> ModelResult<CanteenDayRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_rows()
            .filter(Column::Id.eq(id))
            .into_model::<CanteenDayRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The live canteen days whose Budapest calendar day is from `first` to
    /// `last`, both included, with their dishes, by date: the days of one
    /// week of the week view (ADR 0018 §4.2, §4.4).
    ///
    /// - `db`: the connection or transaction to read with; one statement
    ///   reads every day with its dishes, so the week is read as the saves
    ///   left it.
    /// - `first`: the first calendar day, the week's Monday.
    /// - `last`: the last calendar day, the week's Sunday.
    ///
    /// A day in the trash is left out, as from every read of live days: the
    /// select starts from [`Model::find_live`], as the list and the record
    /// route do. So the week shows a trashed day as no day, an empty weekday
    /// or no weekend day, and a live day that has taken its date since (a
    /// delete frees the date) is the one the week shows.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_rows_between<C>(
        db: &C,
        first: NaiveDate,
        last: NaiveDate,
    ) -> ModelResult<Vec<CanteenDayRow>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live_rows()
            .filter(Expr::cust_with_values(DAYS_BETWEEN_SQL, [first, last]))
            .order_by_asc(Column::Date)
            .into_model::<CanteenDayRow>()
            .all(db)
            .await?)
    }

    /// The Budapest calendar days from `first` to `last`, both included, that
    /// have a live canteen day, in order: what the dashboard's canteen
    /// coverage compares the weekdays with (ADR 0019 §6).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `first`: the first calendar day.
    /// - `last`: the last calendar day.
    ///
    /// The dishes are not asked for: a day covers its date whatever its dishes
    /// are (`crate::domain::dashboard::CanteenCoverage`). A day in the trash is
    /// left out, as from every read of live days.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_dates_between<C>(
        db: &C,
        first: NaiveDate,
        last: NaiveDate,
    ) -> ModelResult<Vec<NaiveDate>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live()
            .select_only()
            .expr_as(Expr::cust(DAY_SQL), "day")
            .filter(Expr::cust_with_values(DAYS_BETWEEN_SQL, [first, last]))
            .order_by_asc(Column::Date)
            .into_tuple()
            .all(db)
            .await?)
    }

    /// The live canteen days whose Budapest calendar day is from `first` to
    /// `last`, both included, each with its live dishes only, by date: the
    /// days of one ISO week of the public API,
    /// `GET /api/v1/canteen/{isoYear}/{isoWeek}` (public-api.md §7.8), or of
    /// the two of `GET /api/v1/canteen/current` (§7.9).
    ///
    /// - `db`: the connection to read with; one statement reads every day
    ///   with its dishes.
    /// - `first`: the first calendar day, the Monday of the first week.
    /// - `last`: the last calendar day, the Sunday of the last week. It may
    ///   be after the last day that backend3 stores (ADR 0041 §2), up to
    ///   10000-01-02, the Sunday of 9999-W52: the comparison is of calendar
    ///   days, so such a bound simply finds no day there.
    ///
    /// The rows are those of [`Model::live_rows_between`], the same days in
    /// the same order, but for their dish arrays, which leave out every
    /// dish in the trash (`dishes.deleted_at IS NULL`), keeping the slot
    /// order of the others. The dish trash refuses to trash a dish that a
    /// live day uses, and a restore refuses a day with a dish in the trash
    /// (ADR 0011 §3), so only a link written directly holds one; the public
    /// API never shows it all the same (§7.8, "a dish in the trash is
    /// absent"). A day whose dishes are all in the trash, like a legacy day
    /// without dishes, has empty arrays and is still listed. `updated_at` is
    /// read as for the admin's rows, and the public answer does not send it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_rows_with_live_dishes_between<C>(
        db: &C,
        first: NaiveDate,
        last: NaiveDate,
    ) -> ModelResult<Vec<CanteenDayRow>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live()
            .select_only()
            .columns([Column::Id, Column::Date, Column::UpdatedAt])
            .expr_as(Expr::cust(LIVE_DISH_IDS_SQL), "dish_ids")
            .expr_as(Expr::cust(LIVE_DISH_NAMES_SQL), "dish_names")
            .expr_as(Expr::cust(LIVE_DISH_COURSES_SQL), "dish_courses")
            .filter(Expr::cust_with_values(DAYS_BETWEEN_SQL, [first, last]))
            .order_by_asc(Column::Date)
            .into_model::<CanteenDayRow>()
            .all(db)
            .await?)
    }

    /// The live canteen day with `id`, as its row is stored.
    ///
    /// - `db`: the connection or transaction to read with; a save reads its
    ///   record in its own transaction.
    /// - `id`: the day's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no day has the id or it is in the
    /// trash; a database error otherwise.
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

    /// The day's calendar day, read from its stored Budapest midnight (ADR
    /// 0010 point 2).
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the stored instant is no Budapest midnight,
    /// which the table's CHECK `canteen_days_date_budapest_midnight` refuses.
    pub fn day(&self) -> ModelResult<NaiveDate> {
        budapest::midnight_to_date(self.date.to_utc()).map_err(ModelError::wrap)
    }

    /// The day's revision snapshot: its calendar day and the ids of its
    /// dishes in position order, as stored (ADR 0011 §4, ADR 0018 §4.1).
    ///
    /// - `db`: the connection or transaction to read the links with; a save
    ///   reads them in its own transaction, after it wrote them.
    ///
    /// # Errors
    ///
    /// The error of [`Model::day`], and a database error.
    pub async fn revision_snapshot<C>(&self, db: &C) -> ModelResult<CanteenDayRevision>
    where
        C: ConnectionTrait,
    {
        Ok(CanteenDayRevision {
            date: self.day()?,
            dish_ids: canteen_day_dishes::Model::dish_ids(db, self.id).await?,
        })
    }

    /// Creates a canteen day as `actor`: the row and its dishes, then its
    /// revision 1 and its `create` entry, in `txn` (ADR 0011 §7), and
    /// returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes `created_by` and `updated_by`, or [`Actor::System`],
    ///   which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked date and dishes.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`.
    ///
    /// # Errors
    ///
    /// - a `FieldError` inside [`ModelError::Any`] for a dish that is missing
    ///   or in the trash, at its slot ([`check_dishes`]), before any write;
    /// - [`ModelError::EntityAlreadyExists`] when another live day has the
    ///   date ([`LIVE_DATE_INDEX`]); `txn` is aborted then;
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &CanteenDayInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        check_dishes(txn, input).await?;
        let day = ActiveModel {
            date: ActiveValue::Set(input.midnight().into()),
            created_by: ActiveValue::Set(actor.user_id()),
            updated_by: ActiveValue::Set(actor.user_id()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .map_err(|error| unique_index::conflict_or_error(error, LIVE_DATE_INDEX))?;
        canteen_day_dishes::Model::replace_dishes(txn, day.id, &input.dish_ids()).await?;
        record_save(txn, actor, &day, Reason::Create, None, request_id).await?;
        Ok(day)
    }

    /// Creates the seed's canteen days whose date no live day has yet, with
    /// their dishes: the invented days of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_CANTEEN_DAYS`), which `Hooks::seed`
    /// passes after it has checked the environment.
    ///
    /// - `db`: the connection to write with; the days are written in one
    ///   transaction of their own.
    /// - `days`: the days to create, in order, so their ids grow in that
    ///   order.
    ///
    /// A day whose date a live day already has is left out, and the live day
    /// stays as it is, so seeding twice gives the result of seeding once.
    /// Each dish of a created day is the live dish with its name and course,
    /// the oldest if several have them, or a new one when none has; its link
    /// takes the dish's slot in the seed's order (`position` 0, 1, 2). Each
    /// date becomes its Budapest midnight through
    /// `budapest::date_to_stored_midnight` (ADR 0010 point 2). `created_by`
    /// and `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many days it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::Message`] when a date has no stored midnight, and
    /// [`ModelError::DbErr`] when a query fails, the tables' checks and the
    /// one-live-day index included. Nothing is written then.
    pub async fn seed_canteen_days<C>(db: &C, days: &[SeedCanteenDay]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for day in days {
            let midnight = budapest::date_to_stored_midnight(day.date).map_err(|error| {
                ModelError::Message(format!("the seed canteen day {}: {error}", day.date))
            })?;
            let same_date = Self::find_live().filter(Column::Date.eq(midnight));
            if same_date.count(&txn).await? > 0 {
                continue;
            }
            let stored = ActiveModel {
                date: ActiveValue::Set(midnight.into()),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            for (position, dish) in (0_i16..).zip(day.dishes) {
                let existing = dishes::Model::find_live()
                    .filter(dishes::Column::Name.eq(dish.name))
                    .filter(dishes::Column::Course.eq(dish.course.code()))
                    .order_by_asc(dishes::Column::Id)
                    .one(&txn)
                    .await?;
                let dish_id = match existing {
                    Some(existing) => existing.id,
                    None => {
                        dishes::ActiveModel {
                            name: ActiveValue::Set(dish.name.to_owned()),
                            course: ActiveValue::Set(dish.course.code()),
                            ..Default::default()
                        }
                        .insert(&txn)
                        .await?
                        .id
                    }
                };
                canteen_day_dishes::ActiveModel {
                    canteen_day_id: ActiveValue::Set(stored.id),
                    dish_id: ActiveValue::Set(dish_id),
                    position: ActiveValue::Set(position),
                }
                .insert(&txn)
                .await?;
            }
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }
}

impl ActiveModel {
    /// Saves `input` over this live canteen day as `actor`: the row and its
    /// dishes, then its next revision and the `update` entry (`revert` for a
    /// save that was loaded from an earlier revision) with the names of the
    /// fields that changed since the latest revision, in `txn` (ADR 0011 §7),
    /// and returns the stored row.
    ///
    /// - `self`: the day, from a stored row (`into_active_model`). Only its
    ///   `id` is read: the columns the edit writes come from `input`, so a
    ///   column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked date and dishes.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// The day's row is locked first, so that a missing day is
    /// `EntityNotFound` before its dishes are asked about, and a second save
    /// of the day waits and then compares with what this one stored. The
    /// `UPDATE` of the row runs whatever changed, so a save that changes only
    /// the dishes, their order included, moves `updated_at` and the version
    /// too. Its links are deleted and inserted again in position order (ADR
    /// 0018 §4.1). A save that changes nothing still writes a revision and an
    /// entry that lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditCanteenDayError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live day has the id;
    /// - a `FieldError` inside [`ModelError::Any`] for a dish of the save that
    ///   is missing or in the trash, one that the day had already included,
    ///   at its slot ([`check_dishes`]), before any write;
    /// - [`ModelError::EntityAlreadyExists`] when another live day has the
    ///   new date ([`LIVE_DATE_INDEX`]); `txn` is aborted then;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the day (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &CanteenDayInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditCanteenDayError::NoId)),
        };
        // The lock of `stale_save::lock_and_check` and of `record_save`, so
        // that the save's later statements on the row ask for nothing more.
        Model::find_live()
            .select_only()
            .column(Column::Id)
            .filter(Column::Id.eq(id))
            .lock(LockType::NoKeyUpdate)
            .into_tuple::<i64>()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        check_dishes(txn, input).await?;
        let columns = ActiveModel {
            date: ActiveValue::Set(input.midnight().into()),
            updated_by: ActiveValue::Set(actor.user_id()),
            ..Default::default()
        };
        // The id addresses the row and is never part of the `SET` list.
        let day = Entity::update_many()
            .set(columns)
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await
            .map_err(|error| unique_index::conflict_or_error(error, LIVE_DATE_INDEX))?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        canteen_day_dishes::Model::replace_dishes(txn, id, &input.dish_ids()).await?;
        record_save(
            txn,
            actor,
            &day,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(day)
    }

    /// Moves this live canteen day to the trash as `actor`, with a `delete`
    /// entry ([`trash::move_to_trash`]), and returns the stored row. Nothing
    /// refuses it: no other record depends on a day. The day keeps its links
    /// to its dishes, and its date is free for a new live day from the commit
    /// on ([`LIVE_DATE_INDEX`], ADR 0018 §4.1).
    ///
    /// - `self`: the day, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction, from [`begin_trash_step`]; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditCanteenDayError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live day has the id;
    /// - every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        self.stored_id()?;
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this canteen day back from the trash as `actor`, with a
    /// `restore` entry ([`trash::restore`]), and returns the stored row,
    /// with the dishes it had.
    ///
    /// - `self`: the day, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction, from [`begin_trash_step`]; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// The day's row is locked first, with the lock of the `UPDATE`, so that
    /// another step of the day waits, and its date is read with the lock,
    /// for the refusal of a date that another live day has. Then its dishes
    /// are locked `FOR SHARE` in either state and read in the same statement
    /// (`dishes::Model::lock_by_ids`): a dish's delete that holds one makes
    /// the restore wait and then read the dish in the trash, and a delete
    /// that comes later waits for the restore and then reads the restored
    /// day among the live ones (the module documentation). The dishes must
    /// pass `crate::domain::canteen::check_restore` (ADR 0011 §3: none in the
    /// trash) before anything is written; their number is not checked
    /// (research: DECISIONS R66 (D305)).
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditCanteenDayError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed day has the id;
    /// - [`ModelError::Any`] with [`RestoreRefusal::DishesTrashed`]
    ///   ([`restore_refusal`]) for a day with a dish in the trash; nothing
    ///   was written then;
    /// - [`ModelError::Any`] with [`RestoreRefusal::DateTaken`] when another
    ///   live day has the date, the calendar day that the locked row holds:
    ///   [`LIVE_DATE_INDEX`] refused the restore, and `txn` is aborted, so
    ///   only a rollback is left to do (ADR 0011 §3, ADR 0018 §4.1);
    /// - [`ModelError::Any`] with a `budapest::BudapestTimeError` for a
    ///   stored date that is no Budapest midnight, which the table's CHECK
    ///   `canteen_days_date_budapest_midnight` refuses;
    /// - [`ModelError::Message`] for a link to a dish that the database does
    ///   not have, which the foreign key `canteen_day_dishes_dish_id_fkey`
    ///   refuses;
    /// - every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        // The date comes from the locked row, not from the caller's earlier
        // read: a restore, an edit of the date and a delete may all commit
        // between that read and this lock, and the refusal must name the
        // date that the index compares.
        let stored_date = Model::find_trashed()
            .select_only()
            .column(Column::Date)
            .filter(Column::Id.eq(id))
            .lock(LockType::NoKeyUpdate)
            .into_tuple::<DateTimeWithTimeZone>()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        let date = budapest::midnight_to_date(stored_date.to_utc()).map_err(ModelError::wrap)?;
        // The links of a day in the trash change no more: a save edits only
        // a live day, and a dish that a day names is never purged.
        let dish_ids = canteen_day_dishes::Model::dish_ids(txn, id).await?;
        let locked = dishes::Model::lock_by_ids(txn, &dish_ids.iter().copied().collect()).await?;
        let stored = dish_ids
            .iter()
            .map(|dish_id| {
                locked
                    .iter()
                    .find(|dish| dish.id == *dish_id)
                    .map(|dish| RestoredDish {
                        name: dish.name.clone(),
                        trashed: dish.deleted_at.is_some(),
                    })
                    .ok_or_else(|| {
                        ModelError::Message(format!(
                            "canteen day {id} names dish {dish_id}, which does not exist: the \
                             foreign key canteen_day_dishes_dish_id_fkey refuses such a link"
                        ))
                    })
            })
            .collect::<ModelResult<Vec<_>>>()?;
        canteen::check_restore(&stored).map_err(ModelError::wrap)?;
        trash::restore::<Entity>(txn, actor, self, request_id)
            .await
            .map_err(|error| match error {
                ModelError::DbErr(error) => {
                    match unique_index::conflict_or_error(error, LIVE_DATE_INDEX) {
                        // Unlike a save's `EntityAlreadyExists`, the refusal
                        // carries the date: the caller cannot read it again
                        // in the aborted transaction.
                        ModelError::EntityAlreadyExists => {
                            ModelError::wrap(RestoreRefusal::DateTaken { date })
                        }
                        error => error,
                    }
                }
                error => error,
            })
    }

    /// Deletes this canteen day in the trash for good as `actor`, with its
    /// links to its dishes and its revisions, and a `purge` entry that keeps
    /// its calendar day ([`trash::purge`]), and returns the row as it was
    /// (ADR 0011 §6). A day owns no file, and its dishes stay.
    ///
    /// - `self`: the day, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, from
    ///   [`begin_trash_step`], which becomes a permanent-delete transaction;
    ///   the caller commits it, or rolls it back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// The links go with the row through the foreign key's `ON DELETE
    /// CASCADE` (ADR 0009), so a dish that only this day used may be deleted
    /// for good afterwards. The `DELETE` is the purge's first statement on
    /// the row and matches only a day in the trash: a restore that it waited
    /// for leaves it nothing to delete (`404`), and a restore that waits for
    /// it finds no row.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditCanteenDayError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed day has the id;
    /// - every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        self.stored_id()?;
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }

    /// The id of the stored row that this active model was built from.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`EditCanteenDayError::NoId`] when it has
    /// none.
    fn stored_id(&self) -> ModelResult<i64> {
        match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
            ActiveValue::NotSet => Err(ModelError::wrap(EditCanteenDayError::NoId)),
        }
    }
}
