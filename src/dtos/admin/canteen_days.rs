//! Wire types of the canteen's days, „menzanapok” (parity CAN-01; ADR 0018
//! §4.6).
//!
//! `GET /api/admin/canteen-days` answers a
//! `ListResponse<CanteenDayResponse>` (`super::list`), and
//! `GET /api/admin/canteen-days/{id}` one [`CanteenDayResponse`]. The writes
//! of the single-day form and the week editor, with the `version` that an
//! edit states (ADR 0064), come with their own slices.

use serde::Serialize;
use ts_rs::TS;

use super::dishes::DishCourse;
use crate::{domain::canteen::DayDish, dtos::shared::CalendarDate};

/// A day of the week, Monday first, as weeks start in Hungary (ADR 0021
/// §5).
// The doc comment above is exported into the TypeScript binding. The
// server derives it from the calendar day (chrono's `Weekday`), so the admin
// never turns a day into a JavaScript `Date` to find it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum Weekday {
    /// Monday, „hétfő”.
    Monday,
    /// Tuesday, „kedd”.
    Tuesday,
    /// Wednesday, „szerda”.
    Wednesday,
    /// Thursday, „csütörtök”.
    Thursday,
    /// Friday, „péntek”.
    Friday,
    /// Saturday, „szombat”.
    Saturday,
    /// Sunday, „vasárnap”.
    Sunday,
}

impl From<chrono::Weekday> for Weekday {
    /// The wire's day of the week of chrono's.
    ///
    /// - `weekday`: the day of the week of a calendar day.
    fn from(weekday: chrono::Weekday) -> Self {
        match weekday {
            chrono::Weekday::Mon => Self::Monday,
            chrono::Weekday::Tue => Self::Tuesday,
            chrono::Weekday::Wed => Self::Wednesday,
            chrono::Weekday::Thu => Self::Thursday,
            chrono::Weekday::Fri => Self::Friday,
            chrono::Weekday::Sat => Self::Saturday,
            chrono::Weekday::Sun => Self::Sunday,
        }
    }
}

/// One dish of a canteen day.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenDayDish {
    /// The dish's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The dish's name. Other dishes may have the same name.
    pub name: String,
    /// The dish's course, which the list shows beside it.
    pub course: DishCourse,
}

impl From<DayDish> for CanteenDayDish {
    /// The wire form of a listed dish.
    ///
    /// - `dish`: the dish as `domain::canteen::listed_dishes` lists it.
    fn from(dish: DayDish) -> Self {
        Self {
            id: dish.id,
            name: dish.name,
            course: dish.course.into(),
        }
    }
}

/// A canteen day as the admin reads it, in the „Menzanapok” list.
///
/// The list sorts on `date` and `id` only; it refuses a sort on any other
/// field, the weekday and the dishes included.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel will
// read them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenDayResponse {
    /// The day's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The calendar day, `YYYY-MM-DD`. No other live canteen day has it.
    pub date: CalendarDate,
    /// The day of the week of `date`.
    pub weekday: Weekday,
    /// The day's dishes, by course (soup, main dish, dessert), and two of
    /// one course in the order of the day's slots: at most 3, as stored. A
    /// save keeps 2 or 3 (CAN-02), but a legacy day that the import keeps
    /// unchanged may have fewer, even none, until its next save
    /// (data-migration.md §8, D7).
    pub dishes: Vec<CanteenDayDish>,
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, NaiveDate};
    use serde_json::json;

    use super::*;
    use crate::domain::dishes;

    #[test]
    fn a_canteen_day_serializes_with_its_date_weekday_and_dishes() {
        let date = NaiveDate::from_ymd_opt(2026, 9, 1).expect("a day");
        let day = CanteenDayResponse {
            id: 12,
            date: CalendarDate::new(date).expect("in range"),
            weekday: date.weekday().into(),
            dishes: vec![
                DayDish {
                    id: 3,
                    name: "Gulyásleves".to_owned(),
                    course: dishes::DishCourse::Soup,
                }
                .into(),
                DayDish {
                    id: 8,
                    name: "Rántott sajt".to_owned(),
                    course: dishes::DishCourse::MainDish,
                }
                .into(),
            ],
        };
        assert_eq!(
            serde_json::to_value(&day).expect("serializes"),
            json!({
                "id": 12,
                "date": "2026-09-01",
                "weekday": "tuesday",
                "dishes": [
                    {"id": 3, "name": "Gulyásleves", "course": "soup"},
                    {"id": 8, "name": "Rántott sajt", "course": "main_dish"},
                ],
            })
        );
    }

    #[test]
    fn every_weekday_is_spelt_in_english_snake_case_monday_first() {
        // 2026-12-28 is a Monday (ADR 0018, "Year end"), so seven days from
        // it are one week.
        let monday = NaiveDate::from_ymd_opt(2026, 12, 28).expect("a day");
        let spelt: Vec<_> = monday
            .iter_days()
            .take(7)
            .map(|day| serde_json::to_value(Weekday::from(day.weekday())).expect("serializes"))
            .collect();
        assert_eq!(
            spelt,
            [
                "monday",
                "tuesday",
                "wednesday",
                "thursday",
                "friday",
                "saturday",
                "sunday"
            ]
            .map(|name| json!(name))
        );
    }

    #[test]
    fn the_ids_are_numbers_and_the_weekday_a_union_of_seven_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let config = ts_rs::Config::default();
        let day = CanteenDayResponse::decl(&config);
        assert!(day.contains("id: number"), "{day}");
        assert!(day.contains("date: CalendarDate"), "{day}");
        assert!(day.contains("weekday: Weekday"), "{day}");
        assert!(day.contains("dishes: Array<CanteenDayDish>"), "{day}");
        assert!(!day.contains("bigint"), "{day}");
        let dish = CanteenDayDish::decl(&config);
        assert!(dish.contains("id: number"), "{dish}");
        assert!(dish.contains("course: DishCourse"), "{dish}");
        let weekday = Weekday::decl(&config);
        assert!(
            weekday.contains(
                r#""monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday""#
            ),
            "{weekday}"
        );
    }
}
