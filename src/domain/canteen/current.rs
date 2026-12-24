//! The two weeks of `GET /api/v1/canteen/current`: the ISO week that contains
//! today in Europe/Budapest and the one after it (public-api.md §7.9, DEC-9;
//! parity PUB-08; ADR 0010 point 7).
//!
//! The public canteen page shows this week and the next. The Angular site
//! worked the two out itself, from the calendar year and the ISO week number,
//! and so asked for wrong or missing weeks around every new year (§7.8's
//! table). Here the server does it once, for every client:
//!
//! - **One instant** ([`CurrentWeeks::at`]). The caller reads the app clock
//!   once per request and passes the instant, and both weeks come from it, so
//!   a request that runs over midnight never pairs one week with the wrong
//!   other.
//! - **The school's day.** Today is the Budapest day of that instant
//!   (`super::super::budapest::today`), so the answer changes at Monday 00:00
//!   in Budapest, which is Sunday 23:00 UTC in winter and 22:00 UTC in summer.
//!   On Saturday and Sunday this week is still the week that contains today.
//! - **ISO weeks.** The weeks are `super::super::v1_params::IsoWeek`s, which
//!   the week endpoint of §7.8 reads from its path, with the arithmetic of
//!   [`super::week`]: after week 52, or 53 of a long ISO year, comes week 1 of
//!   the next ISO year.
//! - **One read of both weeks** ([`CurrentWeeks::first_day`],
//!   [`CurrentWeeks::last_day`], [`CurrentWeeks::split`]). The caller reads
//!   the fourteen days in one query and this module deals them out to their
//!   weeks. Two queries could see an edit between them: a day moved from one
//!   week to the other would then be in both weeks, or in neither.

use chrono::{DateTime, NaiveDate, Utc};

use crate::domain::{
    budapest::{self, BudapestTimeError},
    v1_params::IsoWeek,
};

/// Why an instant has no two current weeks. A clock that answers such an
/// instant is a defect of the machine, never the client's: the caller reports
/// it as an internal error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CurrentWeeksError {
    /// The instant has no Budapest day.
    #[error("the current canteen weeks need today's date: {0}")]
    NoToday(#[from] BudapestTimeError),
    /// This week or the next is no week of the ISO years 1 to 9999, the ones
    /// that the public API has (public-api.md §2.5): from 9999-12-27 on, whose
    /// next week is 10000-W01, and before the year 1.
    #[error(
        "the canteen week of {today} or the one after it is outside the ISO years 1 to 9999; \
         check the server's clock"
    )]
    OutsideYears {
        /// The Budapest day of the instant.
        today: NaiveDate,
    },
}

/// A day that is in neither of the two weeks: a defect in the query that read
/// it, which asks for the days of the two weeks only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the canteen day of {date} is not in the two weeks from {first} to {last}")]
pub struct OutsideWeeks {
    /// The day's calendar day.
    pub date: NaiveDate,
    /// The Monday of the first week.
    pub first: NaiveDate,
    /// The Sunday of the second week.
    pub last: NaiveDate,
}

/// This ISO week and the next, as one instant sees them.
///
/// Built only by [`CurrentWeeks::at`], so the second week always starts the
/// day after the first one ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CurrentWeeks {
    /// The week that contains today.
    this: IsoWeek,
    /// The week after it.
    next: IsoWeek,
}

impl CurrentWeeks {
    /// The week that contains the Budapest day of `now`, and the week after
    /// it.
    ///
    /// - `now`: the instant of the app clock, read once per request
    ///   (ADR 0010 point 7).
    ///
    /// # Errors
    ///
    /// [`CurrentWeeksError::NoToday`] for an instant without a Budapest day,
    /// at the end of chrono's range or in a leap second, and
    /// [`CurrentWeeksError::OutsideYears`] when either week is outside the ISO
    /// years 1 to 9999. No instant makes it panic.
    pub fn at(now: DateTime<Utc>) -> Result<Self, CurrentWeeksError> {
        let today = budapest::today(now)?;
        IsoWeek::containing(today)
            .and_then(|this| {
                Some(Self {
                    this,
                    next: this.next()?,
                })
            })
            .ok_or(CurrentWeeksError::OutsideYears { today })
    }

    /// The first of the fourteen days: the Monday of this week.
    #[must_use]
    pub const fn first_day(self) -> NaiveDate {
        self.this.monday()
    }

    /// The last of the fourteen days: the Sunday of the next week.
    #[must_use]
    pub fn last_day(self) -> NaiveDate {
        self.next.sunday()
    }

    /// The two weeks, this one first, each with its days of `days` in the
    /// order given. A week without a day has an empty list.
    ///
    /// - `days`: the days read from [`Self::first_day`] to
    ///   [`Self::last_day`], each with its calendar day.
    ///
    /// # Errors
    ///
    /// [`OutsideWeeks`] for a day in neither week.
    pub fn split<T>(
        self,
        days: impl IntoIterator<Item = (NaiveDate, T)>,
    ) -> Result<[(IsoWeek, Vec<T>); 2], OutsideWeeks> {
        let mut weeks = [(self.this, Vec::new()), (self.next, Vec::new())];
        for (date, day) in days {
            weeks
                .iter_mut()
                .find(|(week, _)| (week.monday()..=week.sunday()).contains(&date))
                .ok_or(OutsideWeeks {
                    date,
                    first: self.first_day(),
                    last: self.last_day(),
                })?
                .1
                .push(day);
        }
        Ok(weeks)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, Days, TimeDelta, Weekday};
    use proptest::prelude::*;

    use super::*;

    /// An instant of the tests, RFC 3339.
    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().expect("an instant")
    }

    /// A calendar day of the tests, `YYYY-MM-DD`.
    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a calendar day")
    }

    /// The ISO years and numbers of the two weeks at `now`.
    fn weeks_at(now: DateTime<Utc>) -> [(i32, u32); 2] {
        let weeks =
            CurrentWeeks::at(now).unwrap_or_else(|error| panic!("{now} has no weeks: {error}"));
        [weeks.this, weeks.next].map(|week| (week.iso_year(), week.iso_week()))
    }

    #[test]
    fn the_dates_of_section_7_9_have_the_documented_weeks() {
        // public-api.md §7.9's list, over each whole Budapest day: all five
        // are in winter time, so a day runs from 23:00 UTC to 23:00 UTC.
        for (today, weeks) in [
            ("2025-12-22", [(2025, 52), (2026, 1)]),
            ("2025-12-30", [(2026, 1), (2026, 2)]),
            ("2026-12-28", [(2026, 53), (2027, 1)]),
            ("2027-01-02", [(2026, 53), (2027, 1)]),
            ("2027-01-04", [(2027, 1), (2027, 2)]),
        ] {
            let midnight = budapest::date_to_midnight(day(today)).expect("a midnight");
            for (since, moment) in [
                (TimeDelta::zero(), "00:00:00"),
                (TimeDelta::hours(12), "12:00:00"),
                (TimeDelta::seconds(86_399), "23:59:59"),
            ] {
                assert_eq!(weeks_at(midnight + since), weeks, "{today} {moment}");
            }
        }
    }

    #[test]
    fn the_weeks_change_at_monday_midnight_in_budapest() {
        for (monday, before, after) in [
            // Winter: Budapest is an hour ahead of UTC.
            (
                "2026-01-11T23:00:00Z",
                [(2026, 2), (2026, 3)],
                [(2026, 3), (2026, 4)],
            ),
            // The end of a long ISO year.
            (
                "2027-01-03T23:00:00Z",
                [(2026, 53), (2027, 1)],
                [(2027, 1), (2027, 2)],
            ),
            // Summer: two hours ahead.
            (
                "2026-07-05T22:00:00Z",
                [(2026, 27), (2026, 28)],
                [(2026, 28), (2026, 29)],
            ),
            // The Sunday on which the clocks go forward has 23 hours and
            // ends in summer time; the one on which they go back has 25 and
            // ends in winter time.
            (
                "2026-03-29T22:00:00Z",
                [(2026, 13), (2026, 14)],
                [(2026, 14), (2026, 15)],
            ),
            (
                "2026-10-25T23:00:00Z",
                [(2026, 43), (2026, 44)],
                [(2026, 44), (2026, 45)],
            ),
        ] {
            let midnight = utc(monday);
            assert_eq!(weeks_at(midnight - TimeDelta::seconds(1)), before);
            assert_eq!(weeks_at(midnight - TimeDelta::nanoseconds(1)), before);
            assert_eq!(weeks_at(midnight), after, "{monday}");
        }
        // §7.9's last case: Sunday 23:30 UTC in summer time is Monday 01:30.
        assert_eq!(
            weeks_at(utc("2026-07-05T23:30:00Z")),
            [(2026, 28), (2026, 29)]
        );
        // In winter it is 00:30 on Monday too, while 22:30 UTC is still
        // Sunday, as it is on the day the clocks have gone back.
        assert_eq!(
            weeks_at(utc("2026-01-11T23:30:00Z")),
            [(2026, 3), (2026, 4)]
        );
        for sunday in ["2026-01-11T22:30:00Z", "2026-10-25T22:30:00Z"] {
            assert_ne!(
                weeks_at(utc(sunday)),
                weeks_at(utc(sunday) + TimeDelta::minutes(30)),
                "{sunday}"
            );
        }
    }

    #[test]
    fn on_the_weekend_this_week_is_the_one_that_contains_today() {
        for now in [
            "2026-10-12T08:00:00Z",
            "2026-10-16T08:00:00Z",
            "2026-10-17T08:00:00Z",
            "2026-10-18T08:00:00Z",
        ] {
            assert_eq!(weeks_at(utc(now)), [(2026, 42), (2026, 43)], "{now}");
        }
    }

    #[test]
    fn the_weeks_after_the_last_storable_day_are_weeks_too() {
        // ADR 0041 §2 bounds the days that are stored, not the weeks that the
        // public API names (§2.5), so a clock past 2099-W52 still gets both.
        assert_eq!(
            weeks_at(utc("2099-12-22T12:00:00Z")),
            [(2099, 52), (2099, 53)]
        );
        assert_eq!(
            weeks_at(utc("2099-12-30T12:00:00Z")),
            [(2099, 53), (2100, 1)]
        );
    }

    #[test]
    fn an_instant_outside_the_years_1_to_9999_is_an_error_and_no_panic() {
        // The last day whose next week is a week of the public API, and the
        // day after it: 9999-W52 is the last week, and 10000-W01 is none.
        assert_eq!(
            weeks_at(utc("9999-12-26T22:59:59Z")),
            [(9999, 51), (9999, 52)]
        );
        assert_eq!(
            CurrentWeeks::at(utc("9999-12-26T23:00:00Z")),
            Err(CurrentWeeksError::OutsideYears {
                today: day("9999-12-27")
            })
        );
        let end = CurrentWeeks::at(utc("9999-12-31T23:59:59Z")).expect_err("no next week");
        // One hour later in Budapest: the first day of the year 10000.
        assert_eq!(
            end,
            CurrentWeeksError::OutsideYears {
                today: day("9999-12-31") + Days::new(1)
            }
        );
        assert!(end.to_string().contains("check the server's clock"));
        // The first instant of the year 1's first Monday, and the one before.
        let first = budapest::date_to_midnight(day("0001-01-01")).expect("a midnight");
        assert_eq!(weeks_at(first), [(1, 1), (1, 2)]);
        assert!(CurrentWeeks::at(first - TimeDelta::seconds(1)).is_err());
        // The ends of chrono's range.
        assert!(CurrentWeeks::at(DateTime::<Utc>::MIN_UTC).is_err());
        assert!(matches!(
            CurrentWeeks::at(DateTime::<Utc>::MAX_UTC),
            Err(CurrentWeeksError::NoToday(
                BudapestTimeError::OutOfRange { .. }
            ))
        ));
    }

    #[test]
    fn the_days_go_to_their_weeks_in_the_order_given() {
        let weeks = CurrentWeeks::at(utc("2026-12-28T12:00:00Z")).expect("two weeks");
        assert_eq!(weeks.first_day(), day("2026-12-28"));
        assert_eq!(weeks.last_day(), day("2027-01-10"));
        let days = [
            (day("2026-12-28"), "hétfő"),
            (day("2027-01-03"), "vasárnap"),
            (day("2027-01-04"), "következő hétfő"),
            (day("2027-01-10"), "következő vasárnap"),
        ];
        assert_eq!(
            weeks.split(days),
            Ok([
                (weeks.this, vec!["hétfő", "vasárnap"]),
                (weeks.next, vec!["következő hétfő", "következő vasárnap"]),
            ])
        );
        // A week without a day has an empty list, never a missing week.
        assert_eq!(
            weeks.split([(day("2027-01-05"), 1)]),
            Ok([(weeks.this, vec![]), (weeks.next, vec![1])])
        );
        assert_eq!(
            weeks.split::<()>([]),
            Ok([(weeks.this, vec![]), (weeks.next, vec![])])
        );
    }

    #[test]
    fn a_day_in_neither_week_is_an_error_that_names_it() {
        let weeks = CurrentWeeks::at(utc("2026-12-28T12:00:00Z")).expect("two weeks");
        for date in ["2026-12-27", "2027-01-11"] {
            assert_eq!(
                weeks.split([(day("2026-12-29"), ()), (day(date), ())]),
                Err(OutsideWeeks {
                    date: day(date),
                    first: day("2026-12-28"),
                    last: day("2027-01-10"),
                }),
                "{date}"
            );
        }
        assert_eq!(
            weeks
                .split([(day("2027-01-11"), ())])
                .expect_err("outside")
                .to_string(),
            "the canteen day of 2027-01-11 is not in the two weeks from 2026-12-28 to 2027-01-10"
        );
    }

    proptest! {
        #[test]
        fn this_week_contains_today_and_the_next_follows_it(
            // Every second from 1900 to 2200.
            seconds in -2_208_988_800_i64..=7_258_118_399,
        ) {
            let now = DateTime::from_timestamp(seconds, 0).expect("an instant");
            let today = budapest::today(now).expect("a Budapest day");
            let weeks = CurrentWeeks::at(now).expect("two weeks");
            prop_assert_eq!(weeks.first_day().weekday(), Weekday::Mon);
            prop_assert!(weeks.first_day() <= today && today <= weeks.this.sunday());
            prop_assert_eq!(weeks.next.monday(), weeks.this.sunday() + Days::new(1));
            prop_assert_eq!(weeks.last_day(), weeks.first_day() + Days::new(13));
        }

        #[test]
        fn no_instant_makes_the_weeks_panic(
            seconds in DateTime::<Utc>::MIN_UTC.timestamp()..=DateTime::<Utc>::MAX_UTC.timestamp(),
        ) {
            let now = DateTime::from_timestamp(seconds, 0).expect("inside chrono's range");
            if let Ok(weeks) = CurrentWeeks::at(now) {
                prop_assert!((1..=9999).contains(&weeks.this.iso_year()));
                prop_assert!((1..=9999).contains(&weeks.next.iso_year()));
            }
        }

        #[test]
        fn every_day_of_the_two_weeks_is_dealt_out_once(
            seconds in -2_208_988_800_i64..=7_258_118_399,
            present in proptest::collection::btree_set(0_u64..14, 0..=14),
        ) {
            let now = DateTime::from_timestamp(seconds, 0).expect("an instant");
            let weeks = CurrentWeeks::at(now).expect("two weeks");
            let days = present
                .iter()
                .map(|offset| (weeks.first_day() + Days::new(*offset), *offset));
            let [this, next] = weeks.split(days).expect("days of the two weeks");
            prop_assert_eq!(this.0, weeks.this);
            prop_assert_eq!(next.0, weeks.next);
            let expected = |range: core::ops::Range<u64>| -> Vec<u64> {
                present.iter().copied().filter(|offset| range.contains(offset)).collect()
            };
            prop_assert_eq!(this.1, expected(0..7));
            prop_assert_eq!(next.1, expected(7..14));
        }
    }
}
