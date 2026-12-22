//! The pure rules of the week save of „Heti étlap”, the week editor (parity
//! NEW-11, CAN-02; ADR 0018 §4.2, §4.4, ADR 0064 §6, ADR 0007 §4).
//!
//! `PUT /api/admin/canteen-weeks/{isoYear}/{isoWeek}` saves the Monday to
//! Friday rows of one ISO week in one request and one transaction. Each row
//! names its calendar day, the day that the editor loaded on it, if any, with
//! the version it had then, and the dishes of its three slots. This module
//! decides everything about such a save that needs no database:
//!
//! - **The rows** ([`CheckedWeek::check`], ADR 0018 §4.4): every date is a
//!   Monday to Friday of the week (`canteen.date_outside_week`), each at most
//!   once (`canteen.date_repeated`, on the later row), and every row whose
//!   slots hold a dish meets the single-day form's rules, 2 or 3 dishes in at
//!   most three slots, each once (`canteen.dish_count`,
//!   `canteen.dish_repeated`; [`CanteenDayInput::check`]), but for the rows
//!   that the save leaves as they are (below). A row whose slots are all
//!   empty is an empty row: the day has no menu. The rows are checked in the
//!   order of the request, and the first refusal names its row and field by
//!   the request's path, `days.2.dish_ids.1` ([`WeekSaveError::field`]), so
//!   the grid shows it at that slot.
//! - **The rows that the save leaves** (research: DECISIONS R73 (D343),
//!   which amends §4.4's "every non-empty row", and R78 (D359)): a row of a
//!   loaded day that holds the dishes that the day stores, in the same
//!   order, is not held to the dish rules, since the save writes nothing for
//!   it and so cannot make the day worse. A legacy day that the import kept
//!   with one dish (data-migration.md §8, D7), or a day one of whose dishes
//!   went to the trash since it was saved, therefore does not stop a save of
//!   the other weekdays; its row meets the rules when it changes, as the
//!   day's next save at its single-day form does (research: DECISIONS R66
//!   (D305)). Such a row is still held to its version (below) and still asks
//!   for the day's `edit` ([`CheckedRow::day_action`]). The day stores its
//!   dishes at positions 0 to n-1 in the order of the slots that held them,
//!   the empty ones skipped ([`CanteenDayInput::check`]), so a row keeps the
//!   stored dishes when its own, in the order of its slots and with the empty
//!   ones skipped, are the stored ones in position order: the same dishes in
//!   another order are a change. Whether they are is known only once the
//!   model has read the stored day under its lock, so the check leaves to
//!   the plan the one rule that a kept row can break, as an imported day
//!   does: a single dish (`canteen.dish_count`), which the plan refuses only
//!   when it is not the day's one stored dish. Every other rule is checked
//!   before the database is asked, a loaded day's row included: a stored day
//!   holds each dish once (the primary key of `canteen_day_dishes`) in at
//!   most three positions, so a row with a dish twice or with more than
//!   three slots never keeps the stored dishes.
//! - **The empty rows of loaded days** (research: DECISIONS R78 (D359)): a
//!   loaded day's row whose slots are all empty is an emptied row when the
//!   day stores a dish, and moves the day to the trash (§4.4; D343: "a row
//!   you change, add or empty is checked as now"). When the day stores none,
//!   as the one imported day without a dish (D7), the row was loaded with
//!   every slot empty and is untouched, so the save leaves the day alone
//!   like any other row that keeps its stored dishes. The plan tells the two
//!   apart by the stored day, and the admin's dialog, which lists the days
//!   that a save empties, by the week that it loaded (`emptiedDates` of
//!   `admin/src/resources/canteen-weeks/canteen-week-handlers.ts`). The two
//!   agree, since a day that changed after the load refuses the save by its
//!   version. A row that gets dishes on such a day is a changed row like any
//!   other, held to the dish rules.
//! - **The dishes** ([`WeekPlan::unavailable_dish`]): every dish of a row
//!   that the save writes is live, which only the database can tell; the
//!   model locks them and this module names the first row and slot, in
//!   request order, whose dish is not (`field_unavailable_record`). A row
//!   that keeps its stored dishes is not asked about, by the same answer.
//! - **Who may write each day** ([`CheckedRow::day_action`], ADR 0007 §4:
//!   "the week editor writes several days in one request; each day is
//!   checked"): a row that creates a day asks for the `canteen_days` row's
//!   `create`, one that holds dishes on a loaded day for its `edit`, and an
//!   empty row that had a day for its `delete`, as the single-day form and
//!   its trash would.
//! - **The plan** ([`CheckedWeek::plan`], ADR 0018 §4.4, ADR 0064 §6): every
//!   row that had a day at load must find that day live, on the same date
//!   and still at the version that the editor loaded, or the whole save is
//!   refused with `409 record_changed` ([`WeekChanged`]), a row that keeps
//!   its stored dishes included. Then the first row, in request order, that
//!   changes its loaded day to a single dish is refused at its dishes. Then
//!   an emptied row moves its day to the trash, a row with the dishes that
//!   its day stores, in their order, or without a dish on a day that stores
//!   none, writes nothing, a changed row edits its day, and a row without a
//!   loaded day that holds dishes creates one. A row that had no day and
//!   stays empty writes nothing either. The writes run in date order
//!   ([`WeekPlan`]).
//!
//! The version is the day's `updated_at`, compared by equality only (ADR
//! 0064 §1); the week has no "save anyway": its `409` reloads the week
//! (ADR 0018 §4.4). A day that another editor entered meanwhile on a row
//! that was empty at load is the unique index `canteen_days_live_date`'s
//! refusal of the create, which the model answers with the same `409`:
//! only the database can tell it.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate, Utc};

use super::{CanteenDayInput, CanteenDayInputError, SLOTS, week::CanteenWeek};
use crate::domain::authz::AccessAction;

/// The member of the week save's request that lists its rows, and the first
/// segment of every refused field's path, `days.<row>.<field>`.
pub const DAYS_FIELD: &str = "days";

/// The day that a row of the week held when the editor loaded the week: its
/// id and its version, the `updated_at` that the week view sent (ADR 0064).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LoadedDay {
    /// The day's id.
    pub id: i64,
    /// The day's version at load.
    pub version: DateTime<Utc>,
}

/// One row of a week save, as the request sent it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WeekRow {
    /// The row's calendar day.
    pub date: NaiveDate,
    /// The day that the row held at load, or `None` for a row without one.
    pub loaded: Option<LoadedDay>,
    /// The dish of each slot in the slots' order, `None` for an empty slot.
    /// The admin sends all three.
    pub dish_ids: Vec<Option<i64>>,
}

/// Why a week save was refused for one of its rows: the first rule that a
/// row breaks, in the order of the request's rows. [`CheckedWeek::check`]
/// gives it before the database is asked, and [`CheckedWeek::plan`] gives
/// it for a loaded day's row whose single dish is not the stored day's
/// (research: DECISIONS R73 (D343)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum WeekSaveError {
    /// The row's date is not a Monday to Friday of the week: a Saturday or a
    /// Sunday, or a day of another week. The weekend's days are the
    /// single-day form's (ADR 0018 §4.2). A code of its own
    /// (`canteen.date_outside_week`), on the row's `date`.
    #[error("{DAYS_FIELD}.{row}.date is not a Monday to Friday of the week that the path names")]
    DateOutsideWeek {
        /// The row's index in the request.
        row: usize,
    },
    /// An earlier row has the row's date: a week save writes each day at
    /// most once. A code of its own (`canteen.date_repeated`), on the later
    /// row's `date`.
    #[error("{DAYS_FIELD}.{row}.date is the date of an earlier row: a week has each day once")]
    DateRepeated {
        /// The later row's index in the request.
        row: usize,
    },
    /// The row's dishes break a rule of the single-day form: 2 or 3 dishes
    /// in at most three slots, each once ([`CanteenDayInput::check`]).
    #[error("{DAYS_FIELD}.{row}: {error}")]
    Day {
        /// The row's index in the request.
        row: usize,
        /// The rule that its dishes break.
        error: CanteenDayInputError,
    },
}

impl WeekSaveError {
    /// The index in the request of the refused row.
    #[must_use]
    pub const fn row(&self) -> usize {
        match self {
            Self::DateOutsideWeek { row } | Self::DateRepeated { row } | Self::Day { row, .. } => {
                *row
            }
        }
    }

    /// The refused field's path, as the envelope's `field` names it: the
    /// row's `date`, `days.0.date`, its dishes, `days.3.dish_ids`, or a slot,
    /// `days.3.dish_ids.1`, so that the grid shows the refusal at that input.
    #[must_use]
    pub fn field(&self) -> String {
        match self {
            Self::DateOutsideWeek { row } | Self::DateRepeated { row } => {
                row_field(*row, super::DATE_FIELD)
            }
            Self::Day { row, error } => row_field(*row, error.field()),
        }
    }
}

/// The path of a row's field in a refusal: `days.<row>.<field>`.
///
/// - `row`: the row's index in the request.
/// - `field`: the field's own path within the row, as the single-day form
///   names it: `date`, `dish_ids` or `dish_ids.1`.
#[must_use]
pub fn row_field(row: usize, field: &str) -> String {
    format!("{DAYS_FIELD}.{row}.{field}")
}

/// The first dish of a save that is not live, by its row and slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnavailableDish {
    /// The row's index in the request.
    pub row: usize,
    /// The slot that holds the dish, 0 to 2.
    pub slot: usize,
}

impl UnavailableDish {
    /// The refused slot's path, `days.<row>.dish_ids.<slot>`, as the
    /// envelope's `field` names it.
    #[must_use]
    pub fn field(&self) -> String {
        row_field(self.row, super::slot_field(self.slot))
    }
}

/// What the slots of a checked row hold.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum RowDishes {
    /// No slot holds a dish: the row has no menu.
    Empty,
    /// Dishes that meet every rule of the single-day form.
    Checked(CanteenDayInput),
    /// The one dish of a loaded day's row, which the count rule refuses
    /// unless it is the dish that the day stores (research: DECISIONS R73
    /// (D343)): only [`CheckedWeek::plan`], with the stored day, can tell.
    Single {
        /// The dish's id.
        dish_id: i64,
    },
}

/// One row of a checked week save.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CheckedRow {
    /// The row's index in the request, which a refusal names.
    row: usize,
    /// The row's calendar day, a Monday to Friday of the week.
    date: NaiveDate,
    /// The day that the row held at load.
    loaded: Option<LoadedDay>,
    /// What its slots hold.
    dishes: RowDishes,
}

/// What the slots of a row hold, checked against the single-day form's
/// rules, for [`CheckedWeek::check`].
///
/// - `row`: the row's index in the request, which a refusal names.
/// - `sent`: the row as the request sent it.
///
/// A row whose slots are all empty (an empty list included) is an empty
/// row. A loaded day's row with a single dish in at most three slots is
/// kept for the plan ([`RowDishes::Single`]), since it may be the day as the
/// import stored it (D7). No other refusal depends on the stored day: a day
/// holds each dish once and in at most three positions, so a row that
/// breaks another rule never keeps its stored dishes.
///
/// # Errors
///
/// [`WeekSaveError::Day`] with the first rule of [`CanteenDayInput::check`]
/// that the row breaks.
fn row_dishes(row: usize, sent: &WeekRow) -> Result<RowDishes, WeekSaveError> {
    if sent.dish_ids.len() <= SLOTS && sent.dish_ids.iter().all(Option::is_none) {
        return Ok(RowDishes::Empty);
    }
    match CanteenDayInput::check(Some(sent.date), &sent.dish_ids) {
        Ok(input) => Ok(RowDishes::Checked(input)),
        Err(CanteenDayInputError::DishCount)
            if sent.loaded.is_some() && sent.dish_ids.len() <= SLOTS =>
        {
            // At most three slots that are not all empty and break the count:
            // exactly one holds a dish.
            let mut dishes = sent.dish_ids.iter().flatten();
            match (dishes.next(), dishes.next()) {
                (Some(&dish_id), None) => Ok(RowDishes::Single { dish_id }),
                _ => Err(WeekSaveError::Day {
                    row,
                    error: CanteenDayInputError::DishCount,
                }),
            }
        }
        Err(error) => Err(WeekSaveError::Day { row, error }),
    }
}

impl CheckedRow {
    /// The row's index in the request.
    #[must_use]
    pub const fn row(&self) -> usize {
        self.row
    }

    /// The row's calendar day.
    #[must_use]
    pub const fn date(&self) -> NaiveDate {
        self.date
    }

    /// The day that the row held at load, if any.
    #[must_use]
    pub const fn loaded(&self) -> Option<LoadedDay> {
        self.loaded
    }

    /// The day's checked fields, or `None` for an empty row and for a loaded
    /// day's row with a single dish, which [`Self::single_dish`] gives.
    #[must_use]
    pub const fn input(&self) -> Option<&CanteenDayInput> {
        match &self.dishes {
            RowDishes::Checked(input) => Some(input),
            RowDishes::Empty | RowDishes::Single { .. } => None,
        }
    }

    /// The one dish of a loaded day's row that holds a single dish, which
    /// the plan lets through only when it is the dish that the day stores
    /// (research: DECISIONS R73 (D343)), or `None` for any other row.
    #[must_use]
    pub const fn single_dish(&self) -> Option<i64> {
        match self.dishes {
            RowDishes::Single { dish_id } => Some(dish_id),
            RowDishes::Empty | RowDishes::Checked(_) => None,
        }
    }

    /// What the row may do to the canteen days, as the `canteen_days` row of
    /// the access table names it (ADR 0007 §4): `create` for a row without a
    /// loaded day that holds dishes, `edit` for one with a loaded day that
    /// holds dishes, `delete` for an empty row that had a day, and `None`
    /// for a row that had no day and stays empty, which writes nothing.
    ///
    /// A row with a loaded day whose dishes did not change asks for `edit`
    /// too, as the maintainer's answer keeps it (research: DECISIONS R73
    /// (D343)): whether they changed is known only once the model has read
    /// the stored day, while the check of the account comes before the
    /// database is asked. An empty row whose day stores no dish, which the
    /// plan leaves alone (R78 (D359)), asks for `delete` for the same
    /// reason.
    #[must_use]
    pub const fn day_action(&self) -> Option<AccessAction> {
        let holds_dishes = !matches!(self.dishes, RowDishes::Empty);
        match (self.loaded.is_some(), holds_dishes) {
            (true, true) => Some(AccessAction::Edit),
            (true, false) => Some(AccessAction::Delete),
            (false, true) => Some(AccessAction::Create),
            (false, false) => None,
        }
    }
}

/// A day as the model read it from its locked row, for [`CheckedWeek::plan`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoredDay {
    /// The day's id.
    pub id: i64,
    /// Its Budapest calendar day.
    pub date: NaiveDate,
    /// Its version, the stored `updated_at`.
    pub version: DateTime<Utc>,
    /// Its dishes' ids in position order.
    pub dish_ids: Vec<i64>,
}

/// The refusal of a week save that is based on a week that changed since
/// the editor loaded it (ADR 0018 §4.4, ADR 0064 §6): a loaded day is no
/// longer live, has another date, or was saved again. The whole save is
/// refused, and the admin reloads the week. `409 record_changed`, without a
/// field: the message names the date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error(
    "the canteen day of {date} was saved, deleted or entered again since the week was loaded: \
     read the week again"
)]
pub struct WeekChanged {
    /// The calendar day of the row whose day changed.
    pub date: NaiveDate,
}

/// Why the plan of a week save refused it, once the model had read the
/// loaded days under their locks; nothing is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PlanRefusal {
    /// The week changed since the editor loaded it: `409 record_changed`.
    #[error(transparent)]
    Changed(#[from] WeekChanged),
    /// A loaded day's row that holds a single dish, which is not the dish
    /// that the day stores, breaks the count rule (research: DECISIONS R73
    /// (D343)): `422 canteen.dish_count` at the row's `dish_ids`.
    #[error(transparent)]
    Row(#[from] WeekSaveError),
}

/// One write of a week save's plan, in date order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DayStep {
    /// A new day for a row that had none at load.
    Create {
        /// The row's index in the request, which a refusal of a dish names.
        row: usize,
        /// The new day's fields.
        input: CanteenDayInput,
    },
    /// The loaded day with other dishes.
    Edit {
        /// The day's id.
        id: i64,
        /// The row's index in the request, which a refusal of a dish names.
        row: usize,
        /// Its new fields.
        input: CanteenDayInput,
    },
    /// The loaded day of an emptied row, one that stores a dish while the
    /// row holds none, which goes to the trash (ADR 0011 §1): the row now
    /// means no menu.
    Trash {
        /// The day's id.
        id: i64,
        /// Its calendar day.
        date: NaiveDate,
    },
}

impl DayStep {
    /// The row and the fields of a step that stores dishes, a create or an
    /// edit, or `None` for a move to the trash.
    const fn stored_dishes(&self) -> Option<(usize, &CanteenDayInput)> {
        match self {
            Self::Create { row, input } | Self::Edit { row, input, .. } => Some((*row, input)),
            Self::Trash { .. } => None,
        }
    }
}

/// The writes of a week save that its plan allowed, in date order, and
/// the dishes that they store, which must be live.
///
/// The only way to build one is [`CheckedWeek::plan`], so its field is
/// private.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WeekPlan {
    /// The writes in date order.
    steps: Vec<DayStep>,
}

impl WeekPlan {
    /// The writes, in date order.
    #[must_use]
    pub fn steps(&self) -> &[DayStep] {
        &self.steps
    }

    /// The writes, in date order, for the model to carry out.
    #[must_use]
    pub fn into_steps(self) -> Vec<DayStep> {
        self.steps
    }

    /// The ids of every dish that a create or an edit of the plan stores,
    /// as one set: the dishes that the model locks and asks about. A row
    /// that keeps its stored dishes adds none (research: DECISIONS R73
    /// (D343)), and neither does an emptied row.
    #[must_use]
    pub fn dish_id_set(&self) -> BTreeSet<i64> {
        self.steps
            .iter()
            .filter_map(DayStep::stored_dishes)
            .flat_map(|(_, input)| input.dish_id_set())
            .collect()
    }

    /// The first dish that a create or an edit of the plan stores, by row in
    /// the request's order and then by slot, that is not live, or `None`
    /// when every one is.
    ///
    /// - `live`: which of the plan's dishes ([`Self::dish_id_set`]) the
    ///   database found live.
    ///
    /// Every dish of a written row is asked about, also one that its day
    /// had already, as the single-day form asks
    /// (`CanteenDayInput::unavailable_dish`). A row that keeps its stored
    /// dishes writes nothing and is not asked about: a dish of its day that
    /// went to the trash since does not stop the save (research: DECISIONS
    /// R73 (D343)).
    #[must_use]
    pub fn unavailable_dish(&self, live: &BTreeSet<i64>) -> Option<UnavailableDish> {
        self.steps
            .iter()
            .filter_map(DayStep::stored_dishes)
            .filter_map(|(row, input)| {
                input
                    .dishes()
                    .iter()
                    .find(|dish| !live.contains(&dish.dish_id))
                    .map(|dish| UnavailableDish {
                        row,
                        slot: dish.slot,
                    })
            })
            // Each row has one step at most, so the least row is the first
            // in the request's order, and its first slot was found above.
            .min_by_key(|dish| dish.row)
    }
}

/// A week save whose rows passed every rule that needs no database: what
/// the model may plan and write.
///
/// The only way to build one is [`CheckedWeek::check`], so its fields are
/// private.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CheckedWeek {
    /// The week that the path names.
    week: CanteenWeek,
    /// The rows in the request's order.
    rows: Vec<CheckedRow>,
}

impl CheckedWeek {
    /// Checks the rows of a week save, in the order of the request, and
    /// returns them checked.
    ///
    /// - `week`: the week that the path names.
    /// - `rows`: the request's rows, in its order.
    ///
    /// A row is empty when none of its slots holds a dish (an empty list
    /// included); it is otherwise checked as the single-day form's fields,
    /// with the row's date ([`CanteenDayInput::check`]), but for a loaded
    /// day's row that holds a single dish in at most three slots: the plan
    /// decides on it, once the stored day is known (the module
    /// documentation; research: DECISIONS R73 (D343)). Every date of a week
    /// is a day that backend3 can store (`super::week`), so the date's own
    /// checks never refuse one.
    ///
    /// # Errors
    ///
    /// The first refusal, by row and then in the order of the checks: the
    /// date outside the week's Monday to Friday, then a date of an earlier
    /// row, then the dishes' rules ([`WeekSaveError`]).
    pub fn check(week: CanteenWeek, rows: &[WeekRow]) -> Result<Self, WeekSaveError> {
        let weekdays = week.weekdays();
        let mut seen = BTreeSet::new();
        let mut checked = Vec::with_capacity(rows.len());
        for (row, sent) in rows.iter().enumerate() {
            if !weekdays.contains(&sent.date) {
                return Err(WeekSaveError::DateOutsideWeek { row });
            }
            if !seen.insert(sent.date) {
                return Err(WeekSaveError::DateRepeated { row });
            }
            checked.push(CheckedRow {
                row,
                date: sent.date,
                loaded: sent.loaded,
                dishes: row_dishes(row, sent)?,
            });
        }
        Ok(Self {
            week,
            rows: checked,
        })
    }

    /// The week that the path names.
    #[must_use]
    pub const fn week(&self) -> CanteenWeek {
        self.week
    }

    /// The checked rows, in the request's order.
    #[must_use]
    pub fn rows(&self) -> &[CheckedRow] {
        &self.rows
    }

    /// The ids of the loaded days, as one set: the rows that the model
    /// locks, in the order of their ids.
    #[must_use]
    pub fn loaded_ids(&self) -> BTreeSet<i64> {
        self.rows
            .iter()
            .filter_map(|row| row.loaded.map(|loaded| loaded.id))
            .collect()
    }

    /// What the save asks of the canteen days, one action per row that may
    /// write ([`CheckedRow::day_action`]), each action once, in
    /// [`AccessAction`] order.
    #[must_use]
    pub fn day_actions(&self) -> BTreeSet<AccessAction> {
        self.rows
            .iter()
            .filter_map(CheckedRow::day_action)
            .collect()
    }

    /// The writes of the save, in date order, given the loaded days as the
    /// model read them from their locked rows.
    ///
    /// - `stored`: the live days among [`Self::loaded_ids`], each with its
    ///   stored date, version and dishes; a loaded day that is missing here
    ///   is in the trash or gone.
    ///
    /// A row with a loaded day writes nothing when the day stores the row's
    /// dishes in the row's order, an empty row's none included (research:
    /// DECISIONS R78 (D359)): it gets no revision and no activity entry
    /// (ADR 0018 §4.4 gives them to the days that the save creates, changes
    /// or moves to the trash), and its version stays. Such a row is not held
    /// to the dish rules either, a single dish included, and its dishes are
    /// not among those that the plan's writes store ([`WeekPlan`]; research:
    /// DECISIONS R73 (D343)). The comparison reads nothing but `stored`.
    ///
    /// # Errors
    ///
    /// - [`PlanRefusal::Changed`] for the first row, in date order, whose
    ///   loaded day is not among `stored`, has another date than the row, or
    ///   has another version than the one loaded: the whole save is refused
    ///   (ADR 0018 §4.4), a row that keeps its stored dishes included. Two
    ///   rows that name the same loaded day are refused too, since their
    ///   dates differ.
    /// - Otherwise [`PlanRefusal::Row`] for the first row, in the request's
    ///   order, whose single dish ([`CheckedRow::single_dish`]) is not the
    ///   one dish that its day stores: [`WeekSaveError::Day`] with
    ///   [`CanteenDayInputError::DishCount`], as [`Self::check`] refuses a
    ///   new row's single dish.
    pub fn plan(&self, stored: &[StoredDay]) -> Result<WeekPlan, PlanRefusal> {
        let stored: BTreeMap<i64, &StoredDay> = stored.iter().map(|day| (day.id, day)).collect();
        let mut by_date: Vec<&CheckedRow> = self.rows.iter().collect();
        by_date.sort_by_key(|row| row.date);
        // Every loaded day as the editor loaded it, by the row's index.
        let mut days: BTreeMap<usize, &StoredDay> = BTreeMap::new();
        for row in &by_date {
            if let Some(loaded) = row.loaded {
                let day = stored
                    .get(&loaded.id)
                    .filter(|day| day.date == row.date && day.version == loaded.version)
                    .ok_or(WeekChanged { date: row.date })?;
                days.insert(row.row, day);
            }
        }
        // Then a single dish, which only a row that keeps its stored day's
        // one dish may hold (D343).
        for row in &self.rows {
            if let Some(dish_id) = row.single_dish() {
                let kept = days
                    .get(&row.row)
                    .is_some_and(|day| day.dish_ids == [dish_id]);
                if !kept {
                    return Err(WeekSaveError::Day {
                        row: row.row,
                        error: CanteenDayInputError::DishCount,
                    }
                    .into());
                }
            }
        }
        let mut steps = Vec::new();
        for row in by_date {
            match (days.get(&row.row), &row.dishes) {
                // Emptied: the day stores a dish that the row no longer
                // holds.
                (Some(day), RowDishes::Empty) if !day.dish_ids.is_empty() => {
                    steps.push(DayStep::Trash {
                        id: day.id,
                        date: day.date,
                    });
                }
                (Some(day), RowDishes::Checked(input)) if input.dish_ids() != day.dish_ids => {
                    steps.push(DayStep::Edit {
                        id: day.id,
                        row: row.row,
                        input: input.clone(),
                    });
                }
                (None, RowDishes::Checked(input)) => steps.push(DayStep::Create {
                    row: row.row,
                    input: input.clone(),
                }),
                // The stored dishes as they are, two or three, the one that
                // the loop above let through, or none on a day that stores
                // none (D359), and an empty row that had no day: nothing to
                // write.
                (Some(_), RowDishes::Checked(_))
                | (_, RowDishes::Single { .. } | RowDishes::Empty) => {}
            }
        }
        Ok(WeekPlan { steps })
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Days, TimeDelta, TimeZone};
    use proptest::{prelude::*, sample::subsequence};

    use super::*;
    use crate::domain::{
        canteen::{DATE_FIELD, MAX_DISHES, MIN_DISHES},
        input::{FieldError, FieldRule},
    };

    /// A week of the tests.
    fn week(iso_year: i32, iso_week: u32) -> CanteenWeek {
        CanteenWeek::new(iso_year, iso_week).expect("a week of the view")
    }

    /// 2026-W53, from Monday 2026-12-28 to Friday 2027-01-01.
    fn w53() -> CanteenWeek {
        week(2026, 53)
    }

    /// The `index`th weekday of 2026-W53, from Monday.
    fn weekday(index: usize) -> NaiveDate {
        w53().weekdays()[index]
    }

    /// An instant of the tests.
    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, 8, 0, second)
            .single()
            .expect("an instant")
    }

    /// A row of the tests.
    fn row(date: NaiveDate, loaded: Option<(i64, u32)>, dish_ids: &[Option<i64>]) -> WeekRow {
        WeekRow {
            date,
            loaded: loaded.map(|(id, second)| LoadedDay {
                id,
                version: at(second),
            }),
            dish_ids: dish_ids.to_vec(),
        }
    }

    /// A stored day of the tests.
    fn stored(id: i64, date: NaiveDate, second: u32, dish_ids: &[i64]) -> StoredDay {
        StoredDay {
            id,
            date,
            version: at(second),
            dish_ids: dish_ids.to_vec(),
        }
    }

    /// The checked week of `rows` in 2026-W53.
    fn checked(rows: &[WeekRow]) -> CheckedWeek {
        CheckedWeek::check(w53(), rows).expect("a valid week save")
    }

    /// The writes that the plan of `week` makes of `days`, or its refusal.
    fn planned(week: &CheckedWeek, days: &[StoredDay]) -> Result<Vec<DayStep>, PlanRefusal> {
        week.plan(days).map(WeekPlan::into_steps)
    }

    /// The refusal of a plan for a week that changed at `date`.
    fn changed(date: NaiveDate) -> Result<Vec<DayStep>, PlanRefusal> {
        Err(PlanRefusal::Changed(WeekChanged { date }))
    }

    /// The refusal of a plan for the single dish of the request's row `row`.
    fn single_dish_refused(row: usize) -> Result<Vec<DayStep>, PlanRefusal> {
        Err(PlanRefusal::Row(WeekSaveError::Day {
            row,
            error: CanteenDayInputError::DishCount,
        }))
    }

    /// The input of a day with `dish_ids` in its slots.
    fn input(date: NaiveDate, dish_ids: &[Option<i64>]) -> CanteenDayInput {
        CanteenDayInput::check(Some(date), dish_ids).expect("a valid day")
    }

    #[test]
    fn a_week_of_rows_on_its_weekdays_is_checked_in_the_request_s_order() {
        let rows = [
            row(weekday(2), None, &[Some(1), None, Some(2)]),
            row(weekday(0), Some((7, 0)), &[Some(3), Some(4), Some(5)]),
            row(weekday(4), Some((8, 1)), &[None, None, None]),
            row(weekday(1), None, &[]),
        ];
        let week = checked(&rows);
        assert_eq!(week.week(), w53());
        let dates: Vec<NaiveDate> = week.rows().iter().map(CheckedRow::date).collect();
        assert_eq!(dates, [weekday(2), weekday(0), weekday(4), weekday(1)]);
        let indexes: Vec<usize> = week.rows().iter().map(CheckedRow::row).collect();
        assert_eq!(indexes, [0, 1, 2, 3]);
        // The empty slot is skipped, as the single-day form skips it.
        assert_eq!(
            week.rows()[0].input().map(CanteenDayInput::dish_ids),
            Some(vec![1, 2])
        );
        assert_eq!(
            week.rows()[1].loaded(),
            Some(LoadedDay {
                id: 7,
                version: at(0)
            })
        );
        // Three empty slots and none at all are both an empty row.
        assert_eq!(week.rows()[2].input(), None);
        assert_eq!(week.rows()[3].input(), None);
        assert!(week.rows().iter().all(|row| row.single_dish().is_none()));
        assert_eq!(week.loaded_ids(), BTreeSet::from([7, 8]));
    }

    #[test]
    fn a_saturday_a_sunday_and_a_day_of_another_week_are_outside_the_week() {
        // ADR 0018 §4.2: the weekend's days are the single-day form's.
        for date in [
            w53().sunday() - Days::new(1),
            w53().sunday(),
            w53().monday() - Days::new(1),
            w53().sunday() + Days::new(1),
            weekday(0) + Days::new(700),
        ] {
            let rows = [
                row(weekday(0), None, &[Some(1), Some(2), None]),
                row(date, None, &[Some(1), Some(2), None]),
            ];
            let error = CheckedWeek::check(w53(), &rows).expect_err("outside the week");
            assert_eq!(error, WeekSaveError::DateOutsideWeek { row: 1 }, "{date}");
            assert_eq!(error.row(), 1);
            assert_eq!(error.field(), "days.1.date");
        }
    }

    #[test]
    fn a_date_of_an_earlier_row_is_refused_on_the_later_row() {
        let rows = [
            row(weekday(1), None, &[]),
            row(weekday(3), None, &[Some(1), Some(2), None]),
            row(weekday(1), Some((4, 0)), &[Some(1), Some(2), None]),
        ];
        let error = CheckedWeek::check(w53(), &rows).expect_err("a repeated date");
        assert_eq!(error, WeekSaveError::DateRepeated { row: 2 });
        assert_eq!(error.field(), "days.2.date");
        assert_eq!(
            error.to_string(),
            "days.2.date is the date of an earlier row: a week has each day once"
        );
    }

    #[test]
    fn a_new_row_with_one_dish_or_more_than_three_slots_breaks_the_dish_count() {
        // ADR 0018 §4.4: 2-3 live dishes on a row that the save writes; a
        // row without a loaded day always writes.
        for dish_ids in [
            vec![Some(1), None, None],
            vec![None, None, Some(1)],
            vec![Some(1), Some(2), Some(3), Some(4)],
            vec![None, None, None, None],
        ] {
            let rows = [row(weekday(4), None, &dish_ids)];
            let error = CheckedWeek::check(w53(), &rows).expect_err("a dish count");
            assert_eq!(
                error,
                WeekSaveError::Day {
                    row: 0,
                    error: CanteenDayInputError::DishCount,
                },
                "{dish_ids:?}"
            );
            assert_eq!(error.field(), "days.0.dish_ids");
        }
    }

    #[test]
    fn a_loaded_day_s_row_with_one_dish_waits_for_the_plan() {
        // research: DECISIONS R73 (D343): whether the row keeps its stored
        // dish is known only once the stored day has been read.
        for (dish_ids, dish_id) in [
            (vec![Some(11), None, None], 11),
            (vec![None, None, Some(11)], 11),
            (vec![None, Some(12)], 12),
            (vec![Some(13)], 13),
        ] {
            let rows = [row(weekday(1), Some((40, 0)), &dish_ids)];
            let week = checked(&rows);
            assert_eq!(week.rows()[0].single_dish(), Some(dish_id), "{dish_ids:?}");
            assert_eq!(week.rows()[0].input(), None, "{dish_ids:?}");
            // It still asks for the day's edit.
            assert_eq!(
                week.rows()[0].day_action(),
                Some(AccessAction::Edit),
                "{dish_ids:?}"
            );
        }
    }

    #[test]
    fn a_loaded_day_s_row_that_never_keeps_its_stored_dishes_is_refused_at_once() {
        // A stored day has at most three positions, each dish once, so these
        // rows break the rules whatever the day stores.
        for (dish_ids, error) in [
            (
                vec![Some(1), Some(2), Some(3), Some(4)],
                CanteenDayInputError::DishCount,
            ),
            (
                vec![Some(1), None, None, None],
                CanteenDayInputError::DishCount,
            ),
            (
                vec![None, None, None, None],
                CanteenDayInputError::DishCount,
            ),
            (
                vec![Some(5), None, Some(5)],
                CanteenDayInputError::DishRepeated { slot: 2 },
            ),
        ] {
            let rows = [row(weekday(3), Some((9, 0)), &dish_ids)];
            assert_eq!(
                CheckedWeek::check(w53(), &rows),
                Err(WeekSaveError::Day { row: 0, error }),
                "{dish_ids:?}"
            );
        }
    }

    #[test]
    fn a_dish_in_two_slots_of_a_row_is_refused_at_the_later_slot() {
        let rows = [
            row(weekday(0), None, &[Some(1), Some(2), None]),
            row(weekday(1), None, &[Some(5), None, Some(5)]),
        ];
        let error = CheckedWeek::check(w53(), &rows).expect_err("a repeated dish");
        assert_eq!(
            error,
            WeekSaveError::Day {
                row: 1,
                error: CanteenDayInputError::DishRepeated { slot: 2 },
            }
        );
        assert_eq!(error.field(), "days.1.dish_ids.2");
        assert_eq!(
            error.to_string(),
            "days.1: dish_ids.2 holds a dish of an earlier slot: a dish is on a day once"
        );
    }

    #[test]
    fn two_main_dishes_on_one_day_are_a_valid_row() {
        // ADR 0018 §4.1: the course of a slot is only the picker's default.
        let rows = [row(weekday(2), None, &[Some(10), Some(11), Some(12)])];
        let week = checked(&rows);
        assert_eq!(
            week.rows()[0].input().map(CanteenDayInput::dish_ids),
            Some(vec![10, 11, 12])
        );
    }

    #[test]
    fn the_first_refused_row_wins_whatever_the_later_rows_break() {
        let rows = [
            row(weekday(0), None, &[Some(1), None, None]),
            row(w53().sunday(), None, &[]),
            row(weekday(0), None, &[]),
        ];
        assert_eq!(
            CheckedWeek::check(w53(), &rows),
            Err(WeekSaveError::Day {
                row: 0,
                error: CanteenDayInputError::DishCount,
            })
        );
    }

    #[test]
    fn a_later_row_s_refusal_wins_over_an_earlier_loaded_row_with_one_dish() {
        // research: DECISIONS R73 (D343): a loaded day's row with a single
        // dish waits for the stored day, so the check refuses a later row
        // that breaks a rule before the database is asked, whatever the
        // earlier row's dish turns out to be.
        let loaded_single = row(weekday(2), Some((40, 0)), &[Some(13), None, None]);
        for (later, error) in [
            (
                row(w53().sunday(), None, &[Some(1), Some(2), None]),
                WeekSaveError::DateOutsideWeek { row: 1 },
            ),
            (
                row(weekday(0), None, &[Some(10), None, None]),
                WeekSaveError::Day {
                    row: 1,
                    error: CanteenDayInputError::DishCount,
                },
            ),
            (
                row(weekday(2), None, &[]),
                WeekSaveError::DateRepeated { row: 1 },
            ),
        ] {
            let rows = [loaded_single.clone(), later];
            assert_eq!(
                CheckedWeek::check(w53(), &rows),
                Err(error),
                "{:?}",
                rows[1]
            );
        }
        // Alone, the earlier row passes the check and is refused by the plan,
        // once its day turns out to store another dish.
        let rows = [loaded_single];
        assert_eq!(
            planned(&checked(&rows), &[stored(40, weekday(2), 0, &[11])]),
            single_dish_refused(0)
        );
    }

    #[test]
    fn a_save_without_rows_is_valid_and_writes_nothing() {
        let week = checked(&[]);
        assert_eq!(week.rows(), []);
        let plan = week.plan(&[]).expect("a plan");
        assert_eq!(plan.steps(), []);
        assert!(plan.dish_id_set().is_empty());
        assert_eq!(plan.unavailable_dish(&BTreeSet::new()), None);
        assert!(week.day_actions().is_empty());
    }

    #[test]
    fn each_row_asks_for_the_canteen_day_action_that_it_takes() {
        // ADR 0007 §4: each day of the week save is checked.
        let rows = [
            row(weekday(0), None, &[Some(1), Some(2), None]),
            row(weekday(1), Some((5, 0)), &[Some(1), Some(2), None]),
            row(weekday(2), Some((6, 0)), &[None, None, None]),
            row(weekday(3), None, &[None, None, None]),
            // A single dish, which the plan may find to be the stored one.
            row(weekday(4), Some((7, 0)), &[Some(3), None, None]),
        ];
        let week = checked(&rows);
        let actions: Vec<Option<AccessAction>> =
            week.rows().iter().map(CheckedRow::day_action).collect();
        assert_eq!(
            actions,
            [
                Some(AccessAction::Create),
                Some(AccessAction::Edit),
                Some(AccessAction::Delete),
                None,
                Some(AccessAction::Edit),
            ]
        );
        assert_eq!(
            week.day_actions(),
            BTreeSet::from([
                AccessAction::Create,
                AccessAction::Edit,
                AccessAction::Delete
            ])
        );
    }

    #[test]
    fn the_first_dish_that_is_not_live_is_named_by_row_and_slot_in_request_order() {
        let rows = [
            row(weekday(3), None, &[Some(1), None, Some(2)]),
            row(weekday(0), None, &[Some(3), Some(4), Some(5)]),
        ];
        let plan = checked(&rows).plan(&[]).expect("a plan");
        assert_eq!(plan.dish_id_set(), BTreeSet::from([1, 2, 3, 4, 5]));
        let live = BTreeSet::from([1, 2, 3, 4, 5]);
        assert_eq!(plan.unavailable_dish(&live), None);
        // Row 1's dish is missing; row 0, later in the week, comes first.
        let without_four = BTreeSet::from([1, 2, 3, 5]);
        let missing = plan.unavailable_dish(&without_four).expect("a dish");
        assert_eq!(missing, UnavailableDish { row: 1, slot: 1 });
        assert_eq!(missing.field(), "days.1.dish_ids.1");
        let without_two = BTreeSet::from([1, 3]);
        assert_eq!(
            plan.unavailable_dish(&without_two),
            Some(UnavailableDish { row: 0, slot: 2 })
        );
    }

    #[test]
    fn the_plan_creates_edits_trashes_and_leaves_rows_in_date_order() {
        let rows = [
            // Changed: other dishes.
            row(weekday(4), Some((8, 1)), &[Some(1), Some(2), None]),
            // New.
            row(weekday(1), None, &[Some(3), None, Some(4)]),
            // Emptied.
            row(weekday(0), Some((7, 0)), &[None, None, None]),
            // Unchanged, its middle slot emptied: the same dishes in order.
            row(weekday(2), Some((9, 2)), &[Some(5), None, Some(6)]),
            // Empty and still empty.
            row(weekday(3), None, &[]),
        ];
        let days = [
            stored(7, weekday(0), 0, &[1, 2]),
            stored(8, weekday(4), 1, &[2, 1]),
            stored(9, weekday(2), 2, &[5, 6]),
        ];
        let plan = checked(&rows).plan(&days).expect("a plan");
        assert_eq!(
            plan.steps(),
            [
                DayStep::Trash {
                    id: 7,
                    date: weekday(0),
                },
                DayStep::Create {
                    row: 1,
                    input: input(weekday(1), &[Some(3), None, Some(4)]),
                },
                DayStep::Edit {
                    id: 8,
                    row: 0,
                    input: input(weekday(4), &[Some(1), Some(2), None]),
                },
            ]
        );
        // The unchanged Wednesday stores nothing, so its dishes are not
        // asked about; the emptied Monday's are not either.
        assert_eq!(plan.dish_id_set(), BTreeSet::from([1, 2, 3, 4]));
    }

    #[test]
    fn a_loaded_day_that_changed_refuses_the_whole_save() {
        let rows = [
            row(weekday(0), None, &[Some(1), Some(2), None]),
            row(weekday(2), Some((7, 0)), &[Some(1), Some(2), None]),
        ];
        let week = checked(&rows);
        // Saved again: another version.
        assert_eq!(
            planned(&week, &[stored(7, weekday(2), 1, &[1, 2])]),
            changed(weekday(2))
        );
        // In the trash or gone.
        assert_eq!(planned(&week, &[]), changed(weekday(2)));
        // Another date: the loaded day is no longer that row's.
        assert_eq!(
            planned(&week, &[stored(7, weekday(3), 0, &[1, 2])]),
            changed(weekday(2))
        );
        // At the loaded version, it plans: Monday's create, which the
        // refusals above leave out too, and nothing for the unchanged day.
        assert_eq!(
            planned(&week, &[stored(7, weekday(2), 0, &[1, 2])]),
            Ok(vec![DayStep::Create {
                row: 0,
                input: input(weekday(0), &[Some(1), Some(2), None]),
            }])
        );
        assert_eq!(
            WeekChanged { date: weekday(2) }.to_string(),
            "the canteen day of 2026-12-30 was saved, deleted or entered again since the week \
             was loaded: read the week again"
        );
    }

    #[test]
    fn an_unchanged_row_is_still_held_to_its_version() {
        // ADR 0018 §4.4: every row that existed at load must still carry its
        // updated_at, the rows that the save leaves included.
        let rows = [row(weekday(1), Some((7, 0)), &[Some(1), Some(2), None])];
        assert_eq!(
            planned(&checked(&rows), &[stored(7, weekday(1), 3, &[1, 2])]),
            changed(weekday(1))
        );
    }

    #[test]
    fn two_rows_that_name_one_loaded_day_are_refused_as_changed() {
        let rows = [
            row(weekday(3), Some((7, 0)), &[Some(1), Some(2), None]),
            row(weekday(1), Some((7, 0)), &[Some(1), Some(2), None]),
        ];
        assert_eq!(
            planned(&checked(&rows), &[stored(7, weekday(3), 0, &[1, 2])]),
            changed(weekday(1))
        );
    }

    #[test]
    fn a_reordered_row_is_an_edit() {
        // The revision stores the dishes in position order, so a swap
        // changes the day (`super::super::CanteenDayRevision`).
        let rows = [row(weekday(0), Some((7, 0)), &[Some(2), Some(1), None])];
        assert_eq!(
            planned(&checked(&rows), &[stored(7, weekday(0), 0, &[1, 2])]),
            Ok(vec![DayStep::Edit {
                id: 7,
                row: 0,
                input: input(weekday(0), &[Some(2), Some(1), None]),
            }])
        );
    }

    #[test]
    fn an_untouched_legacy_day_with_one_dish_passes_and_writes_nothing() {
        // research: DECISIONS R73 (D343), data-migration.md §8 (D7): the
        // imported day keeps its one dish while the save changes Monday.
        let rows = [
            row(weekday(0), None, &[Some(10), Some(13), None]),
            row(weekday(2), Some((40, 0)), &[Some(11), None, None]),
        ];
        let plan = checked(&rows)
            .plan(&[stored(40, weekday(2), 0, &[11])])
            .expect("a plan");
        assert_eq!(
            plan.steps(),
            [DayStep::Create {
                row: 0,
                input: input(weekday(0), &[Some(10), Some(13), None]),
            }]
        );
        // Its dish is neither locked nor asked about.
        assert_eq!(plan.dish_id_set(), BTreeSet::from([10, 13]));
        assert_eq!(plan.unavailable_dish(&BTreeSet::from([10, 13])), None);
        // In any of its three slots: the day stores no empty slot.
        for slots in [[None, Some(11), None], [None, None, Some(11)]] {
            let rows = [row(weekday(2), Some((40, 0)), &slots)];
            assert_eq!(
                planned(&checked(&rows), &[stored(40, weekday(2), 0, &[11])]),
                Ok(Vec::new()),
                "{slots:?}"
            );
        }
    }

    #[test]
    fn a_legacy_day_with_one_dish_changed_to_another_single_dish_fails_the_count() {
        // research: DECISIONS R73 (D343), R66 (D305): a changed row meets the
        // rule, as the day's next save at its single-day form would.
        let rows = [
            row(weekday(0), None, &[Some(10), Some(13), None]),
            row(weekday(2), Some((40, 0)), &[Some(13), None, None]),
        ];
        let week = checked(&rows);
        let legacy = [stored(40, weekday(2), 0, &[11])];
        assert_eq!(planned(&week, &legacy), single_dish_refused(1));
        let PlanRefusal::Row(error) = week.plan(&legacy).expect_err("a refusal") else {
            panic!("a row's refusal");
        };
        assert_eq!(error.field(), "days.1.dish_ids");
        // A stored day of two dishes, of which the row keeps one, is changed
        // as well.
        let two = [stored(40, weekday(2), 0, &[13, 12])];
        assert_eq!(planned(&week, &two), single_dish_refused(1));
        // With its second dish, it is an edit.
        let rows = [row(weekday(2), Some((40, 0)), &[Some(11), Some(13), None])];
        assert_eq!(
            planned(&checked(&rows), &legacy),
            Ok(vec![DayStep::Edit {
                id: 40,
                row: 0,
                input: input(weekday(2), &[Some(11), Some(13), None]),
            }])
        );
    }

    #[test]
    fn an_untouched_legacy_day_is_still_held_to_its_version_first() {
        // research: DECISIONS R73 (D343): still version-checked, and the
        // whole save refused, before any rule of the dishes.
        let rows = [
            row(weekday(2), Some((40, 0)), &[Some(11), None, None]),
            row(weekday(3), Some((41, 0)), &[Some(12), None, None]),
        ];
        let week = checked(&rows);
        let days = [
            stored(40, weekday(2), 0, &[11]),
            stored(41, weekday(3), 4, &[13]),
        ];
        assert_eq!(planned(&week, &days), changed(weekday(3)));
        assert_eq!(planned(&week, &days[..1]), changed(weekday(3)));
        // At their versions, neither single dish is its day's stored one: the
        // first such row in the request's order is named.
        let days = [
            stored(40, weekday(2), 0, &[12]),
            stored(41, weekday(3), 0, &[13]),
        ];
        assert_eq!(planned(&week, &days), single_dish_refused(0));
    }

    #[test]
    fn an_untouched_day_whose_dish_is_in_the_trash_passes() {
        // research: DECISIONS R73 (D343): a dish that went to the trash since
        // the day was saved stops only a save that writes the day.
        let rows = [
            row(weekday(0), Some((7, 0)), &[Some(10), Some(14), None]),
            row(weekday(1), None, &[Some(12), Some(13), None]),
        ];
        let plan = checked(&rows)
            .plan(&[stored(7, weekday(0), 0, &[10, 14])])
            .expect("a plan");
        let without_fourteen = BTreeSet::from([10, 12, 13]);
        assert_eq!(plan.dish_id_set(), BTreeSet::from([12, 13]));
        assert_eq!(plan.unavailable_dish(&without_fourteen), None);
        // Its dishes in another order are a change, which the dish stops.
        let rows = [row(weekday(0), Some((7, 0)), &[Some(14), Some(10), None])];
        let plan = checked(&rows)
            .plan(&[stored(7, weekday(0), 0, &[10, 14])])
            .expect("a plan");
        assert_eq!(plan.dish_id_set(), BTreeSet::from([10, 14]));
        assert_eq!(
            plan.unavailable_dish(&without_fourteen),
            Some(UnavailableDish { row: 0, slot: 0 })
        );
    }

    #[test]
    fn an_emptied_legacy_day_moves_to_the_trash_as_any_other() {
        // research: DECISIONS R73 (D343): "a row you change, add or empty is
        // checked as now", so an emptied row moves its day to the trash,
        // also a day that the import kept with one dish (D7).
        for dish_ids in [&[11][..], &[11, 12], &[11, 12, 13]] {
            for slots in [&[None, None, None][..], &[]] {
                let rows = [row(weekday(2), Some((40, 0)), slots)];
                assert_eq!(
                    planned(&checked(&rows), &[stored(40, weekday(2), 0, dish_ids)]),
                    Ok(vec![DayStep::Trash {
                        id: 40,
                        date: weekday(2),
                    }]),
                    "{dish_ids:?} {slots:?}"
                );
            }
        }
    }

    #[test]
    fn an_untouched_legacy_day_without_a_dish_is_left_alone() {
        // research: DECISIONS R78 (D359), data-migration.md §8 (D7): the one
        // imported day without a dish was loaded with every slot empty, so
        // its empty row is untouched while the save changes Monday: no write
        // and no move to the trash.
        for slots in [&[None, None, None][..], &[]] {
            let rows = [
                row(weekday(0), None, &[Some(10), Some(13), None]),
                row(weekday(2), Some((40, 0)), slots),
            ];
            let plan = checked(&rows)
                .plan(&[stored(40, weekday(2), 0, &[])])
                .expect("a plan");
            assert_eq!(
                plan.steps(),
                [DayStep::Create {
                    row: 0,
                    input: input(weekday(0), &[Some(10), Some(13), None]),
                }],
                "{slots:?}"
            );
            assert_eq!(plan.dish_id_set(), BTreeSet::from([10, 13]));
        }
    }

    #[test]
    fn an_untouched_legacy_day_without_a_dish_is_still_held_to_its_version() {
        // ADR 0018 §4.4: every row that existed at load, the rows that the
        // save leaves alone included (research: DECISIONS R78 (D359)).
        let rows = [row(weekday(2), Some((40, 0)), &[None, None, None])];
        let week = checked(&rows);
        // Saved again meanwhile, with dishes or, whatever wrote it, without.
        for dish_ids in [&[11, 13][..], &[]] {
            assert_eq!(
                planned(&week, &[stored(40, weekday(2), 4, dish_ids)]),
                changed(weekday(2)),
                "{dish_ids:?}"
            );
        }
        // In the trash or gone, and on another date.
        assert_eq!(planned(&week, &[]), changed(weekday(2)));
        assert_eq!(
            planned(&week, &[stored(40, weekday(3), 0, &[])]),
            changed(weekday(2))
        );
    }

    #[test]
    fn a_legacy_day_without_a_dish_that_gets_dishes_is_a_changed_row() {
        // research: DECISIONS R78 (D359), R73 (D343): once dishes are entered
        // on it, the row meets the rule like any other changed row.
        let legacy = [stored(40, weekday(2), 0, &[])];
        let rows = [
            row(weekday(0), None, &[Some(10), Some(13), None]),
            row(weekday(2), Some((40, 0)), &[None, Some(11), None]),
        ];
        assert_eq!(planned(&checked(&rows), &legacy), single_dish_refused(1));
        let rows = [row(
            weekday(2),
            Some((40, 0)),
            &[Some(10), Some(11), Some(12)],
        )];
        let plan = checked(&rows).plan(&legacy).expect("a plan");
        assert_eq!(
            plan.steps(),
            [DayStep::Edit {
                id: 40,
                row: 0,
                input: input(weekday(2), &[Some(10), Some(11), Some(12)]),
            }]
        );
        // Its dishes are asked about like any written row's.
        assert_eq!(plan.dish_id_set(), BTreeSet::from([10, 11, 12]));
        assert_eq!(
            plan.unavailable_dish(&BTreeSet::from([10, 12])),
            Some(UnavailableDish { row: 0, slot: 1 })
        );
    }

    #[test]
    fn a_plan_refusal_reads_as_its_cause() {
        let changed = PlanRefusal::from(WeekChanged { date: weekday(1) });
        assert_eq!(
            changed.to_string(),
            WeekChanged { date: weekday(1) }.to_string()
        );
        let error = WeekSaveError::Day {
            row: 3,
            error: CanteenDayInputError::DishCount,
        };
        assert_eq!(PlanRefusal::from(error).to_string(), error.to_string());
    }

    #[test]
    fn row_field_prefixes_the_row_s_path() {
        assert_eq!(row_field(0, "date"), "days.0.date");
        assert_eq!(row_field(4, "dish_ids.2"), "days.4.dish_ids.2");
    }

    /// Any week of the view near today, or at either end.
    fn any_week() -> impl Strategy<Value = CanteenWeek> {
        prop_oneof![
            Just(CanteenWeek::first()),
            Just(CanteenWeek::last()),
            (2020_i32..=2040, 1_u32..=53)
                .prop_filter_map("a week of the year", |(year, number)| {
                    CanteenWeek::new(year, number).ok()
                }),
        ]
    }

    /// Any slots of a valid row: 2 or 3 distinct dishes in three slots.
    fn valid_slots() -> impl Strategy<Value = Vec<Option<i64>>> {
        dishes_in_slots(MIN_DISHES..=MAX_DISHES)
    }

    /// Any slots that hold `count` distinct dishes of 1 to 12 in three
    /// slots, in any of them.
    fn dishes_in_slots(
        count: std::ops::RangeInclusive<usize>,
    ) -> impl Strategy<Value = Vec<Option<i64>>> {
        subsequence((1_i64..=12).collect::<Vec<_>>(), count).prop_flat_map(|dishes| {
            let mut slots: Vec<Option<i64>> = dishes.into_iter().map(Some).collect();
            slots.resize(SLOTS, None);
            Just(slots).prop_shuffle()
        })
    }

    /// Any slots of a row: anything of up to four slots.
    fn any_slots() -> impl Strategy<Value = Vec<Option<i64>>> {
        proptest::collection::vec(proptest::option::of(1_i64..=4), 0..=4)
    }

    /// Any rows of a save of 2026-W53 that its check lets through: some of
    /// its weekdays, each once, in any order, each row empty or with 2 or 3
    /// distinct dishes of 1 to 12 in any of its three slots, and with or
    /// without a loaded day, whose ids may repeat across rows; a row with a
    /// loaded day may also hold a single dish.
    fn any_valid_rows() -> impl Strategy<Value = Vec<WeekRow>> {
        (
            subsequence(vec![0_usize, 1, 2, 3, 4], 0..=5).prop_shuffle(),
            proptest::collection::vec(proptest::option::of(valid_slots()), 5),
            proptest::collection::vec(proptest::option::of(1_i64..=6), 5),
            proptest::collection::vec(proptest::option::of(dishes_in_slots(1..=1)), 5),
        )
            .prop_map(|(picks, slots, loaded, singles)| {
                picks
                    .into_iter()
                    .map(|index| {
                        let loaded = loaded[index].map(|id| LoadedDay { id, version: at(0) });
                        // An empty row as the admin sends it: three empty
                        // slots.
                        let mut dish_ids =
                            slots[index].clone().unwrap_or_else(|| vec![None; SLOTS]);
                        if let (Some(_), Some(single)) = (loaded, &singles[index]) {
                            dish_ids.clone_from(single);
                        }
                        WeekRow {
                            date: weekday(index),
                            loaded,
                            dish_ids,
                        }
                    })
                    .collect()
            })
    }

    proptest! {
        #[test]
        fn the_first_dish_that_is_not_live_is_the_first_by_row_and_then_by_slot(
            rows in any_valid_rows(),
            live in proptest::collection::btree_set(1_i64..=12, 0..=12),
        ) {
            // New rows only, each of which the plan creates.
            let rows: Vec<WeekRow> = rows
                .into_iter()
                .map(|sent| WeekRow { loaded: None, ..sent })
                .filter(|sent| sent.dish_ids.iter().flatten().count() != 1)
                .collect();
            let plan = checked(&rows).plan(&[]).expect("a plan");
            // A model: the rows in the request's order, and each row's slots
            // in their order, an empty slot skipped.
            let expected = rows.iter().enumerate().find_map(|(index, sent)| {
                sent.dish_ids.iter().enumerate().find_map(|(slot, dish)| {
                    dish.filter(|id| !live.contains(id))
                        .map(|_| UnavailableDish { row: index, slot })
                })
            });
            let found = plan.unavailable_dish(&live);
            prop_assert_eq!(found, expected);
            // None exactly when every dish that the model locks is live.
            prop_assert_eq!(found.is_none(), plan.dish_id_set().is_subset(&live));
            let dishes: BTreeSet<i64> = rows
                .iter()
                .flat_map(|sent| sent.dish_ids.iter().flatten().copied())
                .collect();
            prop_assert_eq!(plan.dish_id_set(), dishes);
            if let Some(dish) = found {
                prop_assert_eq!(
                    dish.field(),
                    format!("days.{}.dish_ids.{}", dish.row, dish.slot)
                );
            }
        }

        #[test]
        fn the_locks_and_the_access_of_a_save_are_the_unions_over_its_rows(
            rows in any_valid_rows(),
        ) {
            let week = checked(&rows);
            let loaded: BTreeSet<i64> = rows
                .iter()
                .filter_map(|sent| sent.loaded.map(|day| day.id))
                .collect();
            prop_assert_eq!(week.loaded_ids(), loaded);
            // ADR 0007 §4: what each row does to its day, by whether it had
            // one at load and whether it holds dishes now, a single dish of a
            // loaded day's row included (research: DECISIONS R73 (D343)).
            let mut actions = BTreeSet::new();
            for (checked_row, sent) in week.rows().iter().zip(&rows) {
                let holds_dishes = sent.dish_ids.iter().any(Option::is_some);
                let expected = match (sent.loaded.is_some(), holds_dishes) {
                    (true, true) => Some(AccessAction::Edit),
                    (true, false) => Some(AccessAction::Delete),
                    (false, true) => Some(AccessAction::Create),
                    (false, false) => None,
                };
                prop_assert_eq!(checked_row.day_action(), expected);
                actions.extend(expected);
            }
            prop_assert_eq!(week.day_actions(), actions);
        }

        #[test]
        fn a_refused_field_is_its_row_s_path_in_the_request(
            row in 0_usize..=100_000,
            slot in 0_usize..=5,
            field in "[a-z_]{1,12}(\\.[0-9])?",
        ) {
            prop_assert_eq!(row_field(row, &field), format!("days.{row}.{field}"));
            // A slot past the three is the whole list, as the single-day
            // form's `slot_field` names it.
            let slot_path = if slot < SLOTS {
                format!("days.{row}.dish_ids.{slot}")
            } else {
                format!("days.{row}.dish_ids")
            };
            prop_assert_eq!(UnavailableDish { row, slot }.field(), slot_path.clone());
            let date = format!("days.{row}.date");
            let missing_date = CanteenDayInputError::Field(FieldError::new(
                DATE_FIELD,
                FieldRule::Required,
            ));
            for (error, path) in [
                (WeekSaveError::DateOutsideWeek { row }, date.clone()),
                (WeekSaveError::DateRepeated { row }, date.clone()),
                (WeekSaveError::Day { row, error: missing_date }, date),
                (
                    WeekSaveError::Day { row, error: CanteenDayInputError::DishCount },
                    format!("days.{row}.dish_ids"),
                ),
                (
                    WeekSaveError::Day {
                        row,
                        error: CanteenDayInputError::DishRepeated { slot },
                    },
                    slot_path.clone(),
                ),
            ] {
                prop_assert_eq!(error.row(), row);
                prop_assert_eq!(error.field(), path);
            }
        }

        #[test]
        fn valid_rows_on_distinct_weekdays_always_pass(
            week in any_week(),
            picks in subsequence(vec![0_usize, 1, 2, 3, 4], 0..=5).prop_shuffle(),
            slots in proptest::collection::vec(valid_slots(), 5),
            loaded in proptest::collection::vec(proptest::option::of(1_i64..=1000), 5),
        ) {
            let rows: Vec<WeekRow> = picks
                .iter()
                .map(|&index| WeekRow {
                    date: week.weekdays()[index],
                    loaded: loaded[index].map(|id| LoadedDay { id, version: at(0) }),
                    dish_ids: slots[index].clone(),
                })
                .collect();
            let checked = CheckedWeek::check(week, &rows).expect("valid rows");
            prop_assert_eq!(checked.rows().len(), rows.len());
            for (checked_row, sent) in checked.rows().iter().zip(&rows) {
                prop_assert_eq!(checked_row.date(), sent.date);
                prop_assert_eq!(checked_row.loaded(), sent.loaded);
                let kept: Vec<i64> = sent.dish_ids.iter().flatten().copied().collect();
                prop_assert_eq!(checked_row.input().map(CanteenDayInput::dish_ids), Some(kept));
                prop_assert_eq!(checked_row.single_dish(), None);
            }
        }

        #[test]
        fn the_check_refuses_exactly_what_the_rules_name_at_the_first_row(
            week in any_week(),
            offsets in proptest::collection::vec(-8_i64..=14, 0..=7),
            slots in proptest::collection::vec(any_slots(), 7),
            loaded in proptest::collection::vec(any::<bool>(), 7),
        ) {
            let rows: Vec<WeekRow> = offsets
                .iter()
                .zip(&slots)
                .zip(&loaded)
                .filter_map(|((&offset, dish_ids), &loaded)| {
                    let date = week.monday().checked_add_signed(TimeDelta::days(offset))?;
                    let loaded = loaded.then(|| LoadedDay { id: offset + 100, version: at(0) });
                    Some(WeekRow { date, loaded, dish_ids: dish_ids.clone() })
                })
                .collect();
            // A model of the rules, row by row.
            let mut seen = BTreeSet::new();
            let mut expected = Ok(());
            for (index, sent) in rows.iter().enumerate() {
                if !week.weekdays().contains(&sent.date) {
                    expected = Err(WeekSaveError::DateOutsideWeek { row: index });
                    break;
                }
                if !seen.insert(sent.date) {
                    expected = Err(WeekSaveError::DateRepeated { row: index });
                    break;
                }
                let dishes: Vec<i64> = sent.dish_ids.iter().flatten().copied().collect();
                let empty = sent.dish_ids.len() <= SLOTS && dishes.is_empty();
                if empty {
                    continue;
                }
                // research: DECISIONS R73 (D343): the plan decides on a
                // loaded day's single dish in the three slots.
                if sent.loaded.is_some() && sent.dish_ids.len() <= SLOTS && dishes.len() == 1 {
                    continue;
                }
                let distinct: BTreeSet<i64> = dishes.iter().copied().collect();
                if sent.dish_ids.len() > SLOTS
                    || !(MIN_DISHES..=MAX_DISHES).contains(&dishes.len())
                {
                    expected = Err(WeekSaveError::Day {
                        row: index,
                        error: CanteenDayInputError::DishCount,
                    });
                    break;
                }
                if distinct.len() != dishes.len() {
                    // Which slot repeats is the single-day form's rule
                    // (`CanteenDayInput::check`), tested there.
                    let result = CheckedWeek::check(week, &rows);
                    let repeated = matches!(
                        result,
                        Err(WeekSaveError::Day {
                            row,
                            error: CanteenDayInputError::DishRepeated { .. },
                        }) if row == index
                    );
                    prop_assert!(repeated, "{:?}", result);
                    return Ok(());
                }
            }
            let result = CheckedWeek::check(week, &rows);
            prop_assert_eq!(result.as_ref().err(), expected.as_ref().err());
            if let Ok(checked) = result {
                // Each single dish waits for the plan, and no other row does.
                for (checked_row, sent) in checked.rows().iter().zip(&rows) {
                    let dishes: Vec<i64> = sent.dish_ids.iter().flatten().copied().collect();
                    let single = match dishes.as_slice() {
                        [dish] => Some(*dish),
                        _ => None,
                    };
                    prop_assert_eq!(checked_row.single_dish(), single);
                }
            }
        }

        #[test]
        fn the_plan_follows_each_row_s_stored_day(
            changes in proptest::collection::vec((0_u8..=4, valid_slots(), valid_slots()), 5),
        ) {
            // Per weekday: 0 no day and empty, 1 no day and dishes, 2 a day
            // left as it is, 3 a day with other dishes, 4 a day emptied.
            let mut rows = Vec::new();
            let mut days = Vec::new();
            let mut expected = Vec::new();
            let count = changes.len();
            for (index, (kind, before, after)) in changes.iter().enumerate() {
                let date = weekday(index);
                // The rows are sent in reverse date order below.
                let request_row = count - 1 - index;
                let id = i64::try_from(index).expect("an index") + 100;
                let stored_ids: Vec<i64> = before.iter().flatten().copied().collect();
                match kind {
                    0 => rows.push(row(date, None, &[])),
                    1 => {
                        rows.push(row(date, None, after));
                        expected.push(DayStep::Create { row: request_row, input: input(date, after) });
                    }
                    _ => {
                        days.push(stored(id, date, 5, &stored_ids));
                        let sent: Vec<Option<i64>> = match kind {
                            2 => before.clone(),
                            3 => after.clone(),
                            _ => vec![None; SLOTS],
                        };
                        rows.push(row(date, Some((id, 5)), &sent));
                        let now: Vec<i64> = sent.iter().flatten().copied().collect();
                        if now.is_empty() {
                            expected.push(DayStep::Trash { id, date });
                        } else if now != stored_ids {
                            expected.push(DayStep::Edit {
                                id,
                                row: request_row,
                                input: input(date, &sent),
                            });
                        }
                    }
                }
            }
            rows.reverse();
            let week = checked(&rows);
            prop_assert_eq!(planned(&week, &days), Ok(expected));
            // Any loaded day saved again since refuses the whole save.
            if let Some(first) = days.first() {
                let mut later = days.clone();
                later[0].version = first.version + TimeDelta::microseconds(1);
                prop_assert_eq!(planned(&week, &later), changed(first.date));
            }
        }

        #[test]
        fn the_plan_holds_only_the_rows_that_change_to_the_dish_rules(
            days in proptest::collection::vec(
                (dishes_in_slots(0..=3), 0_u8..=3, dishes_in_slots(1..=1), valid_slots()),
                5,
            ),
            order in Just(vec![0_usize, 1, 2, 3, 4]).prop_shuffle(),
            live in proptest::collection::btree_set(1_i64..=12, 0..=12),
        ) {
            // research: DECISIONS R73 (D343), R78 (D359). Each weekday has a
            // stored day of 0 to 3 dishes (one or none, as an imported D7 day
            // has), and its row keeps them (0), changes them to a single dish
            // (1) or to 2 or 3 dishes (2), or is empty (3), which empties a
            // day with dishes and keeps one without; the rows go in `order`.
            let mut rows = Vec::new();
            let mut stored_days = Vec::new();
            for (request_row, &index) in order.iter().enumerate() {
                let (before, kind, single, after) = &days[index];
                let id = i64::try_from(index).expect("an index") + 100;
                let stored_ids: Vec<i64> = before.iter().flatten().copied().collect();
                stored_days.push(stored(id, weekday(index), 5, &stored_ids));
                let sent = match kind {
                    0 => before.clone(),
                    1 => single.clone(),
                    2 => after.clone(),
                    _ => vec![None; SLOTS],
                };
                rows.push((request_row, index, stored_ids, sent));
            }
            let request: Vec<WeekRow> = rows
                .iter()
                .map(|(_, index, _, sent)| {
                    row(weekday(*index), Some((i64::try_from(*index).expect("an index") + 100, 5)), sent)
                })
                .collect();
            let week = checked(&request);
            // A model: the first row, in request order, whose single dish is
            // not its day's stored one dish is refused; otherwise every row
            // whose dishes are not the stored ones is written, to the trash
            // when it holds none, and only the dishes of the other written
            // rows are locked and asked about.
            let refused = rows.iter().find_map(|(request_row, _, stored_ids, sent)| {
                let now: Vec<i64> = sent.iter().flatten().copied().collect();
                (now.len() == 1 && now != *stored_ids).then_some(*request_row)
            });
            let result = week.plan(&stored_days);
            if let Some(request_row) = refused {
                prop_assert_eq!(
                    result.map(WeekPlan::into_steps),
                    single_dish_refused(request_row)
                );
                return Ok(());
            }
            let plan = result.expect("a plan");
            let mut written = Vec::new();
            let mut expected_steps = Vec::new();
            let mut by_date = rows.clone();
            by_date.sort_by_key(|(_, index, _, _)| *index);
            for (request_row, index, stored_ids, sent) in &by_date {
                let id = i64::try_from(*index).expect("an index") + 100;
                let now: Vec<i64> = sent.iter().flatten().copied().collect();
                if now == *stored_ids {
                    continue;
                }
                if now.is_empty() {
                    expected_steps.push(DayStep::Trash { id, date: weekday(*index) });
                } else {
                    expected_steps.push(DayStep::Edit {
                        id,
                        row: *request_row,
                        input: input(weekday(*index), sent),
                    });
                    written.push((*request_row, sent.clone()));
                }
            }
            prop_assert_eq!(plan.steps(), expected_steps.as_slice());
            let dishes: BTreeSet<i64> = written
                .iter()
                .flat_map(|(_, sent)| sent.iter().flatten().copied())
                .collect();
            prop_assert_eq!(plan.dish_id_set(), dishes);
            written.sort_by_key(|(request_row, _)| *request_row);
            let missing = written.iter().find_map(|(request_row, sent)| {
                sent.iter().enumerate().find_map(|(slot, dish)| {
                    dish.filter(|id| !live.contains(id))
                        .map(|_| UnavailableDish { row: *request_row, slot })
                })
            });
            prop_assert_eq!(plan.unavailable_dish(&live), missing);
        }
    }
}
