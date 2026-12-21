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
//!   `canteen.dish_repeated`; [`CanteenDayInput::check`]). A row whose slots
//!   are all empty is an empty row: the day has no menu. The rows are
//!   checked in the order of the request, and the first refusal names its
//!   row and field by the request's path, `days.2.dish_ids.1`
//!   ([`WeekSaveError::field`]), so the grid shows it at that slot. Every
//!   row that holds dishes is checked, one that the save leaves as it is
//!   too: §4.4 asks it of each non-empty row, and a legacy day that the
//!   import kept with fewer than 2 dishes (data-migration.md §8, D7) meets
//!   the rule at the first save of its row, as at its single-day form's
//!   (research: DECISIONS R66 (D305)).
//! - **The dishes** ([`CheckedWeek::unavailable_dish`]): every dish of the
//!   save is live, which only the database can tell; the model locks them
//!   and this module names the first row and slot, in request order, whose
//!   dish is not (`field_unavailable_record`).
//! - **Who may write each day** ([`CheckedRow::day_action`], ADR 0007 §4:
//!   "the week editor writes several days in one request; each day is
//!   checked"): a row that creates a day asks for the `canteen_days` row's
//!   `create`, one that changes a loaded day for its `edit`, and an emptied
//!   row that had a day for its `delete`, as the single-day form and its
//!   trash would.
//! - **The plan** ([`CheckedWeek::plan`], ADR 0018 §4.4, ADR 0064 §6): every
//!   row that had a day at load must find that day live, on the same date
//!   and still at the version that the editor loaded, or the whole save is
//!   refused with `409 record_changed` ([`WeekChanged`]). Then an emptied row
//!   moves its day to the trash, a row with the dishes that its day stores,
//!   in their order, writes nothing, a changed row edits its day, and a row
//!   without a loaded day that holds dishes creates one. A row that had no
//!   day and stays empty writes nothing either. The plan runs in date
//!   order.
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

/// Why a week save was refused before the database was asked: the first
/// rule that a row breaks, in the order of the request's rows.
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

/// One row of a checked week save.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CheckedRow {
    /// The row's index in the request, which a refusal names.
    row: usize,
    /// The row's calendar day, a Monday to Friday of the week.
    date: NaiveDate,
    /// The day that the row held at load.
    loaded: Option<LoadedDay>,
    /// The day's checked fields, or `None` for an empty row.
    input: Option<CanteenDayInput>,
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

    /// The day's checked fields, or `None` for an empty row.
    #[must_use]
    pub const fn input(&self) -> Option<&CanteenDayInput> {
        self.input.as_ref()
    }

    /// What the row may do to the canteen days, as the `canteen_days` row of
    /// the access table names it (ADR 0007 §4): `create` for a row without a
    /// loaded day that holds dishes, `edit` for one with a loaded day that
    /// holds dishes, `delete` for an emptied row that had a day, and `None`
    /// for a row that had no day and stays empty, which writes nothing.
    ///
    /// A row with a loaded day whose dishes did not change asks for `edit`
    /// too: whether they changed is known only once the model has read the
    /// stored day, while the check of the account comes before the
    /// database is asked.
    #[must_use]
    pub const fn day_action(&self) -> Option<AccessAction> {
        match (self.loaded.is_some(), self.input.is_some()) {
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

/// One write of a week save's plan, in date order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DayStep {
    /// A new day for a row that had none at load.
    Create {
        /// The new day's fields.
        input: CanteenDayInput,
    },
    /// The loaded day with other dishes.
    Edit {
        /// The day's id.
        id: i64,
        /// Its new fields.
        input: CanteenDayInput,
    },
    /// The loaded day of an emptied row, which goes to the trash (ADR 0011
    /// §1): the row now means no menu.
    Trash {
        /// The day's id.
        id: i64,
        /// Its calendar day.
        date: NaiveDate,
    },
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
    /// with the row's date ([`CanteenDayInput::check`]). Every date of a
    /// week is a day that backend3 can store (`super::week`), so the date's
    /// own checks never refuse one.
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
            let empty = sent.dish_ids.len() <= SLOTS && sent.dish_ids.iter().all(Option::is_none);
            let input = if empty {
                None
            } else {
                Some(
                    CanteenDayInput::check(Some(sent.date), &sent.dish_ids)
                        .map_err(|error| WeekSaveError::Day { row, error })?,
                )
            };
            checked.push(CheckedRow {
                row,
                date: sent.date,
                loaded: sent.loaded,
                input,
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

    /// The ids of every dish of the save, as one set: the dishes that the
    /// model locks and asks about.
    #[must_use]
    pub fn dish_id_set(&self) -> BTreeSet<i64> {
        self.rows
            .iter()
            .filter_map(|row| row.input.as_ref())
            .flat_map(CanteenDayInput::dish_id_set)
            .collect()
    }

    /// What the save asks of the canteen days, one action per row that
    /// writes ([`CheckedRow::day_action`]), each action once, in
    /// [`AccessAction`] order.
    #[must_use]
    pub fn day_actions(&self) -> BTreeSet<AccessAction> {
        self.rows
            .iter()
            .filter_map(CheckedRow::day_action)
            .collect()
    }

    /// The first dish of the save, by row in the request's order and then
    /// by slot, that is not live, or `None` when every dish is.
    ///
    /// - `live`: which of the save's dishes the database found live.
    ///
    /// Every dish is asked about, also one that a row's day had already, as
    /// the single-day form asks (`CanteenDayInput::unavailable_dish`).
    #[must_use]
    pub fn unavailable_dish(&self, live: &BTreeSet<i64>) -> Option<UnavailableDish> {
        self.rows.iter().find_map(|row| {
            row.input.as_ref().and_then(|input| {
                input
                    .dishes()
                    .iter()
                    .find(|dish| !live.contains(&dish.dish_id))
                    .map(|dish| UnavailableDish {
                        row: row.row,
                        slot: dish.slot,
                    })
            })
        })
    }

    /// The writes of the save, in date order, given the loaded days as the
    /// model read them from their locked rows.
    ///
    /// - `stored`: the live days among [`Self::loaded_ids`], each with its
    ///   stored date, version and dishes; a loaded day that is missing here
    ///   is in the trash or gone.
    ///
    /// A row with a loaded day writes nothing when the day stores the row's
    /// dishes in the row's order: it gets no revision and no activity entry
    /// (ADR 0018 §4.4 gives them to the days that the save creates, changes
    /// or moves to the trash), and its version stays.
    ///
    /// # Errors
    ///
    /// [`WeekChanged`] for the first row, in date order, whose loaded day is
    /// not among `stored`, has another date than the row, or has another
    /// version than the one loaded: the whole save is refused (ADR 0018
    /// §4.4). Two rows that name the same loaded day are refused too, since
    /// their dates differ.
    pub fn plan(&self, stored: &[StoredDay]) -> Result<Vec<DayStep>, WeekChanged> {
        let stored: BTreeMap<i64, &StoredDay> = stored.iter().map(|day| (day.id, day)).collect();
        let mut rows: Vec<&CheckedRow> = self.rows.iter().collect();
        rows.sort_by_key(|row| row.date);
        let mut steps = Vec::new();
        for row in rows {
            match (row.loaded, &row.input) {
                (Some(loaded), input) => {
                    let day = stored
                        .get(&loaded.id)
                        .filter(|day| day.date == row.date && day.version == loaded.version)
                        .ok_or(WeekChanged { date: row.date })?;
                    match input {
                        None => steps.push(DayStep::Trash {
                            id: day.id,
                            date: day.date,
                        }),
                        Some(input) if input.dish_ids() == day.dish_ids => {}
                        Some(input) => steps.push(DayStep::Edit {
                            id: day.id,
                            input: input.clone(),
                        }),
                    }
                }
                (None, Some(input)) => steps.push(DayStep::Create {
                    input: input.clone(),
                }),
                (None, None) => {}
            }
        }
        Ok(steps)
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
        assert_eq!(week.loaded_ids(), BTreeSet::from([7, 8]));
        assert_eq!(week.dish_id_set(), BTreeSet::from([1, 2, 3, 4, 5]));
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
    fn a_row_with_one_dish_or_more_than_three_slots_breaks_the_dish_count() {
        // ADR 0018 §4.4: 2-3 live dishes per non-empty row.
        for dish_ids in [
            vec![Some(1), None, None],
            vec![None, None, Some(1)],
            vec![Some(1), Some(2), Some(3), Some(4)],
            vec![None, None, None, None],
        ] {
            let rows = [row(weekday(4), Some((9, 0)), &dish_ids)];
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
    fn a_save_without_rows_is_valid_and_writes_nothing() {
        let week = checked(&[]);
        assert_eq!(week.rows(), []);
        assert_eq!(week.plan(&[]), Ok(Vec::new()));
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
        let week = checked(&rows);
        let live = BTreeSet::from([1, 2, 3, 4, 5]);
        assert_eq!(week.unavailable_dish(&live), None);
        // Row 1's dish is missing; row 0, later in the week, comes first.
        let without_four = BTreeSet::from([1, 2, 3, 5]);
        let missing = week.unavailable_dish(&without_four).expect("a dish");
        assert_eq!(missing, UnavailableDish { row: 1, slot: 1 });
        assert_eq!(missing.field(), "days.1.dish_ids.1");
        let without_two = BTreeSet::from([1, 3]);
        assert_eq!(
            week.unavailable_dish(&without_two),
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
        assert_eq!(
            checked(&rows).plan(&days),
            Ok(vec![
                DayStep::Trash {
                    id: 7,
                    date: weekday(0),
                },
                DayStep::Create {
                    input: input(weekday(1), &[Some(3), None, Some(4)]),
                },
                DayStep::Edit {
                    id: 8,
                    input: input(weekday(4), &[Some(1), Some(2), None]),
                },
            ])
        );
    }

    #[test]
    fn a_loaded_day_that_changed_refuses_the_whole_save() {
        let rows = [
            row(weekday(0), None, &[Some(1), Some(2), None]),
            row(weekday(2), Some((7, 0)), &[Some(1), Some(2), None]),
        ];
        let week = checked(&rows);
        let changed = Err(WeekChanged { date: weekday(2) });
        // Saved again: another version.
        assert_eq!(week.plan(&[stored(7, weekday(2), 1, &[1, 2])]), changed);
        // In the trash or gone.
        assert_eq!(week.plan(&[]), changed);
        // Another date: the loaded day is no longer that row's.
        assert_eq!(week.plan(&[stored(7, weekday(3), 0, &[1, 2])]), changed);
        // At the loaded version, it plans: Monday's create, which the
        // refusals above leave out too, and nothing for the unchanged day.
        assert_eq!(
            week.plan(&[stored(7, weekday(2), 0, &[1, 2])]),
            Ok(vec![DayStep::Create {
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
            checked(&rows).plan(&[stored(7, weekday(1), 3, &[1, 2])]),
            Err(WeekChanged { date: weekday(1) })
        );
    }

    #[test]
    fn two_rows_that_name_one_loaded_day_are_refused_as_changed() {
        let rows = [
            row(weekday(3), Some((7, 0)), &[Some(1), Some(2), None]),
            row(weekday(1), Some((7, 0)), &[Some(1), Some(2), None]),
        ];
        assert_eq!(
            checked(&rows).plan(&[stored(7, weekday(3), 0, &[1, 2])]),
            Err(WeekChanged { date: weekday(1) })
        );
    }

    #[test]
    fn a_reordered_row_is_an_edit() {
        // The revision stores the dishes in position order, so a swap
        // changes the day (`super::super::CanteenDayRevision`).
        let rows = [row(weekday(0), Some((7, 0)), &[Some(2), Some(1), None])];
        assert_eq!(
            checked(&rows).plan(&[stored(7, weekday(0), 0, &[1, 2])]),
            Ok(vec![DayStep::Edit {
                id: 7,
                input: input(weekday(0), &[Some(2), Some(1), None]),
            }])
        );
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
        subsequence((1_i64..=12).collect::<Vec<_>>(), MIN_DISHES..=MAX_DISHES).prop_flat_map(
            |dishes| {
                let mut slots: Vec<Option<i64>> = dishes.into_iter().map(Some).collect();
                slots.resize(SLOTS, None);
                Just(slots).prop_shuffle()
            },
        )
    }

    /// Any slots of a row: anything of up to four slots.
    fn any_slots() -> impl Strategy<Value = Vec<Option<i64>>> {
        proptest::collection::vec(proptest::option::of(1_i64..=4), 0..=4)
    }

    /// Any rows of a valid save of 2026-W53: some of its weekdays, each
    /// once, in any order, each row empty or with 2 or 3 distinct dishes of
    /// 1 to 12 in any of its three slots, and with or without a loaded day,
    /// whose ids may repeat across rows.
    fn any_valid_rows() -> impl Strategy<Value = Vec<WeekRow>> {
        (
            subsequence(vec![0_usize, 1, 2, 3, 4], 0..=5).prop_shuffle(),
            proptest::collection::vec(proptest::option::of(valid_slots()), 5),
            proptest::collection::vec(proptest::option::of(1_i64..=6), 5),
        )
            .prop_map(|(picks, slots, loaded)| {
                picks
                    .into_iter()
                    .map(|index| WeekRow {
                        date: weekday(index),
                        loaded: loaded[index].map(|id| LoadedDay { id, version: at(0) }),
                        // An empty row as the admin sends it: three empty
                        // slots.
                        dish_ids: slots[index].clone().unwrap_or_else(|| vec![None; SLOTS]),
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
            let week = checked(&rows);
            // A model: the rows in the request's order, and each row's slots
            // in their order, an empty slot skipped.
            let expected = rows.iter().enumerate().find_map(|(index, sent)| {
                sent.dish_ids.iter().enumerate().find_map(|(slot, dish)| {
                    dish.filter(|id| !live.contains(id))
                        .map(|_| UnavailableDish { row: index, slot })
                })
            });
            let found = week.unavailable_dish(&live);
            prop_assert_eq!(found, expected);
            // None exactly when every dish that the model locks is live.
            prop_assert_eq!(found.is_none(), week.dish_id_set().is_subset(&live));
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
            let dishes: BTreeSet<i64> = rows
                .iter()
                .flat_map(|sent| sent.dish_ids.iter().flatten().copied())
                .collect();
            prop_assert_eq!(week.dish_id_set(), dishes);
            // ADR 0007 §4: what each row does to its day, by whether it had
            // one at load and whether it holds dishes now.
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
            }
        }

        #[test]
        fn the_check_refuses_exactly_what_the_rules_name_at_the_first_row(
            week in any_week(),
            offsets in proptest::collection::vec(-8_i64..=14, 0..=7),
            slots in proptest::collection::vec(any_slots(), 7),
        ) {
            let rows: Vec<WeekRow> = offsets
                .iter()
                .zip(&slots)
                .filter_map(|(&offset, dish_ids)| {
                    let date = week.monday().checked_add_signed(TimeDelta::days(offset))?;
                    Some(WeekRow { date, loaded: None, dish_ids: dish_ids.clone() })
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
            prop_assert_eq!(CheckedWeek::check(week, &rows).map(|_| ()), expected);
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
            for (index, (kind, before, after)) in changes.iter().enumerate() {
                let date = weekday(index);
                let id = i64::try_from(index).expect("an index") + 100;
                let stored_ids: Vec<i64> = before.iter().flatten().copied().collect();
                match kind {
                    0 => rows.push(row(date, None, &[])),
                    1 => {
                        rows.push(row(date, None, after));
                        expected.push(DayStep::Create { input: input(date, after) });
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
                            expected.push(DayStep::Edit { id, input: input(date, &sent) });
                        }
                    }
                }
            }
            rows.reverse();
            let week = checked(&rows);
            prop_assert_eq!(week.plan(&days), Ok(expected));
            // Any loaded day saved again since refuses the whole save.
            if let Some(first) = days.first() {
                let mut later = days.clone();
                later[0].version = first.version + TimeDelta::microseconds(1);
                prop_assert_eq!(week.plan(&later), Err(WeekChanged { date: first.date }));
            }
        }
    }
}
