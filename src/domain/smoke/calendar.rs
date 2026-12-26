//! Which canteen weeks and which months of events the suite asks for.
//!
//! The public API answers one week or one month at a time and names none
//! that has data, so the suite has to choose a range:
//!
//! - **It starts with the month of the oldest published post.** The posts,
//!   the canteen and the calendar were filled by the same old site from its
//!   first day, and the archive is the one public answer that says when that
//!   was. The output prints how many days and events were found, so the
//!   operator sees from the import's report when something lies before it.
//! - **It ends some weeks and months after today** ([`WEEKS_AHEAD`],
//!   [`MONTHS_AHEAD`]), because the canteen and the calendar are filled in
//!   advance.
//! - **It never reaches back more than [`MOST_YEARS`]**, so that one post
//!   with a wrong date cannot turn a run into a walk through the centuries.
//!
//! For the archive that public-api.md describes, from November 2014 on, that
//! is one request for each of some 650 weeks and 160 months: two fifths
//! of a run, and the only way to see every day that an editor or the import
//! could have entered twice.

use chrono::{Days, Months, NaiveDate};

use crate::domain::{calendar_month::CalendarMonth, v1_params::IsoWeek};

/// How many weeks after the current one are asked for.
pub const WEEKS_AHEAD: u64 = 8;

/// How many months after the current one are asked for: a school year's
/// calendar is entered at its start.
pub const MONTHS_AHEAD: u32 = 12;

/// The most years that the range reaches back.
pub const MOST_YEARS: u32 = 20;

/// The first day of the range: the first of the month of `oldest`, or of
/// today's month when there is no older day, and never earlier than
/// [`MOST_YEARS`] before today.
fn first_day(oldest: Option<NaiveDate>, today: NaiveDate) -> NaiveDate {
    let earliest = today - Months::new(12 * MOST_YEARS);
    let day = oldest.unwrap_or(today).min(today).max(earliest);
    CalendarMonth::containing(day).map_or(day, CalendarMonth::first_day)
}

/// The canteen weeks to ask for, the oldest first.
///
/// - `oldest`: the day of the oldest published post, `None` without a post.
/// - `today`: today in the school's time zone.
#[must_use]
pub fn weeks(oldest: Option<NaiveDate>, today: NaiveDate) -> Vec<IsoWeek> {
    let last = today + Days::new(7 * WEEKS_AHEAD);
    std::iter::successors(IsoWeek::containing(first_day(oldest, today)), |week| {
        week.next()
    })
    .take_while(|week| week.monday() <= last)
    .collect()
}

/// The months of events to ask for, the oldest first.
///
/// - `oldest`, `today`: as for [`weeks`].
#[must_use]
pub fn months(oldest: Option<NaiveDate>, today: NaiveDate) -> Vec<CalendarMonth> {
    let last = today + Months::new(MONTHS_AHEAD);
    std::iter::successors(
        CalendarMonth::containing(first_day(oldest, today)),
        |month| CalendarMonth::containing(month.next_first_day()),
    )
    .take_while(|month| month.first_day() <= last)
    .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a day")
    }

    #[test]
    fn the_range_runs_from_the_oldest_post_to_some_time_ahead() {
        let (oldest, today) = (Some(day("2026-09-28")), day("2026-10-14"));
        let weeks = weeks(oldest, today);
        // The first of September 2026 is in week 36; the Monday eight weeks
        // after 14 October is that of week 50.
        assert_eq!(weeks.first().map(|week| week.iso_week()), Some(36));
        assert_eq!(weeks.last().map(|week| week.iso_week()), Some(50));
        assert_eq!(weeks.len(), 15);
        let months = months(oldest, today);
        assert_eq!(months.first(), CalendarMonth::new(2026, 9).as_ref());
        assert_eq!(months.last(), CalendarMonth::new(2027, 10).as_ref());
        assert_eq!(months.len(), 14);
    }

    #[test]
    fn the_documented_archive_is_a_range_of_some_hundred_requests() {
        let (oldest, today) = (Some(day("2014-11-01")), day("2027-01-31"));
        assert_eq!(weeks(oldest, today).len(), 648);
        assert_eq!(months(oldest, today).len(), 159);
    }

    #[test]
    fn no_post_or_a_wrong_date_leaves_a_bounded_range() {
        let today = day("2026-10-14");
        for oldest in [None, Some(day("2090-01-01"))] {
            assert_eq!(months(oldest, today).len(), 13);
        }
        let years = usize::try_from(MOST_YEARS).expect("small");
        assert_eq!(
            months(Some(day("0201-01-01")), today).len(),
            years * 12 + 13
        );
    }

    proptest! {
        #[test]
        fn today_is_always_in_the_range_and_no_week_is_left_out(
            back in 0_u64..12_000,
            now in 0_u64..20_000,
        ) {
            let today = day("2014-01-01") + Days::new(now);
            let oldest = today - Days::new(back);
            let weeks = weeks(Some(oldest), today);
            prop_assert!(weeks.iter().any(|week| week.monday() <= today && today <= week.sunday()));
            for pair in weeks.windows(2) {
                prop_assert_eq!(pair[0].next(), Some(pair[1]));
            }
            let months = months(Some(oldest), today);
            prop_assert!(months.contains(&CalendarMonth::containing(today).unwrap()));
            prop_assert!(months.is_sorted());
            prop_assert!(weeks.len() < 1_100 && months.len() < 260);
        }
    }
}
