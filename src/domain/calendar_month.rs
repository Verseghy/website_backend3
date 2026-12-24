//! The calendar months of the public API (public-api.md §2.5, §4, §7.6,
//! §7.7, §7.10; ADR 0010; parity POS-H03, PUB-06, PUB-07, EVT-05, PUB-09).
//!
//! The site's archive page lists the months that have published posts and
//! opens one of them at a time, and its calendar shows the events of one
//! month at a time. A month there is a month of the school's calendar,
//! Europe/Budapest, while a post's date is stored as an instant, the Budapest
//! midnight of its day (ADR 0010 point 2), and so are an event's start and
//! end (point 1). This module holds the month and what connects it with those
//! instants, so that no query and no handler works out a month by itself:
//!
//! - [`CalendarMonth`] is one month of the years 1 to 9999, the years that a
//!   public path may name (DEC-13), built from its two numbers
//!   ([`CalendarMonth::new`]) or from a day of it
//!   ([`CalendarMonth::containing`]).
//! - [`CalendarMonth::bounds`] gives the month as a half-open range of
//!   instants, from the Budapest midnight of its first day to that of the
//!   next month's first day. A stored date lies in the month exactly when it
//!   lies in the range, so `first day of month <= date < first day of next
//!   month` (§7.7) is a comparison of the bare column with two values, which
//!   an index of the column serves.
//! - [`CalendarMonth::grid_bounds`] gives the month's calendar grid the same
//!   way: the whole weeks, Monday to Sunday, that hold a day of the month,
//!   which the site's calendar draws as its rows (§7.10). It runs from the
//!   Budapest midnight of the first Monday of [`CalendarMonth::grid_days`] to
//!   that of the Monday after the last Sunday, so that the events of that
//!   Sunday are on the grid and no spare week is (§13, row 5).
//!
//! **Why the end is the next month's first day** and not the last day: it
//! needs no table of month lengths, December rolls over into January of the
//! next year like every other month into its next one, and no instant between
//! two months belongs to neither. The grid's end is the day after its last
//! Sunday for the same reasons.
//!
//! **Every month has its bounds and its grid's.** The midnights come from
//! [`super::budapest::date_to_midnight`], the one conversion of a day to its
//! instant (ADR 0010 point 5). That function refuses the few days on which
//! the clocks skipped 00:00 (1954-05-23 and four from 1980 to 1983), and none
//! of them is the first of a month or a Monday: each was a Sunday. On the two
//! firsts whose midnight came twice, 1916-10-01 and 1945-11-01, it takes the
//! earlier one, where the day starts; no Monday's midnight came twice. The
//! end of December 9999 is the first day of the year 10000, and its grid's
//! end the third; the grid of January of the year 1 starts on that month's
//! first day, a Monday, whose midnight is still the year 1 BC in UTC. chrono
//! holds all of these, and PostgreSQL's `timestamptz` too. A test walks every
//! month of the 9999 years, so "no year in 1 to 9999 and no month in 1 to 12
//! errors" (§16.1).
//!
//! **Months after 2099** are months like any other here. backend3 stores no
//! day after 31 December of `super::budapest::CHRONO_TZ_LAST_CHANGE_YEAR`,
//! where chrono-tz's table ends (ADR 0041 §2), so such a month holds no post,
//! and the public paths keep taking the years up to 9999 (research: DECISIONS
//! R25 (D122)). An event may be stored in such a month, because a wall time is
//! an instant and no calendar day: its times and the grid's bounds go through
//! the same table, so it is found in the month that it is shown in.

use core::ops::Range;

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, Utc, Weekday};

use super::{
    budapest::{self, BudapestTimeError},
    date_text::{FIRST_YEAR, LAST_YEAR},
};

/// The number of a year's last month, December.
pub const LAST_MONTH: u32 = 12;

/// One month of the calendar, in a year from 1 to 9999 (public-api.md §2.5).
///
/// Built only by [`Self::new`] and [`Self::containing`], so a value is always
/// such a month. Ordered by time, so the newest month is the greatest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarMonth {
    /// The month's first day, which names it.
    first_day: NaiveDate,
}

impl CalendarMonth {
    /// The month `month` of `year`, or `None` for a year outside 1 to 9999
    /// or a month outside 1 to 12.
    ///
    /// - `year`: the calendar year.
    /// - `month`: the month's number, 1 for January to 12 for December.
    #[must_use]
    pub fn new(year: i32, month: u32) -> Option<Self> {
        NaiveDate::from_ymd_opt(year, month, 1).and_then(Self::containing)
    }

    /// The month that holds `day`, or `None` when its year is outside 1 to
    /// 9999.
    ///
    /// - `day`: a day of the school's calendar, for example the first day of
    ///   the month that a query grouped posts by.
    #[must_use]
    pub fn containing(day: NaiveDate) -> Option<Self> {
        (FIRST_YEAR..=LAST_YEAR)
            .contains(&day.year())
            // Every month has a first day, so this never gives `None`.
            .then(|| day.with_day(1))
            .flatten()
            .map(|first_day| Self { first_day })
    }

    /// The month's calendar year, 1 to 9999.
    #[must_use]
    pub fn year(self) -> i32 {
        self.first_day.year()
    }

    /// The month's number in its year, 1 to 12.
    #[must_use]
    pub fn month(self) -> u32 {
        self.first_day.month()
    }

    /// The month's first day.
    #[must_use]
    pub const fn first_day(self) -> NaiveDate {
        self.first_day
    }

    /// The first day of the next month, which is no day of this one: January
    /// of the next year after a December.
    ///
    /// December 9999 is followed by 10000-01-01, which chrono holds (its
    /// range reaches far beyond that year), so the sum never fails.
    #[must_use]
    pub fn next_first_day(self) -> NaiveDate {
        self.first_day + Months::new(1)
    }

    /// The month as a range of stored dates: from the Budapest midnight of
    /// its first day, included, to that of the next month's first day,
    /// excluded.
    ///
    /// The bounds are compared with stored instants and never stored, so
    /// they are converted for every year (`budapest::date_to_midnight`).
    ///
    /// # Errors
    ///
    /// The conversion's error for a first day without a midnight. No month of
    /// the years 1 to 9999 has one (the module documentation), so an error
    /// would mean that a new release of the time zone data moved a change of
    /// the clocks to the first of a month.
    pub fn bounds(self) -> Result<Range<DateTime<Utc>>, BudapestTimeError> {
        midnights(&(self.first_day..self.next_first_day()))
    }

    /// The days of the month's calendar grid (public-api.md §7.10): from the
    /// Monday on or before the first of the month, included, to the first
    /// Monday on or after the first of the next month, excluded.
    ///
    /// They are the whole weeks, Monday to Sunday, that hold a day of the
    /// month: 28, 35 or 42 days. The days before the first and after the last
    /// of the month are those of its neighbours, whose grids hold them too.
    ///
    /// The sums never fail: at most six days are taken from a first day of
    /// the years 1 to 9999 or added to one, up to 10000-01-03, far inside
    /// chrono's range.
    #[must_use]
    pub fn grid_days(self) -> Range<NaiveDate> {
        let next = self.next_first_day();
        // `days_since` counts forward from the given weekday to its own, 0 to
        // 6: 0 when the day is a Monday itself.
        let before = self.first_day.weekday().days_since(Weekday::Mon);
        let after = Weekday::Mon.days_since(next.weekday());
        self.first_day - Days::new(before.into())..next + Days::new(after.into())
    }

    /// The month's calendar grid as a range of instants (public-api.md
    /// §7.10): from the Budapest midnight of the first day of
    /// [`Self::grid_days`], included, to that of its end, excluded.
    ///
    /// An event is on the grid when it ends at or after the start and starts
    /// before the end (ADR 0010 point 8). As in [`Self::bounds`], the
    /// bounds are compared with stored instants and never stored, so they are
    /// converted for every year.
    ///
    /// # Errors
    ///
    /// The conversion's error for a Monday without a midnight. No month of
    /// the years 1 to 9999 has one at an end of its grid (the module
    /// documentation), so an error would mean that a new release of the time
    /// zone data moved a change of the clocks to a Monday's midnight.
    pub fn grid_bounds(self) -> Result<Range<DateTime<Utc>>, BudapestTimeError> {
        midnights(&self.grid_days())
    }
}

/// A half-open range of calendar days as the range of instants between their
/// Budapest midnights.
///
/// - `days`: the first day, and the day after the last one.
///
/// # Errors
///
/// The error of `budapest::date_to_midnight` for an end without a midnight.
fn midnights(days: &Range<NaiveDate>) -> Result<Range<DateTime<Utc>>, BudapestTimeError> {
    let start = budapest::date_to_midnight(days.start)?;
    let end = budapest::date_to_midnight(days.end)?;
    Ok(start..end)
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveTime, TimeDelta};
    use proptest::prelude::*;

    use super::*;

    /// The month `month` of `year`.
    fn month_of(year: i32, month: u32) -> CalendarMonth {
        CalendarMonth::new(year, month).unwrap_or_else(|| panic!("{year}-{month}"))
    }

    /// The day `text`, `YYYY-MM-DD`.
    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a day")
    }

    /// The instant `text`, RFC 3339.
    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().expect("an instant")
    }

    #[test]
    fn a_month_is_one_of_twelve_in_a_year_from_1_to_9999() {
        for (year, month) in [(1, 1), (1, 12), (2026, 1), (2026, 10), (9999, 12)] {
            let built = month_of(year, month);
            assert_eq!((built.year(), built.month()), (year, month));
            assert_eq!(
                built.first_day(),
                NaiveDate::from_ymd_opt(year, month, 1).expect("a day")
            );
        }
        for (year, month) in [
            (0, 1),
            (-1, 12),
            (10_000, 1),
            (i32::MIN, 1),
            (i32::MAX, 1),
            (2026, 0),
            (2026, 13),
            (2026, u32::MAX),
        ] {
            assert_eq!(CalendarMonth::new(year, month), None, "{year}-{month}");
        }
        assert_eq!(LAST_MONTH, 12);
    }

    #[test]
    fn a_month_holds_each_of_its_days() {
        for (text, year, month) in [
            ("2025-12-31", 2025, 12),
            ("2026-01-01", 2026, 1),
            ("2026-01-31", 2026, 1),
            ("2026-02-01", 2026, 2),
            // The leap day.
            ("2024-02-29", 2024, 2),
            ("0001-01-01", 1, 1),
            ("9999-12-31", 9999, 12),
        ] {
            assert_eq!(
                CalendarMonth::containing(day(text)),
                Some(month_of(year, month)),
                "{text}"
            );
        }
        // Years that no public path names: 1 BC, chrono's year 0, and 10000.
        let before = day("0001-01-01") - Days::new(1);
        let after = day("9999-12-31") + Days::new(1);
        assert_eq!(CalendarMonth::containing(before), None);
        assert_eq!(CalendarMonth::containing(after), None);
        assert_eq!(CalendarMonth::containing(NaiveDate::MIN), None);
        assert_eq!(CalendarMonth::containing(NaiveDate::MAX), None);
    }

    #[test]
    fn months_are_ordered_by_time_across_years() {
        let mut months = [
            month_of(2026, 1),
            month_of(2025, 12),
            month_of(2026, 10),
            month_of(2025, 2),
        ];
        months.sort_unstable();
        assert_eq!(
            months.map(|month| (month.year(), month.month())),
            [(2025, 2), (2025, 12), (2026, 1), (2026, 10)]
        );
    }

    #[test]
    fn december_rolls_over_into_january_of_the_next_year() {
        // public-api.md §7.7.
        assert_eq!(month_of(2025, 12).next_first_day(), day("2026-01-01"));
        assert_eq!(month_of(2026, 1).next_first_day(), day("2026-02-01"));
        assert_eq!(month_of(2024, 2).next_first_day(), day("2024-03-01"));
        // The first day of the year 10000 has no four-digit text.
        let last = month_of(9999, 12).next_first_day();
        assert_eq!((last.year(), last.month(), last.day()), (10_000, 1, 1));
    }

    #[test]
    fn the_bounds_are_the_budapest_midnights_of_two_firsts() {
        for (year, month, start, end) in [
            // Winter time: midnight is 23:00 UTC of the day before.
            (2025, 12, "2025-11-30T23:00:00Z", "2025-12-31T23:00:00Z"),
            (2026, 1, "2025-12-31T23:00:00Z", "2026-01-31T23:00:00Z"),
            // Summer time: 22:00 UTC of the day before.
            (2026, 7, "2026-06-30T22:00:00Z", "2026-07-31T22:00:00Z"),
            // The clocks change inside these two months, on 2026-03-29 and
            // 2026-10-25: one bound in winter time, one in summer time.
            (2026, 3, "2026-02-28T23:00:00Z", "2026-03-31T22:00:00Z"),
            (2026, 10, "2026-09-30T22:00:00Z", "2026-10-31T23:00:00Z"),
            // The months around the two firsts whose midnight came twice: the
            // day starts at the earlier one, still in summer time, and is
            // the end of one month and the start of the next.
            (1916, 9, "1916-08-31T22:00:00Z", "1916-09-30T22:00:00Z"),
            (1916, 10, "1916-09-30T22:00:00Z", "1916-10-31T23:00:00Z"),
            (1945, 10, "1945-09-30T22:00:00Z", "1945-10-31T22:00:00Z"),
            (1945, 11, "1945-10-31T22:00:00Z", "1945-11-30T23:00:00Z"),
            // The months with a day whose midnight the clocks skipped.
            (1954, 5, "1954-04-30T23:00:00Z", "1954-05-31T22:00:00Z"),
            (1981, 3, "1981-02-28T23:00:00Z", "1981-03-31T22:00:00Z"),
        ] {
            assert_eq!(
                month_of(year, month).bounds(),
                Ok(utc(start)..utc(end)),
                "{year}-{month}"
            );
        }
    }

    #[test]
    fn every_month_of_the_years_1_to_9999_has_bounds_that_meet_the_next_ones() {
        // public-api.md §16.1: "no year in 1 to 9999 and no month in 1 to 12
        // errors", for every one of them rather than for a sample.
        let mut previous_end = None;
        for year in FIRST_YEAR..=LAST_YEAR {
            for month in 1..=LAST_MONTH {
                let bounds = month_of(year, month)
                    .bounds()
                    .unwrap_or_else(|error| panic!("{year}-{month}: {error}"));
                assert!(bounds.start < bounds.end, "{year}-{month}");
                // No gap and no overlap: a stored date is in one month.
                if let Some(end) = previous_end {
                    assert_eq!(bounds.start, end, "{year}-{month}");
                }
                previous_end = Some(bounds.end);
            }
        }
    }

    /// The first day of the grid of `year`-`month` and the day after its last,
    /// as text.
    fn grid_of(year: i32, month: u32) -> (String, String) {
        let days = month_of(year, month).grid_days();
        (days.start.to_string(), days.end.to_string())
    }

    #[test]
    fn a_grid_is_the_whole_weeks_that_hold_a_day_of_the_month() {
        for (year, month, start, end) in [
            // The table of public-api.md §7.10: a month that starts on a
            // Tuesday, one that ends on a Sunday, and one of exactly four
            // weeks, which needs no day of its neighbours.
            (2026, 9, "2026-08-31", "2026-10-05"),
            (2026, 5, "2026-04-27", "2026-06-01"),
            (2027, 2, "2027-02-01", "2027-03-01"),
            // Six weeks: 31 days that start on a Sunday.
            (2026, 3, "2026-02-23", "2026-04-06"),
            // Over the end of a year, at each side.
            (2026, 1, "2025-12-29", "2026-02-02"),
            (2026, 12, "2026-11-30", "2027-01-04"),
            // A leap day.
            (2024, 2, "2024-01-29", "2024-03-04"),
            // The first month starts on a Monday, so no grid needs a day
            // before the year 1; the last one ends in the year 10000, which
            // chrono writes with a sign.
            (1, 1, "0001-01-01", "0001-02-05"),
            (9999, 12, "9999-11-29", "+10000-01-03"),
        ] {
            assert_eq!(
                grid_of(year, month),
                (start.to_owned(), end.to_owned()),
                "{year}-{month}"
            );
        }
    }

    #[test]
    fn the_grid_s_bounds_are_the_budapest_midnights_of_two_mondays() {
        for (year, month, start, end) in [
            // Summer time at both ends, 22:00 UTC of the day before.
            (2026, 9, "2026-08-30T22:00:00Z", "2026-10-04T22:00:00Z"),
            (2026, 5, "2026-04-26T22:00:00Z", "2026-05-31T22:00:00Z"),
            // Winter time at both ends, 23:00 UTC.
            (2027, 2, "2027-01-31T23:00:00Z", "2027-02-28T23:00:00Z"),
            // The clocks change inside: five weeks and an hour in October,
            // and six weeks less an hour in March.
            (2026, 10, "2026-09-27T22:00:00Z", "2026-11-01T23:00:00Z"),
            (2026, 3, "2026-02-22T23:00:00Z", "2026-04-05T22:00:00Z"),
            // The Sundays whose midnight the clocks skipped or gave twice
            // are inside a grid, never at its end: 1980-04-06, 1980-09-28.
            (1980, 4, "1980-03-30T23:00:00Z", "1980-05-04T22:00:00Z"),
            (1980, 9, "1980-08-31T22:00:00Z", "1980-10-05T23:00:00Z"),
            // Before 1890 Budapest kept its local mean time, 1:16:20 ahead
            // of UTC: the first grid starts in the year 1 BC in UTC.
            (1, 1, "0000-12-31T22:43:40Z", "0001-02-04T22:43:40Z"),
            (9999, 12, "9999-11-28T23:00:00Z", "+10000-01-02T23:00:00Z"),
        ] {
            assert_eq!(
                month_of(year, month).grid_bounds(),
                Ok(utc(start)..utc(end)),
                "{year}-{month}"
            );
        }
    }

    #[test]
    fn every_month_of_the_years_1_to_9999_has_a_grid_from_one_monday_to_another() {
        // public-api.md §16.1, for every month rather than for a sample: "no
        // year in 1 to 9999 and no month in 1 to 12 errors" and "the grid
        // always starts on a Monday at local midnight and covers the whole
        // month".
        let hour = TimeDelta::hours(1);
        let mut previous_end: Option<NaiveDate> = None;
        for year in FIRST_YEAR..=LAST_YEAR {
            for number in 1..=LAST_MONTH {
                let month = month_of(year, number);
                let days = month.grid_days();
                assert!(
                    [28, 35, 42].contains(&(days.end - days.start).num_days()),
                    "{year}-{number}: {days:?}"
                );
                let grid = month
                    .grid_bounds()
                    .unwrap_or_else(|error| panic!("{year}-{number}: {error}"));
                for (instant, monday) in [(grid.start, days.start), (grid.end, days.end)] {
                    let wall = budapest::instant_to_wall(instant).expect("a wall time");
                    assert_eq!(wall, monday.and_time(NaiveTime::MIN), "{year}-{number}");
                    assert_eq!(monday.weekday(), Weekday::Mon, "{year}-{number}");
                    // No such midnight came twice, so an event at 00:00 of the
                    // day is on one side of the bound, whichever 00:00 it is.
                    let later = budapest::instant_to_wall(instant + hour).expect("a wall time");
                    assert_ne!(later, wall, "{year}-{number}");
                }
                let bounds = month.bounds().expect("bounds");
                assert!(
                    grid.start <= bounds.start && bounds.end <= grid.end,
                    "{year}-{number}"
                );
                // Two neighbouring grids meet, or share the one week that
                // holds days of both months: no day lies between them.
                if let Some(end) = previous_end {
                    assert!(
                        [0, 7].contains(&(end - days.start).num_days()),
                        "{year}-{number}: {days:?} after {end}"
                    );
                }
                previous_end = Some(days.end);
            }
        }
    }

    proptest! {
        #[test]
        fn a_grid_starts_on_a_monday_at_midnight_and_covers_its_month(
            year in 1_i32..=9999,
            month in 1_u32..=12,
        ) {
            // public-api.md §16.1.
            let month = month_of(year, month);
            let days = month.grid_days();
            prop_assert_eq!(days.start.weekday(), Weekday::Mon);
            prop_assert_eq!(days.end.weekday(), Weekday::Mon);
            // It holds the first and the last day of the month, and less
            // than a week before the one and after the other.
            let week = TimeDelta::days(7);
            prop_assert!(days.start <= month.first_day());
            prop_assert!(month.first_day() - days.start < week);
            prop_assert!(month.next_first_day() <= days.end);
            prop_assert!(days.end - month.next_first_day() < week);
            let grid = month.grid_bounds();
            prop_assert_eq!(
                grid,
                Ok(budapest::date_to_midnight(days.start).expect("a midnight")
                    ..budapest::date_to_midnight(days.end).expect("a midnight"))
            );
        }

        #[test]
        fn every_day_is_on_the_grid_of_its_own_month_and_of_no_month_two_away(
            // 0001-01-01 to 9999-12-31, as days since the first.
            offset in 0_u64..3_652_059,
        ) {
            let day = day("0001-01-01") + Days::new(offset);
            let own = CalendarMonth::containing(day).expect("a year from 1 to 9999");
            prop_assert!(own.grid_days().contains(&day));
            // A day of the grid that is not the month's is a neighbour's.
            for (other, near) in [
                (own.first_day().checked_sub_months(Months::new(1)), true),
                (own.first_day().checked_add_months(Months::new(1)), true),
                (own.first_day().checked_sub_months(Months::new(2)), false),
                (own.first_day().checked_add_months(Months::new(2)), false),
            ] {
                let Some(other) = other.and_then(CalendarMonth::containing) else {
                    continue;
                };
                let listed = other.grid_days().contains(&day);
                if near {
                    // Exactly when the day's week holds a day of that month.
                    let monday = day - Days::new(day.weekday().days_since(Weekday::Mon).into());
                    let shares = (0..7).any(|n| {
                        CalendarMonth::containing(monday + Days::new(n)) == Some(other)
                    });
                    prop_assert_eq!(listed, shares);
                } else {
                    prop_assert!(!listed);
                }
            }
        }

        #[test]
        fn a_day_with_a_midnight_is_in_the_bounds_of_its_own_month_only(
            // 0001-01-01 to 9999-12-31, as days since the first.
            offset in 0_u64..3_652_059,
        ) {
            let day = day("0001-01-01") + Days::new(offset);
            let month = CalendarMonth::containing(day).expect("a year from 1 to 9999");
            prop_assert_eq!((month.year(), month.month()), (day.year(), day.month()));
            // The days without a midnight cannot be stored at all.
            if let Ok(midnight) = budapest::date_to_midnight(day) {
                prop_assert!(month.bounds().expect("bounds").contains(&midnight));
                for neighbour in [
                    month.first_day() - Days::new(1),
                    month.next_first_day(),
                ] {
                    if let Some(other) = CalendarMonth::containing(neighbour) {
                        prop_assert_ne!(other, month);
                        prop_assert!(!other.bounds().expect("bounds").contains(&midnight));
                    }
                }
            }
        }

        #[test]
        fn any_two_numbers_are_a_month_or_none(year in any::<i32>(), month in any::<u32>()) {
            let valid = (1..=9999).contains(&year) && (1..=12).contains(&month);
            prop_assert_eq!(CalendarMonth::new(year, month).is_some(), valid);
        }

        #[test]
        fn a_month_is_the_two_numbers_it_was_built_from(
            year in 1_i32..=9999,
            month in 1_u32..=12,
        ) {
            let built = month_of(year, month);
            prop_assert_eq!((built.year(), built.month()), (year, month));
            prop_assert_eq!(CalendarMonth::containing(built.first_day()), Some(built));
            // Its next month is the month of the day after its last one.
            let next = CalendarMonth::containing(built.next_first_day());
            let expected = if month == 12 {
                CalendarMonth::new(year + 1, 1)
            } else {
                CalendarMonth::new(year, month + 1)
            };
            prop_assert_eq!(next, expected);
        }
    }
}
