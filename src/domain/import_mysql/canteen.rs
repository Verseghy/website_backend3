//! The pure part of the canteen steps (docs/design/data-migration.md
//! §6.6-§6.8): from the legacy `canteen_menus`, `canteen_data` and
//! `canteen_pivot_menus_data` to the rows of `dishes`, `canteen_days` and
//! `canteen_day_dishes`.
//!
//! - **A dish** ([`LegacyDish`], §6.6): its id, its name verbatim (§5.3) and
//!   its audit instants, which Laravel wrote as UTC (§5.2), are copied; the
//!   legacy `type` becomes the course code, 0 soup, 1 main dish, 2 dessert
//!   ([`legacy_course`]). Dishes with equal names stay apart (parity DSH-03),
//!   and a dish that no day uses is imported like any other. The import
//!   keeps the rules of a dish save ([`crate::domain::dishes::DishInput`])
//!   but for the trimming, which it leaves out, and the length, which it only
//!   reports ([`Exemption::LengthLimit`]): a name that is empty or only white
//!   space refuses the row on its field, and a code outside 0 to 2 on the
//!   table's CHECK [`COURSE_CHECK`], which the step names itself, because no
//!   revision snapshot can hold such a course.
//! - **A day** ([`LegacyDay`], §6.7): the legacy `DATE` becomes the instant
//!   of its Europe/Budapest midnight through `input::stored_day`, the
//!   conversion of every canteen day save (§5.2, ADR 0010 point 2). The two
//!   audit values follow the rule of §5.2 for `canteen_data`
//!   ([`audit_time`]): a value that lies before the run's
//!   `canteen_audit_local_before`, read as UTC, is Europe/Budapest wall time,
//!   because backend2's fix 03 shifted it there, and converts through
//!   `input::stored_wall_time` (an autumn hour that the clock repeats takes
//!   the earlier instant, `+02:00`, and a time that the spring change skips
//!   refuses the row on its field, ADR 0010 point 6); a later value was
//!   written by Laravel in UTC and is read as UTC. The cut-off is
//!   [`CanteenAuditLocalBefore::is_wall_time`], the rule by which the source
//!   session checks `snapshot_at` too, so the two never read one value in
//!   different zones.
//! - **A day's dishes** ([`day_links`], §6.8): the legacy links have no slot
//!   order, so the dishes of a day take the positions 0, 1, 2 by their
//!   course, then by their id (ADR 0018 §4.1). A day keeps every link it has:
//!   a link to a dish that does not exist is the foreign key's to refuse, and
//!   a fourth dish is refused by the position CHECK
//!   `canteen_day_dishes_position_slot` (the target has three slots), each
//!   naming the link (data-migration.md §4.2). The links of a day that a D6
//!   resolution drops are not imported (§6.8): they are counted, and the
//!   join table's V1 takes them off as the delta that §10 documents for
//!   `canteen_day_dishes` (`writer::JoinTable::drop_rows` by D6,
//!   [`super::tables::DOCUMENTED_LINK_DROPS`]).
//! - **D6** ([`DuplicateDates`], §6.7, §8.1): two or more days on one date,
//!   which the target's unique index `canteen_days_live_date` refuses. Each
//!   date needs a signed `[[canteen_duplicate]]` entry, whose `expect_ids`
//!   are every day on it and whose `keep` is the day that is imported; the
//!   proposed default keeps the day with the most dishes and, on a tie, the
//!   later id. The other days are dropped with their links ([`DayDrops`]),
//!   and the editors compare the days' menus side by side on the sign-off
//!   sheet ([`duplicate_menus`]), the one place the dish names go (ADR 0047
//!   §3). D6 counts every legacy link of a day, the same numbers as D7.
//! - **D7** ([`FewDishes`], §8.1): a day with fewer than the two dishes that
//!   a save asks for (ADR 0018 §4.1) is imported unchanged. The step lists
//!   it twice: the detector puts it on the sign-off sheet and in the report's
//!   Defects part, with the proposed resolution „változatlanul átvéve”, and
//!   the day is an exempted row of the Tables part ([`Exemption::DishCount`],
//!   §4.3), whose next save asks for two or three dishes. A day with more
//!   than three dishes cannot be imported unchanged, because the target has
//!   three slots, so D7 does not list it: its fourth link is refused, as
//!   above. D7 runs after D6 and judges only the days that D6 keeps: a day
//!   that D6 drops is not imported, so it is no D7 instance.
//!
//! **V11** (§10, [`super::times`]): the stored `canteen_days.date` converts
//! back to the legacy day's Budapest midnight, each audit value back to its
//! legacy wall time ([`SourceTime::BudapestWall`]) or its UTC instant
//! ([`SourceTime::Instant`]) by the same cut-off, and each dish's audit
//! instants are the legacy UTC values. [`LegacyDish::expected_times`] and
//! [`LegacyDay::expected_times`] give the source's side, in the order of
//! [`DISH_TIME_COLUMNS`] and [`DAY_TIME_COLUMNS`].
//!
//! No message shows a stored value: a refusal names the field and its rule.

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};

use super::{
    defects::{Decisions, DefectId, DefectRule, Instance, NoEntry, Proposal, Subject, Value},
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
    options::CanteenAuditLocalBefore,
    resolutions::CanteenDuplicate,
    signoff::{DayMenu, DuplicateMenus},
    tables::{ExemptedRow, Exemption, TargetRule},
    times::SourceTime,
    values::RowKey,
};
use crate::domain::{
    canteen::{CanteenDayRevision, DATE_FIELD, DISH_IDS_FIELD, MIN_DISHES},
    dishes::{COURSE_FIELD, DishCourse, DishRevision, NAME_FIELD, NAME_MAX_CHARS},
    input::{self, FieldError},
};

/// The legacy table of the dishes.
pub const LEGACY_DISHES: &str = "canteen_menus";

/// The legacy table of the canteen days.
pub const LEGACY_DAYS: &str = "canteen_data";

/// The legacy table that links the days with their dishes.
pub const LEGACY_LINKS: &str = "canteen_pivot_menus_data";

/// The CHECK of `dishes` that holds `course` to the three known codes.
pub const COURSE_CHECK: &str = "dishes_course_known";

/// The audit field of a row's creation, a column of both tables.
pub const CREATED_AT_FIELD: &str = "created_at";

/// The audit field of a row's last change, a column of both tables.
pub const UPDATED_AT_FIELD: &str = "updated_at";

/// The columns of `dishes` that V11 compares with the source (§10), in the
/// order of [`LegacyDish::expected_times`].
pub const DISH_TIME_COLUMNS: [&str; 2] = [CREATED_AT_FIELD, UPDATED_AT_FIELD];

/// The columns of `canteen_days` that V11 compares with the source (§10),
/// in the order of [`LegacyDay::expected_times`].
pub const DAY_TIME_COLUMNS: [&str; 3] = [DATE_FIELD, CREATED_AT_FIELD, UPDATED_AT_FIELD];

/// How V4 compares `dishes` ([`LegacyDish::expected_cells`]). The rows are
/// listed in the report: a dish is food on a public menu.
pub const DISH_DIGESTS: DigestedTable = DigestedTable {
    table: "dishes",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(NAME_FIELD),
        DigestColumn::source(COURSE_FIELD),
        DigestColumn::source(CREATED_AT_FIELD),
        DigestColumn::source(UPDATED_AT_FIELD),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// How V4 compares `canteen_days` ([`LegacyDay::expected_cells`]). The rows are
/// listed in the report: the canteen's public menus show the days.
pub const DAY_DIGESTS: DigestedTable = DigestedTable {
    table: "canteen_days",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::transform(DATE_FIELD),
        DigestColumn::transform(CREATED_AT_FIELD),
        DigestColumn::transform(UPDATED_AT_FIELD),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// How V4 compares `canteen_day_dishes` ([`PositionedLink::expected_cells`]).
/// The rows are listed in the report, as those of the two tables they join.
pub const DAY_DISH_DIGESTS: DigestedTable = DigestedTable {
    table: "canteen_day_dishes",
    key: &["canteen_day_id", "dish_id"],
    columns: &[
        DigestColumn::source("canteen_day_id"),
        DigestColumn::source("dish_id"),
        DigestColumn::transform("position"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `canteen_menus`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyDish {
    /// The dish's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, the legacy `menu`, as stored.
    pub name: String,
    /// The course code, the legacy `type`, as stored.
    pub course: u16,
    /// When the dish was created, a UTC instant (§5.2).
    pub created_at: DateTime<Utc>,
    /// When the dish was last changed, a UTC instant (§5.2).
    pub updated_at: DateTime<Utc>,
}

impl LegacyDish {
    /// Checks the dish against the rules of a dish save, as the module
    /// documentation says, and returns its imported state, which the row and
    /// its `import` revision hold (§5.4), with the rules it is exempted from.
    ///
    /// # Errors
    ///
    /// The first rule that the dish breaks, in the order of the dish form:
    /// the [`TargetRule::Field`] of a name that is empty or only white space,
    /// then the [`TargetRule::Check`] [`COURSE_CHECK`] of a course code
    /// outside 0 to 2.
    pub fn import(&self) -> Result<(DishRevision, Vec<ExemptedRow>), TargetRule> {
        // No limit here: the length is only reported.
        input::required_text(NAME_FIELD, &self.name, usize::MAX).map_err(TargetRule::Field)?;
        let course = legacy_course(self.course)?;
        let exempted = ExemptedRow::over_length(self.id, NAME_FIELD, &self.name, NAME_MAX_CHARS);
        Ok((
            DishRevision {
                // Verbatim (§5.3): a save would trim it, the import does not.
                name: self.name.clone(),
                course,
            },
            exempted.into_iter().collect(),
        ))
    }

    /// What V4 expects the dish's row to hold, in the order of
    /// [`DISH_DIGESTS`]: every value is the legacy row's own.
    #[must_use]
    pub fn expected_cells(&self) -> Vec<ExpectedCell> {
        let mut cells: Vec<ExpectedCell> = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.name).into(),
            DigestValue::Integer(self.course.into()).into(),
            DigestValue::Instant(self.created_at).into(),
            DigestValue::Instant(self.updated_at).into(),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The source's side of V11 for this dish, in the order of
    /// [`DISH_TIME_COLUMNS`]: the two audit instants.
    #[must_use]
    pub const fn expected_times(&self) -> [SourceTime; DISH_TIME_COLUMNS.len()] {
        [
            SourceTime::Instant(self.created_at),
            SourceTime::Instant(self.updated_at),
        ]
    }
}

/// The course of the legacy code `code`, `canteen_menus.type` (§5.3: copied
/// as a `smallint`, which must be 0 to 2).
///
/// - `code`: the legacy value, as stored.
///
/// # Errors
///
/// The [`TargetRule::Check`] [`COURSE_CHECK`] for any code but 0 to 2, which
/// the table's CHECK would refuse on the column
/// [`COURSE_FIELD`](crate::domain::dishes::COURSE_FIELD).
pub fn legacy_course(code: u16) -> Result<DishCourse, TargetRule> {
    i16::try_from(code)
        .ok()
        .and_then(DishCourse::from_code)
        .ok_or_else(|| TargetRule::Check {
            constraint: COURSE_CHECK.to_owned(),
        })
}

/// A row of the legacy `canteen_data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyDay {
    /// The day's id, which it keeps.
    pub id: NonZeroU32,
    /// The calendar day, as stored.
    pub date: NaiveDate,
    /// When the day was created, as stored: Budapest wall time or UTC by the
    /// run's cut-off ([`audit_time`]).
    pub created_at: NaiveDateTime,
    /// When the day was last changed, read as `created_at` is.
    pub updated_at: NaiveDateTime,
}

/// What a legacy day becomes: the values of its `canteen_days` row and the
/// snapshot of its `import` revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedDay {
    /// `date`: the instant of the day's Europe/Budapest midnight.
    pub midnight: DateTime<Utc>,
    /// `created_at`, an instant.
    pub created_at: DateTime<Utc>,
    /// `updated_at`, an instant.
    pub updated_at: DateTime<Utc>,
    /// The day as its `import` revision records it: the calendar day and
    /// the ids of its dishes in position order (§5.4).
    pub snapshot: CanteenDayRevision,
}

impl LegacyDay {
    /// Converts the day's values as the module documentation says, and
    /// returns its imported state, with the rule it is exempted from.
    ///
    /// - `cutoff`: the run's `canteen_audit_local_before`, which decides how
    ///   each audit value is read.
    /// - `dish_ids`: the ids of the day's dishes in position order
    ///   ([`DayLinks::dish_ids`]). Fewer than two make the day an exempted
    ///   row ([`Exemption::DishCount`], D7).
    ///
    /// # Errors
    ///
    /// The [`TargetRule::Field`] of the first field that cannot be stored:
    /// the date, [`input::FieldRule::InvalidDay`], for a day that has no
    /// Budapest midnight or lies after the tz table's last year (ADR 0041
    /// §2), then each audit value that is wall time and that the spring
    /// change skips, [`input::FieldRule::InvalidTime`].
    pub fn import(
        &self,
        cutoff: CanteenAuditLocalBefore,
        dish_ids: Vec<i64>,
    ) -> Result<(ImportedDay, Vec<ExemptedRow>), TargetRule> {
        let midnight = input::stored_day(DATE_FIELD, self.date).map_err(TargetRule::Field)?;
        let created_at =
            audit_instant(CREATED_AT_FIELD, self.created_at, cutoff).map_err(TargetRule::Field)?;
        let updated_at =
            audit_instant(UPDATED_AT_FIELD, self.updated_at, cutoff).map_err(TargetRule::Field)?;
        let exempted = (dish_ids.len() < MIN_DISHES).then(|| ExemptedRow {
            key: RowKey::id(self.id.get().into()),
            field: DISH_IDS_FIELD,
            exemption: Exemption::DishCount {
                dishes: dish_ids.len(),
            },
        });
        Ok((
            ImportedDay {
                midnight,
                created_at,
                updated_at,
                snapshot: CanteenDayRevision {
                    date: self.date,
                    dish_ids,
                },
            },
            exempted.into_iter().collect(),
        ))
    }

    /// What V4 expects the day's row to hold, in the order of
    /// [`DAY_DIGESTS`].
    ///
    /// - `imported`: what [`Self::import`] made of the row.
    #[must_use]
    pub fn expected_cells(&self, imported: &ImportedDay) -> Vec<ExpectedCell> {
        let mut cells: Vec<ExpectedCell> = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::Instant(imported.midnight).into(),
            DigestValue::Instant(imported.created_at).into(),
            DigestValue::Instant(imported.updated_at).into(),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The source's side of V11 for this day, in the order of
    /// [`DAY_TIME_COLUMNS`]: the legacy day's Budapest midnight as a wall
    /// time, and each audit value as [`audit_time`] reads it under `cutoff`.
    ///
    /// - `cutoff`: the run's `canteen_audit_local_before`.
    #[must_use]
    pub fn expected_times(
        &self,
        cutoff: CanteenAuditLocalBefore,
    ) -> [SourceTime; DAY_TIME_COLUMNS.len()] {
        [
            SourceTime::BudapestWall(self.date.and_time(NaiveTime::MIN)),
            audit_time(self.created_at, cutoff),
            audit_time(self.updated_at, cutoff),
        ]
    }
}

/// How a `canteen_data` audit value is read (data-migration.md §5.2): as the
/// Europe/Budapest wall time it holds when the cut-off says so
/// ([`CanteenAuditLocalBefore::is_wall_time`]), otherwise as the UTC instant.
///
/// - `value`: `created_at` or `updated_at`, as the `+00:00` source session
///   returns it.
/// - `cutoff`: the run's `canteen_audit_local_before`.
#[must_use]
pub fn audit_time(value: NaiveDateTime, cutoff: CanteenAuditLocalBefore) -> SourceTime {
    if cutoff.is_wall_time(value) {
        SourceTime::BudapestWall(value)
    } else {
        SourceTime::Instant(value.and_utc())
    }
}

/// The instant that the `canteen_data` audit value `value` stands for, read
/// as [`audit_time`] says: a wall time through `input::stored_wall_time`, the
/// conversion of every wall time that the target stores (ADR 0010 point 6).
///
/// - `field`: the audit field, which a refusal names.
/// - `value`: the legacy value.
/// - `cutoff`: the run's `canteen_audit_local_before`.
///
/// # Errors
///
/// A [`FieldError`] on `field` with [`input::FieldRule::InvalidTime`] for a
/// wall time that the spring change skips. A UTC value is never refused.
pub fn audit_instant(
    field: &'static str,
    value: NaiveDateTime,
    cutoff: CanteenAuditLocalBefore,
) -> Result<DateTime<Utc>, FieldError> {
    match audit_time(value, cutoff) {
        SourceTime::BudapestWall(wall) => input::stored_wall_time(field, wall),
        SourceTime::Instant(instant) => Ok(instant),
    }
}

/// A row of the legacy `canteen_pivot_menus_data`: one dish of one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LegacyDayDish {
    /// The day, the legacy `data_id`, as stored.
    pub day_id: i64,
    /// The dish, the legacy `menu_id`, as stored.
    pub dish_id: i64,
}

/// A row of `canteen_day_dishes`: a legacy link with its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositionedLink {
    /// The day.
    pub day_id: i64,
    /// The dish.
    pub dish_id: i64,
    /// The dish's slot within the day, from 0. One from 3 on is the position
    /// CHECK's to refuse; the import never moves a dish to make room.
    pub position: i16,
}

impl PositionedLink {
    /// What V4 expects the link's row to hold, in the order of
    /// [`DAY_DISH_DIGESTS`].
    #[must_use]
    pub fn expected_cells(&self) -> Vec<ExpectedCell> {
        vec![
            DigestValue::Integer(self.day_id).into(),
            DigestValue::Integer(self.dish_id).into(),
            DigestValue::Integer(self.position.into()).into(),
        ]
    }
}

/// The links of every day, positioned, and how many legacy links were left
/// out with their day ([`day_links`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayLinks {
    /// The links to write, by day id and then by position.
    pub links: Vec<PositionedLink>,
    /// How many legacy links belong to a day that a resolution drops
    /// (§6.8), which the join table's V1 takes off its legacy rows.
    pub dropped: usize,
}

impl DayLinks {
    /// The ids of the dishes of day `day_id`, in position order: the
    /// `dish_ids` of its revision snapshot. Empty for a day without links.
    ///
    /// - `day_id`: a legacy day's id.
    #[must_use]
    pub fn dish_ids(&self, day_id: i64) -> Vec<i64> {
        // The links are sorted by day, so the day's are one run of them.
        let start = self.links.partition_point(|link| link.day_id < day_id);
        self.links[start..]
            .iter()
            .take_while(|link| link.day_id == day_id)
            .map(|link| link.dish_id)
            .collect()
    }

    /// How many links each day has, by day id: the dish counts that D6
    /// compares ([`DuplicateDates`]) and D7 judges ([`FewDishes`]).
    #[must_use]
    pub fn dish_counts(&self) -> BTreeMap<i64, usize> {
        let mut counts = BTreeMap::new();
        for link in &self.links {
            *counts.entry(link.day_id).or_insert(0) += 1;
        }
        counts
    }
}

/// Positions the legacy links within their days (§6.8): by the dish's
/// course code, then by the dish's id, from 0; a dish that `courses` does not
/// know comes after the others.
///
/// - `links`: every row of `canteen_pivot_menus_data`, in any order.
/// - `courses`: the legacy course code of every dish of `canteen_menus`, by
///   id, as stored: a dish that the step refuses keeps its place, so that
///   the others' positions do not depend on what a dry run left out.
/// - `dropped_days`: the ids of the days that a D6 resolution drops; their
///   links are counted in [`DayLinks::dropped`] and not positioned.
///
/// The legacy primary key, `(menu_id, data_id)`, makes every link of a day
/// name another dish, so the order is total.
#[must_use]
pub fn day_links(
    links: &[LegacyDayDish],
    courses: &BTreeMap<i64, u16>,
    dropped_days: &BTreeSet<i64>,
) -> DayLinks {
    let (dropped, mut kept): (Vec<LegacyDayDish>, Vec<LegacyDayDish>) = links
        .iter()
        .partition(|link| dropped_days.contains(&link.day_id));
    // A missing course sorts after the three codes and every other number.
    kept.sort_by_key(|link| {
        let course = courses
            .get(&link.dish_id)
            .map_or(u32::MAX, |code| u32::from(*code));
        (link.day_id, course, link.dish_id)
    });
    let mut positioned = Vec::with_capacity(kept.len());
    let mut position: usize = 0;
    let mut previous_day = None;
    for link in kept {
        if previous_day != Some(link.day_id) {
            position = 0;
            previous_day = Some(link.day_id);
        }
        positioned.push(PositionedLink {
            day_id: link.day_id,
            dish_id: link.dish_id,
            // More than `i16::MAX` links of one day cannot be stored either.
            position: i16::try_from(position).unwrap_or(i16::MAX),
        });
        position += 1;
    }
    DayLinks {
        links: positioned,
        dropped: dropped.len(),
    }
}

/// A legacy day as D6 and D7 read it: its id, its date and the number of
/// its dishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountedDay {
    /// The day's id.
    pub id: NonZeroU32,
    /// The day's calendar day: D6 groups the days by it, and D7's report
    /// shows it as the found value.
    pub date: NaiveDate,
    /// How many dishes the legacy links give the day.
    pub dishes: usize,
}

/// The days as D6 and D7 read them, in the order of `days`.
///
/// - `days`: every legacy day.
/// - `counts`: the number of each day's links ([`DayLinks::dish_counts`]);
///   a day that is not there has none.
#[must_use]
pub fn counted_days(days: &[LegacyDay], counts: &BTreeMap<i64, usize>) -> Vec<CountedDay> {
    days.iter()
        .map(|day| CountedDay {
            id: day.id,
            date: day.date,
            dishes: counts.get(&i64::from(day.id.get())).copied().unwrap_or(0),
        })
        .collect()
}

/// D7 (data-migration.md §8.1): the canteen days with fewer dishes than the
/// two that a save asks for, which are imported unchanged. D7 has no section
/// in the resolution file, so every instance is listed and none is a
/// problem (`EntryPolicy::Listed`).
///
/// An instance is about the day ([`Subject::CanteenDay`]), touches its row
/// and has no path, because the live site shows a canteen week, never one
/// day; its found value is the day's date, by which the report and the
/// editors find it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FewDishes;

impl DefectRule for FewDishes {
    type Row = CountedDay;
    type Entry = NoEntry;
    type Resolution = ();
    const DEFECT: DefectId = DefectId::D7;

    fn detect(&self, rows: &[CountedDay]) -> Vec<Instance<()>> {
        rows.iter()
            .filter(|day| day.dishes < MIN_DISHES)
            .map(|day| Instance::new(Subject::CanteenDay(day.id), Value::Date(day.date)))
            .collect()
    }

    fn found(&self, rows: &[CountedDay], subject: &Subject) -> Option<Value> {
        // Never asked: D7 has no entries whose subject the rule could miss.
        match subject {
            Subject::CanteenDay(id) => rows
                .iter()
                .find(|day| day.id == *id)
                .map(|day| Value::Date(day.date)),
            _ => None,
        }
    }

    fn resolution(&self, entry: &NoEntry) -> Proposal<()> {
        match *entry {}
    }
}

/// What D6 decides for one date (data-migration.md §6.7, §8.1): the days on
/// it and the one that is kept with its dishes. The others are dropped with
/// their links ([`DayDrops`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayKept {
    /// Every day on the date, the kept one included.
    pub days: BTreeSet<NonZeroU32>,
    /// The day that is kept.
    pub keep: NonZeroU32,
}

impl DayKept {
    /// The decision to keep `keep` of `days`, as the report and the sign-off
    /// sheet show it: the id of the kept day.
    fn proposal(days: BTreeSet<NonZeroU32>, keep: NonZeroU32) -> Proposal<Self> {
        Proposal {
            resolution: Self { days, keep },
            shown: Value::Id(keep),
        }
    }
}

/// D6 (data-migration.md §8.1): live canteen days that share a date, which
/// the target's unique index `canteen_days_live_date` refuses. Every
/// instance needs a signed entry (`EntryPolicy::Required`), whose
/// precondition is the ids of every day on the date, so a day that was
/// added to the date or removed from it since the sign-off stops `apply`.
///
/// An instance is about the date ([`Subject::CanteenDate`]), touches the
/// rows of every day on it and has no path, because the live site shows a
/// canteen week, never one day; the editors compare the days' menus, which
/// the sign-off sheet shows below the D6 table (`signoff::DuplicateMenus`,
/// [`duplicate_menus`]). The proposed default keeps the day with the most
/// dishes and, on a tie, the later id (§8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateDates;

impl DefectRule for DuplicateDates {
    type Row = CountedDay;
    type Entry = CanteenDuplicate;
    type Resolution = DayKept;
    const DEFECT: DefectId = DefectId::D6;

    /// Every date with two or more days, found as the ids of its days.
    ///
    /// - `rows`: every legacy day, each with the number of all its legacy
    ///   links ([`counted_days`] over the links of every day).
    fn detect(&self, rows: &[CountedDay]) -> Vec<Instance<DayKept>> {
        let mut dates: BTreeMap<NaiveDate, Vec<&CountedDay>> = BTreeMap::new();
        for day in rows {
            dates.entry(day.date).or_default().push(day);
        }
        dates
            .into_iter()
            .filter(|(_, days)| days.len() > 1)
            .filter_map(|(date, days)| {
                let keep = days.iter().max_by_key(|day| (day.dishes, day.id))?.id;
                let ids: BTreeSet<NonZeroU32> = days.iter().map(|day| day.id).collect();
                let listed: Vec<NonZeroU32> = ids.iter().copied().collect();
                Some(
                    Instance::new(Subject::CanteenDate(date), Value::Ids(listed.clone()))
                        .with_rows(listed)
                        .with_proposed(DayKept::proposal(ids, keep)),
                )
            })
            .collect()
    }

    /// The days that the entry's date now has: one alone once the others
    /// were deleted or moved, `None` when it has none.
    fn found(&self, rows: &[CountedDay], subject: &Subject) -> Option<Value> {
        let Subject::CanteenDate(date) = subject else {
            return None;
        };
        let ids: BTreeSet<NonZeroU32> = rows
            .iter()
            .filter(|day| day.date == *date)
            .map(|day| day.id)
            .collect();
        (!ids.is_empty()).then(|| Value::Ids(ids.into_iter().collect()))
    }

    fn resolution(&self, entry: &CanteenDuplicate) -> Proposal<DayKept> {
        DayKept::proposal(entry.expect_ids.iter().copied().collect(), entry.keep)
    }
}

/// The days that a run's D6 decisions drop, and the days of every date they
/// resolve: the canteen step drops the first from `canteen_days`
/// (`EntityTable::drop_row`) with their links (`JoinTable::drop_rows`), and
/// records the second in the table's activity entry (data-migration.md
/// §5.4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DayDrops {
    dropped: BTreeSet<i64>,
    resolved: BTreeSet<i64>,
}

impl DayDrops {
    /// The ids of the days that are not imported: every day on a resolved
    /// date but the kept one.
    #[must_use]
    pub const fn dropped(&self) -> &BTreeSet<i64> {
        &self.dropped
    }

    /// The ids of every day on a resolved date, dropped and kept ones
    /// alike, for the activity entry of `canteen_days`, as D8 records its
    /// merged labels.
    #[must_use]
    pub const fn resolved(&self) -> &BTreeSet<i64> {
        &self.resolved
    }
}

impl From<&Decisions<DayKept>> for DayDrops {
    /// The drops that a run of [`DuplicateDates`] decided: an entry's or,
    /// in a dry run, the proposed default's.
    fn from(decisions: &Decisions<DayKept>) -> Self {
        let mut drops = Self::default();
        for kept in decisions
            .iter()
            .filter_map(|(_, decision)| decision.resolution())
        {
            for day in &kept.days {
                let id = i64::from(day.get());
                drops.resolved.insert(id);
                if *day != kept.keep {
                    drops.dropped.insert(id);
                }
            }
        }
        drops
    }
}

/// The menus of the days that share a date, for D6's menus side by side on
/// the sign-off sheet, and nothing else (ADR 0047 §3): every date with more
/// than one day, each day with the names of its dishes in the order of its
/// slots.
///
/// - `days`: every legacy day.
/// - `dishes`: every legacy dish, whose names the menus show as stored; a
///   link to a dish that is not here shows as missing.
/// - `links`: the links of every day, positioned ([`day_links`] with no day
///   dropped), so that the menus are those that the source holds whatever
///   D6 decides.
#[must_use]
pub fn duplicate_menus(
    days: &[LegacyDay],
    dishes: &[LegacyDish],
    links: &DayLinks,
) -> DuplicateMenus {
    let names: BTreeMap<i64, &str> = dishes
        .iter()
        .map(|dish| (i64::from(dish.id.get()), dish.name.as_str()))
        .collect();
    let mut dates: BTreeMap<NaiveDate, Vec<DayMenu>> = BTreeMap::new();
    for day in days {
        dates.entry(day.date).or_default().push(DayMenu {
            day: day.id,
            dishes: links
                .dish_ids(i64::from(day.id.get()))
                .into_iter()
                .map(|dish| names.get(&dish).map(|name| (*name).to_owned()))
                .collect(),
        });
    }
    DuplicateMenus::new(
        dates
            .into_iter()
            .filter(|(_, menus)| menus.len() > 1)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, TimeDelta};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        budapest,
        canteen::MAX_DISHES,
        dishes::DishInput,
        import_mysql::{
            defects::{Decision, DefectDetector, DefectOutcome, DefectsPart},
            digests::testing::row_by_column,
            options::Mode,
            resolutions::{ResolutionFile, parse},
        },
        input::FieldRule,
    };

    fn id(value: u32) -> NonZeroU32 {
        NonZeroU32::new(value).expect("a test id")
    }

    fn wall(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a test wall time")
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("a test instant")
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a test day")
    }

    fn cutoff() -> CanteenAuditLocalBefore {
        CanteenAuditLocalBefore::default_cutoff()
    }

    fn dish(name: &str, course: u16) -> LegacyDish {
        LegacyDish {
            id: id(12),
            name: name.to_owned(),
            course,
            created_at: instant("2019-08-30T06:00:00Z"),
            updated_at: instant("2019-08-30T06:00:59Z"),
        }
    }

    fn legacy_day(date: &str, created_at: &str, updated_at: &str) -> LegacyDay {
        LegacyDay {
            id: id(307),
            date: day(date),
            created_at: wall(created_at),
            updated_at: wall(updated_at),
        }
    }

    fn link(day_id: i64, dish_id: i64) -> LegacyDayDish {
        LegacyDayDish { day_id, dish_id }
    }

    #[test]
    fn a_dish_is_imported_verbatim_with_its_course() {
        for (code, course) in [
            (0, DishCourse::Soup),
            (1, DishCourse::MainDish),
            (2, DishCourse::Dessert),
        ] {
            assert_eq!(
                dish(" Gulyásleves ", code).import(),
                Ok((
                    DishRevision {
                        name: " Gulyásleves ".to_owned(),
                        course,
                    },
                    Vec::new()
                ))
            );
        }
    }

    #[test]
    fn a_blank_name_and_an_unknown_course_are_refused() {
        for name in ["", " ", "\t\n"] {
            assert_eq!(
                dish(name, 1).import(),
                Err(TargetRule::Field(FieldError::new(
                    NAME_FIELD,
                    FieldRule::Required
                ))),
                "{name:?}"
            );
        }
        // The name first, as the dish form checks it.
        assert_eq!(
            dish("", 7).import(),
            Err(TargetRule::Field(FieldError::new(
                NAME_FIELD,
                FieldRule::Required
            )))
        );
        for code in [3, 255, u16::MAX] {
            assert_eq!(
                dish("Rakott krumpli", code).import(),
                Err(TargetRule::Check {
                    constraint: COURSE_CHECK.to_owned()
                }),
                "{code}"
            );
        }
    }

    #[test]
    fn a_long_name_is_exempted_and_counted() {
        let at_limit = dish(&"ő".repeat(NAME_MAX_CHARS), 0);
        assert_eq!(
            at_limit.import().map(|(_, exempted)| exempted),
            Ok(Vec::new())
        );
        let over = dish(&format!("{}x", "ő".repeat(NAME_MAX_CHARS)), 0);
        assert_eq!(
            over.import().map(|(_, exempted)| exempted),
            Ok(vec![ExemptedRow {
                key: RowKey::id(12),
                field: NAME_FIELD,
                exemption: Exemption::LengthLimit {
                    chars: NAME_MAX_CHARS + 1,
                    max: NAME_MAX_CHARS
                },
            }])
        );
    }

    #[test]
    fn the_dish_s_expected_times_are_its_utc_instants() {
        let legacy = dish("Túrós csusza", 1);
        assert_eq!(
            legacy.expected_times(),
            [
                SourceTime::Instant(instant("2019-08-30T06:00:00Z")),
                SourceTime::Instant(instant("2019-08-30T06:00:59Z")),
            ]
        );
        assert_eq!(DISH_TIME_COLUMNS, ["created_at", "updated_at"]);
    }

    #[test]
    fn legacy_course_maps_the_three_codes_and_refuses_the_rest() {
        assert_eq!(legacy_course(0), Ok(DishCourse::Soup));
        assert_eq!(legacy_course(1), Ok(DishCourse::MainDish));
        assert_eq!(legacy_course(2), Ok(DishCourse::Dessert));
        // 32 768 and up do not fit the target's `smallint` either.
        for code in [3, 4, 255, 32_767, 32_768, u16::MAX] {
            assert_eq!(
                legacy_course(code),
                Err(TargetRule::Check {
                    constraint: COURSE_CHECK.to_owned()
                }),
                "{code}"
            );
        }
    }

    #[test]
    fn an_audit_value_is_read_by_its_side_of_the_cut_off() {
        // Before the default cut-off: wall time, converted in Budapest.
        let before = wall("2021-06-01 07:30:00");
        assert_eq!(
            audit_time(before, cutoff()),
            SourceTime::BudapestWall(before)
        );
        assert_eq!(
            audit_instant(UPDATED_AT_FIELD, before, cutoff()),
            Ok(instant("2021-06-01T05:30:00Z"))
        );
        // From the cut-off on: UTC, taken as it stands.
        let from = wall("2022-01-21 00:00:00");
        assert_eq!(
            audit_time(from, cutoff()),
            SourceTime::Instant(instant("2022-01-21T00:00:00Z"))
        );
        assert_eq!(
            audit_instant(CREATED_AT_FIELD, from, cutoff()),
            Ok(instant("2022-01-21T00:00:00Z"))
        );
        // A wall time that the spring change skips is refused on the field
        // that the caller names; under an earlier cut-off the same value is
        // UTC, which every value is.
        let skipped = wall("2021-03-28 02:30:00");
        assert_eq!(
            audit_instant(UPDATED_AT_FIELD, skipped, cutoff()),
            Err(FieldError::new(UPDATED_AT_FIELD, FieldRule::InvalidTime))
        );
        let early = CanteenAuditLocalBefore::Before(instant("2020-01-01T00:00:00Z"));
        assert_eq!(
            audit_time(skipped, early),
            SourceTime::Instant(instant("2021-03-28T02:30:00Z"))
        );
        assert_eq!(
            audit_instant(UPDATED_AT_FIELD, skipped, early),
            Ok(instant("2021-03-28T02:30:00Z"))
        );
    }

    #[test]
    fn the_date_becomes_its_budapest_midnight() {
        for (date, midnight) in [
            // Summer time, +02:00, and winter time, +01:00.
            ("2019-09-02", "2019-09-01T22:00:00Z"),
            ("2020-01-13", "2020-01-12T23:00:00Z"),
            // The days on which the clocks change have one midnight each.
            ("2021-03-28", "2021-03-27T23:00:00Z"),
            ("2021-10-31", "2021-10-30T22:00:00Z"),
        ] {
            let legacy = legacy_day(date, "2019-08-30 08:00:00", "2019-08-30 08:00:00");
            let (imported, _) = legacy.import(cutoff(), vec![1, 2]).expect(date);
            assert_eq!(imported.midnight, instant(midnight), "{date}");
            assert_eq!(imported.snapshot.date, day(date));
        }
        // ADR 0041 §2: no day after the tz table's last year is stored.
        let late = legacy_day("2100-01-04", "2019-08-30 08:00:00", "2019-08-30 08:00:00");
        assert_eq!(
            late.import(cutoff(), vec![1, 2]),
            Err(TargetRule::Field(FieldError::new(
                DATE_FIELD,
                FieldRule::InvalidDay {
                    max_year: budapest::CHRONO_TZ_LAST_CHANGE_YEAR
                }
            )))
        );
    }

    #[test]
    fn audit_values_before_the_cut_off_are_budapest_wall_time() {
        // Just before the default cut-off, read as UTC: wall time, winter
        // time, +01:00; and a summer value, +02:00.
        let legacy = legacy_day("2022-01-21", "2022-01-20 23:59:59", "2021-06-01 07:30:00");
        let (imported, _) = legacy.import(cutoff(), vec![1, 2]).expect("imported");
        assert_eq!(imported.created_at, instant("2022-01-20T22:59:59Z"));
        assert_eq!(imported.updated_at, instant("2021-06-01T05:30:00Z"));
        assert_eq!(
            legacy.expected_times(cutoff()),
            [
                SourceTime::BudapestWall(wall("2022-01-21 00:00:00")),
                SourceTime::BudapestWall(wall("2022-01-20 23:59:59")),
                SourceTime::BudapestWall(wall("2021-06-01 07:30:00")),
            ]
        );
    }

    #[test]
    fn audit_values_at_or_after_the_cut_off_are_utc() {
        let legacy = legacy_day("2022-01-24", "2022-01-21 00:00:00", "2023-05-02 06:15:00");
        let (imported, _) = legacy.import(cutoff(), vec![1, 2]).expect("imported");
        assert_eq!(imported.created_at, instant("2022-01-21T00:00:00Z"));
        assert_eq!(imported.updated_at, instant("2023-05-02T06:15:00Z"));
        assert_eq!(
            legacy.expected_times(cutoff()),
            [
                SourceTime::BudapestWall(wall("2022-01-24 00:00:00")),
                SourceTime::Instant(instant("2022-01-21T00:00:00Z")),
                SourceTime::Instant(instant("2023-05-02T06:15:00Z")),
            ]
        );
    }

    #[test]
    fn the_cut_off_argument_moves_the_line() {
        let legacy = legacy_day("2023-05-02", "2023-05-02 06:15:00", "2019-09-02 07:00:00");
        // `all`: every value is wall time.
        let (all, _) = legacy
            .import(CanteenAuditLocalBefore::All, vec![1, 2])
            .expect("imported");
        assert_eq!(all.created_at, instant("2023-05-02T04:15:00Z"));
        assert_eq!(all.updated_at, instant("2019-09-02T05:00:00Z"));
        // An earlier cut-off: both values after it are UTC.
        let early = CanteenAuditLocalBefore::Before(instant("2019-01-01T00:00:00Z"));
        let (utc, _) = legacy.import(early, vec![1, 2]).expect("imported");
        assert_eq!(utc.created_at, instant("2023-05-02T06:15:00Z"));
        assert_eq!(utc.updated_at, instant("2019-09-02T07:00:00Z"));
    }

    #[test]
    fn a_wall_time_that_the_spring_change_skips_refuses_the_day() {
        // 2021-03-28 02:30 does not exist in Budapest.
        let skipped = legacy_day("2021-03-29", "2021-03-28 02:30:00", "2021-03-29 08:00:00");
        assert_eq!(
            skipped.import(cutoff(), vec![1, 2]),
            Err(TargetRule::Field(FieldError::new(
                CREATED_AT_FIELD,
                FieldRule::InvalidTime
            )))
        );
        let skipped = legacy_day("2021-03-29", "2021-03-29 08:00:00", "2021-03-28 02:00:00");
        assert_eq!(
            skipped.import(cutoff(), vec![1, 2]),
            Err(TargetRule::Field(FieldError::new(
                UPDATED_AT_FIELD,
                FieldRule::InvalidTime
            )))
        );
        // After the cut-off the same reading is UTC, which every value is.
        let late = legacy_day("2024-04-01", "2024-03-31 02:30:00", "2024-03-31 02:30:00");
        let (imported, _) = late.import(cutoff(), vec![1, 2]).expect("UTC");
        assert_eq!(imported.created_at, instant("2024-03-31T02:30:00Z"));
    }

    #[test]
    fn a_wall_time_that_the_autumn_change_repeats_takes_summer_time() {
        let repeated = legacy_day("2021-11-02", "2021-10-31 02:30:00", "2021-10-31 02:30:00");
        let (imported, _) = repeated.import(cutoff(), vec![1, 2]).expect("imported");
        assert_eq!(imported.created_at, instant("2021-10-31T00:30:00Z"));
        // V11 reads it back to the same wall time.
        assert!(
            SourceTime::BudapestWall(wall("2021-10-31 02:30:00"))
                .is_given_back_by(imported.created_at)
        );
    }

    #[test]
    fn a_day_with_fewer_than_two_dishes_is_exempted() {
        let legacy = legacy_day("2019-09-02", "2019-08-30 08:00:00", "2019-08-30 08:00:00");
        for dishes in [vec![], vec![5]] {
            let count = dishes.len();
            let (imported, exempted) = legacy.import(cutoff(), dishes.clone()).expect("imported");
            assert_eq!(imported.snapshot.dish_ids, dishes);
            assert_eq!(
                exempted,
                [ExemptedRow {
                    key: RowKey::id(307),
                    field: DISH_IDS_FIELD,
                    exemption: Exemption::DishCount { dishes: count },
                }]
            );
        }
        for dishes in [vec![5, 3], vec![5, 3, 9], vec![5, 3, 9, 1]] {
            let (imported, exempted) = legacy.import(cutoff(), dishes.clone()).expect("imported");
            // A fourth dish is the position CHECK's to refuse, on its link.
            assert_eq!(imported.snapshot.dish_ids, dishes);
            assert_eq!(exempted, []);
        }
    }

    #[test]
    fn links_take_their_positions_by_course_then_dish_id() {
        let courses = BTreeMap::from([(1, 2), (2, 0), (3, 1), (4, 1), (5, 0), (6, 9)]);
        let links = [
            link(20, 1),
            link(10, 4),
            link(10, 3),
            link(10, 2),
            link(20, 7),
            link(20, 6),
            link(20, 5),
            link(30, 3),
        ];
        let positioned = day_links(&links, &courses, &BTreeSet::new());
        assert_eq!(positioned.dropped, 0);
        let rows: Vec<(i64, i64, i16)> = positioned
            .links
            .iter()
            .map(|link| (link.day_id, link.dish_id, link.position))
            .collect();
        assert_eq!(
            rows,
            [
                // Soup, then the two main dishes by id.
                (10, 2, 0),
                (10, 3, 1),
                (10, 4, 2),
                // A code outside 0-2 sorts by its number, a missing dish
                // last; the fourth link takes position 3, which the CHECK
                // refuses.
                (20, 5, 0),
                (20, 1, 1),
                (20, 6, 2),
                (20, 7, 3),
                (30, 3, 0),
            ]
        );
        assert_eq!(positioned.dish_ids(10), [2, 3, 4]);
        assert_eq!(positioned.dish_ids(20), [5, 1, 6, 7]);
        assert_eq!(positioned.dish_ids(30), [3]);
        assert_eq!(positioned.dish_ids(40), Vec::<i64>::new());
        assert_eq!(
            positioned.dish_counts(),
            BTreeMap::from([(10, 3), (20, 4), (30, 1)])
        );
    }

    #[test]
    fn the_links_of_a_dropped_day_are_counted_not_positioned() {
        let courses = BTreeMap::from([(1, 0), (2, 1), (3, 2)]);
        let links = [link(5, 1), link(5, 2), link(6, 3), link(6, 1), link(7, 2)];
        let positioned = day_links(&links, &courses, &BTreeSet::from([6, 99]));
        assert_eq!(positioned.dropped, 2);
        assert_eq!(positioned.dish_ids(5), [1, 2]);
        assert_eq!(positioned.dish_ids(6), Vec::<i64>::new());
        assert_eq!(positioned.dish_ids(7), [2]);
    }

    #[test]
    fn d7_lists_the_days_with_fewer_than_two_dishes_unchanged() {
        let days = [
            legacy_day("2019-09-02", "2019-08-30 08:00:00", "2019-08-30 08:00:00"),
            LegacyDay {
                id: id(308),
                ..legacy_day("2019-09-03", "2019-08-30 08:00:00", "2019-08-30 08:00:00")
            },
            LegacyDay {
                id: id(309),
                ..legacy_day("2019-09-04", "2019-08-30 08:00:00", "2019-08-30 08:00:00")
            },
        ];
        let counted = counted_days(&days, &BTreeMap::from([(308, 1), (309, 2)]));
        assert_eq!(
            counted.iter().map(|day| day.dishes).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(
            FewDishes.detect(&counted),
            [
                Instance::new(Subject::CanteenDay(id(307)), Value::Date(day("2019-09-02"))),
                Instance::new(Subject::CanteenDay(id(308)), Value::Date(day("2019-09-03"))),
            ]
        );
        assert_eq!(
            FewDishes.found(&counted, &Subject::CanteenDay(id(309))),
            Some(Value::Date(day("2019-09-04")))
        );
        assert_eq!(FewDishes.found(&counted, &Subject::CanteenDay(id(1))), None);
        assert_eq!(FewDishes.found(&counted, &Subject::Post(id(309))), None);

        // Both modes import them unchanged, and none is a problem.
        let file = ResolutionFile::default();
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut part = DefectsPart::default();
            let decisions = DefectDetector::new(mode, &file)
                .run(&FewDishes, &counted, &mut part)
                .expect("listed");
            for subject in [307, 308] {
                assert_eq!(
                    decisions.get(&Subject::CanteenDay(id(subject))),
                    Some(&Decision::Kept)
                );
            }
            assert_eq!(decisions.len(), 2);
            assert_eq!(part.checked(), [DefectId::D7]);
            let outcomes: Vec<(Subject, DefectOutcome)> = part
                .records()
                .iter()
                .map(|record| (record.subject.clone(), record.outcome))
                .collect();
            assert_eq!(
                outcomes,
                [
                    (Subject::CanteenDay(id(307)), DefectOutcome::Unchanged),
                    (Subject::CanteenDay(id(308)), DefectOutcome::Unchanged),
                ]
            );
            assert_eq!(part.uncovered(), 0);
        }
    }

    /// A day as D6 reads it.
    fn counted(number: u32, date: &str, dishes: usize) -> CountedDay {
        CountedDay {
            id: id(number),
            date: day(date),
            dishes,
        }
    }

    fn ids(numbers: &[u32]) -> Vec<NonZeroU32> {
        numbers.iter().copied().map(id).collect()
    }

    /// The decision to keep `keep` of `days`, as D6 proposes it.
    fn kept(days: &[u32], keep: u32) -> Proposal<DayKept> {
        DayKept::proposal(days.iter().copied().map(id).collect(), id(keep))
    }

    #[test]
    fn d6_finds_every_date_with_more_than_one_day_and_proposes_the_fuller_or_later_day() {
        // data-migration.md §8.1: the row with more dishes; on a tie, the
        // later id. A date with one day is no instance.
        let rows = [
            counted(310, "2021-11-24", 2),
            counted(307, "2021-11-24", 2),
            counted(398, "2022-04-01", 3),
            counted(393, "2022-04-01", 2),
            counted(544, "2023-01-24", 2),
            counted(549, "2023-01-24", 1),
            counted(550, "2023-01-24", 0),
            counted(600, "2023-02-01", 3),
        ];
        let instance = |date: &str, days: &[u32], keep: u32| {
            Instance::new(Subject::CanteenDate(day(date)), Value::Ids(ids(days)))
                .with_rows(ids(days))
                .with_proposed(kept(days, keep))
        };
        assert_eq!(
            DuplicateDates.detect(&rows),
            [
                instance("2021-11-24", &[307, 310], 310),
                instance("2022-04-01", &[393, 398], 398),
                instance("2023-01-24", &[544, 549, 550], 544),
            ]
        );
        // The live site shows a canteen week, so no instance has a path, and
        // the report and the sheet show the kept day's id.
        assert_eq!(kept(&[393, 398], 398).shown, Value::Id(id(398)));
        assert!(
            DuplicateDates
                .detect(&rows)
                .iter()
                .all(|instance| instance.paths.is_empty())
        );

        // What an entry's date has now: one day, none, or not a date.
        let found = |subject: &Subject| DuplicateDates.found(&rows, subject);
        assert_eq!(
            found(&Subject::CanteenDate(day("2023-02-01"))),
            Some(Value::Ids(ids(&[600])))
        );
        assert_eq!(
            found(&Subject::CanteenDate(day("2022-04-01"))),
            Some(Value::Ids(ids(&[393, 398])))
        );
        assert_eq!(found(&Subject::CanteenDate(day("2030-01-01"))), None);
        assert_eq!(found(&Subject::CanteenDay(id(600))), None);

        // An entry keeps the day it names, of the days it lists.
        let entry = CanteenDuplicate {
            date: day("2022-04-01"),
            expect_ids: ids(&[398, 393]),
            keep: id(393),
        };
        assert_eq!(DuplicateDates.resolution(&entry), kept(&[393, 398], 393));
        assert_eq!(DuplicateDates.detect(&[]), Vec::new());
    }

    #[test]
    fn d6_needs_an_entry_for_every_date_and_its_drops_follow_the_decisions() {
        // public-api.md §17.2: an identical pair and a differing pair with
        // entries, the identical one keeping the day that the default would
        // drop; a third pair without one.
        let rows = [
            counted(307, "2021-11-24", 2),
            counted(310, "2021-11-24", 2),
            counted(393, "2022-04-01", 2),
            counted(398, "2022-04-01", 3),
            counted(544, "2023-01-24", 1),
            counted(549, "2023-01-24", 0),
            counted(600, "2023-02-01", 2),
        ];
        let signed = parse(
            "version = 1\n[[canteen_duplicate]]\ndate = 2021-11-24\nexpect_ids = [310, 307]\nkeep \
             = 307\n[[canteen_duplicate]]\ndate = 2022-04-01\nexpect_ids = [393, 398]\nkeep = \
             398\n",
        )
        .expect("a valid synthetic file");

        // `apply` stops at the date without an entry, before anything is
        // decided for the step.
        let mut part = DefectsPart::default();
        let refused = DefectDetector::new(Mode::Apply, &signed)
            .run(&DuplicateDates, &rows, &mut part)
            .expect_err("2023-01-24 has no entry");
        assert!(
            refused
                .to_string()
                .starts_with("refusing to import: D6 canteen date 2023-01-24 is not covered"),
            "{refused}"
        );

        // A dry run keeps the default there and fails at its end.
        let mut part = DefectsPart::default();
        let decisions = DefectDetector::new(Mode::DryRun, &signed)
            .run(&DuplicateDates, &rows, &mut part)
            .expect("a dry run goes on");
        assert_eq!(
            decisions.get(&Subject::CanteenDate(day("2021-11-24"))),
            Some(&Decision::Entry(kept(&[307, 310], 307).resolution))
        );
        assert_eq!(
            decisions.get(&Subject::CanteenDate(day("2023-01-24"))),
            Some(&Decision::Default(kept(&[544, 549], 544).resolution))
        );
        assert_eq!(part.uncovered(), 1);
        assert!(part.conclude().is_err());
        let drops = DayDrops::from(&decisions);
        assert_eq!(drops.dropped(), &BTreeSet::from([310, 393, 549]));
        assert_eq!(
            drops.resolved(),
            &BTreeSet::from([307, 310, 393, 398, 544, 549])
        );

        // With an entry for the third pair, `apply` decides every date, also
        // when it keeps the day with fewer dishes.
        let all = parse(
            "version = 1\n[[canteen_duplicate]]\ndate = 2021-11-24\nexpect_ids = [310, 307]\nkeep \
             = 307\n[[canteen_duplicate]]\ndate = 2022-04-01\nexpect_ids = [393, 398]\nkeep = \
             398\n[[canteen_duplicate]]\ndate = 2023-01-24\nexpect_ids = [544, 549]\nkeep = 549\n",
        )
        .expect("a valid synthetic file");
        let mut part = DefectsPart::default();
        let decisions = DefectDetector::new(Mode::Apply, &all)
            .run(&DuplicateDates, &rows, &mut part)
            .expect("every date is covered");
        assert_eq!(part.uncovered(), 0);
        assert_eq!(
            DayDrops::from(&decisions).dropped(),
            &BTreeSet::from([310, 393, 544])
        );

        // An entry whose `expect_ids` no longer name every day on the date
        // stops `apply`: a day was added since the sign-off.
        let added = [rows.as_slice(), &[counted(551, "2023-01-24", 2)]].concat();
        let mut part = DefectsPart::default();
        let refused = DefectDetector::new(Mode::Apply, &all)
            .run(&DuplicateDates, &added, &mut part)
            .expect_err("the precondition no longer holds");
        assert!(refused.to_string().contains("2023-01-24"), "{refused}");

        // No instance, no drop.
        assert_eq!(
            DayDrops::from(
                &DefectDetector::new(Mode::Apply, &ResolutionFile::default())
                    .run(&DuplicateDates, &rows[6..], &mut DefectsPart::default())
                    .expect("no instance")
            ),
            DayDrops::default()
        );
    }

    #[test]
    fn duplicate_menus_show_every_day_of_a_shared_date_by_slot() {
        let dishes = [
            LegacyDish {
                id: id(1),
                ..dish("Húsleves", 0)
            },
            LegacyDish {
                id: id(2),
                ..dish("Rántott hús", 1)
            },
            LegacyDish {
                id: id(3),
                ..dish("Palacsinta", 2)
            },
        ];
        let on = |number: u32, date: &str| LegacyDay {
            id: id(number),
            ..legacy_day(date, "2022-03-30 08:00:00", "2022-03-30 08:00:00")
        };
        let days = [
            on(398, "2022-04-01"),
            on(393, "2022-04-01"),
            on(400, "2022-04-02"),
            on(544, "2023-01-24"),
            on(549, "2023-01-24"),
        ];
        // Day 398 names a dish that does not exist (9), which comes last.
        let links = day_links(
            &[
                link(398, 3),
                link(398, 9),
                link(398, 1),
                link(393, 2),
                link(393, 1),
                link(400, 1),
                link(544, 2),
            ],
            &BTreeMap::from([(1, 0), (2, 1), (3, 2)]),
            &BTreeSet::new(),
        );
        let menus = duplicate_menus(&days, &dishes, &links);
        let names = |names: &[Option<&str>]| -> Vec<Option<String>> {
            names.iter().map(|name| name.map(str::to_owned)).collect()
        };
        assert_eq!(
            menus.get(day("2022-04-01")),
            Some(
                [
                    DayMenu {
                        day: id(393),
                        dishes: names(&[Some("Húsleves"), Some("Rántott hús")]),
                    },
                    DayMenu {
                        day: id(398),
                        dishes: names(&[Some("Húsleves"), Some("Palacsinta"), None]),
                    },
                ]
                .as_slice()
            )
        );
        assert_eq!(
            menus.get(day("2023-01-24")),
            Some(
                [
                    DayMenu {
                        day: id(544),
                        dishes: names(&[Some("Rántott hús")]),
                    },
                    DayMenu {
                        day: id(549),
                        dishes: Vec::new(),
                    },
                ]
                .as_slice()
            )
        );
        // A date with one day has no menus side by side.
        assert_eq!(menus.get(day("2022-04-02")), None);
        assert!(duplicate_menus(&days[2..3], &dishes, &links).is_empty());
    }

    /// A day from 2019 to 2030 and its legacy audit values: half of them any
    /// time, half of them on a day on which Budapest's clocks change, from
    /// 01:00 to 03:59, around the change.
    fn audit_value() -> impl Strategy<Value = NaiveDateTime> {
        let last_sunday = |year: i32, month: u32| {
            let last = NaiveDate::from_ymd_opt(year, month, 31).expect("March and October");
            last - TimeDelta::days(i64::from(last.weekday().num_days_from_sunday()))
        };
        prop_oneof![
            (
                (2019..=2030_i32, 1..=12_u32, 1..=28_u32),
                (0..24_u32, 0..60_u32, 0..60_u32)
            )
                .prop_map(|((year, month, day), (h, m, s))| {
                    NaiveDate::from_ymd_opt(year, month, day)
                        .and_then(|date| date.and_hms_opt(h, m, s))
                        .expect("in range")
                }),
            (
                2019..=2030_i32,
                prop_oneof![Just(3_u32), Just(10_u32)],
                1..4_u32,
                0..60_u32,
                0..60_u32
            )
                .prop_map(move |(year, month, h, m, s)| {
                    last_sunday(year, month)
                        .and_hms_opt(h, m, s)
                        .expect("in range")
                }),
        ]
    }

    /// The cut-off of a run: `all`, the default, or an instant from 2019 to
    /// 2030.
    fn any_cutoff() -> impl Strategy<Value = CanteenAuditLocalBefore> {
        prop_oneof![
            Just(CanteenAuditLocalBefore::All),
            Just(CanteenAuditLocalBefore::default_cutoff()),
            (1_546_300_800_i64..1_924_992_000).prop_map(|secs| {
                CanteenAuditLocalBefore::Before(
                    DateTime::from_timestamp(secs, 0).expect("in range"),
                )
            }),
        ]
    }

    proptest! {
        /// §5.2 and V11: every audit value that the import stores gives
        /// back its legacy value under the same cut-off; a wall time that
        /// the spring change skips refuses the row on its field, and a UTC
        /// value is never refused.
        #[test]
        fn every_stored_audit_value_gives_back_its_legacy_value(
            created_at in audit_value(),
            updated_at in audit_value(),
            date in (2019..=2030_i32, 1..=366_u32)
                .prop_filter_map("a day of the year", |(year, ordinal)| {
                    NaiveDate::from_yo_opt(year, ordinal)
                }),
            cutoff in any_cutoff(),
        ) {
            let legacy = LegacyDay { id: id(5), date, created_at, updated_at };
            let skipped = |value: NaiveDateTime| {
                cutoff.is_wall_time(value) && budapest::wall_to_instant(value).is_err()
            };
            match legacy.import(cutoff, vec![1, 2]) {
                Ok((imported, exempted)) => {
                    prop_assert!(!skipped(created_at) && !skipped(updated_at));
                    prop_assert_eq!(exempted, Vec::new());
                    let stored = [imported.midnight, imported.created_at, imported.updated_at];
                    for (expected, stored) in legacy.expected_times(cutoff).into_iter().zip(stored) {
                        prop_assert!(expected.is_given_back_by(stored), "{:?}", expected);
                    }
                    prop_assert_eq!(budapest::midnight_to_date(imported.midnight), Ok(date));
                }
                Err(refused) => {
                    let field = if skipped(created_at) { CREATED_AT_FIELD } else { UPDATED_AT_FIELD };
                    prop_assert!(skipped(created_at) || skipped(updated_at));
                    prop_assert_eq!(
                        refused,
                        TargetRule::Field(FieldError::new(field, FieldRule::InvalidTime))
                    );
                }
            }
        }

        /// The codes 0 to 2 are the three courses, each its own code, and
        /// every other code is the course CHECK's to refuse.
        #[test]
        fn legacy_course_knows_exactly_the_codes_0_to_2(
            code in prop_oneof![0..3_u16, any::<u16>()],
        ) {
            match legacy_course(code) {
                Ok(course) => {
                    prop_assert!(code <= 2);
                    prop_assert_eq!(i32::from(course.code()), i32::from(code));
                }
                Err(refused) => {
                    prop_assert!(code > 2);
                    prop_assert_eq!(
                        refused,
                        TargetRule::Check { constraint: COURSE_CHECK.to_owned() }
                    );
                }
            }
        }

        /// A value is wall time exactly when the cut-off says so, and a UTC
        /// value is the value itself.
        #[test]
        fn audit_time_follows_the_cut_off(value in audit_value(), cutoff in any_cutoff()) {
            let expected = if cutoff.is_wall_time(value) {
                SourceTime::BudapestWall(value)
            } else {
                SourceTime::Instant(value.and_utc())
            };
            prop_assert_eq!(audit_time(value, cutoff), expected);
        }

        /// `audit_instant` refuses only a wall time that the spring change
        /// skips, on the field it is given, and the instant it returns gives
        /// back what `audit_time` reads.
        #[test]
        fn audit_instant_refuses_only_a_skipped_wall_time(
            value in audit_value(),
            cutoff in any_cutoff(),
            field in prop_oneof![Just(CREATED_AT_FIELD), Just(UPDATED_AT_FIELD)],
        ) {
            let skipped = cutoff.is_wall_time(value) && budapest::wall_to_instant(value).is_err();
            match audit_instant(field, value, cutoff) {
                Ok(stored) => {
                    prop_assert!(!skipped);
                    prop_assert!(audit_time(value, cutoff).is_given_back_by(stored));
                }
                Err(refused) => {
                    prop_assert!(skipped);
                    prop_assert_eq!(refused, FieldError::new(field, FieldRule::InvalidTime));
                }
            }
        }

        /// A dish's side of V11 is its two legacy instants, in the order of
        /// `DISH_TIME_COLUMNS`, which the values that its row stores give
        /// back.
        #[test]
        fn a_dish_s_expected_times_are_given_back_by_its_row(
            created in 1_546_300_800_i64..1_924_992_000,
            updated in 1_546_300_800_i64..1_924_992_000,
        ) {
            let legacy = LegacyDish {
                created_at: DateTime::from_timestamp(created, 0).expect("in range"),
                updated_at: DateTime::from_timestamp(updated, 0).expect("in range"),
                ..dish("Lecsó", 1)
            };
            let expected = legacy.expected_times();
            prop_assert_eq!(
                expected,
                [SourceTime::Instant(legacy.created_at), SourceTime::Instant(legacy.updated_at)]
            );
            // The step stores the legacy instants with their `+00:00`
            // offset, and V11 reads them back as UTC.
            for (expected, stored) in expected.into_iter().zip([legacy.created_at, legacy.updated_at]) {
                prop_assert!(expected.is_given_back_by(stored.fixed_offset().to_utc()));
            }
        }

        /// The import refuses what a dish save refuses, but for the length,
        /// which it reports, and stores what a save would store, but for the
        /// trimming.
        #[test]
        fn the_import_keeps_the_rules_of_a_dish_save(
            name in "[ a-zőű]{0,3}|[a-zőű]{60,70}|[ \\t]?[A-ZÁ][a-zőű ]{1,20}",
            code in prop_oneof![0..3_u16, 3..=u16::MAX],
        ) {
            let legacy = LegacyDish { name: name.clone(), course: code, ..dish("x", 0) };
            let course = i16::try_from(code).ok().and_then(DishCourse::from_code);
            let saved = DishInput::check(&name, course);
            match legacy.import() {
                Ok((imported, exempted)) => {
                    prop_assert_eq!(&imported.name, &name);
                    prop_assert_eq!(Some(imported.course), course);
                    match (saved, exempted.first()) {
                        (Ok(saved), None) => {
                            prop_assert_eq!(saved.name(), input::trim(&name));
                            prop_assert_eq!(saved.course(), imported.course);
                        }
                        (Err(refused), Some(first)) => prop_assert_eq!(
                            refused,
                            FieldError::new(first.field, FieldRule::TooLong { max: NAME_MAX_CHARS })
                        ),
                        (saved, first) => prop_assert!(false, "{:?} {:?}", saved, first),
                    }
                }
                Err(TargetRule::Field(refused)) => {
                    prop_assert_eq!(saved, Err(refused));
                }
                Err(refused) => {
                    prop_assert_eq!(refused, TargetRule::Check { constraint: COURSE_CHECK.to_owned() });
                    prop_assert!(course.is_none());
                    prop_assert!(saved.is_err());
                }
            }
        }

        /// The positions of every day are 0 to n-1 in the order of (course,
        /// dish id), every kept link is positioned once, and the links of a
        /// dropped day are counted instead.
        #[test]
        fn positions_number_each_day_s_dishes_by_course_then_id(
            pairs in proptest::collection::btree_set((1..8_i64, 1..20_i64), 0..40),
            courses in proptest::collection::btree_map(1..20_i64, 0..4_u16, 0..20),
            dropped_days in proptest::collection::btree_set(1..8_i64, 0..3),
        ) {
            let links: Vec<LegacyDayDish> =
                pairs.iter().rev().map(|(day_id, dish_id)| link(*day_id, *dish_id)).collect();
            let positioned = day_links(&links, &courses, &dropped_days);
            let dropped = links.iter().filter(|link| dropped_days.contains(&link.day_id)).count();
            prop_assert_eq!(positioned.dropped, dropped);
            prop_assert_eq!(positioned.links.len() + dropped, links.len());
            let days: BTreeSet<i64> = links.iter().map(|link| link.day_id).collect();
            for day_id in days {
                let dish_ids = positioned.dish_ids(day_id);
                if dropped_days.contains(&day_id) {
                    prop_assert!(dish_ids.is_empty());
                    continue;
                }
                let mut expected: Vec<i64> = links
                    .iter()
                    .filter(|link| link.day_id == day_id)
                    .map(|link| link.dish_id)
                    .collect();
                expected.sort_by_key(|dish_id| {
                    (courses.get(dish_id).map_or(u32::MAX, |code| u32::from(*code)), *dish_id)
                });
                prop_assert_eq!(&dish_ids, &expected);
                let positions: Vec<i16> = positioned
                    .links
                    .iter()
                    .filter(|link| link.day_id == day_id)
                    .map(|link| link.position)
                    .collect();
                let numbered: Vec<i16> = (0..).take(positions.len()).collect();
                prop_assert_eq!(positions, numbered);
                prop_assert_eq!(positioned.dish_counts().get(&day_id).copied(), Some(dish_ids.len()));
            }
        }

        /// D7 lists exactly the days with fewer than two dishes, and the day
        /// import exempts exactly those; more than three is never D7's.
        #[test]
        fn d7_and_the_exemption_agree(counts in proptest::collection::vec(0..6_usize, 0..12)) {
            let days: Vec<LegacyDay> = (1..)
                .zip(&counts)
                .map(|(index, _)| LegacyDay {
                    id: id(index),
                    ..legacy_day("2019-09-02", "2019-08-30 08:00:00", "2019-08-30 08:00:00")
                })
                .collect();
            let by_id: BTreeMap<i64, usize> =
                (1..).zip(counts.iter().copied()).filter(|(_, count)| *count > 0).collect();
            let counted = counted_days(&days, &by_id);
            let listed: BTreeSet<Subject> =
                FewDishes.detect(&counted).into_iter().map(|instance| instance.subject).collect();
            for (day, count) in days.iter().zip(&counts) {
                let dish_ids: Vec<i64> = (1..).take(*count).collect();
                let (_, exempted) = day.import(cutoff(), dish_ids).expect("imported");
                let few = *count < MIN_DISHES;
                prop_assert_eq!(listed.contains(&Subject::CanteenDay(day.id)), few);
                prop_assert_eq!(!exempted.is_empty(), few);
                prop_assert!(few || *count <= MAX_DISHES || exempted.is_empty());
            }
        }

        /// D6 lists every date with more than one day, once, with every day
        /// on it, and proposes the day with the most dishes, the highest id
        /// among those; dropping the others leaves one day per date, and a
        /// date with one day keeps it.
        #[test]
        fn d6_leaves_one_day_per_date(
            days in proptest::collection::btree_map(
                1_u32..200,
                (0_i64..6, 0..4_usize),
                0..20,
            ),
        ) {
            let rows: Vec<CountedDay> = days
                .iter()
                .map(|(number, (offset, dishes))| CountedDay {
                    id: id(*number),
                    date: day("2021-11-24") + TimeDelta::days(*offset),
                    dishes: *dishes,
                })
                .collect();
            let instances = DuplicateDates.detect(&rows);
            let mut on_date: BTreeMap<NaiveDate, Vec<&CountedDay>> = BTreeMap::new();
            for row in &rows {
                on_date.entry(row.date).or_default().push(row);
            }
            let shared: Vec<NaiveDate> = on_date
                .iter()
                .filter(|(_, rows)| rows.len() > 1)
                .map(|(date, _)| *date)
                .collect();
            prop_assert_eq!(
                instances.iter().map(|instance| instance.subject.clone()).collect::<Vec<_>>(),
                shared.iter().map(|date| Subject::CanteenDate(*date)).collect::<Vec<_>>()
            );
            for instance in &instances {
                let Subject::CanteenDate(date) = instance.subject else {
                    unreachable!("D6 is about dates");
                };
                let mut listed: Vec<NonZeroU32> = on_date[&date].iter().map(|row| row.id).collect();
                listed.sort_unstable();
                prop_assert_eq!(&instance.rows, &listed);
                prop_assert_eq!(&instance.found, &Value::Ids(listed.clone()));
                prop_assert_eq!(
                    DuplicateDates.found(&rows, &instance.subject),
                    Some(instance.found.clone())
                );
                let proposed = instance.proposed.as_ref().expect("D6 has a default");
                let keep = proposed.resolution.keep;
                let most = on_date[&date].iter().map(|row| row.dishes).max().expect("days");
                let fullest: Vec<NonZeroU32> = on_date[&date]
                    .iter()
                    .filter(|row| row.dishes == most)
                    .map(|row| row.id)
                    .collect();
                prop_assert_eq!(Some(keep), fullest.into_iter().max());
                prop_assert_eq!(&proposed.shown, &Value::Id(keep));
                prop_assert_eq!(
                    proposed.resolution.days.iter().copied().collect::<Vec<_>>(),
                    listed
                );
            }

            // The dry run's defaults leave one day on every date.
            let mut part = DefectsPart::default();
            let decisions = DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
                .run(&DuplicateDates, &rows, &mut part)
                .expect("a dry run goes on");
            let drops = DayDrops::from(&decisions);
            let left: BTreeMap<NaiveDate, usize> = rows
                .iter()
                .filter(|row| !drops.dropped().contains(&i64::from(row.id.get())))
                .fold(BTreeMap::new(), |mut left, row| {
                    *left.entry(row.date).or_default() += 1;
                    left
                });
            prop_assert!(left.values().all(|count| *count == 1));
            prop_assert_eq!(left.len(), on_date.len());
            let resolved: BTreeSet<i64> = shared
                .iter()
                .flat_map(|date| on_date[date].iter().map(|row| i64::from(row.id.get())))
                .collect();
            prop_assert_eq!(drops.resolved(), &resolved);
            prop_assert!(drops.dropped().is_subset(drops.resolved()));
            prop_assert_eq!(drops.resolved().len() - drops.dropped().len(), shared.len());
        }

        /// The menus side by side hold exactly the dates with more than one
        /// day, each day with its positioned dishes' names, a missing dish
        /// as `None`.
        #[test]
        fn duplicate_menus_hold_each_shared_date_s_days(
            days in proptest::collection::btree_map(1_i64..30, 0_i64..5, 0..15),
            pairs in proptest::collection::btree_set((1..30_i64, 1..12_i64), 0..40),
            names in proptest::collection::btree_map(1..12_i64, "[a-zőű ]{0,8}", 0..10),
        ) {
            let legacy_days: Vec<LegacyDay> = days
                .iter()
                .map(|(number, offset)| LegacyDay {
                    id: id(u32::try_from(*number).expect("small")),
                    date: day("2021-11-24") + TimeDelta::days(*offset),
                    ..legacy_day("2021-11-24", "2021-11-20 08:00:00", "2021-11-20 08:00:00")
                })
                .collect();
            let dishes: Vec<LegacyDish> = names
                .iter()
                .map(|(number, name)| LegacyDish {
                    id: id(u32::try_from(*number).expect("small")),
                    ..dish(name, 1)
                })
                .collect();
            let links: Vec<LegacyDayDish> =
                pairs.iter().map(|(day_id, dish_id)| link(*day_id, *dish_id)).collect();
            let courses: BTreeMap<i64, u16> = names.keys().map(|dish| (*dish, 1)).collect();
            let positioned = day_links(&links, &courses, &BTreeSet::new());
            let menus = duplicate_menus(&legacy_days, &dishes, &positioned);
            let mut on_date: BTreeMap<NaiveDate, Vec<&LegacyDay>> = BTreeMap::new();
            for legacy in &legacy_days {
                on_date.entry(legacy.date).or_default().push(legacy);
            }
            for (date, on) in &on_date {
                let Some(shown) = menus.get(*date) else {
                    prop_assert_eq!(on.len(), 1);
                    continue;
                };
                prop_assert!(on.len() > 1);
                prop_assert_eq!(shown.len(), on.len());
                for menu in shown {
                    let day_id = i64::from(menu.day.get());
                    let expected: Vec<Option<String>> = positioned
                        .dish_ids(day_id)
                        .into_iter()
                        .map(|dish| names.get(&dish).cloned())
                        .collect();
                    prop_assert_eq!(&menu.dishes, &expected);
                }
                let ids: Vec<NonZeroU32> = shown.iter().map(|menu| menu.day).collect();
                let mut sorted = ids.clone();
                sorted.sort_unstable();
                prop_assert_eq!(ids, sorted);
            }
        }
    }

    #[test]
    fn v4_expects_the_rows_of_the_three_canteen_tables() {
        let at = |text| DigestValue::Instant(instant(text)).into();
        assert_eq!(
            row_by_column(&DISH_DIGESTS, dish(" Gulyásleves ", 2).expected_cells()),
            [
                ("id", DigestValue::Integer(12).into()),
                ("name", DigestValue::text(" Gulyásleves ").into()),
                ("course", DigestValue::Integer(2).into()),
                ("created_at", at("2019-08-30T06:00:00Z")),
                ("updated_at", at("2019-08-30T06:00:59Z")),
            ]
        );
        // The day's Budapest midnight; one audit value before the cut-off,
        // Budapest wall time, and one after it, UTC.
        let legacy = legacy_day("2022-01-24", "2022-01-19 10:00:00", "2023-05-02 06:15:00");
        let (imported, _) = legacy.import(cutoff(), vec![1, 2]).expect("imported");
        assert_eq!(
            row_by_column(&DAY_DIGESTS, legacy.expected_cells(&imported)),
            [
                ("id", DigestValue::Integer(307).into()),
                ("date", at("2022-01-23T23:00:00Z")),
                ("created_at", at("2022-01-19T09:00:00Z")),
                ("updated_at", at("2023-05-02T06:15:00Z")),
            ]
        );
        let link = PositionedLink {
            day_id: 307,
            dish_id: 12,
            position: 2,
        };
        assert_eq!(
            row_by_column(&DAY_DISH_DIGESTS, link.expected_cells()),
            [
                ("canteen_day_id", DigestValue::Integer(307).into()),
                ("dish_id", DigestValue::Integer(12).into()),
                ("position", DigestValue::Integer(2).into()),
            ]
        );
    }

    proptest! {
        // Every value of a canteen row is expected in its own column.
        #[test]
        fn v4_expects_every_value_of_the_canteen_in_its_column(
            name in any::<String>(),
            course in 0_u16..3,
            days in 0_i64..2000,
            seconds in 0_i64..60_000_000,
            ids in proptest::array::uniform2(any::<i64>()),
            position in 0_i16..3,
        ) {
            let row = row_by_column(&DISH_DIGESTS, dish(&name, course).expected_cells());
            prop_assert_eq!(&row[1].1, &DigestValue::Text(name).into());
            prop_assert_eq!(&row[2].1, &DigestValue::Integer(course.into()).into());

            let mut legacy = legacy_day("2019-09-02", "2022-02-01 00:00:00", "2022-02-01 00:00:00");
            legacy.date += TimeDelta::days(days);
            // From the cut-off on, so UTC: no time is skipped.
            legacy.updated_at += TimeDelta::seconds(seconds);
            let (imported, _) = legacy.import(cutoff(), vec![1, 2]).expect("imported");
            let row = row_by_column(&DAY_DIGESTS, legacy.expected_cells(&imported));
            prop_assert_eq!(&row[1].1, &DigestValue::Instant(imported.midnight).into());
            prop_assert_eq!(&row[3].1, &DigestValue::Instant(imported.updated_at).into());

            let [day_id, dish_id] = ids;
            let link = PositionedLink { day_id, dish_id, position };
            let row = row_by_column(&DAY_DISH_DIGESTS, link.expected_cells());
            for ((_, cell), value) in row.iter().zip([day_id, dish_id, position.into()]) {
                prop_assert_eq!(cell, &DigestValue::Integer(value).into());
            }
        }
    }
}
