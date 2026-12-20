//! Wire types of the canteen's week view, „Heti étlap” (ADR 0018 §4.2,
//! §4.4; parity NEW-11).
//!
//! `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}` answers one
//! [`CanteenWeekResponse`]: the week's Monday to Friday, each with its
//! canteen day or none, the Saturday and Sunday days that exist, and the
//! weeks before and after it. `GET /api/admin/canteen-weeks/defaults`
//! answers the [`CanteenWeekDefaultsResponse`], the week that the page opens
//! on by the server's clock (ADR 0010 point 7), as the post form's date comes
//! from `GET /api/admin/posts/defaults`. Every day goes out as the single-day
//! form's record route sends it, a `super::canteen_days::CanteenDayResponse`
//! with its `version`, the `updated_at` that a save of the day states (ADR
//! 0064, ADR 0018 §4.4): the week save will take the same value for each day
//! that the page loaded. The calendar days are `CalendarDate`s, `YYYY-MM-DD`
//! (ADR 0010), and the week is its ISO year and number, never a text that
//! the server formats; the admin writes the label „2026. 44. hét (okt. 26. –
//! okt. 30.)” itself (ADR 0021 §5).

use serde::Serialize;
use ts_rs::TS;

use super::canteen_days::{CanteenDayResponse, Weekday};
use crate::{domain::canteen::week::CanteenWeek, dtos::shared::CalendarDate};

/// One ISO week, by its ISO year and its number in that year.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenWeekRef {
    /// The ISO week-numbering year, which at the year's end can differ from
    /// the calendar year of the week's days: 2026-W53 ends on 2027-01-03.
    pub iso_year: i32,
    /// The week's number in its ISO year, 1 to 53.
    pub iso_week: u32,
}

impl From<CanteenWeek> for CanteenWeekRef {
    /// The wire form of a week of the view.
    ///
    /// - `week`: the week.
    fn from(week: CanteenWeek) -> Self {
        Self {
            iso_year: week.iso_year(),
            iso_week: week.iso_week(),
        }
    }
}

/// One of the week's days from Monday to Friday, a row of the week view.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenWeekdayResponse {
    /// The calendar day, `YYYY-MM-DD`.
    pub date: CalendarDate,
    /// The day of the week of `date`, Monday to Friday.
    pub weekday: Weekday,
    /// The live canteen day of `date`, or `null` when there is none: no menu
    /// that day (ADR 0018 §4.2, "Empty row"). A day in the trash is none.
    pub day: Option<CanteenDayResponse>,
}

/// One ISO week of the canteen's days, as the week view shows it.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenWeekResponse {
    /// The ISO week-numbering year of the week.
    pub iso_year: i32,
    /// The week's number in its ISO year, 1 to 53.
    pub iso_week: u32,
    /// Monday to Friday, in that order: always five, each with its live day
    /// or none.
    pub weekdays: Vec<CanteenWeekdayResponse>,
    /// The week's Saturday and Sunday days that exist and are live, in date
    /// order: none, one or two. The single-day form enters them, and the
    /// week view shows them read-only.
    pub weekend: Vec<CanteenDayResponse>,
    /// The week before, or `null` for the first week that the server has,
    /// 0001-W01.
    pub previous: Option<CanteenWeekRef>,
    /// The week after, or `null` for the last week that the server can hold
    /// days for, 2099-W52: no calendar day after 2099-12-31 is stored.
    pub next: Option<CanteenWeekRef>,
}

/// The week that the week view opens on.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenWeekDefaultsResponse {
    /// The ISO week after the one that holds today in Europe/Budapest by the
    /// server's clock, because menus are entered about a week ahead. Never
    /// use the browser's day for it.
    pub week: CanteenWeekRef,
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_week_goes_out_as_its_iso_year_and_number() {
        let week = CanteenWeek::new(2026, 53).expect("a week of the view");
        let reference = CanteenWeekRef::from(week);
        assert_eq!(
            serde_json::to_value(reference).expect("serialisable"),
            json!({ "iso_year": 2026, "iso_week": 53 })
        );
        assert_eq!(
            serde_json::to_value(CanteenWeekDefaultsResponse { week: reference })
                .expect("serialisable"),
            json!({ "week": { "iso_year": 2026, "iso_week": 53 } })
        );
    }

    #[test]
    fn a_weekday_without_a_day_sends_null() {
        let date = NaiveDate::from_ymd_opt(2027, 1, 1).expect("a calendar day");
        let row = CanteenWeekdayResponse {
            date: CalendarDate::new(date).expect("a day of the wire"),
            weekday: Weekday::Friday,
            day: None,
        };
        assert_eq!(
            serde_json::to_value(row).expect("serialisable"),
            json!({ "date": "2027-01-01", "weekday": "friday", "day": null })
        );
    }
}
