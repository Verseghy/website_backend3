//! The pure rules of the canteen's days, „menzanapok” (parity CAN-01,
//! CAN-02; ADR 0009, ADR 0010, ADR 0011 §4, ADR 0018 §4, ADR 0020, ADR 0021
//! §6).
//!
//! - The list of `GET /api/admin/canteen-days`: its contract ([`LIST`]), the
//!   fields a list of canteen days may be sorted on and the filters it
//!   takes. The days come by date, the latest first (CAN-01), then by id
//!   descending (SHR-03).
//! - The dishes of each listed day ([`listed_dishes`]), labelled and ordered
//!   by course, „fogás”, as the list shows them (ADR 0018 §4.6; CAN-01: "The
//!   list groups dishes by course"): soup, main dish, dessert, and within one
//!   course in the order of the day's slots, as the public week orders them
//!   (ADR 0018 §4.1: by course, then position).
//! - The fields of a save of the single-day form ([`CanteenDayInput::check`],
//!   CAN-02, ADR 0018 §4.5): the date, required, and the dishes of the
//!   form's three slots in their order, of which 2 or 3 hold a dish (ADR
//!   0018 §4.1, `canteen.dish_count`), each dish at most once
//!   (`canteen.dish_repeated`). An empty slot is skipped, and the dishes
//!   take the positions `0..n-1` in the order of their slots (ADR 0018 §4.1),
//!   as backend1's pivot sync kept a day's dishes without gaps. Whether a
//!   dish is live only the database can tell; the model asks it, and this
//!   module names the slot of the first one that is not
//!   ([`CanteenDayInput::unavailable_dish`]).
//! - The revision snapshot of a day ([`CanteenDayRevision`], version 1): the
//!   calendar day and the dishes' ids in position order (ADR 0011 §4, ADR
//!   0018 §4.1), so a revert restores the order of the slots.
//! - What the restore of a day from the trash asks of its stored dishes
//!   ([`check_restore`], parity CAN-04; ADR 0011 §3): none in the trash. A
//!   restore brings the day back as it was deleted, so it does not count
//!   them: a legacy day that the import kept with fewer than 2 dishes comes
//!   back like any other, and its next save must meet the rule of 2 or 3
//!   (research: DECISIONS R66 (D305), "Restore it as it was"; ADR 0018
//!   §4.1's editorial note). Whether a dish is in the trash only the
//!   database can tell; the model locks and reads them, and this module
//!   decides. The refusals are [`RestoreRefusal`]'s, with the date that
//!   another live day has, which the index tells.
//!
//! A day is stored as the instant of its Europe/Budapest midnight (ADR 0010
//! point 2) and goes on the wire as the calendar day `YYYY-MM-DD`
//! (`dtos::shared::CalendarDate`); the list sorts by the stored instant,
//! which for midnights is the order of the days. One live day per date is the
//! unique index `canteen_days_live_date`'s rule, which the model reads
//! (`canteen.date_taken`), never a lookup here. The ISO-week arithmetic of
//! the week view, „Heti étlap” (ADR 0018 §4.2, §4.7), is [`week`], and the
//! rules of its week save, which writes the Monday to Friday rows of one
//! week in one request (§4.4), are [`week_save`]. The public site's two weeks,
//! this one and the next (public-api.md §7.9), are [`current`].

pub mod current;
pub mod week;
pub mod week_save;

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::{
    dishes::DishCourse,
    input::{self, FieldError, FieldRule},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    revision::{Reference, RevisionSnapshot},
    trash::Dependents,
};

/// The date field of a canteen day save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const DATE_FIELD: &str = "date";

/// The dishes field of a canteen day save, as the request DTO and the
/// revision snapshot spell it: the dishes' ids, by slot in a request and by
/// position in a snapshot.
pub const DISH_IDS_FIELD: &str = "dish_ids";

/// How many dish slots the single-day form has (ADR 0018 §4.2, §4.5), and so
/// the most entries that `dish_ids` takes in a request.
pub const SLOTS: usize = 3;

/// The fewest dishes a saved day has (CAN-02; backend1's `menus` rule
/// `min:2`).
pub const MIN_DISHES: usize = 2;

/// The most dishes a saved day has (CAN-02; backend1's `max:3`), which the
/// `canteen_day_dishes_position_slot` CHECK holds too (positions 0 to 2).
pub const MAX_DISHES: usize = 3;

/// The path of each slot's dish in a refusal, by slot: the field's name, a
/// dot and the index of the entry in the request's list, as the site
/// settings name one phone's field (ADR 0021 §4), so the form shows the
/// refusal at the slot's input.
pub const SLOT_FIELDS: [&str; SLOTS] = ["dish_ids.0", "dish_ids.1", "dish_ids.2"];

/// Why a canteen day save was refused before the database was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum CanteenDayInputError {
    /// A field broke one of the rules that every resource shares: the date
    /// is missing or has no Budapest midnight that can be stored.
    #[error(transparent)]
    Field(#[from] FieldError),
    /// The slots hold fewer than [`MIN_DISHES`] or more than [`MAX_DISHES`]
    /// dishes, or the request has more than [`SLOTS`] slots (CAN-02). A code
    /// of its own (`canteen.dish_count`, ADR 0018 §4.1), on `dish_ids`.
    #[error(
        "{DISH_IDS_FIELD} holds a day's dishes in at most 3 slots, of which 2 or 3 hold a dish"
    )]
    DishCount,
    /// The dish of `slot` is in an earlier slot too: a dish is on a day at
    /// most once, which the primary key of `canteen_day_dishes` holds. A
    /// code of its own (`canteen.dish_repeated`), on the later slot's path.
    #[error("{DISH_IDS_FIELD}.{slot} holds a dish of an earlier slot: a dish is on a day once")]
    DishRepeated {
        /// The later slot, 0 to 2.
        slot: usize,
    },
}

impl CanteenDayInputError {
    /// The refused field: `date`, `dish_ids` or the path of a slot,
    /// `dish_ids.1`, as the envelope's `field` names it.
    #[must_use]
    pub const fn field(&self) -> &'static str {
        match self {
            Self::Field(error) => error.field,
            Self::DishCount => DISH_IDS_FIELD,
            // `check` builds the variant only for a slot below `SLOTS`.
            Self::DishRepeated { slot } => slot_field(*slot),
        }
    }
}

/// The path of `slot`'s dish in a refusal ([`SLOT_FIELDS`]).
///
/// - `slot`: the slot, 0 to 2; a greater one gives `dish_ids`, the whole
///   list, which [`CanteenDayInput::check`] never asks for.
#[must_use]
pub const fn slot_field(slot: usize) -> &'static str {
    if slot < SLOTS {
        SLOT_FIELDS[slot]
    } else {
        DISH_IDS_FIELD
    }
}

/// One dish of a checked save, with the slot that held it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SlotDish {
    /// The dish's id.
    pub dish_id: i64,
    /// The form's slot that held it, 0 to 2; a refusal of the dish names it.
    pub slot: usize,
}

/// The fields of a canteen day save, checked, with the date as the instant
/// to store: what a create or an update writes, and nothing else (parity
/// SHR-10).
///
/// The only way to build one is [`CanteenDayInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CanteenDayInput {
    /// The calendar day as the request sent it.
    day: NaiveDate,
    /// Its Europe/Budapest midnight, the value of the `date` column.
    midnight: DateTime<Utc>,
    /// The dishes in position order: 2 or 3, each once.
    dishes: Vec<SlotDish>,
}

impl CanteenDayInput {
    /// Checks the fields of a canteen day save, in the order the form shows
    /// them (the date, then the dishes), and returns the values to store.
    ///
    /// - `date`: the calendar day as the request sent it; `None` when it
    ///   named none (`null`, an empty date input).
    /// - `slots`: the form's slots in their order, each the id of its dish
    ///   or `None` for an empty slot. The admin sends all three.
    ///
    /// The dishes keep the order of their slots and take the positions
    /// `0..n-1`, the empty slots skipped (ADR 0018 §4.1): a day whose middle
    /// slot was emptied stores its two dishes at 0 and 1, as backend1's
    /// pivot sync left no gap either. Two dishes of one course are allowed
    /// (ADR 0018 §4.1).
    ///
    /// # Errors
    ///
    /// The first rule that the save breaks:
    ///
    /// - a [`FieldError`] on the date: [`FieldRule::Required`] for `None`,
    ///   [`FieldRule::InvalidDay`] for a day without a storable Budapest
    ///   midnight (`super::input::stored_day`);
    /// - [`CanteenDayInputError::DishCount`] for more than [`SLOTS`] slots,
    ///   or for fewer than [`MIN_DISHES`] or more than [`MAX_DISHES`] dishes;
    /// - [`CanteenDayInputError::DishRepeated`] for the first slot whose dish
    ///   an earlier slot holds too.
    pub fn check(
        date: Option<NaiveDate>,
        slots: &[Option<i64>],
    ) -> Result<Self, CanteenDayInputError> {
        let day = date.ok_or_else(|| FieldError::new(DATE_FIELD, FieldRule::Required))?;
        let midnight = input::stored_day(DATE_FIELD, day)?;
        if slots.len() > SLOTS {
            return Err(CanteenDayInputError::DishCount);
        }
        let dishes: Vec<SlotDish> = slots
            .iter()
            .enumerate()
            .filter_map(|(slot, dish_id)| dish_id.map(|dish_id| SlotDish { dish_id, slot }))
            .collect();
        if !(MIN_DISHES..=MAX_DISHES).contains(&dishes.len()) {
            return Err(CanteenDayInputError::DishCount);
        }
        let mut seen = BTreeSet::new();
        if let Some(repeated) = dishes.iter().find(|dish| !seen.insert(dish.dish_id)) {
            return Err(CanteenDayInputError::DishRepeated {
                slot: repeated.slot,
            });
        }
        Ok(Self {
            day,
            midnight,
            dishes,
        })
    }

    /// The checked calendar day.
    #[must_use]
    pub const fn day(&self) -> NaiveDate {
        self.day
    }

    /// The Budapest midnight of the checked day, the value of the `date`
    /// column (ADR 0010 point 2).
    #[must_use]
    pub const fn midnight(&self) -> DateTime<Utc> {
        self.midnight
    }

    /// The dishes in position order, each with the slot that held it: the
    /// first is stored at position 0.
    #[must_use]
    pub fn dishes(&self) -> &[SlotDish] {
        &self.dishes
    }

    /// The dishes' ids in position order, as a revision stores them.
    #[must_use]
    pub fn dish_ids(&self) -> Vec<i64> {
        self.dishes.iter().map(|dish| dish.dish_id).collect()
    }

    /// The ids of the save's dishes, as one set: the rows that the model
    /// locks and asks about.
    #[must_use]
    pub fn dish_id_set(&self) -> BTreeSet<i64> {
        self.dishes.iter().map(|dish| dish.dish_id).collect()
    }

    /// The refusal of the first dish of the save, in slot order, that is not
    /// live, or `None` when every dish is.
    ///
    /// - `live`: which of the save's dishes the database found live.
    ///
    /// Every dish is asked about, also one that the day had before the save:
    /// a live day holds 2 or 3 live dishes (ADR 0018 §4.4, and §4.5 gives
    /// the single-day form the same rules), and a dish is a record that a
    /// live day depends on, so it cannot go to the trash while one uses it
    /// (ADR 0011 §3). A post's author is checked on every save for the same
    /// reason. Only a tag, a post's label, may stay on its record from the
    /// trash (research: DECISIONS R48 (D208)), which a dish is not.
    ///
    /// The refusal is [`FieldRule::UnavailableRecord`] on the slot's path
    /// ([`SLOT_FIELDS`]), so the form shows it at the slot that holds the
    /// dish.
    #[must_use]
    pub fn unavailable_dish(&self, live: &BTreeSet<i64>) -> Option<FieldError> {
        self.dishes
            .iter()
            .find(|dish| !live.contains(&dish.dish_id))
            .map(|dish| FieldError::new(slot_field(dish.slot), FieldRule::UnavailableRecord))
    }
}

/// The revision snapshot of a canteen day (ADR 0011 §4), version 1: its
/// fields as stored after the save, in the order of the form.
///
/// The day is the calendar day, not the stored instant, as a post's and a
/// Diáktoll issue's are: it is what a revert gives back to the form, and new
/// tz data cannot move it. `dish_ids` lists the dishes in position order
/// (ADR 0011 §4, ADR 0018 §4.1), so a revert restores the order of the slots
/// and a save that only swaps two dishes changes the field. The model builds
/// the snapshot from the stored rows (`models::canteen_days`), never from
/// the request, so a revision is always the day as the database holds it.
/// The audit columns are the revision's own `created_at` and `created_by`,
/// so they stay out.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CanteenDayRevision {
    /// The day's calendar day, `YYYY-MM-DD`.
    pub date: NaiveDate,
    /// The ids of the day's dishes, in position order.
    pub dish_ids: Vec<i64>,
}

impl RevisionSnapshot for CanteenDayRevision {
    const ENTITY_TYPE: &'static str = "canteen_days";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[DATE_FIELD, DISH_IDS_FIELD];
    const REFERENCES: &'static [Reference] = &[Reference {
        field: DISH_IDS_FIELD,
        table: "dishes",
    }];
}

/// What the admin list of canteen days accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `date`, by the stored midnight, which orders the days as
///   the calendar does; and `id`, which ra-core sorts on when a screen sets
///   no sort of its own. The list shows a day's date, its weekday and its
///   dishes (ADR 0018 §4.6), but only the date is a stored column of the
///   day (SHR-03: "Header sorting on stored columns"): the weekday follows
///   from the date, and the dishes are another table's rows, which backend1
///   did not sort either.
/// - Default order: by date, the latest first (CAN-01, "ordered by date,
///   descending"), then by id descending (SHR-03). No two live days share a
///   date (the index `canteen_days_live_date`), so the tie-break decides only
///   between days in the trash, which its filter lists.
/// - Filters: `id`, for ra-core's `getMany`, and the trash filter
///   `trashed=true` (ADR 0011 §8), which lists the days in the trash in the
///   same order. No search: a canteen day has no text column (SHR-04
///   searches "the entity's text columns"; recipe 11 step 1 of the project
///   skill), and backend1's search box matched only the text of the date
///   (research: SYNTHESIS §2.15).
///
/// The field names are those of the canteen day DTO
/// (`dtos::admin::canteen_days::CanteenDayResponse`), because ra-core sorts
/// on a record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[SortKey::plain("date", "date"), SortKey::plain("id", "id")],
    default_sort: "date",
    default_direction: Direction::Desc,
    filters: &[FilterKey::ids("id", "id"), FilterKey::trash()],
};

/// One stored dish of a canteen day in the trash, as its restore reads it:
/// what [`check_restore`] asks of each.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RestoredDish {
    /// The dish's name, as stored, which a refusal names.
    pub name: String,
    /// Whether the dish is in the trash.
    pub trashed: bool,
}

/// Why a canteen day in the trash may not come back (ADR 0011 §3, ADR 0018
/// §4.1): a live day holds live dishes only, and no other live day has its
/// date. The number of its dishes is no reason: a restore brings the day
/// back as it was deleted (research: DECISIONS R66 (D305)).
///
/// [`check_restore`] gives the refusal of the dishes. The date's,
/// [`Self::DateTaken`], is the database's: the unique index over the live
/// days' dates refuses the restore's write, and the model names the date
/// that it read under the day's lock.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RestoreRefusal {
    /// Another live day has the day's date: a delete freed it, and a new
    /// day took it meanwhile (ADR 0018 §4.1). A code of its own
    /// (`canteen.restore_date_taken`), whose message names the date, because
    /// a restore has no date field that could show it.
    #[error("another live canteen day has the date {date}")]
    DateTaken {
        /// The calendar day of the day in the trash, as its locked row holds
        /// it.
        date: NaiveDate,
    },
    /// Dishes of the day are in the trash: the restore would give a live day
    /// a dish that is not live (ADR 0011 §3, "a canteen day with a trashed
    /// dish"). A code of its own (`canteen.restore_dish_trashed`), whose
    /// message names them.
    #[error("{} dishes of the canteen day are in the trash", dishes.total)]
    DishesTrashed {
        /// The trashed dishes, by name in the order of the day's slots, and
        /// how many there are: at most [`MAX_DISHES`], the slots that the
        /// table's CHECK `canteen_day_dishes_position_slot` allows, so all
        /// are named.
        dishes: Dependents,
    },
}

/// Whether a canteen day in the trash may come back with the dishes it
/// stores (ADR 0011 §3): only while none of them is in the trash.
///
/// - `dishes`: the day's dishes as stored, in the order of its slots, each
///   with whether it is in the trash.
///
/// The number of the dishes is not checked: a restore brings the day back
/// as it was deleted, so a legacy day that the import kept with fewer than
/// [`MIN_DISHES`] dishes (data-migration.md §8, D7) comes back like any
/// other, and the rule of 2 or 3 meets it at its next save, whose form
/// refuses it with `canteen.dish_count` ([`CanteenDayInput::check`];
/// research: DECISIONS R66 (D305), "Restore it as it was"; ADR 0018 §4.1's
/// editorial note). A day's dishes are kept whatever happens to them while
/// it is in the trash (a dish that a day names, live or trashed, cannot be
/// deleted for good), so they are the ones that the day had when it went.
///
/// # Errors
///
/// [`RestoreRefusal::DishesTrashed`] with every dish in the trash, in slot
/// order; never [`RestoreRefusal::DateTaken`], which only the database can
/// tell.
pub fn check_restore(dishes: &[RestoredDish]) -> Result<(), RestoreRefusal> {
    let names: Vec<String> = dishes
        .iter()
        .filter(|dish| dish.trashed)
        .map(|dish| dish.name.clone())
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    // At most three, so the number fits and every one is named.
    let total = i64::try_from(names.len()).unwrap_or(i64::MAX);
    Err(RestoreRefusal::DishesTrashed {
        dishes: Dependents { total, names },
    })
}

/// One dish of a canteen day, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DayDish {
    /// The dish's id.
    pub id: i64,
    /// The dish's name, as stored.
    pub name: String,
    /// The dish's course.
    pub course: DishCourse,
}

/// Why the stored dishes of a day cannot be listed: a defect in the stored
/// data or in the query that read them, never the client's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredDishesError {
    /// The day's ids, names and courses were read as lists of different
    /// lengths: the three lists of one day's dishes always have one entry
    /// per dish.
    LengthMismatch {
        /// How many ids were read.
        ids: usize,
        /// How many names were read.
        names: usize,
        /// How many course codes were read.
        courses: usize,
    },
    /// A dish's stored course is none of the three codes, which the CHECK
    /// `dishes_course_known` keeps out of the column.
    UnknownCourse {
        /// The dish's id.
        dish_id: i64,
        /// The stored code.
        code: i16,
    },
}

impl core::fmt::Display for StoredDishesError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::LengthMismatch {
                ids,
                names,
                courses,
            } => write!(
                formatter,
                "the dishes of a day were read as {ids} ids, {names} names and {courses} courses"
            ),
            Self::UnknownCourse { dish_id, code } => {
                write!(formatter, "dish {dish_id} has the unknown course {code}")
            }
        }
    }
}

impl core::error::Error for StoredDishesError {}

/// The dishes of one canteen day as the list shows them: by course (soup,
/// main dish, dessert), and within one course in the order of the day's
/// slots.
///
/// - `ids`: the ids of the day's dishes, in the order of the day's slots
///   (`canteen_day_dishes.position`, ADR 0018 §4.1).
/// - `names`: their names, in the same order.
/// - `course_codes`: their stored courses (`dishes.course`, 0 to 2), in the
///   same order.
///
/// Two dishes of one course keep their slot order (ADR 0018 §4.1: "two
/// dishes of the same course on one day are allowed"), because the sort is
/// stable. Every dish of the day is listed, whether or not it is in the
/// trash: the day stores it. The dish trash refuses to trash a dish that a
/// live day uses (`models::dishes`, ADR 0011 §3), so only a day in the trash,
/// or a link written directly, holds a trashed dish.
///
/// # Errors
///
/// [`StoredDishesError::LengthMismatch`] when the three lists differ in
/// length, and [`StoredDishesError::UnknownCourse`] for a course code that
/// is none of the three, naming the first such dish in slot order.
pub fn listed_dishes(
    ids: Vec<i64>,
    names: Vec<String>,
    course_codes: Vec<i16>,
) -> Result<Vec<DayDish>, StoredDishesError> {
    if ids.len() != names.len() || ids.len() != course_codes.len() {
        return Err(StoredDishesError::LengthMismatch {
            ids: ids.len(),
            names: names.len(),
            courses: course_codes.len(),
        });
    }
    let mut dishes = ids
        .into_iter()
        .zip(names)
        .zip(course_codes)
        .map(|((id, name), code)| {
            DishCourse::from_code(code)
                .map(|course| DayDish { id, name, course })
                .ok_or(StoredDishesError::UnknownCourse { dish_id: id, code })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // `sort_by_key` is stable: dishes of one course keep their slot order.
    dishes.sort_by_key(|dish| dish.course);
    Ok(dishes)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    /// Every field of [`LIST`] that a header may sort on.
    const SORTABLE: [&str; 2] = ["date", "id"];

    #[test]
    fn the_canteen_day_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn canteen_days_are_listed_by_date_latest_first_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "date",
                    collation: Collation::Default,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
        // A header click on the date without a direction is ascending, as
        // ra-core never sends one: the tie-break stays descending (D157).
        let ascending = parse(&LIST, Some("sort=date")).expect("by date");
        assert_eq!(ascending.direction, Direction::Asc);
        assert_eq!(ascending.order().last(), Some(&TIE_BREAK));
    }

    #[test]
    fn only_the_date_and_the_id_are_sortable() {
        for field in SORTABLE {
            let query = parse(&LIST, Some(&format!("sort={field}&order=ASC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, Collation::Default);
        }
        // The weekday and the dishes are no stored columns of a day, the
        // audit columns are not shown, and the camel case is not the DTO's.
        for field in [
            "weekday",
            "dishes",
            "dish_ids",
            "created_at",
            "deleted_at",
            "Date",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_list_reads_days_by_id_and_has_no_search() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        assert!(!query.in_trash());
        // No text column, so no search box, and the week has its own editor.
        for param in ["q", "date", "dish_id", "week"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    #[test]
    fn the_trash_filter_lists_the_trashed_days_in_the_live_lists_order() {
        // ADR 0011 §8: the trash filter takes the sorts and the paging of
        // the live list, and only `true`.
        let trashed = parse(&LIST, Some("trashed=true&sort=date&order=ASC&perPage=10"))
            .expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.sort.column, "date");
        assert_eq!(trashed.direction, Direction::Asc);
        assert_eq!(trashed.per_page, 10);
        let by_ids = parse(&LIST, Some("trashed=true&id=3")).expect("getMany in the trash");
        assert!(by_ids.in_trash());
        assert_eq!(by_ids.filters.len(), 2);
        for value in ["false", "", "1"] {
            assert!(
                matches!(
                    parse(&LIST, Some(&format!("trashed={value}"))),
                    Err(ListQueryError::Filter("trashed", _))
                ),
                "trashed={value}"
            );
        }
    }

    /// A stored dish of a day in the trash.
    fn restored(name: &str, trashed: bool) -> RestoredDish {
        RestoredDish {
            name: name.to_owned(),
            trashed,
        }
    }

    #[test]
    fn a_day_with_two_or_three_live_dishes_comes_back() {
        let soup = restored("Gulyásleves", false);
        let main = restored("Rakott krumpli", false);
        let dessert = restored("Almás pite", false);
        assert_eq!(check_restore(&[soup.clone(), main.clone()]), Ok(()));
        assert_eq!(check_restore(&[soup, main, dessert]), Ok(()));
    }

    #[test]
    fn a_day_with_another_number_of_live_dishes_comes_back_as_it_was() {
        // Research: DECISIONS R66 (D305), "Restore it as it was": a restore
        // does not count the dishes, so a legacy day that the import kept
        // with none or one (data-migration.md §8, D7) comes back, and so
        // would one with more than the form's three slots.
        assert_eq!(check_restore(&[]), Ok(()));
        assert_eq!(check_restore(&[restored("Gulyásleves", false)]), Ok(()));
        let four: Vec<_> = ["A", "B", "C", "D"]
            .into_iter()
            .map(|name| restored(name, false))
            .collect();
        assert_eq!(check_restore(&four), Ok(()));
    }

    #[test]
    fn a_day_with_another_number_of_dishes_is_still_refused_for_a_trashed_dish() {
        // ADR 0011 §3 holds whatever the number: a live day never names a
        // dish in the trash.
        assert_eq!(
            check_restore(&[restored("Gulyásleves", true)]),
            Err(RestoreRefusal::DishesTrashed {
                dishes: Dependents {
                    total: 1,
                    names: vec!["Gulyásleves".to_owned()],
                },
            })
        );
        let four: Vec<_> = [("A", false), ("B", true), ("C", false), ("D", true)]
            .into_iter()
            .map(|(name, trashed)| restored(name, trashed))
            .collect();
        assert_eq!(
            check_restore(&four),
            Err(RestoreRefusal::DishesTrashed {
                dishes: Dependents {
                    total: 2,
                    names: vec!["B".to_owned(), "D".to_owned()],
                },
            })
        );
    }

    #[test]
    fn every_trashed_dish_is_named_in_slot_order() {
        // ADR 0011 §3: "a canteen day with a trashed dish" is refused, and
        // the refusal names the blocking rows.
        let refused = check_restore(&[
            restored("Paradicsomleves", true),
            restored("Rakott krumpli", false),
            restored("Almás pite", true),
        ]);
        assert_eq!(
            refused,
            Err(RestoreRefusal::DishesTrashed {
                dishes: Dependents {
                    total: 2,
                    names: vec!["Paradicsomleves".to_owned(), "Almás pite".to_owned()],
                },
            })
        );
        let Err(RestoreRefusal::DishesTrashed { dishes }) = refused else {
            unreachable!("asserted above");
        };
        assert_eq!(dishes.named(), "„Paradicsomleves”, „Almás pite”");
        // Two dishes of one name are two dishes.
        assert_eq!(
            check_restore(&[restored("Leves", true), restored("Leves", true)]),
            Err(RestoreRefusal::DishesTrashed {
                dishes: Dependents {
                    total: 2,
                    names: vec!["Leves".to_owned(), "Leves".to_owned()],
                },
            })
        );
    }

    /// A dish of the tests.
    fn dish(id: i64, name: &str, course: DishCourse) -> DayDish {
        DayDish {
            id,
            name: name.to_owned(),
            course,
        }
    }

    #[test]
    fn a_days_dishes_come_by_course_and_one_course_keeps_its_slot_order() {
        // Slots: a dessert, a main dish, a soup.
        assert_eq!(
            listed_dishes(
                vec![3, 2, 1],
                vec![
                    "Palacsinta".into(),
                    "Rántott sajt".into(),
                    "Gulyásleves".into()
                ],
                vec![2, 1, 0],
            ),
            Ok(vec![
                dish(1, "Gulyásleves", DishCourse::Soup),
                dish(2, "Rántott sajt", DishCourse::MainDish),
                dish(3, "Palacsinta", DishCourse::Dessert),
            ])
        );
        // Two main dishes (ADR 0018 §4.1) stay in their slots' order,
        // whatever their ids and names.
        assert_eq!(
            listed_dishes(
                vec![9, 4, 7],
                vec![
                    "Túrós csusza".into(),
                    "Paradicsomleves".into(),
                    "Bableves".into()
                ],
                vec![1, 0, 1],
            ),
            Ok(vec![
                dish(4, "Paradicsomleves", DishCourse::Soup),
                dish(9, "Túrós csusza", DishCourse::MainDish),
                dish(7, "Bableves", DishCourse::MainDish),
            ])
        );
        // A day without links lists none.
        assert_eq!(listed_dishes(vec![], vec![], vec![]), Ok(vec![]));
    }

    #[test]
    fn a_stored_course_outside_the_three_is_a_defect() {
        assert_eq!(
            listed_dishes(vec![1, 2], vec!["Leves".into(), "Más".into()], vec![0, 3]),
            Err(StoredDishesError::UnknownCourse {
                dish_id: 2,
                code: 3
            })
        );
        assert_eq!(
            listed_dishes(vec![5], vec!["Más".into()], vec![-1]),
            Err(StoredDishesError::UnknownCourse {
                dish_id: 5,
                code: -1
            })
        );
        assert_eq!(
            StoredDishesError::UnknownCourse {
                dish_id: 5,
                code: -1
            }
            .to_string(),
            "dish 5 has the unknown course -1"
        );
    }

    #[test]
    fn lists_of_different_lengths_are_a_defect() {
        let refused = StoredDishesError::LengthMismatch {
            ids: 2,
            names: 1,
            courses: 2,
        };
        assert_eq!(
            listed_dishes(vec![1, 2], vec!["Leves".into()], vec![0, 1]),
            Err(refused.clone())
        );
        assert_eq!(
            refused.to_string(),
            "the dishes of a day were read as 2 ids, 1 names and 2 courses"
        );
        assert!(matches!(
            listed_dishes(vec![1], vec!["Leves".into()], vec![]),
            Err(StoredDishesError::LengthMismatch { courses: 0, .. })
        ));
    }

    /// A day's stored dishes: up to three slots, each with an id, a name and
    /// a course code that is one of the three.
    fn stored_day() -> impl Strategy<Value = Vec<(i64, String, i16)>> {
        proptest::collection::vec((1..1_000i64, "\\PC{0,8}", 0..=2i16), 0..=3)
    }

    proptest! {
        #[test]
        fn every_sort_of_the_canteen_day_list_ends_on_the_id_descending(
            field in proptest::sample::select(SORTABLE.to_vec()),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            let terms = query.order();
            prop_assert_eq!(terms[0].column, field);
            if field == "id" {
                prop_assert_eq!(terms.len(), 1);
            } else {
                prop_assert_eq!(terms.last(), Some(&TIE_BREAK));
            }
        }

        #[test]
        fn a_sort_on_any_other_field_is_refused(field in "[a-zA-Z_]{1,12}") {
            prop_assume!(!SORTABLE.contains(&field.as_str()));
            prop_assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort)
            );
        }

        #[test]
        fn the_listed_dishes_are_the_stored_ones_by_course_in_slot_order(
            stored in stored_day(),
        ) {
            let ids = stored.iter().map(|(id, _, _)| *id).collect();
            let names = stored.iter().map(|(_, name, _)| name.clone()).collect();
            let codes = stored.iter().map(|(_, _, code)| *code).collect();
            let listed = listed_dishes(ids, names, codes).expect("known courses");
            // The same dishes, each with its own name and course.
            prop_assert_eq!(listed.len(), stored.len());
            let as_stored = |dish: &DayDish| (dish.id, dish.name.clone(), dish.course.code());
            let mut listed_sorted: Vec<_> = listed.iter().map(as_stored).collect();
            let mut stored_sorted = stored.clone();
            listed_sorted.sort();
            stored_sorted.sort();
            prop_assert_eq!(listed_sorted, stored_sorted);
            // By course; within a course, in slot order.
            for course in DishCourse::ALL {
                let in_slots: Vec<_> = stored
                    .iter()
                    .filter(|(_, _, code)| *code == course.code())
                    .map(|(id, name, _)| (*id, name.clone()))
                    .collect();
                let in_list: Vec<_> = listed
                    .iter()
                    .filter(|dish| dish.course == course)
                    .map(|dish| (dish.id, dish.name.clone()))
                    .collect();
                prop_assert_eq!(in_list, in_slots);
            }
            prop_assert!(listed.windows(2).all(|pair| pair[0].course <= pair[1].course));
        }

        #[test]
        fn any_other_stored_course_is_refused_with_its_dish(
            stored in stored_day().prop_filter("a dish", |day| !day.is_empty()),
            slot in any::<prop::sample::Index>(),
            code in any::<i16>().prop_filter("no course", |code| !(0..=2).contains(code)),
        ) {
            let slot = slot.index(stored.len());
            let mut codes: Vec<i16> = stored.iter().map(|(_, _, code)| *code).collect();
            codes[slot] = code;
            let ids: Vec<i64> = stored.iter().map(|(id, _, _)| *id).collect();
            let names = stored.iter().map(|(_, name, _)| name.clone()).collect();
            prop_assert_eq!(
                listed_dishes(ids.clone(), names, codes),
                Err(StoredDishesError::UnknownCourse { dish_id: ids[slot], code })
            );
        }

        #[test]
        fn lists_of_unequal_lengths_are_refused(
            ids in proptest::collection::vec(1..100i64, 0..4),
            names in proptest::collection::vec("[a-z]{0,4}", 0..4),
            codes in proptest::collection::vec(0..=2i16, 0..4),
        ) {
            prop_assume!(ids.len() != names.len() || ids.len() != codes.len());
            let lengths = (ids.len(), names.len(), codes.len());
            prop_assert_eq!(
                listed_dishes(ids, names, codes),
                Err(StoredDishesError::LengthMismatch {
                    ids: lengths.0,
                    names: lengths.1,
                    courses: lengths.2,
                })
            );
        }
    }

    /// A calendar day of the tests.
    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a calendar day")
    }

    /// The dishes' ids and slots of a checked save, in position order.
    fn saved(input: &CanteenDayInput) -> Vec<(i64, usize)> {
        input
            .dishes()
            .iter()
            .map(|dish| (dish.dish_id, dish.slot))
            .collect()
    }

    #[test]
    fn the_slot_paths_are_the_dish_ids_field_with_the_slot() {
        for (slot, field) in SLOT_FIELDS.iter().enumerate() {
            assert_eq!(*field, format!("{DISH_IDS_FIELD}.{slot}"));
            assert_eq!(slot_field(slot), *field);
        }
        assert_eq!(slot_field(SLOTS), DISH_IDS_FIELD);
        assert_eq!((MIN_DISHES, MAX_DISHES, SLOTS), (2, 3, 3));
    }

    #[test]
    fn a_day_keeps_its_dishes_in_slot_order_without_the_empty_slots() {
        let date = day(2026, 9, 1);
        let full = CanteenDayInput::check(Some(date), &[Some(7), Some(3), Some(9)]).expect("valid");
        assert_eq!(saved(&full), [(7, 0), (3, 1), (9, 2)]);
        assert_eq!(full.dish_ids(), [7, 3, 9]);
        assert_eq!(full.day(), date);
        // Summer time: the midnight is 22:00 UTC of the day before.
        assert_eq!(
            full.midnight(),
            "2026-08-31T22:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("an instant")
        );
        // An empty slot is skipped, and the dishes close up: positions 0, 1.
        for slots in [
            [None, Some(4), Some(2)],
            [Some(4), None, Some(2)],
            [Some(4), Some(2), None],
        ] {
            let input = CanteenDayInput::check(Some(date), &slots).expect("two dishes");
            assert_eq!(input.dish_ids(), [4, 2], "{slots:?}");
        }
        let middle_empty =
            CanteenDayInput::check(Some(date), &[Some(4), None, Some(2)]).expect("valid");
        assert_eq!(saved(&middle_empty), [(4, 0), (2, 2)]);
        // Fewer slots than the form's three are slots all the same.
        assert_eq!(
            CanteenDayInput::check(Some(date), &[Some(5), Some(6)]).map(|input| input.dish_ids()),
            Ok(vec![5, 6])
        );
        // Winter time: the midnight is 23:00 UTC of the day before.
        let winter = CanteenDayInput::check(Some(day(2026, 12, 7)), &[Some(1), Some(2), None])
            .expect("valid");
        assert_eq!(
            winter.midnight(),
            "2026-12-06T23:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("an instant")
        );
    }

    #[test]
    fn a_day_takes_two_or_three_dishes_in_at_most_three_slots() {
        let date = Some(day(2026, 9, 5));
        for slots in [
            &[][..],
            &[None, None, None],
            &[Some(1), None, None],
            &[None, None, Some(1)],
            &[Some(1)],
            // A fourth slot, even an empty one, is no slot of the form.
            &[Some(1), Some(2), Some(3), None],
            &[Some(1), Some(2), None, None],
            &[Some(1), Some(2), Some(3), Some(4)],
        ] {
            assert_eq!(
                CanteenDayInput::check(date, slots),
                Err(CanteenDayInputError::DishCount),
                "{slots:?}"
            );
        }
        let error = CanteenDayInputError::DishCount;
        assert_eq!(error.field(), "dish_ids");
        assert_eq!(
            error.to_string(),
            "dish_ids holds a day's dishes in at most 3 slots, of which 2 or 3 hold a dish"
        );
    }

    #[test]
    fn a_dish_is_on_a_day_once_and_the_later_slot_is_refused() {
        let date = Some(day(2026, 9, 7));
        for (slots, slot) in [
            ([Some(3), Some(3), None], 1),
            ([Some(3), None, Some(3)], 2),
            ([None, Some(8), Some(8)], 2),
            ([Some(3), Some(3), Some(3)], 1),
            ([Some(1), Some(3), Some(3)], 2),
        ] {
            let refused = CanteenDayInput::check(date, &slots);
            assert_eq!(
                refused,
                Err(CanteenDayInputError::DishRepeated { slot }),
                "{slots:?}"
            );
            assert_eq!(
                refused.expect_err("refused").field(),
                SLOT_FIELDS[slot],
                "{slots:?}"
            );
        }
        assert_eq!(
            CanteenDayInputError::DishRepeated { slot: 2 }.to_string(),
            "dish_ids.2 holds a dish of an earlier slot: a dish is on a day once"
        );
        // Two dishes of one course are two dishes (ADR 0018 §4.1): the
        // course is the dish's, and only the same dish repeats.
        assert!(CanteenDayInput::check(date, &[Some(3), Some(4), Some(5)]).is_ok());
    }

    #[test]
    fn the_date_is_required_storable_and_checked_before_the_dishes() {
        for slots in [&[Some(1), Some(2)][..], &[], &[Some(1), Some(1)]] {
            assert_eq!(
                CanteenDayInput::check(None, slots),
                Err(CanteenDayInputError::Field(FieldError::new(
                    DATE_FIELD,
                    FieldRule::Required
                ))),
                "{slots:?}"
            );
            // A day after the last year of chrono-tz's rules has no midnight
            // that can be stored (ADR 0041 §2).
            assert_eq!(
                CanteenDayInput::check(Some(day(9999, 1, 1)), slots),
                Err(CanteenDayInputError::Field(FieldError::new(
                    DATE_FIELD,
                    FieldRule::InvalidDay {
                        max_year: crate::domain::budapest::CHRONO_TZ_LAST_CHANGE_YEAR
                    }
                ))),
                "{slots:?}"
            );
        }
        assert_eq!(
            CanteenDayInputError::from(FieldError::new(DATE_FIELD, FieldRule::Required)).field(),
            "date"
        );
    }

    #[test]
    fn a_save_checks_every_dish_and_names_the_slot_of_the_first_one_gone() {
        let input = CanteenDayInput::check(Some(day(2026, 9, 8)), &[Some(5), None, Some(9)])
            .expect("valid");
        assert_eq!(input.dish_id_set(), BTreeSet::from([5, 9]));
        assert_eq!(input.unavailable_dish(&BTreeSet::from([5, 9])), None);
        // A live dish that the save does not name changes nothing.
        assert_eq!(input.unavailable_dish(&BTreeSet::from([5, 9, 11])), None);
        // The gone dish is named by the slot that holds it, past the empty
        // one.
        assert_eq!(
            input.unavailable_dish(&BTreeSet::from([5])),
            Some(FieldError::new("dish_ids.2", FieldRule::UnavailableRecord))
        );
        // The first gone dish in slot order is named.
        assert_eq!(
            input.unavailable_dish(&BTreeSet::new()),
            Some(FieldError::new("dish_ids.0", FieldRule::UnavailableRecord))
        );
        assert_eq!(
            input.unavailable_dish(&BTreeSet::from([9])),
            Some(FieldError::new("dish_ids.0", FieldRule::UnavailableRecord))
        );
        // The set follows the slots, not the order of the ids.
        let three = CanteenDayInput::check(Some(day(2026, 9, 8)), &[Some(9), Some(2), Some(5)])
            .expect("valid");
        assert_eq!(three.dish_id_set(), BTreeSet::from([2, 5, 9]));
        assert_eq!(
            three.unavailable_dish(&BTreeSet::from([9])),
            Some(FieldError::new("dish_ids.1", FieldRule::UnavailableRecord))
        );
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_day_and_the_dishes_in_position_order() {
        check_snapshot_type::<CanteenDayRevision>().expect("a valid snapshot type");
        assert_eq!(CanteenDayRevision::ENTITY_TYPE, "canteen_days");
        assert_eq!(CanteenDayRevision::SCHEMA_VERSION, 1);
        assert!(CanteenDayRevision::UPCASTS.is_empty());
        assert_eq!(
            CanteenDayRevision::REFERENCES,
            [Reference {
                field: "dish_ids",
                table: "dishes"
            }]
        );
        assert_eq!(CanteenDayRevision::WALL_TIME_FIELDS, &[] as &[&str]);
        let revision = CanteenDayRevision {
            date: day(2026, 10, 24),
            dish_ids: vec![9, 2, 5],
        };
        let stored = snapshot_object(&revision).expect("the allow-list");
        // The order of the ids is the order of the positions, not of the ids.
        assert_eq!(
            Value::Object(stored.clone()),
            json!({"date": "2026-10-24", "dish_ids": [9, 2, 5]})
        );
        assert_eq!(
            read_snapshot::<CanteenDayRevision>(1, Value::Object(stored)),
            Ok(revision)
        );
    }

    /// Up to four slots of a save, each empty or one of a few dishes, so that
    /// repeats are common.
    fn slots() -> impl Strategy<Value = Vec<Option<i64>>> {
        proptest::collection::vec(proptest::option::of(1..6i64), 0..=4)
    }

    proptest! {
        #[test]
        fn a_save_is_accepted_exactly_when_two_or_three_distinct_dishes_fill_at_most_three_slots(
            slots in slots(),
        ) {
            let date = day(2026, 11, 2);
            let filled: Vec<(usize, i64)> = slots
                .iter()
                .enumerate()
                .filter_map(|(slot, dish)| dish.map(|dish| (slot, dish)))
                .collect();
            let distinct: BTreeSet<i64> = filled.iter().map(|(_, dish)| *dish).collect();
            match CanteenDayInput::check(Some(date), &slots) {
                Ok(input) => {
                    prop_assert!(slots.len() <= SLOTS);
                    prop_assert!((MIN_DISHES..=MAX_DISHES).contains(&filled.len()));
                    prop_assert_eq!(distinct.len(), filled.len());
                    // The filled slots in their order: positions 0..n-1.
                    prop_assert_eq!(
                        saved(&input),
                        filled.iter().map(|(slot, dish)| (*dish, *slot)).collect::<Vec<_>>()
                    );
                    // The CHECK of `position` holds: 0 to 2.
                    prop_assert!(input.dishes().len() <= MAX_DISHES);
                    // A stored day, sent back in its positions, checks again
                    // to the same dishes.
                    let again: Vec<Option<i64>> =
                        input.dish_ids().into_iter().map(Some).collect();
                    prop_assert_eq!(
                        CanteenDayInput::check(Some(date), &again).map(|day| day.dish_ids()),
                        Ok(input.dish_ids())
                    );
                }
                Err(CanteenDayInputError::DishCount) => {
                    prop_assert!(
                        slots.len() > SLOTS
                            || !(MIN_DISHES..=MAX_DISHES).contains(&filled.len())
                    );
                }
                Err(CanteenDayInputError::DishRepeated { slot }) => {
                    prop_assert!(slots.len() <= SLOTS);
                    prop_assert!((MIN_DISHES..=MAX_DISHES).contains(&filled.len()));
                    // The slot is the first whose dish an earlier slot holds.
                    let dish = slots[slot].expect("a filled slot");
                    prop_assert!(slots[..slot].contains(&Some(dish)));
                    for earlier in 0..slot {
                        if let Some(earlier_dish) = slots[earlier] {
                            prop_assert!(!slots[..earlier].contains(&Some(earlier_dish)));
                        }
                    }
                }
                Err(CanteenDayInputError::Field(error)) => {
                    prop_assert!(false, "the date is valid: {error:?}");
                }
            }
        }

        #[test]
        fn the_first_dish_that_is_not_live_is_named_by_its_slot(
            dishes in proptest::sample::subsequence(vec![1i64, 2, 3, 4, 5, 6], 2..=3)
                .prop_shuffle(),
            empty in 0..=3usize,
            live in proptest::collection::btree_set(1..7i64, 0..7),
        ) {
            // The dishes in their slots, in any order of their ids, with the
            // empty one at `empty` when there is room for it.
            let mut slots: Vec<Option<i64>> = dishes.iter().copied().map(Some).collect();
            if slots.len() < SLOTS {
                slots.insert(empty.min(slots.len()), None);
            }
            let input = CanteenDayInput::check(Some(day(2026, 11, 3)), &slots).expect("valid");
            prop_assert_eq!(
                input.dish_id_set(),
                dishes.iter().copied().collect::<BTreeSet<i64>>()
            );
            let expected = slots
                .iter()
                .enumerate()
                .find(|(_, dish)| dish.is_some_and(|dish| !live.contains(&dish)))
                .map(|(slot, _)| FieldError::new(SLOT_FIELDS[slot], FieldRule::UnavailableRecord));
            prop_assert_eq!(input.unavailable_dish(&live), expected);
        }

        #[test]
        fn a_revision_of_any_day_reads_back_as_itself(
            days in 0..3_000_000i32,
            dish_ids in proptest::collection::vec(1..i64::MAX, 0..=3),
        ) {
            let date = NaiveDate::from_num_days_from_ce_opt(days).expect("a calendar day");
            let revision = CanteenDayRevision { date, dish_ids };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<CanteenDayRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }

        #[test]
        fn a_restore_is_refused_exactly_for_a_trashed_dish_whatever_the_count(
            dishes in proptest::collection::vec((".{0,12}", any::<bool>()), 0..=5),
        ) {
            // Research: DECISIONS R66 (D305): the number of the dishes, 0 to
            // 5 here, never refuses a restore; only a dish in the trash does.
            let dishes: Vec<RestoredDish> = dishes
                .into_iter()
                .map(|(name, trashed)| RestoredDish { name, trashed })
                .collect();
            let trashed: Vec<String> = dishes
                .iter()
                .filter(|dish| dish.trashed)
                .map(|dish| dish.name.clone())
                .collect();
            let expected = if trashed.is_empty() {
                Ok(())
            } else {
                Err(RestoreRefusal::DishesTrashed {
                    dishes: Dependents {
                        total: i64::try_from(trashed.len()).expect("at most three"),
                        names: trashed,
                    },
                })
            };
            prop_assert_eq!(check_restore(&dishes), expected);
        }
    }
}
