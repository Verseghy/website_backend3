//! The ISO weeks of the canteen's week view, „Heti étlap” (ADR 0018 §4.2,
//! §4.4, §4.7; ADR 0010, ADR 0021 §5, ADR 0041 §2).
//!
//! The week view shows one ISO week at a time: Monday to Friday, each with
//! its canteen day or none, and the Saturday or Sunday days that the
//! single-day form entered, read-only. ISO weeks start on Monday, as weeks do
//! in Hungary (ADR 0021 §5), and an ISO year has 52 or 53 of them: 2026 has a
//! week 53, from Monday 2026-12-28 to Sunday 2027-01-03, and 2027 has none,
//! so 2027-W01 starts on Monday 2027-01-04 (ADR 0018, "Year end"). This
//! module is the arithmetic of ADR 0018 §4.7, on calendar days only:
//!
//! - [`CanteenWeek`], a week that backend3 can hold canteen days for, built
//!   from an ISO year and week ([`CanteenWeek::new`]), from the two path
//!   segments of `/api/admin/canteen-weeks/{isoYear}/{isoWeek}`
//!   ([`CanteenWeek::parse`]) or from a day of it
//!   ([`CanteenWeek::containing`]), with its Monday to Friday
//!   ([`CanteenWeek::weekdays`]) and its neighbours
//!   ([`CanteenWeek::previous`], [`CanteenWeek::next`]);
//! - the week that the page opens on, the ISO week after the one that holds
//!   today ([`CanteenWeek::opening`]): menus are entered about a week ahead
//!   (ADR 0018 §4.2), and "today" is the app clock's Budapest day, an
//!   argument here (ADR 0008 rule 1, ADR 0010 point 7);
//! - the placing of a week's stored days on its seven days
//!   ([`CanteenWeek::place`]): Monday to Friday each get theirs or none, and
//!   a Saturday or Sunday day goes to the read-only weekend.
//!
//! **Which weeks there are.** A week's path takes what the public API's
//! `{isoYear}` and `{isoWeek}` take (public-api.md §2.5): ASCII digits, an
//! ISO year from 1 to 9999, and a week that the year has, 1 to 52, or 53 in a
//! long ISO year. On top of that, every one of its seven days is a day that
//! backend3 can store: none after 31 December of
//! [`CHRONO_TZ_LAST_CHANGE_YEAR`], where chrono-tz's Budapest table ends
//! (ADR 0041 §2), which refuses every such day on a save
//! (`super::super::input::stored_day`). A week that reaches past it could
//! neither hold a day nor be saved, so it is no week of the view:
//! 2099-W52 is the last one, and 2099-W53, whose Friday is 2100-01-01, is
//! refused like any day after it. The first week is 0001-W01, whose Monday
//! is 0001-01-01.
//!
//! The admin API answers every refusal of a week's path the same way, `404
//! not_found` (`controllers::admin::canteen_weeks`): the week is the address
//! of what the route reads, as a record's id is, and an id that cannot name a
//! record is a `404` there too (recipe 11 step 4 of the project skill).
//! [`WeekError`] keeps the reason for the log and the tests.
//!
//! The public API reads the same two segments of
//! `GET /api/v1/canteen/{isoYear}/{isoWeek}` with [`CanteenWeek::parse`]
//! (`super::super::v1_params::iso_week`, public-api.md §7.8). It answers
//! every refusal but one with `400 invalid_week`, and takes a week that
//! only [`WeekError::AfterTzTable`] refuses all the same: §2.5 names every
//! week of the years 1 to 9999, and such a week simply holds no stored day
//! after the end of the table.
//!
//! Nothing here converts a day to an instant: the model reads the days whose
//! Budapest calendar day, as PostgreSQL's one-live-day index reads it, lies
//! between the week's Monday and Sunday (ADR 0010 point 10), and the wire
//! carries calendar days (`dtos::shared::CalendarDate`).

use core::fmt;

use chrono::{Datelike, Days, NaiveDate, Weekday};

use crate::domain::budapest::CHRONO_TZ_LAST_CHANGE_YEAR;

/// The first ISO year that a week's path takes (public-api.md §2.5).
pub const FIRST_ISO_YEAR: i32 = 1;

/// The last ISO year that a week's path takes (public-api.md §2.5). The
/// weeks of the years after [`CHRONO_TZ_LAST_CHANGE_YEAR`] are refused all
/// the same ([`WeekError::AfterTzTable`]).
pub const LAST_ISO_YEAR: i32 = 9999;

/// How many days of a week the view has rows for: Monday to Friday (ADR 0018
/// §4.2). Saturday and Sunday show only the days that exist, read-only.
pub const WEEKDAYS: usize = 5;

/// How many days a week has.
pub const DAYS: usize = 7;

/// The last day that backend3 stores: 31 December of
/// [`CHRONO_TZ_LAST_CHANGE_YEAR`] (ADR 0041 §2).
const LAST_STORED_DAY: NaiveDate = match NaiveDate::from_ymd_opt(CHRONO_TZ_LAST_CHANGE_YEAR, 12, 31)
{
    Some(day) => day,
    // A compile-time check: the constant is a day of the calendar.
    None => panic!("CHRONO_TZ_LAST_CHANGE_YEAR has no 31 December"),
};

/// The Monday of the first week, 0001-W01: 1 January of the year 1 is a
/// Monday in the proleptic Gregorian calendar that chrono and ISO 8601 use.
const FIRST_MONDAY: NaiveDate = match NaiveDate::from_ymd_opt(FIRST_ISO_YEAR, 1, 1) {
    Some(day) => day,
    None => panic!("the year 1 has no 1 January"),
};

/// Why a week cannot be shown, in the order the checks run: the text of the
/// path, the year, the week, and then whether its days can be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum WeekError {
    /// The year's or the week's path segment is empty or holds anything but
    /// ASCII digits: a sign, a space, a letter.
    #[error("the ISO year and the ISO week are written in ASCII digits only")]
    NotDigits,
    /// The ISO year is outside [`FIRST_ISO_YEAR`] to [`LAST_ISO_YEAR`].
    #[error("ISO year {iso_year} is outside 1 to 9999")]
    YearOutOfRange {
        /// The year as read, saturated at `u32::MAX` for a longer number.
        iso_year: i64,
    },
    /// The ISO year has no such week: week 0, a week above 53, or week 53 of
    /// a year with 52 weeks, such as 2027-W53.
    #[error("week {iso_week} does not exist in ISO year {iso_year}")]
    NoSuchWeek {
        /// The ISO year.
        iso_year: i32,
        /// The week as read, saturated at `u32::MAX` for a longer number.
        iso_week: u32,
    },
    /// The week exists, but one of its days is after 31 December of
    /// [`CHRONO_TZ_LAST_CHANGE_YEAR`], which backend3 does not store (ADR
    /// 0041 §2).
    #[error(
        "{iso_year}-W{iso_week:02} has days after {last}-12-31, the last calendar day that can \
         be stored",
        last = CHRONO_TZ_LAST_CHANGE_YEAR
    )]
    AfterTzTable {
        /// The ISO year.
        iso_year: i32,
        /// The ISO week.
        iso_week: u32,
    },
}

/// Why the stored days of a week cannot be placed on it: a defect in the
/// stored data or in the query that read them, never the client's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PlaceError {
    /// A day is outside the week, which the query asked about only.
    #[error("the canteen day of {date} is not in {week}")]
    OutsideWeek {
        /// The day's calendar day.
        date: NaiveDate,
        /// The week.
        week: CanteenWeek,
    },
    /// Two days have one date, which the one-live-day index
    /// `canteen_days_live_date` keeps out of the live days (ADR 0018 §4.1).
    #[error("two canteen days have the date {date}")]
    RepeatedDate {
        /// The calendar day that two days have.
        date: NaiveDate,
    },
}

/// One ISO week whose days backend3 can store: what the week view shows and,
/// with the week save, writes (ADR 0018 §4.2, §4.4).
///
/// The only ways to build one check the rules of the module documentation,
/// so a value is always a week of the view; it is ordered by time. Its text
/// form is ISO 8601's, `2026-W53`, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanteenWeek {
    /// The week's Monday, which names it: its ISO year and week are the
    /// Monday's.
    monday: NaiveDate,
}

/// A week's stored days, placed on its days by their dates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedWeek<T> {
    /// Monday to Friday, each with its day, or `None` for a weekday without
    /// one: no menu that day (ADR 0018 §4.2, "Empty row").
    pub weekdays: [Option<T>; WEEKDAYS],
    /// The Saturday and Sunday days that exist, in date order: the
    /// single-day form entered them, and the view shows them read-only.
    pub weekend: Vec<T>,
}

impl CanteenWeek {
    /// The week `iso_week` of the ISO year `iso_year`.
    ///
    /// - `iso_year`: the ISO week-numbering year, which differs from the
    ///   calendar year of the days at the year end (2026-W53 ends on
    ///   2027-01-03).
    /// - `iso_week`: the week of that year, from 1.
    ///
    /// # Errors
    ///
    /// The first rule that the week breaks: [`WeekError::YearOutOfRange`]
    /// for a year outside 1 to 9999, [`WeekError::NoSuchWeek`] for a week
    /// that the year does not have, and [`WeekError::AfterTzTable`] for a
    /// week with a day after 31 December of [`CHRONO_TZ_LAST_CHANGE_YEAR`].
    pub fn new(iso_year: i32, iso_week: u32) -> Result<Self, WeekError> {
        if !(FIRST_ISO_YEAR..=LAST_ISO_YEAR).contains(&iso_year) {
            return Err(WeekError::YearOutOfRange {
                iso_year: i64::from(iso_year),
            });
        }
        let monday = NaiveDate::from_isoywd_opt(iso_year, iso_week, Weekday::Mon)
            .ok_or(WeekError::NoSuchWeek { iso_year, iso_week })?;
        let week = Self { monday };
        if week.sunday() > LAST_STORED_DAY {
            return Err(WeekError::AfterTzTable { iso_year, iso_week });
        }
        Ok(week)
    }

    /// The week that the two path segments of
    /// `/api/admin/canteen-weeks/{isoYear}/{isoWeek}` name.
    ///
    /// - `iso_year`: the year's segment, as axum decoded it.
    /// - `iso_week`: the week's segment, as axum decoded it.
    ///
    /// Each is ASCII digits only, as public-api.md §2.5 reads `{isoYear}`
    /// and `{isoWeek}`: no sign, no space, no other digit of Unicode, and
    /// not empty; leading zeros are read, so `2026/09` is the week `2026/9`,
    /// as the public `{id}` reads them (`super::super::v1_params::id`). A
    /// number too long for `u32` is read as `u32::MAX`, which no year and no
    /// week is.
    ///
    /// # Errors
    ///
    /// [`WeekError::NotDigits`] when either segment is not digits, checked
    /// before any value; then the errors of [`CanteenWeek::new`].
    pub fn parse(iso_year: &str, iso_week: &str) -> Result<Self, WeekError> {
        let (Some(year), Some(week)) = (digits(iso_year), digits(iso_week)) else {
            return Err(WeekError::NotDigits);
        };
        let year = i32::try_from(year).map_err(|_| WeekError::YearOutOfRange {
            iso_year: i64::from(year),
        })?;
        Self::new(year, week)
    }

    /// The week that holds `day`.
    ///
    /// - `day`: any calendar day.
    ///
    /// # Errors
    ///
    /// The errors of [`CanteenWeek::new`] for the ISO year and week of
    /// `day`: a day before the year 1 or in a week that reaches past
    /// [`CHRONO_TZ_LAST_CHANGE_YEAR`] has none.
    pub fn containing(day: NaiveDate) -> Result<Self, WeekError> {
        let iso = day.iso_week();
        Self::new(iso.year(), iso.week())
    }

    /// The first week of the view, 0001-W01.
    #[must_use]
    pub const fn first() -> Self {
        Self {
            monday: FIRST_MONDAY,
        }
    }

    /// The last week of the view: the last one whose Sunday is no later than
    /// 31 December of [`CHRONO_TZ_LAST_CHANGE_YEAR`], 2099-W52 (the module
    /// documentation says why).
    #[must_use]
    pub fn last() -> Self {
        // The last Sunday on or before that day ends the last whole week.
        let back = u64::from(LAST_STORED_DAY.weekday().num_days_from_sunday());
        let sunday = LAST_STORED_DAY - Days::new(back);
        Self {
            monday: sunday - Days::new(6),
        }
    }

    /// The week that the page opens on: the ISO week after the one that
    /// holds `today`, because menus are entered about a week ahead (ADR 0018
    /// §4.2).
    ///
    /// - `today`: the Budapest calendar day of the app clock's instant
    ///   (`super::super::budapest::today`, ADR 0010 point 7), never the
    ///   browser's.
    ///
    /// The next week of a day in the last week of the view, or after it, is
    /// no week of the view; the page then opens on [`CanteenWeek::last`],
    /// the nearest week that it can show, and on [`CanteenWeek::first`] for
    /// a day before the year 1. A clock that late is a deployment that
    /// missed ADR 0041 §3's tz data bump, and the page still opens.
    #[must_use]
    pub fn opening(today: NaiveDate) -> Self {
        let Some(next) = today.checked_add_days(Days::new(7)) else {
            return Self::last();
        };
        if next < FIRST_MONDAY {
            return Self::first();
        }
        Self::containing(next).unwrap_or_else(|_| Self::last())
    }

    /// The week's ISO week-numbering year.
    #[must_use]
    pub fn iso_year(self) -> i32 {
        self.monday.iso_week().year()
    }

    /// The week's number in its ISO year, 1 to 53.
    #[must_use]
    pub fn iso_week(self) -> u32 {
        self.monday.iso_week().week()
    }

    /// The week's Monday.
    #[must_use]
    pub const fn monday(self) -> NaiveDate {
        self.monday
    }

    /// The week's Sunday, its last day.
    #[must_use]
    pub fn sunday(self) -> NaiveDate {
        self.day(DAYS - 1)
    }

    /// Monday to Friday of the week, the rows of the view (ADR 0018 §4.2,
    /// §4.7).
    #[must_use]
    pub fn weekdays(self) -> [NaiveDate; WEEKDAYS] {
        core::array::from_fn(|index| self.day(index))
    }

    /// The week before this one, or `None` for [`CanteenWeek::first`].
    #[must_use]
    pub fn previous(self) -> Option<Self> {
        let monday = self.monday.checked_sub_days(Days::new(7))?;
        Self::containing(monday).ok()
    }

    /// The week after this one, or `None` for [`CanteenWeek::last`].
    #[must_use]
    pub fn next(self) -> Option<Self> {
        let monday = self.monday.checked_add_days(Days::new(7))?;
        Self::containing(monday).ok()
    }

    /// Places the stored days of the week on its days by their dates.
    ///
    /// - `days`: the stored days, each with its calendar day, in any order.
    ///
    /// # Errors
    ///
    /// [`PlaceError::OutsideWeek`] for a day outside the week, and
    /// [`PlaceError::RepeatedDate`] for a second day of one date: neither can
    /// come from the model's read of the week's live days, so each is a
    /// defect that the caller reports.
    pub fn place<T>(
        self,
        days: impl IntoIterator<Item = (NaiveDate, T)>,
    ) -> Result<PlacedWeek<T>, PlaceError> {
        let mut slots: [Option<T>; DAYS] = core::array::from_fn(|_| None);
        for (date, day) in days {
            let slot = date
                .signed_duration_since(self.monday)
                .num_days()
                .try_into()
                .ok()
                .and_then(|index: usize| slots.get_mut(index))
                .ok_or(PlaceError::OutsideWeek { date, week: self })?;
            if slot.replace(day).is_some() {
                return Err(PlaceError::RepeatedDate { date });
            }
        }
        let mut slots = slots.into_iter();
        let weekdays = core::array::from_fn(|_| slots.next().flatten());
        Ok(PlacedWeek {
            weekdays,
            weekend: slots.flatten().collect(),
        })
    }

    /// The day `index` days after the Monday, 0 to 6.
    ///
    /// - `index`: the day of the week from Monday, below [`DAYS`].
    ///
    /// Every week of the view ends by 31 December of
    /// [`CHRONO_TZ_LAST_CHANGE_YEAR`], so the sum never leaves chrono's
    /// range.
    fn day(self, index: usize) -> NaiveDate {
        // `index` is below 7, so the conversion is exact.
        self.monday + Days::new(index as u64)
    }
}

impl fmt::Display for CanteenWeek {
    /// ISO 8601's week form, such as `2026-W53`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-W{:02}", self.iso_year(), self.iso_week())
    }
}

/// The value of a path segment of ASCII digits, or `None` for an empty one
/// or one with anything else; a number above `u32::MAX` is `u32::MAX`.
///
/// - `text`: the segment, as axum decoded it.
fn digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(text.bytes().fold(0_u32, |value, byte| {
        value
            .saturating_mul(10)
            .saturating_add(u32::from(byte - b'0'))
    }))
}

#[cfg(test)]
mod tests {
    use chrono::Weekday;
    use proptest::prelude::*;

    use super::*;

    /// A calendar day of the tests.
    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a calendar day")
    }

    /// A week of the tests.
    fn week(iso_year: i32, iso_week: u32) -> CanteenWeek {
        CanteenWeek::new(iso_year, iso_week).expect("a week of the view")
    }

    #[test]
    fn week_53_of_2026_runs_from_28_december_to_1_january() {
        // ADR 0018, "Year end": 2026 is a long ISO year.
        let long = week(2026, 53);
        assert_eq!(
            long.weekdays(),
            [
                day(2026, 12, 28),
                day(2026, 12, 29),
                day(2026, 12, 30),
                day(2026, 12, 31),
                day(2027, 1, 1),
            ]
        );
        assert_eq!(long.sunday(), day(2027, 1, 3));
        assert_eq!((long.iso_year(), long.iso_week()), (2026, 53));
        assert_eq!(long.to_string(), "2026-W53");
        // The new year's first days belong to the old ISO year.
        assert_eq!(CanteenWeek::containing(day(2027, 1, 3)), Ok(long));
        assert_eq!(long.previous(), Some(week(2026, 52)));
    }

    #[test]
    fn week_1_of_2027_starts_on_4_january_and_follows_week_53() {
        let first = week(2027, 1);
        assert_eq!(first.monday(), day(2027, 1, 4));
        assert_eq!(first.weekdays()[4], day(2027, 1, 8));
        assert_eq!(first.to_string(), "2027-W01");
        assert_eq!(week(2026, 53).next(), Some(first));
        assert_eq!(first.previous(), Some(week(2026, 53)));
        assert_eq!(CanteenWeek::containing(day(2027, 1, 4)), Ok(first));
    }

    #[test]
    fn a_week_that_the_year_does_not_have_is_refused() {
        // 2027 has 52 weeks; no year has a week 0 or 54.
        for (iso_year, iso_week) in [
            (2027, 53),
            (2026, 0),
            (2026, 54),
            (2025, 53),
            (2026, u32::MAX),
        ] {
            assert_eq!(
                CanteenWeek::new(iso_year, iso_week),
                Err(WeekError::NoSuchWeek { iso_year, iso_week }),
                "{iso_year}-W{iso_week}"
            );
        }
        assert_eq!(
            WeekError::NoSuchWeek {
                iso_year: 2027,
                iso_week: 53
            }
            .to_string(),
            "week 53 does not exist in ISO year 2027"
        );
        // A year outside the path's range is refused before its weeks.
        for iso_year in [0, -1, 10_000, i32::MAX, i32::MIN] {
            assert_eq!(
                CanteenWeek::new(iso_year, 54),
                Err(WeekError::YearOutOfRange {
                    iso_year: i64::from(iso_year)
                }),
                "{iso_year}"
            );
        }
    }

    #[test]
    fn a_week_with_a_day_after_the_tz_table_is_refused_and_2099_w52_is_the_last() {
        // ADR 0041 §2: no day after 2099-12-31 is stored. 2099-W53's Friday
        // is 2100-01-01.
        assert_eq!(CHRONO_TZ_LAST_CHANGE_YEAR, 2099);
        let last = CanteenWeek::last();
        assert_eq!(last, week(2099, 52));
        assert_eq!(last.sunday(), day(2099, 12, 27));
        assert_eq!(last.next(), None);
        assert_eq!(last.previous(), Some(week(2099, 51)));
        for (iso_year, iso_week) in [(2099, 53), (2100, 1), (9999, 1), (9999, 52)] {
            assert_eq!(
                CanteenWeek::new(iso_year, iso_week),
                Err(WeekError::AfterTzTable { iso_year, iso_week }),
                "{iso_year}-W{iso_week}"
            );
        }
        assert_eq!(
            WeekError::AfterTzTable {
                iso_year: 2099,
                iso_week: 53
            }
            .to_string(),
            "2099-W53 has days after 2099-12-31, the last calendar day that can be stored"
        );
        // The days of the week after the last one have no week of the view.
        assert_eq!(
            CanteenWeek::containing(day(2099, 12, 31)),
            Err(WeekError::AfterTzTable {
                iso_year: 2099,
                iso_week: 53
            })
        );
    }

    #[test]
    fn the_first_week_starts_on_the_first_day_of_the_year_1() {
        let first = CanteenWeek::first();
        assert_eq!(first, week(1, 1));
        assert_eq!(first.monday(), day(1, 1, 1));
        assert_eq!(first.monday().weekday(), Weekday::Mon);
        assert_eq!(first.previous(), None);
        assert_eq!(first.next(), Some(week(1, 2)));
        assert_eq!(first.to_string(), "1-W01");
        assert_eq!(
            CanteenWeek::containing(day(0, 12, 31)),
            Err(WeekError::YearOutOfRange { iso_year: 0 })
        );
    }

    #[test]
    fn a_path_is_ascii_digits_with_the_year_and_the_week_that_it_names() {
        assert_eq!(CanteenWeek::parse("2026", "53"), Ok(week(2026, 53)));
        // Leading zeros are read, as the public `{id}` reads them.
        assert_eq!(CanteenWeek::parse("02026", "009"), Ok(week(2026, 9)));
        for (year, week_text) in [
            ("", "1"),
            ("2026", ""),
            ("+2026", "1"),
            ("-2026", "1"),
            ("2026", "+1"),
            (" 2026", "1"),
            ("2026", "1 "),
            ("2026", "W1"),
            ("2026", "1.0"),
            ("2026", "0x1"),
            // Arabic-Indic digits are digits, but not ASCII ones.
            ("٢٠٢٦", "1"),
            ("2026", "١"),
            // Both are checked before any value.
            ("0", "x"),
        ] {
            assert_eq!(
                CanteenWeek::parse(year, week_text),
                Err(WeekError::NotDigits),
                "{year:?} {week_text:?}"
            );
        }
        assert_eq!(
            CanteenWeek::parse("2027", "53"),
            Err(WeekError::NoSuchWeek {
                iso_year: 2027,
                iso_week: 53
            })
        );
        assert_eq!(
            CanteenWeek::parse("0", "1"),
            Err(WeekError::YearOutOfRange { iso_year: 0 })
        );
        // A number too long for `u32` is read as its largest value.
        assert_eq!(
            CanteenWeek::parse("99999999999999999999", "1"),
            Err(WeekError::YearOutOfRange {
                iso_year: i64::from(u32::MAX)
            })
        );
        assert_eq!(
            CanteenWeek::parse("2147483648", "1"),
            Err(WeekError::YearOutOfRange {
                iso_year: 2_147_483_648
            })
        );
        assert_eq!(
            CanteenWeek::parse("2026", "99999999999999999999"),
            Err(WeekError::NoSuchWeek {
                iso_year: 2026,
                iso_week: u32::MAX
            })
        );
        assert_eq!(
            WeekError::NotDigits.to_string(),
            "the ISO year and the ISO week are written in ASCII digits only"
        );
        assert_eq!(
            WeekError::YearOutOfRange { iso_year: 0 }.to_string(),
            "ISO year 0 is outside 1 to 9999"
        );
    }

    #[test]
    fn the_page_opens_on_the_week_after_todays() {
        for (today, opening) in [
            // A Saturday: next week starts on the coming Monday.
            (day(2026, 12, 19), week(2026, 52)),
            // A Monday: not the week that starts today.
            (day(2026, 12, 21), week(2026, 53)),
            // A Sunday: the coming Monday's week.
            (day(2026, 12, 27), week(2026, 53)),
            // Across the ISO year's end.
            (day(2026, 12, 28), week(2027, 1)),
            (day(2027, 1, 3), week(2027, 1)),
            (day(2027, 1, 4), week(2027, 2)),
            (day(2025, 12, 22), week(2026, 1)),
            (day(2025, 12, 29), week(2026, 2)),
            // At the end of the view, the last week.
            (day(2099, 12, 13), week(2099, 51)),
            (day(2099, 12, 20), week(2099, 52)),
            (day(2099, 12, 21), CanteenWeek::last()),
            (day(2500, 6, 1), CanteenWeek::last()),
            (NaiveDate::MAX, CanteenWeek::last()),
            // Before the year 1, the first week.
            (day(0, 12, 20), CanteenWeek::first()),
            (NaiveDate::MIN, CanteenWeek::first()),
        ] {
            assert_eq!(CanteenWeek::opening(today), opening, "{today}");
        }
    }

    #[test]
    fn the_stored_days_go_to_their_weekdays_and_the_weekend() {
        let long = week(2026, 53);
        let placed = long
            .place([
                (day(2027, 1, 2), "szombat"),
                (day(2026, 12, 28), "hétfő"),
                (day(2027, 1, 1), "péntek"),
                (day(2027, 1, 3), "vasárnap"),
            ])
            .expect("the week's days");
        assert_eq!(
            placed,
            PlacedWeek {
                weekdays: [Some("hétfő"), None, None, None, Some("péntek")],
                weekend: vec!["szombat", "vasárnap"],
            }
        );
        assert_eq!(
            long.place(Vec::<(NaiveDate, u8)>::new()),
            Ok(PlacedWeek {
                weekdays: [None; WEEKDAYS],
                weekend: vec![],
            })
        );
        // Only a Sunday: the weekend holds it alone.
        assert_eq!(
            long.place([(day(2027, 1, 3), 7)])
                .map(|placed| placed.weekend),
            Ok(vec![7])
        );
    }

    #[test]
    fn a_day_outside_the_week_or_a_second_day_of_a_date_is_a_defect() {
        let long = week(2026, 53);
        for outside in [day(2026, 12, 27), day(2027, 1, 4), day(1, 1, 1)] {
            let refused = PlaceError::OutsideWeek {
                date: outside,
                week: long,
            };
            assert_eq!(long.place([(outside, ())]), Err(refused), "{outside}");
        }
        assert_eq!(
            PlaceError::OutsideWeek {
                date: day(2027, 1, 4),
                week: long
            }
            .to_string(),
            "the canteen day of 2027-01-04 is not in 2026-W53"
        );
        let repeated = long.place([(day(2026, 12, 30), 1), (day(2026, 12, 30), 2)]);
        assert_eq!(
            repeated,
            Err(PlaceError::RepeatedDate {
                date: day(2026, 12, 30)
            })
        );
        assert_eq!(
            PlaceError::RepeatedDate {
                date: day(2026, 12, 30)
            }
            .to_string(),
            "two canteen days have the date 2026-12-30"
        );
    }

    /// An ISO year and week of the view's years, which the year may lack.
    fn any_week_number() -> impl Strategy<Value = (i32, u32)> {
        (FIRST_ISO_YEAR..=CHRONO_TZ_LAST_CHANGE_YEAR, 1..=53_u32)
    }

    /// A day of the view's range, from 0001-01-01 to 2099-12-27.
    fn any_day() -> impl Strategy<Value = NaiveDate> {
        let first = FIRST_MONDAY.num_days_from_ce();
        let last = CanteenWeek::last().sunday().num_days_from_ce();
        (first..=last)
            .prop_map(|days| NaiveDate::from_num_days_from_ce_opt(days).expect("a calendar day"))
    }

    proptest! {
        #[test]
        fn every_valid_week_is_five_consecutive_weekdays_of_that_iso_week(
            (iso_year, iso_week) in any_week_number(),
        ) {
            // chrono's own reading of the week decides whether it exists.
            let chrono_monday = NaiveDate::from_isoywd_opt(iso_year, iso_week, Weekday::Mon);
            match CanteenWeek::new(iso_year, iso_week) {
                Ok(week) => {
                    prop_assert_eq!(Some(week.monday()), chrono_monday);
                    prop_assert_eq!((week.iso_year(), week.iso_week()), (iso_year, iso_week));
                    let weekdays = week.weekdays();
                    let names = [
                        Weekday::Mon,
                        Weekday::Tue,
                        Weekday::Wed,
                        Weekday::Thu,
                        Weekday::Fri,
                    ];
                    for (index, (date, name)) in weekdays.iter().zip(names).enumerate() {
                        prop_assert_eq!(date.weekday(), name);
                        // The same ISO week as chrono reads it: a round trip.
                        let iso = date.iso_week();
                        prop_assert_eq!((iso.year(), iso.week()), (iso_year, iso_week));
                        prop_assert_eq!(
                            NaiveDate::from_isoywd_opt(iso_year, iso_week, name),
                            Some(*date)
                        );
                        prop_assert_eq!(CanteenWeek::containing(*date), Ok(week));
                        if index > 0 {
                            prop_assert_eq!(date.pred_opt(), Some(weekdays[index - 1]));
                        }
                    }
                    prop_assert_eq!(week.sunday().weekday(), Weekday::Sun);
                    prop_assert!(week.sunday() <= LAST_STORED_DAY);
                    // Its text and its path read back as the same week.
                    prop_assert_eq!(
                        CanteenWeek::parse(&iso_year.to_string(), &iso_week.to_string()),
                        Ok(week)
                    );
                }
                Err(WeekError::NoSuchWeek { .. }) => prop_assert_eq!(chrono_monday, None),
                Err(WeekError::AfterTzTable { .. }) => {
                    let monday = chrono_monday.expect("a week of the year");
                    prop_assert!(monday + Days::new(6) > LAST_STORED_DAY);
                }
                Err(error) => prop_assert!(false, "{error}"),
            }
        }

        #[test]
        fn every_day_of_the_view_is_in_the_week_that_contains_it(day in any_day()) {
            let week = CanteenWeek::containing(day).expect("a day of the view");
            prop_assert!(week.monday() <= day && day <= week.sunday());
            prop_assert_eq!(week.monday().weekday(), Weekday::Mon);
            let iso = day.iso_week();
            prop_assert_eq!((week.iso_year(), week.iso_week()), (iso.year(), iso.week()));
            prop_assert_eq!(week.monday().iso_week(), iso);
            prop_assert_eq!(CanteenWeek::new(iso.year(), iso.week()), Ok(week));
        }

        #[test]
        fn the_previous_and_the_next_week_are_seven_days_away_and_undo_each_other(
            day in any_day(),
        ) {
            let week = CanteenWeek::containing(day).expect("a day of the view");
            if let Some(next) = week.next() {
                prop_assert_eq!(next.monday(), week.monday() + Days::new(7));
                prop_assert_eq!(next.previous(), Some(week));
                prop_assert!(next > week);
            } else {
                prop_assert_eq!(week, CanteenWeek::last());
            }
            if let Some(previous) = week.previous() {
                prop_assert_eq!(previous.monday() + Days::new(7), week.monday());
                prop_assert_eq!(previous.next(), Some(week));
                prop_assert!(previous < week);
            } else {
                prop_assert_eq!(week, CanteenWeek::first());
            }
            prop_assert!(CanteenWeek::first() <= week && week <= CanteenWeek::last());
        }

        #[test]
        fn the_page_opens_on_the_iso_week_after_todays_within_the_view(day in any_day()) {
            let opening = CanteenWeek::opening(day);
            let todays = CanteenWeek::containing(day).expect("a day of the view");
            let expected = todays.next().unwrap_or_else(CanteenWeek::last);
            prop_assert_eq!(opening, expected);
        }

        #[test]
        fn any_path_that_is_not_ascii_digits_is_refused(
            year in "\\PC{0,6}",
            week_text in "\\PC{0,4}",
        ) {
            let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
            prop_assume!(!is_digits(&year) || !is_digits(&week_text));
            prop_assert_eq!(CanteenWeek::parse(&year, &week_text), Err(WeekError::NotDigits));
        }

        #[test]
        fn a_path_of_digits_reads_as_its_numbers(
            year in 0_u32..100_000,
            week_number in 0_u32..100,
            zeros in 0_usize..3,
        ) {
            let padded = |value: u32| format!("{}{value}", "0".repeat(zeros));
            let parsed = CanteenWeek::parse(&padded(year), &padded(week_number));
            let expected = i32::try_from(year)
                .map_err(|_| WeekError::YearOutOfRange { iso_year: i64::from(year) })
                .and_then(|year| CanteenWeek::new(year, week_number));
            prop_assert_eq!(parsed, expected);
        }

        #[test]
        fn each_stored_day_lands_on_its_own_day_of_the_week(
            day in any_day(),
            present in proptest::collection::btree_set(0_usize..DAYS, 0..=DAYS),
        ) {
            let week = CanteenWeek::containing(day).expect("a day of the view");
            let days: Vec<(NaiveDate, usize)> = present
                .iter()
                .rev()
                .map(|index| (week.monday() + Days::new(*index as u64), *index))
                .collect();
            let placed = week.place(days).expect("the week's days");
            for (index, slot) in placed.weekdays.iter().enumerate() {
                prop_assert_eq!(*slot, present.contains(&index).then_some(index));
            }
            let weekend: Vec<usize> = present.iter().copied().filter(|index| *index >= WEEKDAYS).collect();
            prop_assert_eq!(placed.weekend, weekend);
        }
    }
}
