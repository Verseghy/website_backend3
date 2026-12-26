//! The days that three of the dashboard's figures are about (ADR 0019 §6):
//! the last 30 and 90 days of the edits per user ([`EditPeriods`]), the last
//! 7 and 30 days of the most-read posts and pages ([`ReadPeriods`]), and the
//! next 14 days of the canteen coverage ([`CoverageDays`]).
//!
//! **Whole days in Budapest, today included** (ADR 0010 point 7). A period of
//! 30 days is today, as far as it has gone, and the 29 days before it, so its
//! figure grows during the day and never leaves out the hours just gone. The
//! school counts days and not hours: a period bounded by the hour of the
//! request would cut the first day in two, and the reads are stored per day
//! anyway. The days are counted on the calendar and only then turned into
//! instants, so a day of 23 or 25 hours, when the clocks change, is one day
//! like any other.
//!
//! **The canteen's days begin with today.** The canteen cooks today, and a day
//! that nobody entered can still be. Fourteen days in a row hold ten weekdays,
//! whatever day it is. A Saturday on which the school works is no weekday
//! here: nobody can tell it from a free one, as nobody can tell a school
//! holiday from a day that was forgotten.
//!
//! Every type names itself in the cache by its first or last day, so that
//! what was read just before midnight is not shown for the next day.

use std::collections::BTreeSet;

use chrono::{DateTime, Datelike, Days, NaiveDate, Utc, Weekday};

use super::{CanteenCoverage, UncoveredWeek};
use crate::domain::{
    budapest::{self, BudapestTimeError},
    read_count::Resource,
};

/// How many days the longer period of the edits per user has.
pub const EDIT_DAYS_LONG: u32 = 90;

/// How many days the shorter period of the edits per user has.
pub const EDIT_DAYS_SHORT: u32 = 30;

/// How many days the longer period of the most-read posts and pages has.
pub const READ_DAYS_LONG: u32 = 30;

/// How many days the shorter period of the most-read posts and pages has.
pub const READ_DAYS_SHORT: u32 = 7;

/// How many days the canteen coverage looks at, today included.
pub const COVERAGE_DAYS: u32 = 14;

/// A number of whole days in Budapest that end with today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastDays {
    /// The first of the days.
    first: NaiveDate,
    /// The last of them, today.
    last: NaiveDate,
    /// The midnight at which the first day begins.
    from: DateTime<Utc>,
    /// The midnight at which the last day ends.
    until: DateTime<Utc>,
}

impl LastDays {
    /// Today, at `now`, and the days before it, `count` in all.
    ///
    /// - `now`: the current instant from the caller's injected clock.
    /// - `count`: how many days there are, today included. `0` counts as `1`:
    ///   a period always holds today.
    ///
    /// # Errors
    ///
    /// The errors of [`budapest::today`] and [`budapest::date_to_midnight`]:
    /// a first day without a midnight (before 1984 only), or an instant at an
    /// end of chrono's range.
    pub fn ending_today(now: DateTime<Utc>, count: u32) -> Result<Self, BudapestTimeError> {
        let last = budapest::today(now)?;
        let out_of_range = || BudapestTimeError::OutOfRange {
            value: now.naive_utc(),
        };
        let before = Days::new(u64::from(count.saturating_sub(1)));
        let first = last.checked_sub_days(before).ok_or_else(out_of_range)?;
        let next = last.succ_opt().ok_or_else(out_of_range)?;
        Ok(Self {
            first,
            last,
            from: budapest::date_to_midnight(first)?,
            until: budapest::date_to_midnight(next)?,
        })
    }

    /// The first of the days.
    #[must_use]
    pub const fn first(self) -> NaiveDate {
        self.first
    }

    /// The last of the days, today.
    #[must_use]
    pub const fn last(self) -> NaiveDate {
        self.last
    }

    /// The first instant of the period: what happened from it on counts.
    #[must_use]
    pub const fn from(self) -> DateTime<Utc> {
        self.from
    }

    /// The first instant after the period, the midnight that ends today: what
    /// happened before it counts.
    #[must_use]
    pub const fn until(self) -> DateTime<Utc> {
        self.until
    }
}

/// The two periods of the edits per user. Both end with today, so the shorter
/// one is a part of the longer one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditPeriods {
    /// The last [`EDIT_DAYS_LONG`] days.
    pub long: LastDays,
    /// The last [`EDIT_DAYS_SHORT`] days.
    pub short: LastDays,
}

impl EditPeriods {
    /// The periods that end with today at `now`.
    ///
    /// - `now`: the current instant from the caller's injected clock.
    ///
    /// # Errors
    ///
    /// Those of [`LastDays::ending_today`].
    pub fn at(now: DateTime<Utc>) -> Result<Self, BudapestTimeError> {
        Ok(Self {
            long: LastDays::ending_today(now, EDIT_DAYS_LONG)?,
            short: LastDays::ending_today(now, EDIT_DAYS_SHORT)?,
        })
    }

    /// The cache key of the edits of these periods.
    #[must_use]
    pub fn cache_key(self) -> String {
        format!("dashboard:edits_per_user:{}", self.long.last())
    }
}

/// The two periods of the most-read posts, and of the most-read pages. Both
/// end with today, so the shorter one is a part of the longer one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadPeriods {
    /// The last [`READ_DAYS_LONG`] days.
    pub long: LastDays,
    /// The last [`READ_DAYS_SHORT`] days.
    pub short: LastDays,
}

impl ReadPeriods {
    /// The periods that end with today at `now`.
    ///
    /// - `now`: the current instant from the caller's injected clock.
    ///
    /// # Errors
    ///
    /// Those of [`LastDays::ending_today`].
    pub fn at(now: DateTime<Utc>) -> Result<Self, BudapestTimeError> {
        Ok(Self {
            long: LastDays::ending_today(now, READ_DAYS_LONG)?,
            short: LastDays::ending_today(now, READ_DAYS_SHORT)?,
        })
    }

    /// The cache key of the most-read records of these periods. The posts and
    /// the pages have a key each, because they are two sections that ask for
    /// different permissions.
    ///
    /// - `resource`: which records the figures are about.
    #[must_use]
    pub fn cache_key(self, resource: Resource) -> String {
        let section = match resource {
            Resource::Post => "most_read_posts",
            Resource::Page => "most_read_pages",
        };
        format!("dashboard:{section}:{}", self.long.last())
    }
}

/// The days that the canteen coverage looks at: today and the days after it,
/// [`COVERAGE_DAYS`] in all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoverageDays {
    /// The first of the days, today.
    first: NaiveDate,
    /// The last of them.
    last: NaiveDate,
}

impl CoverageDays {
    /// The days that begin with today at `now`.
    ///
    /// - `now`: the current instant from the caller's injected clock.
    ///
    /// # Errors
    ///
    /// The errors of [`budapest::today`], and
    /// [`BudapestTimeError::OutOfRange`] at the end of chrono's range.
    pub fn at(now: DateTime<Utc>) -> Result<Self, BudapestTimeError> {
        let first = budapest::today(now)?;
        let after = Days::new(u64::from(COVERAGE_DAYS - 1));
        let last = first
            .checked_add_days(after)
            .ok_or_else(|| BudapestTimeError::OutOfRange {
                value: now.naive_utc(),
            })?;
        Ok(Self { first, last })
    }

    /// The first of the days, today.
    #[must_use]
    pub const fn first(self) -> NaiveDate {
        self.first
    }

    /// The last of the days.
    #[must_use]
    pub const fn last(self) -> NaiveDate {
        self.last
    }

    /// The weekdays, Monday to Friday, that have no canteen day, by ISO week.
    ///
    /// - `covered`: the Budapest calendar days of the live canteen days, in
    ///   any order. A day outside these days, or on a weekend, changes
    ///   nothing.
    ///
    /// The weeks are what the week editor opens (ADR 0018 §4.2), so the ISO
    /// year stands beside the week's number: 2027-01-01 is a Friday of
    /// 2026-W53. A week without a missing day is left out.
    #[must_use]
    pub fn without(self, covered: &[NaiveDate]) -> CanteenCoverage {
        let covered: BTreeSet<NaiveDate> = covered.iter().copied().collect();
        let mut weeks: Vec<UncoveredWeek> = Vec::new();
        for day in self.first.iter_days().take_while(|day| *day <= self.last) {
            if matches!(day.weekday(), Weekday::Sat | Weekday::Sun) || covered.contains(&day) {
                continue;
            }
            let week = day.iso_week();
            match weeks.last_mut() {
                Some(open) if open.iso_year == week.year() && open.iso_week == week.week() => {
                    open.days.push(day);
                }
                _ => weeks.push(UncoveredWeek {
                    iso_year: week.year(),
                    iso_week: week.week(),
                    days: vec![day],
                }),
            }
        }
        CanteenCoverage {
            first: self.first,
            last: self.last,
            weeks,
        }
    }

    /// The cache key of these days' coverage.
    #[must_use]
    pub fn cache_key(self) -> String {
        format!("dashboard:canteen_coverage:{}", self.first)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone as _};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::canteen::week::CanteenWeek;

    /// An instant of UTC.
    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, second)
            .single()
            .expect("an instant")
    }

    /// A calendar day.
    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a day")
    }

    /// Any instant from 1990 to November 2099, whose days all begin with a
    /// midnight, and whose next fortnight has weeks that the week editor opens
    /// (ADR 0041 §2).
    fn instants() -> impl Strategy<Value = DateTime<Utc>> {
        (631_152_000_i64..4_099_000_000)
            .prop_map(|seconds| Utc.timestamp_opt(seconds, 0).single().expect("an instant"))
    }

    /// The Budapest days that the instants of `period` fall on, each as often
    /// as the walk over its hours meets a new one.
    fn days_of(period: LastDays) -> Vec<NaiveDate> {
        let mut days = Vec::new();
        let mut at = period.from();
        while at < period.until() {
            let today = budapest::today(at).expect("a day");
            if days.last() != Some(&today) {
                days.push(today);
            }
            at += TimeDelta::hours(1);
        }
        days
    }

    #[test]
    fn a_period_ends_with_today_and_has_whole_days() {
        // In winter time a day begins at 23:00 UTC of the day before.
        let now = utc(2026, 12, 26, 9, 30, 0);
        let edits = EditPeriods::at(now).expect("the periods");
        assert_eq!(edits.long.first(), day(2026, 9, 28));
        assert_eq!(edits.short.first(), day(2026, 11, 27));
        // The first of the 90 days began in summer time, at 22:00 UTC.
        assert_eq!(edits.long.from(), utc(2026, 9, 27, 22, 0, 0));
        assert_eq!(edits.short.from(), utc(2026, 11, 26, 23, 0, 0));
        let reads = ReadPeriods::at(now).expect("the periods");
        assert_eq!(reads.long.first(), day(2026, 11, 27));
        assert_eq!(reads.short.first(), day(2026, 12, 20));
        assert_eq!(reads.short.from(), utc(2026, 12, 19, 23, 0, 0));
        for period in [edits.long, edits.short, reads.long, reads.short] {
            assert_eq!(period.last(), day(2026, 12, 26));
            assert_eq!(period.until(), utc(2026, 12, 26, 23, 0, 0));
        }
    }

    #[test]
    fn today_turns_at_midnight_in_budapest() {
        // The last second of 26 December in Budapest and the first of the
        // 27th, and the same at the turn of the year and in summer time.
        for (now, today) in [
            (utc(2026, 12, 26, 22, 59, 59), day(2026, 12, 26)),
            (utc(2026, 12, 26, 23, 0, 0), day(2026, 12, 27)),
            (utc(2026, 12, 31, 22, 59, 59), day(2026, 12, 31)),
            (utc(2026, 12, 31, 23, 0, 0), day(2027, 1, 1)),
            (utc(2026, 7, 9, 21, 59, 59), day(2026, 7, 9)),
            (utc(2026, 7, 9, 22, 0, 0), day(2026, 7, 10)),
        ] {
            let edits = EditPeriods::at(now).expect("the periods");
            let reads = ReadPeriods::at(now).expect("the periods");
            let coverage = CoverageDays::at(now).expect("the days");
            for last in [edits.long, edits.short, reads.long, reads.short].map(LastDays::last) {
                assert_eq!(last, today, "{now}");
            }
            assert_eq!(coverage.first(), today, "{now}");
        }
    }

    #[test]
    fn a_period_keeps_its_number_of_days_across_both_clock_changes() {
        // The clocks went back on 25 October 2026, a day of 25 hours, and go
        // forward on 28 March 2027, one of 23.
        for (now, change) in [
            (utc(2026, 10, 28, 12, 0, 0), day(2026, 10, 25)),
            (utc(2027, 3, 30, 12, 0, 0), day(2027, 3, 28)),
        ] {
            let edits = EditPeriods::at(now).expect("the periods");
            let reads = ReadPeriods::at(now).expect("the periods");
            for (period, count) in [
                (edits.long, 90),
                (edits.short, 30),
                (reads.long, 30),
                (reads.short, 7),
            ] {
                let days = days_of(period);
                assert_eq!(days.len(), count, "{now}");
                assert_eq!(days.iter().filter(|one| **one == change).count(), 1);
            }
        }
    }

    #[test]
    fn a_period_of_no_day_is_today() {
        let now = utc(2026, 12, 26, 9, 30, 0);
        assert_eq!(
            LastDays::ending_today(now, 0),
            LastDays::ending_today(now, 1)
        );
    }

    #[test]
    fn an_instant_at_the_end_of_the_range_is_an_error() {
        for now in [DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC] {
            assert!(EditPeriods::at(now).is_err(), "{now}");
            assert!(ReadPeriods::at(now).is_err(), "{now}");
        }
        assert!(CoverageDays::at(DateTime::<Utc>::MAX_UTC).is_err());
    }

    #[test]
    fn a_cache_key_names_the_section_and_the_day() {
        let now = utc(2026, 12, 31, 23, 0, 0);
        let reads = ReadPeriods::at(now).expect("the periods");
        assert_eq!(
            [
                EditPeriods::at(now).expect("the periods").cache_key(),
                reads.cache_key(Resource::Post),
                reads.cache_key(Resource::Page),
                CoverageDays::at(now).expect("the days").cache_key(),
            ],
            [
                "dashboard:edits_per_user:2027-01-01",
                "dashboard:most_read_posts:2027-01-01",
                "dashboard:most_read_pages:2027-01-01",
                "dashboard:canteen_coverage:2027-01-01",
            ]
        );
    }

    #[test]
    fn a_weekday_without_a_canteen_day_is_missing() {
        // Saturday, 26 December 2026: the first weekday is Monday the 28th,
        // and the last of the fourteen days is Friday, 8 January.
        let days = CoverageDays::at(utc(2026, 12, 26, 9, 0, 0)).expect("the days");
        let coverage = days.without(&[
            day(2026, 12, 28),
            day(2027, 1, 5),
            // Neither a weekend's day nor one outside the days counts.
            day(2027, 1, 2),
            day(2027, 1, 11),
        ]);
        assert_eq!(coverage.first, day(2026, 12, 26));
        assert_eq!(coverage.last, day(2027, 1, 8));
        // The Friday after New Year's Eve is of the last ISO week of 2026.
        assert_eq!(
            coverage.weeks,
            [
                UncoveredWeek {
                    iso_year: 2026,
                    iso_week: 53,
                    days: vec![
                        day(2026, 12, 29),
                        day(2026, 12, 30),
                        day(2026, 12, 31),
                        day(2027, 1, 1),
                    ],
                },
                UncoveredWeek {
                    iso_year: 2027,
                    iso_week: 1,
                    days: vec![
                        day(2027, 1, 4),
                        day(2027, 1, 6),
                        day(2027, 1, 7),
                        day(2027, 1, 8),
                    ],
                },
            ]
        );
    }

    #[test]
    fn today_is_one_of_the_days_until_it_ends() {
        // Monday, 14 December 2026, at 23:59:59 in Budapest and a second
        // later.
        let monday = CoverageDays::at(utc(2026, 12, 14, 22, 59, 59)).expect("the days");
        assert_eq!(monday.without(&[]).weeks[0].days[0], day(2026, 12, 14));
        let tuesday = CoverageDays::at(utc(2026, 12, 14, 23, 0, 0)).expect("the days");
        assert_eq!(tuesday.without(&[]).weeks[0].days[0], day(2026, 12, 15));
        assert_eq!(tuesday.last(), day(2026, 12, 28));
    }

    #[test]
    fn covered_days_leave_no_week() {
        let days = CoverageDays::at(utc(2026, 12, 14, 9, 0, 0)).expect("the days");
        let every: Vec<NaiveDate> = days.first().iter_days().take(14).collect();
        assert_eq!(days.without(&every).weeks, []);
    }

    proptest! {
        #[test]
        fn a_period_has_exactly_its_days(now in instants(), count in 1_u32..=120) {
            let period = LastDays::ending_today(now, count).expect("a period");
            prop_assert!(period.from() <= now && now < period.until());
            prop_assert_eq!(period.last(), budapest::today(now).expect("today"));
            // Every day once, in a row, whatever the clocks did meanwhile.
            let expected: Vec<NaiveDate> =
                period.first().iter_days().take(count as usize).collect();
            prop_assert_eq!(expected.last(), Some(&period.last()));
            prop_assert_eq!(days_of(period), expected);
            // The bounds are the midnights, not a second off.
            let second = TimeDelta::seconds(1);
            prop_assert_eq!(budapest::today(period.from()).expect("a day"), period.first());
            prop_assert!(budapest::today(period.from() - second).expect("a day") < period.first());
            prop_assert_eq!(budapest::today(period.until() - second).expect("a day"), period.last());
            prop_assert!(budapest::today(period.until()).expect("a day") > period.last());
        }

        #[test]
        fn a_shorter_period_is_the_end_of_the_longer_one(now in instants()) {
            let edits = EditPeriods::at(now).expect("the periods");
            let reads = ReadPeriods::at(now).expect("the periods");
            for (long, short) in [(edits.long, edits.short), (reads.long, reads.short)] {
                prop_assert_eq!(long.until(), short.until());
                prop_assert!(long.from() < short.from());
            }
            prop_assert_eq!(edits.short, reads.long);
        }

        #[test]
        fn every_weekday_is_covered_or_missing_once(
            now in instants(),
            covered in proptest::collection::btree_set(0_u64..20, 0..20),
        ) {
            let days = CoverageDays::at(now).expect("the days");
            let covered: Vec<NaiveDate> =
                covered.iter().map(|after| days.first() + Days::new(*after)).collect();
            let coverage = days.without(&covered);
            let missing: Vec<NaiveDate> =
                coverage.weeks.iter().flat_map(|week| week.days.clone()).collect();
            // Fourteen days hold ten weekdays, and each is missing exactly
            // when no canteen day covers it.
            let weekdays: Vec<NaiveDate> = days
                .first()
                .iter_days()
                .take(COVERAGE_DAYS as usize)
                .filter(|one| one.weekday().number_from_monday() <= 5)
                .collect();
            prop_assert_eq!(weekdays.len(), 10);
            let expected: Vec<NaiveDate> =
                weekdays.into_iter().filter(|one| !covered.contains(one)).collect();
            prop_assert_eq!(missing, expected);
            // Each week is the one that the week editor opens, and stands
            // there once and never empty.
            for week in &coverage.weeks {
                prop_assert!(!week.days.is_empty());
                let opened = CanteenWeek::new(week.iso_year, week.iso_week).expect("a week");
                for one in &week.days {
                    prop_assert!(opened.weekdays().contains(one));
                }
            }
            let mut weeks: Vec<(i32, u32)> =
                coverage.weeks.iter().map(|week| (week.iso_year, week.iso_week)).collect();
            weeks.dedup();
            prop_assert_eq!(weeks.len(), coverage.weeks.len());
        }
    }
}
