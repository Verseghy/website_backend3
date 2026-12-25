//! V11, the times (docs/design/data-migration.md §10), the pure part: every
//! stored time of a table, read back after the rows are written, gives back
//! the value of the legacy row.
//!
//! Why a check of its own: V4 compares a transformed column with the
//! transform's output, so a conversion that is wrong in the transform itself
//! (a wrong offset, a lost second) passes V4. V11 compares the stored
//! instants with the source instead, from the other side: an event's start
//! and end ([`SourceTime::BudapestWall`]) must convert back to the legacy
//! Europe/Budapest wall time to the second through the one conversion module
//! (ADR 0010 point 5), which is what both APIs send, and an instant that
//! the legacy row holds in UTC ([`SourceTime::Instant`]) must be stored as
//! that instant. The import writes rows that the database could round or
//! shift (a fraction of a second, a session time zone), and only a read-back
//! shows that it did not.
//!
//! Every table with a time of the legacy row is checked: the events' start,
//! end and audit instants; the dishes' audit instants; each canteen day's
//! date, a Budapest midnight, and its audit values, which the run's
//! `canteen_audit_local_before` reads as Budapest wall time or as UTC (§5.2);
//! the pages' audit instants; those of the menu items and of the accounts,
//! whose NULLs become the run's `snapshot_at`; and each post's audit instants
//! and its date, the Budapest midnight of the legacy day or of the day that
//! D1 and D5 give (`super::post_dates::SignedDates`), or none. The labels, the
//! authors and the colleagues have no legacy time: both their instants are
//! `snapshot_at`, which V4 compares.
//!
//! A column may hold NULL on purpose: a draft without a date. The legacy side
//! is then `None`, which only a stored NULL gives back.
//!
//! The table writer (`tasks::import_mysql::writer`) reads the written rows
//! back once for V4 and V11 and calls [`verify_times`], which fails the run
//! at once, like V1 to V4, naming the table, the columns and the first rows that differ. No
//! message shows a value: only table and column names and ids (§11.3).

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDateTime, Utc};

use super::tables::CheckOutcome;
use crate::domain::budapest;

/// How many ids a failed check names per column; the rest are counted.
const SHOWN_IDS: usize = 10;

/// A legacy time value, as V11 compares a stored instant with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceTime {
    /// A Europe/Budapest wall time, such as `events_data.date_from`: the
    /// stored instant, converted back to Budapest, must be this wall time to
    /// the second.
    BudapestWall(NaiveDateTime),
    /// A UTC instant, such as a `DATETIME` that Laravel wrote in UTC: the
    /// stored instant must be it.
    Instant(DateTime<Utc>),
}

impl SourceTime {
    /// Whether `stored`, read back from the table, gives back this value.
    ///
    /// - `stored`: the instant that the column holds.
    #[must_use]
    pub fn is_given_back_by(self, stored: DateTime<Utc>) -> bool {
        match self {
            // `instant_to_wall` keeps a fraction of a second, so a stored
            // fraction differs from a legacy wall time, which has none.
            Self::BudapestWall(wall) => budapest::instant_to_wall(stored) == Ok(wall),
            Self::Instant(instant) => stored == instant,
        }
    }
}

/// The source's side of V11 for one table: per row, the legacy value of each
/// compared column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedTimes {
    columns: &'static [&'static str],
    rows: BTreeMap<i64, Vec<Option<SourceTime>>>,
}

/// The column count of a row differs from the compared columns: a mistake of
/// the step, never of the data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the V11 values of id {id} have {found} columns, but the check compares {expected}: the step \
     must give one value per compared column"
)]
pub struct ColumnCountMismatch {
    /// The row.
    pub id: i64,
    /// How many columns the check compares.
    pub expected: usize,
    /// How many values the row has.
    pub found: usize,
}

impl ExpectedTimes {
    /// No row yet, for the columns `columns`.
    ///
    /// - `columns`: the compared columns, in the order of each row's values.
    #[must_use]
    pub const fn new(columns: &'static [&'static str]) -> Self {
        Self {
            columns,
            rows: BTreeMap::new(),
        }
    }

    /// Adds the legacy values of row `id`, which replace any it had.
    ///
    /// - `id`: the row's id, which the target row keeps.
    /// - `values`: one value per compared column, in their order: a
    ///   [`SourceTime`], or `None` for a column that must be NULL.
    ///
    /// # Errors
    ///
    /// [`ColumnCountMismatch`] when `values` has another length than the
    /// columns.
    pub fn insert<T: Into<Option<SourceTime>>>(
        &mut self,
        id: i64,
        values: impl IntoIterator<Item = T>,
    ) -> Result<(), ColumnCountMismatch> {
        let values: Vec<Option<SourceTime>> = values.into_iter().map(Into::into).collect();
        if values.len() != self.columns.len() {
            return Err(ColumnCountMismatch {
                id,
                expected: self.columns.len(),
                found: values.len(),
            });
        }
        self.rows.insert(id, values);
        Ok(())
    }

    /// Keeps only the rows whose id `keep` accepts: the writer drops those
    /// that a dry run left out.
    ///
    /// - `keep`: whether row `id` stays.
    pub fn retain(&mut self, mut keep: impl FnMut(i64) -> bool) {
        self.rows.retain(|id, _| keep(*id));
    }

    /// The compared columns.
    #[must_use]
    pub const fn columns(&self) -> &'static [&'static str] {
        self.columns
    }
}

/// The target's side of V11: per row read back, the instant of each compared
/// column, `None` for a NULL, in the order of [`ExpectedTimes::columns`].
pub type FoundTimes = BTreeMap<i64, Vec<Option<DateTime<Utc>>>>;

/// Whether `stored`, the value of a column read back, gives back the legacy
/// one: a stored instant does so by [`SourceTime::is_given_back_by`], and a
/// NULL is given back by a NULL alone.
fn gives_back(value: Option<SourceTime>, stored: Option<DateTime<Utc>>) -> bool {
    match (value, stored) {
        (Some(value), Some(stored)) => value.is_given_back_by(stored),
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// V11 failed for a table: the message names the table, each column whose
/// stored values do not give back the source's with its first ids, and the
/// rows that one side has and the other lacks, never a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing to import: V11 failed for `{table}`: {} (data-migration.md §10)", .lines.join("; "))]
pub struct TimesFailure {
    /// The table.
    pub table: &'static str,
    /// One sentence per differing column or missing row set.
    pub lines: Vec<String>,
}

/// Runs V11 on one table: every row of `expected` must be read back, and
/// each of its compared columns must give back the legacy value
/// ([`SourceTime::is_given_back_by`]).
///
/// - `table`: the target table, for the message.
/// - `expected`: the legacy values of the written rows.
/// - `found`: the instants read back from the table, by id.
///
/// The writer reads every row of a table that was empty before the import,
/// so a row read back that the step did not write fails the check too. A
/// row read back with more or fewer values than the compared columns is a
/// mistake of the step's read-back, not of the data: it fails the check
/// under a line of its own, and its values are not compared, because their
/// columns are not known.
///
/// # Errors
///
/// [`TimesFailure`] when a value is not given back, when a row is missing
/// on either side, or when a row read back has another number of values
/// than the compared columns.
pub fn verify_times(
    table: &'static str,
    expected: &ExpectedTimes,
    found: &FoundTimes,
) -> Result<CheckOutcome, TimesFailure> {
    let columns = expected.columns.len();
    let mut differing: Vec<BTreeSet<i64>> = vec![BTreeSet::new(); columns];
    let mut missing = BTreeSet::new();
    let mut miscounted = BTreeSet::new();
    for (id, values) in &expected.rows {
        let Some(stored) = found.get(id) else {
            missing.insert(*id);
            continue;
        };
        if stored.len() != columns {
            miscounted.insert(*id);
            continue;
        }
        // `insert` holds every expected row to the column count, so both
        // sides have one value per column here.
        for (index, (value, stored)) in values.iter().zip(stored).enumerate() {
            if !gives_back(*value, *stored) {
                differing[index].insert(*id);
            }
        }
    }
    let unexpected: BTreeSet<i64> = found
        .keys()
        .filter(|id| !expected.rows.contains_key(id))
        .copied()
        .collect();

    let mut lines: Vec<String> = expected
        .columns
        .iter()
        .zip(&differing)
        .filter(|(_, ids)| !ids.is_empty())
        .map(|(column, ids)| {
            format!(
                "`{column}` does not give back the legacy value in {}",
                id_list(ids)
            )
        })
        .collect();
    if !miscounted.is_empty() {
        lines.push(format!(
            "rows read back with another number of values than the {columns} compared columns \
             (a mistake of the step): {}",
            id_list(&miscounted)
        ));
    }
    if !missing.is_empty() {
        lines.push(format!("rows not read back: {}", id_list(&missing)));
    }
    if !unexpected.is_empty() {
        lines.push(format!(
            "rows read back that the step did not write: {}",
            id_list(&unexpected)
        ));
    }
    if lines.is_empty() {
        Ok(CheckOutcome::Passed)
    } else {
        Err(TimesFailure { table, lines })
    }
}

/// `id 3, id 7`, the first [`SHOWN_IDS`] of `ids` and a count of the rest.
fn id_list(ids: &BTreeSet<i64>) -> String {
    let shown: Vec<String> = ids
        .iter()
        .take(SHOWN_IDS)
        .map(|id| format!("id {id}"))
        .collect();
    match ids.len().saturating_sub(SHOWN_IDS) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, TimeDelta};
    use proptest::prelude::*;

    use super::*;

    const COLUMNS: [&str; 2] = ["starts_at", "created_at"];

    fn wall(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a test wall time")
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("a test instant")
    }

    /// The columns of a row as read back, none of them NULL.
    fn read(texts: &[&str]) -> Vec<Option<DateTime<Utc>>> {
        texts.iter().map(|text| Some(instant(text))).collect()
    }

    /// The expected values of rows 1 and 2: a summer evening and a winter
    /// one, each with its creation instant.
    fn expected() -> ExpectedTimes {
        let mut expected = ExpectedTimes::new(&COLUMNS);
        for (id, wall_time, created) in [
            (1, "2019-07-01 23:30:00", "2019-06-01T10:00:00Z"),
            (2, "2019-12-01 23:30:07", "2019-11-01T10:00:00Z"),
        ] {
            expected
                .insert(
                    id,
                    vec![
                        SourceTime::BudapestWall(wall(wall_time)),
                        SourceTime::Instant(instant(created)),
                    ],
                )
                .expect("two values");
        }
        expected
    }

    /// The instants that rows 1 and 2 of [`expected`] store.
    fn stored() -> FoundTimes {
        FoundTimes::from([
            (1, read(&["2019-07-01T21:30:00Z", "2019-06-01T10:00:00Z"])),
            (2, read(&["2019-12-01T22:30:07Z", "2019-11-01T10:00:00Z"])),
        ])
    }

    #[test]
    fn stored_instants_that_give_back_the_legacy_values_pass() {
        assert_eq!(
            verify_times("events", &expected(), &stored()),
            Ok(CheckOutcome::Passed)
        );
        // Nothing to compare passes too: an empty table.
        assert_eq!(
            verify_times("events", &ExpectedTimes::new(&COLUMNS), &FoundTimes::new()),
            Ok(CheckOutcome::Passed)
        );
    }

    #[test]
    fn a_wall_time_is_compared_in_budapest_to_the_second() {
        let summer = SourceTime::BudapestWall(wall("2019-07-01 23:30:00"));
        assert!(summer.is_given_back_by(instant("2019-07-01T21:30:00Z")));
        // An hour off, as a UTC or a winter-time reading would be.
        assert!(!summer.is_given_back_by(instant("2019-07-01T23:30:00Z")));
        assert!(!summer.is_given_back_by(instant("2019-07-01T22:30:00Z")));
        // A second off, and a fraction that the database kept.
        assert!(!summer.is_given_back_by(instant("2019-07-01T21:30:01Z")));
        assert!(!summer.is_given_back_by(instant("2019-07-01T21:30:00.000001Z")));
        // The repeated autumn hour: both instants show the wall time.
        let repeated = SourceTime::BudapestWall(wall("2019-10-27 02:30:00"));
        assert!(repeated.is_given_back_by(instant("2019-10-27T00:30:00Z")));
        assert!(repeated.is_given_back_by(instant("2019-10-27T01:30:00Z")));

        let utc = SourceTime::Instant(instant("2019-06-01T10:00:00Z"));
        assert!(utc.is_given_back_by(instant("2019-06-01T10:00:00Z")));
        assert!(!utc.is_given_back_by(instant("2019-06-01T08:00:00Z")));
    }

    #[test]
    fn a_failure_names_each_column_and_the_rows_never_a_value() {
        let mut found = stored();
        // Row 1 stored as UTC wall time, row 2 created an hour off.
        found.insert(1, read(&["2019-07-01T23:30:00Z", "2019-06-01T10:00:00Z"]));
        found.insert(2, read(&["2019-12-01T22:30:07Z", "2019-11-01T11:00:00Z"]));
        let failure = verify_times("events", &expected(), &found).expect_err("two differ");
        assert_eq!(
            failure.to_string(),
            "refusing to import: V11 failed for `events`: `starts_at` does not give back the \
             legacy value in id 1; `created_at` does not give back the legacy value in id 2 \
             (data-migration.md §10)"
        );
        assert!(!failure.to_string().contains("2019"), "{failure}");
    }

    #[test]
    fn a_null_is_given_back_by_a_null_alone() {
        let midnight = SourceTime::BudapestWall(wall("2019-07-01 00:00:00"));
        let mut expected = ExpectedTimes::new(&COLUMNS[..1]);
        for (id, value) in [(1, Some(midnight)), (2, None)] {
            expected.insert(id, [value]).expect("one value");
        }
        let at = Some(instant("2019-06-30T22:00:00Z"));
        let found = |first, second| FoundTimes::from([(1, vec![first]), (2, vec![second])]);
        assert_eq!(
            verify_times("posts", &expected, &found(at, None)),
            Ok(CheckOutcome::Passed)
        );
        // A day that was lost, and one that came from nowhere.
        for (stored, ids) in [
            (found(None, None), "id 1"),
            (found(at, at), "id 2"),
            (found(None, at), "id 1, id 2"),
        ] {
            assert_eq!(
                verify_times("posts", &expected, &stored)
                    .expect_err("a NULL on one side")
                    .lines,
                [format!(
                    "`starts_at` does not give back the legacy value in {ids}"
                )]
            );
        }
    }

    #[test]
    fn rows_that_one_side_lacks_fail_the_check() {
        let mut found = stored();
        found.remove(&2);
        found.insert(9, read(&["2019-01-01T00:00:00Z"; 2]));
        assert_eq!(
            verify_times("events", &expected(), &found)
                .expect_err("missing rows")
                .lines,
            [
                "rows not read back: id 2",
                "rows read back that the step did not write: id 9",
            ]
        );
    }

    #[test]
    fn a_row_read_back_with_a_value_too_few_or_too_many_fails_the_check() {
        let mut found = stored();
        // Row 1 a value short, row 2 with its two right values and one more:
        // neither is compared column by column.
        found.insert(1, read(&["2019-07-01T21:30:00Z"]));
        found
            .get_mut(&2)
            .expect("row 2")
            .push(Some(instant("2019-11-01T10:00:00Z")));
        assert_eq!(
            verify_times("events", &expected(), &found)
                .expect_err("miscounted rows")
                .lines,
            [
                "rows read back with another number of values than the 2 compared columns (a \
                 mistake of the step): id 1, id 2"
            ]
        );
    }

    #[test]
    fn a_failure_shows_the_first_ten_ids_and_counts_the_rest() {
        let mut expected = ExpectedTimes::new(&COLUMNS[..1]);
        let mut found = FoundTimes::new();
        let source = instant("2019-06-01T10:00:00Z");
        for id in 1..=12 {
            expected
                .insert(id, vec![SourceTime::Instant(source)])
                .expect("one value");
            found.insert(id, vec![Some(source + TimeDelta::seconds(1))]);
        }
        assert_eq!(
            verify_times("events", &expected, &found)
                .expect_err("all differ")
                .lines,
            [
                "`starts_at` does not give back the legacy value in id 1, id 2, id 3, id 4, id 5, \
              id 6, id 7, id 8, id 9, id 10 and 2 more"
            ]
        );
    }

    #[test]
    fn rows_left_out_are_not_expected_and_a_wrong_count_is_refused() {
        let mut expected = expected();
        expected.retain(|id| id != 2);
        let mut found = stored();
        found.remove(&2);
        assert_eq!(
            verify_times("events", &expected, &found),
            Ok(CheckOutcome::Passed)
        );
        assert_eq!(expected.columns(), COLUMNS);
        assert_eq!(
            expected.insert(
                3,
                vec![SourceTime::Instant(instant("2019-06-01T10:00:00Z"))]
            ),
            Err(ColumnCountMismatch {
                id: 3,
                expected: 2,
                found: 1
            })
        );
    }

    /// A wall time from 2018 to 2030 that exists in Budapest, with the
    /// instant that stores it, and a UTC instant of the same years.
    fn row_values() -> impl Strategy<Value = (NaiveDateTime, DateTime<Utc>, DateTime<Utc>)> {
        (0..4000_i64, 0..86_400_i64, 1_514_764_800..1_924_991_999_i64).prop_filter_map(
            "a wall time that exists",
            |(day, seconds, created)| {
                let wall = NaiveDate::from_ymd_opt(2018, 1, 1)?
                    .checked_add_signed(TimeDelta::days(day))?
                    .and_hms_opt(0, 0, 0)?
                    + TimeDelta::seconds(seconds);
                let stored = budapest::wall_to_instant(wall).ok()?;
                Some((wall, stored, DateTime::from_timestamp(created, 0)?))
            },
        )
    }

    proptest! {
        /// V11 passes exactly when every written row is read back, with
        /// nothing more, and each of its stored instants gives back the
        /// legacy value; otherwise each line names exactly the ids at fault,
        /// the shifted column's included, and no line shows a value. A row
        /// that `retain` leaves out is neither expected nor read.
        #[test]
        fn the_check_passes_exactly_when_every_row_gives_back_its_values(
            rows in proptest::collection::btree_map(1_i64..60, row_values(), 0..12),
            // A column of a row moved by less than an hour, so that no clock
            // change can bring the wall time back.
            shifted in proptest::option::of((1_i64..60, 0..2_usize, 1..3_600_i64)),
            missing in proptest::option::of(1_i64..60),
            extra in proptest::option::of(60_i64..80),
            left_out in proptest::option::of(1_i64..60),
        ) {
            let mut expected = ExpectedTimes::new(&COLUMNS);
            let mut found = FoundTimes::new();
            for (id, (wall, stored, created)) in &rows {
                expected
                    .insert(
                        *id,
                        vec![SourceTime::BudapestWall(*wall), SourceTime::Instant(*created)],
                    )
                    .expect("two values");
                found.insert(*id, vec![Some(*stored), Some(*created)]);
            }
            if let Some(id) = left_out {
                expected.retain(|kept| kept != id);
                found.remove(&id);
            }
            let present = |id: i64| rows.contains_key(&id) && left_out != Some(id);
            let shifted = shifted.filter(|(id, ..)| present(*id) && missing != Some(*id));
            if let Some((id, column, seconds)) = shifted {
                let values = found.get_mut(&id).expect("a written row");
                values[column] = values[column].map(|at| at + TimeDelta::seconds(seconds));
            }
            let missing = missing.filter(|id| present(*id));
            if let Some(id) = missing {
                found.remove(&id);
            }
            if let Some(id) = extra {
                found.insert(id, read(&["2019-01-01T00:00:00Z"; 2]));
            }

            let mut lines = Vec::new();
            if let Some((id, column, _)) = shifted {
                lines.push(format!(
                    "`{}` does not give back the legacy value in id {id}",
                    COLUMNS[column]
                ));
            }
            if let Some(id) = missing {
                lines.push(format!("rows not read back: id {id}"));
            }
            if let Some(id) = extra {
                lines.push(format!("rows read back that the step did not write: id {id}"));
            }
            match verify_times("events", &expected, &found) {
                Ok(outcome) => {
                    prop_assert_eq!(outcome, CheckOutcome::Passed);
                    prop_assert!(lines.is_empty(), "passed despite {:?}", lines);
                }
                Err(failure) => {
                    prop_assert_eq!(&failure.lines, &lines);
                    let message = failure.to_string();
                    for (wall, stored, created) in rows.values() {
                        for value in [
                            wall.date().to_string(),
                            stored.date_naive().to_string(),
                            created.date_naive().to_string(),
                        ] {
                            prop_assert!(!message.contains(&value), "{}", message);
                        }
                    }
                }
            }
        }

        /// Every existing wall time, stored as its instant, passes; the same
        /// instant moved by any whole number of seconds up to a day fails,
        /// except where the autumn change shows the moved instant with the
        /// same wall time (exactly an hour later in the repeated hour).
        #[test]
        fn only_the_converted_instant_gives_back_a_wall_time(
            day in 0..4000_i64,
            seconds in 0..86_400_i64,
            shift in -86_400..=86_400_i64,
        ) {
            let wall = NaiveDate::from_ymd_opt(2018, 1, 1)
                .and_then(|first| first.checked_add_signed(TimeDelta::days(day)))
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .expect("a day")
                + TimeDelta::seconds(seconds);
            let Ok(stored) = budapest::wall_to_instant(wall) else {
                return Ok(());
            };
            let value = SourceTime::BudapestWall(wall);
            prop_assert!(value.is_given_back_by(stored));
            let moved = stored + TimeDelta::seconds(shift);
            let same_wall = budapest::instant_to_wall(moved) == Ok(wall);
            prop_assert_eq!(value.is_given_back_by(moved), shift == 0 || same_wall);
            prop_assert!(shift == 0 || !same_wall || shift == 3_600);
        }
    }
}
