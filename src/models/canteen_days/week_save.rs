//! The week save of „Heti étlap”, the week editor (parity NEW-11, CAN-02;
//! ADR 0018 §4.4, ADR 0064 §6, ADR 0011 §4, §5, §7): the Monday to Friday
//! rows of one ISO week, written in one transaction ([`Model::save_week`]).
//!
//! The rows come checked (`crate::domain::canteen::week_save::CheckedWeek`):
//! their dates, their dish counts and repeats need no database, but for a
//! loaded day's row with a single dish, which the plan lets through only
//! when it is the day's stored dish (research: DECISIONS R73 (D343)). What
//! needs the database is done here, in this order, so that a refused save
//! writes nothing:
//!
//! 1. **The loaded days are locked**, `FOR NO KEY UPDATE` in the order of
//!    their ids, the lock that a single-day edit takes on its row (and that
//!    `stale_save::lock_and_check` takes), and then read in a statement of
//!    their own: under `READ COMMITTED` that statement sees what a save
//!    that held a lock committed, so a day saved, moved to the trash or
//!    deleted meanwhile is read as it is now. The plan of the domain then
//!    refuses the whole save when one of them is not live, has another date
//!    or another version than the one loaded (`409 record_changed`, ADR
//!    0018 §4.4), and holds the locks until the commit, so nothing comes in
//!    between. Comparing each row with the day read here, and nothing read
//!    again, the plan also refuses a loaded day's row whose single dish is
//!    not the day's stored one (`422 canteen.dish_count`), and leaves out
//!    every row that keeps its stored dishes, the empty row of a day that
//!    stores none included (research: DECISIONS R78 (D359)).
//! 2. **The dishes are locked**, every dish of a row that the plan writes,
//!    a created or a changed day's, `FOR SHARE`
//!    (`super::super::dishes::Model::lock_live_ids`), as a single-day save
//!    locks its own: none goes to the trash before the save ends, and the
//!    first one that is not live refuses the save at its row and slot
//!    (`field_unavailable_record`). A row that keeps its stored dishes
//!    writes nothing, so its dishes are neither locked nor asked about: a
//!    dish of its day that went to the trash since does not stop the save
//!    (research: DECISIONS R73 (D343)).
//! 3. **The days are written in date order**, each through the single-day
//!    form's own write, so a week writes nothing that the form would not:
//!    a changed row through [`super::ActiveModel::edit`], with its next
//!    revision and its `update` entry; a new row through [`Model::create`],
//!    with its revision 1 and its `create` entry; and an emptied row, whose
//!    day stores a dish, through [`super::ActiveModel::move_to_trash`], the
//!    canteen days' trash step, with its `delete` entry and no revision (ADR
//!    0011 §4). A row that keeps its dishes writes nothing. Every entry
//!    carries the request's id, so the activity log shows the save as one
//!    request. A row that had no day at load but got one from another editor
//!    meanwhile is refused by the one-live-day index at its create,
//!    [`super::LIVE_DATE_INDEX`], which aborts the transaction: the save
//!    answers `409 record_changed` for it too.
//! 4. **The week is read** in the same transaction, as the week view reads
//!    it (`Model::live_rows_between`), and the transaction commits.
//!
//! The transaction runs under `READ COMMITTED` whatever the server's
//! default ([`begin_week_save`]), as the trash steps do
//! (`super::begin_trash_step`): a locking read that waited for another save
//! of a day reads what that save committed, and is refused by the version,
//! where a stricter level would fail with a serialization error, a `500`.

use std::collections::BTreeSet;

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, IsolationLevel, QueryOrder, QuerySelect,
    TransactionTrait, sea_query::LockType,
};

use super::{super::dishes, CanteenDayRow, Column, Model};
use crate::domain::{
    activity::Actor,
    budapest,
    canteen::week_save::{
        CheckedWeek, DayStep, PlanRefusal, StoredDay, UnavailableDish, WeekChanged, WeekSaveError,
    },
};

/// Why the database refused a checked week save; nothing was written. The
/// handler answers each with its envelope
/// (`crate::dtos::admin::canteen_weeks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WeekRefusal {
    /// The week changed since it was loaded: a loaded day is no longer live,
    /// has another date or another version, or another editor entered a day
    /// on a row that was empty at load (ADR 0018 §4.4, ADR 0064 §6). `409
    /// record_changed`.
    #[error(transparent)]
    Changed(#[from] WeekChanged),
    /// A loaded day's row holds a single dish that is not the one dish that
    /// the day stores, so the save would change the day to one that breaks
    /// the count rule (research: DECISIONS R73 (D343)): the first such row
    /// in the request's order. `422 canteen.dish_count` on the row's
    /// `dish_ids`.
    #[error(transparent)]
    Row(#[from] WeekSaveError),
    /// A dish of a row that the save writes is missing or in the trash: the
    /// first one, by row in the request's order and then by slot. `422
    /// field_unavailable_record` on the slot's path.
    #[error("{} names a dish that is not live", .0.field())]
    UnavailableDish(UnavailableDish),
}

impl From<PlanRefusal> for WeekRefusal {
    /// The refusal of the domain's plan as the save's own.
    ///
    /// - `refusal`: why the plan refused the save.
    fn from(refusal: PlanRefusal) -> Self {
        match refusal {
            PlanRefusal::Changed(changed) => Self::Changed(changed),
            PlanRefusal::Row(error) => Self::Row(error),
        }
    }
}

/// Begins the transaction of a week save under `READ COMMITTED`, whatever
/// the `default_transaction_isolation` of the server, the database or the
/// role.
///
/// - `db`: the application's pool.
///
/// The save locks the loaded days and then reads them in a second
/// statement: under `READ COMMITTED` that read sees what a save that held
/// a lock committed, so the version check refuses it. A stricter level
/// would fail with a serialization error instead, and the trash step that
/// an emptied row takes is written for this level too
/// (`super::begin_trash_step`). sea-orm sets the level right after
/// `BEGIN`, before any query, as PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
async fn begin_week_save(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// Locks the live rows of the loaded days until `txn` ends, in the order of
/// their ids, and reads them as stored now: their dates, versions and
/// dishes.
///
/// - `txn`: the save's transaction.
/// - `ids`: the loaded days' ids; none asks nothing.
///
/// A day that is missing or in the trash is simply not among the returned
/// days; the plan refuses its row. The lock is the single-day edit's,
/// `FOR NO KEY UPDATE`, so a save of one of these days waits for this one
/// and then compares its version with what this one stored. The read comes
/// after the lock, in a statement of its own, so it sees the newest
/// committed row (the module documentation).
///
/// # Errors
///
/// A database error, or [`ModelError::Any`] with a
/// `budapest::BudapestTimeError` for a stored date that is no Budapest
/// midnight, which the table's CHECK `canteen_days_date_budapest_midnight`
/// refuses.
async fn lock_loaded_days(
    txn: &DatabaseTransaction,
    ids: &BTreeSet<i64>,
) -> ModelResult<Vec<StoredDay>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let locked: Vec<i64> = Model::find_live()
        .select_only()
        .column(Column::Id)
        .filter(Column::Id.is_in(ids.iter().copied()))
        .order_by_asc(Column::Id)
        .lock(LockType::NoKeyUpdate)
        .into_tuple()
        .all(txn)
        .await?;
    if locked.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<CanteenDayRow> = Model::find_live_rows()
        .filter(Column::Id.is_in(locked))
        .into_model::<CanteenDayRow>()
        .all(txn)
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(StoredDay {
                id: row.id,
                date: budapest::midnight_to_date(row.date.to_utc()).map_err(ModelError::wrap)?,
                version: row.updated_at.to_utc(),
                dish_ids: row.dish_ids,
            })
        })
        .collect()
}

impl Model {
    /// Saves the Monday to Friday rows of one week as `actor`, in one
    /// transaction (ADR 0018 §4.4), and returns the week's live days as
    /// stored after the save, by date, as the week view reads them.
    ///
    /// - `db`: the application's pool; the save begins, commits or rolls
    ///   back its own transaction ([`begin_week_save`]).
    /// - `actor`: who saves the week; the user id of the days' audit columns,
    ///   revisions and entries.
    /// - `week`: the checked rows (`CheckedWeek::check`), whose access the
    ///   caller has checked day by day.
    /// - `request_id`: Loco's request id, written on every revision and
    ///   entry of the save, so that the activity log shows them as one
    ///   request; `None` outside a request.
    ///
    /// The steps and their order are the module documentation's. A refusal
    /// rolls the transaction back, so nothing of the save is written.
    ///
    /// # Errors
    ///
    /// The outer error is a database failure, or an error of a day's write
    /// that the checks before it rule out (a dish that the save holds locked
    /// refused by the write's own check), each a `500`. The inner one is the
    /// refusal of the request: [`WeekRefusal::Changed`] for a week that
    /// changed since it was loaded, a day that another editor entered
    /// meanwhile on an empty row included, [`WeekRefusal::Row`] for a loaded
    /// day's row whose single dish is not the stored one, and
    /// [`WeekRefusal::UnavailableDish`] for the first dish of a written row
    /// that is not live.
    pub async fn save_week(
        db: &DatabaseConnection,
        actor: Actor,
        week: &CheckedWeek,
        request_id: Option<String>,
    ) -> ModelResult<Result<Vec<CanteenDayRow>, WeekRefusal>> {
        let txn = begin_week_save(db).await?;
        let outcome = write_week(&txn, actor, week, request_id).await;
        match outcome {
            Ok(Ok(())) => {
                let rows =
                    Self::live_rows_between(&txn, week.week().monday(), week.week().sunday())
                        .await?;
                txn.commit().await?;
                Ok(Ok(rows))
            }
            Ok(Err(refusal)) => {
                txn.rollback().await?;
                Ok(Err(refusal))
            }
            Err(error) => {
                txn.rollback().await?;
                Err(error)
            }
        }
    }
}

/// Plans and writes the days of a checked week save in `txn`, or refuses
/// it before the first write, or, for a day that another editor entered
/// meanwhile on an empty row, at that day's create, which aborts `txn`.
///
/// - `txn`: the save's transaction; the caller commits or rolls it back.
/// - `actor`, `week`, `request_id`: as for [`Model::save_week`].
///
/// # Errors
///
/// As for [`Model::save_week`].
async fn write_week(
    txn: &DatabaseTransaction,
    actor: Actor,
    week: &CheckedWeek,
    request_id: Option<String>,
) -> ModelResult<Result<(), WeekRefusal>> {
    let stored = lock_loaded_days(txn, &week.loaded_ids()).await?;
    let plan = match week.plan(&stored) {
        Ok(plan) => plan,
        Err(refusal) => return Ok(Err(refusal.into())),
    };
    let live = dishes::Model::lock_live_ids(txn, &plan.dish_id_set()).await?;
    if let Some(dish) = plan.unavailable_dish(&live) {
        return Ok(Err(WeekRefusal::UnavailableDish(dish)));
    }
    for step in plan.into_steps() {
        match step {
            DayStep::Trash { id, .. } => {
                Model::find_live_by_id(txn, id)
                    .await?
                    .into_active_model()
                    .move_to_trash(txn, actor, request_id.clone())
                    .await?;
            }
            DayStep::Edit { id, input, .. } => {
                Model::find_live_by_id(txn, id)
                    .await?
                    .into_active_model()
                    .edit(txn, actor, &input, None, request_id.clone())
                    .await?;
            }
            DayStep::Create { input, .. } => {
                match Model::create(txn, actor, &input, request_id.clone()).await {
                    Ok(_) => {}
                    // Another live day has the date: an editor entered it
                    // after this week was loaded (the index's refusal,
                    // `super::LIVE_DATE_INDEX`).
                    Err(ModelError::EntityAlreadyExists) => {
                        return Ok(Err(WeekChanged { date: input.day() }.into()));
                    }
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(Ok(()))
}
