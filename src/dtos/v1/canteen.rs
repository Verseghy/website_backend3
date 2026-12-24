//! The canteen's menus in the public read API (public-api.md §6.6; parity
//! CAN-05, PUB-08; ADR 0018 §4).
//!
//! - [`CanteenDay`] is one canteen day with its dishes, the item of
//!   `GET /api/v1/canteen/{isoYear}/{isoWeek}` (§7.8), whose answer is an
//!   array of them.
//! - [`CanteenMenu`] is one dish of a day. The names are the public site's:
//!   the dish's name is `menu` and its course is `type`, the codes 0 soup,
//!   1 main dish and 2 dessert that `dishes.course` stores
//!   (`crate::domain::dishes::DishCourse::code`).
//! - [`CanteenWeek`] is one ISO week with its days, and
//!   [`CurrentCanteenWeeks`] the answer of `GET /api/v1/canteen/current`
//!   (§7.9): this week and the next, always two.
//! - [`CanteenWeekPath`] describes the two path parameters of §7.8 for the
//!   document. The handler reads them as text and checks them with
//!   `crate::domain::v1_params::iso_week`, so that every refused value gets
//!   the same `400 invalid_week` (§2.5), whatever axum would make of it.
//!
//! The members are the allow-list of ADR 0005: of a day, its id, calendar day
//! and dishes, never its audit columns, its version or its trash state; of a
//! dish, its id, name and course. A dish in the trash is never listed
//! (§7.8): the model's read leaves it out
//! (`crate::models::canteen_days::Model::live_rows_with_live_dishes_between`).
//!
//! The doc comments of the types and fields are published as the schemas'
//! descriptions, for API users (docs/design/openapi-spike.md §3, rule 5);
//! notes for the Rust reader are `//` comments. No field is an `Option`, so
//! rule 1's `required = true` has nothing to mark.

use serde::Serialize;
use utoipa::{IntoParams, ToSchema};

use crate::{
    domain::{canteen::DayDish, v1_params::IsoWeek},
    dtos::shared::CalendarDate,
};

/// One day of the canteen's menu: its date and the dishes served on it.
// Fields in the order of public-api.md §6.6, which serde writes them in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CanteenDay {
    /// The canteen day's id.
    pub id: i64,
    /// The day, in the school's calendar (Europe/Budapest). No two days of
    /// the canteen have the same date.
    pub date: CalendarDate,
    /// The dishes served on the day, by course (soup, main dish, dessert),
    /// and two dishes of one course in the order the editor gave them. Show
    /// them in this order. Can be `[]`: some days of the old site have no
    /// dishes.
    pub menus: Vec<CanteenMenu>,
}

impl CanteenDay {
    /// The wire form of a canteen day.
    ///
    /// - `id`: the day's id.
    /// - `date`: its calendar day, read from the stored Budapest midnight.
    /// - `dishes`: its dishes as `crate::domain::canteen::listed_dishes`
    ///   lists them, by course and then in slot order, which the answer
    ///   keeps (§6.6). Only the live ones: the caller leaves a dish in the
    ///   trash out (§7.8).
    #[must_use]
    pub fn new(id: i64, date: CalendarDate, dishes: Vec<DayDish>) -> Self {
        Self {
            id,
            date,
            menus: dishes.into_iter().map(CanteenMenu::from).collect(),
        }
    }
}

/// One dish of a canteen day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CanteenMenu {
    /// The dish's id. A dish served on several days has the same id on each.
    pub id: i64,
    /// The dish's name, for example `Zöldségleves`.
    pub menu: String,
    /// The dish's course: 0 soup, 1 main dish, 2 dessert.
    // `type` on the wire, the public site's name; `course` in Rust, as the
    // stored column is called. The bounds are the three courses.
    #[serde(rename = "type")]
    #[schema(minimum = 0, maximum = 2)]
    pub course: i16,
}

impl From<DayDish> for CanteenMenu {
    /// The wire form of a listed dish.
    ///
    /// - `dish`: the dish as `crate::domain::canteen::listed_dishes` lists
    ///   it, with its id, its stored name and its course, whose stored code
    ///   is the wire's `type`.
    fn from(dish: DayDish) -> Self {
        Self {
            id: dish.id,
            menu: dish.name,
            course: dish.course.code(),
        }
    }
}

/// One ISO week of the canteen's menu: the ISO week-numbering year, the week
/// and its days, Monday to Sunday, by date. Only the days that have a menu
/// are listed: a weekday without one is missing, not empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CanteenWeek {
    /// The ISO week-numbering year. In the last days of December or the
    /// first days of January it can differ from the calendar year: ISO week
    /// 1 of 2026 starts on 2025-12-29.
    #[schema(minimum = 1, maximum = 9999)]
    pub iso_year: i32,
    /// The ISO week of that year: 1 to 52, or 53 in a long ISO year.
    #[schema(minimum = 1, maximum = 53)]
    pub iso_week: u32,
    /// The week's days that have a menu, by date. `[]` for a week without
    /// any.
    pub days: Vec<CanteenDay>,
}

impl CanteenWeek {
    /// The wire form of one ISO week with its days.
    ///
    /// - `week`: the week, whose ISO year and number the answer names.
    /// - `days`: its days, by date, as the week's read lists them (§7.8).
    #[must_use]
    pub fn new(week: IsoWeek, days: Vec<CanteenDay>) -> Self {
        Self {
            iso_year: week.iso_year(),
            iso_week: week.iso_week(),
            days,
        }
    }
}

/// This ISO week and the next of the canteen's menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CurrentCanteenWeeks {
    /// Always two weeks: the ISO week that contains today in the school's
    /// time zone (Europe/Budapest), then the week after it. On Saturday and
    /// Sunday the first is still the week that contains today.
    // An array, so that no code can send one week or three. utoipa describes
    // it as an array of any length, so the attribute states the length.
    #[schema(min_items = 2, max_items = 2)]
    pub weeks: [CanteenWeek; 2],
}

impl CurrentCanteenWeeks {
    /// The wire form of the two current weeks.
    ///
    /// - `weeks`: this week and the next, in this order, each with its days
    ///   by date, as `crate::domain::canteen::current::CurrentWeeks::split`
    ///   gives them.
    #[must_use]
    pub fn new(weeks: [(IsoWeek, Vec<CanteenDay>); 2]) -> Self {
        Self {
            weeks: weeks.map(|(week, days)| CanteenWeek::new(week, days)),
        }
    }
}

/// The path parameters of one ISO week (public-api.md §2.5, §7.8).
// For the document only: the handler reads both segments as text and checks
// them with `v1_params::iso_week`, so that a value that is no number, or one
// that the types below could not hold, is the same `400 invalid_week`
// (§2.5), never axum's own rejection. The types bound nothing the check
// does not: `minimum` and `maximum` are §2.5's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Path, rename_all = "camelCase")]
pub struct CanteenWeekPath {
    /// The ISO week-numbering year, 1 to 9999. In the last days of December
    /// or the first days of January it can differ from the calendar year:
    /// ISO week 1 of 2026 starts on 2025-12-29.
    #[param(minimum = 1, maximum = 9999)]
    pub iso_year: u16,
    /// The ISO week of that year: 1 to 52, or 53 in a long ISO year. A week
    /// that the year does not have, such as 53 in 2025, is
    /// `400 invalid_week`.
    #[param(minimum = 1, maximum = 53)]
    pub iso_week: u8,
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::{IntoParams, PartialSchema};

    use super::*;
    use crate::domain::{dishes::DishCourse, v1_params};

    /// The calendar day `text`, `YYYY-MM-DD`.
    fn day(text: &str) -> CalendarDate {
        text.parse().expect("a calendar day")
    }

    /// A listed dish.
    fn dish(id: i64, name: &str, course: DishCourse) -> DayDish {
        DayDish {
            id,
            name: name.to_owned(),
            course,
        }
    }

    #[test]
    fn a_day_serializes_as_the_example_of_section_6_6() {
        let canteen_day = CanteenDay::new(
            1201,
            day("2026-09-28"),
            vec![
                dish(140, "Zöldségleves", DishCourse::Soup),
                dish(233, "Paprikás krumpli", DishCourse::MainDish),
                dish(51, "Túrós palacsinta", DishCourse::Dessert),
            ],
        );
        // The exact bytes: the field order of §6.6, UTF-8 as it is
        // (public-api.md §2.1) and the course as `type`.
        assert_eq!(
            serde_json::to_string(&canteen_day).expect("serializes"),
            concat!(
                r#"{"id":1201,"date":"2026-09-28","menus":["#,
                r#"{"id":140,"menu":"Zöldségleves","type":0},"#,
                r#"{"id":233,"menu":"Paprikás krumpli","type":1},"#,
                r#"{"id":51,"menu":"Túrós palacsinta","type":2}]}"#
            )
        );
    }

    #[test]
    fn a_day_without_dishes_has_an_empty_menu_list() {
        let canteen_day = CanteenDay::new(7, day("2019-09-04"), Vec::new());
        assert_eq!(
            serde_json::to_value(&canteen_day).expect("serializes"),
            json!({ "id": 7, "date": "2019-09-04", "menus": [] })
        );
    }

    #[test]
    fn a_day_keeps_the_order_of_its_listed_dishes() {
        // Two main dishes whose ids are the reverse of their slot order:
        // `listed_dishes` put them in slot order, and the answer keeps it.
        let canteen_day = CanteenDay::new(
            3,
            day("2026-01-02"),
            vec![
                dish(9, "Bableves", DishCourse::Soup),
                dish(31, "Rakott krumpli", DishCourse::MainDish),
                dish(30, "Lecsó", DishCourse::MainDish),
            ],
        );
        let ids: Vec<i64> = canteen_day.menus.iter().map(|menu| menu.id).collect();
        assert_eq!(ids, [9, 31, 30]);
    }

    #[test]
    fn every_course_has_its_stored_code_as_its_type() {
        for (course, code) in [
            (DishCourse::Soup, 0),
            (DishCourse::MainDish, 1),
            (DishCourse::Dessert, 2),
        ] {
            let menu = CanteenMenu::from(dish(1, "Étel", course));
            assert_eq!(menu.course, code, "{course:?}");
            assert_eq!(
                serde_json::to_value(&menu).expect("serializes")["type"],
                json!(code)
            );
        }
    }

    #[test]
    fn a_week_names_its_iso_year_and_week() {
        let week = v1_params::iso_week("2026", "53").expect("2026 is a long year");
        let canteen_week = CanteenWeek::new(
            week,
            vec![CanteenDay::new(1, day("2027-01-01"), Vec::new())],
        );
        // The example of public-api.md §7.9, with one day.
        assert_eq!(
            serde_json::to_string(&canteen_week).expect("serializes"),
            r#"{"isoYear":2026,"isoWeek":53,"days":[{"id":1,"date":"2027-01-01","menus":[]}]}"#
        );
        let first = v1_params::iso_week("2026", "1").expect("week 1");
        assert_eq!(
            serde_json::to_value(CanteenWeek::new(first, Vec::new())).expect("serializes"),
            json!({ "isoYear": 2026, "isoWeek": 1, "days": [] })
        );
    }

    #[test]
    fn the_current_weeks_serialize_as_the_example_of_section_7_9() {
        let this = v1_params::iso_week("2026", "53").expect("2026 is a long year");
        let next = this.next().expect("the first week of 2027");
        // Two weeks without a day: the bytes of public-api.md §7.9's example.
        assert_eq!(
            serde_json::to_string(&CurrentCanteenWeeks::new([
                (this, Vec::new()),
                (next, Vec::new()),
            ]))
            .expect("serializes"),
            concat!(
                r#"{"weeks":[{"isoYear":2026,"isoWeek":53,"days":[]},"#,
                r#"{"isoYear":2027,"isoWeek":1,"days":[]}]}"#
            )
        );
        // Each day stays in the week that it was given with.
        let weeks = CurrentCanteenWeeks::new([
            (
                this,
                vec![CanteenDay::new(1, day("2027-01-01"), Vec::new())],
            ),
            (
                next,
                vec![CanteenDay::new(2, day("2027-01-04"), Vec::new())],
            ),
        ]);
        let ids = weeks
            .weeks
            .map(|week| week.days.iter().map(|day| day.id).collect::<Vec<_>>());
        assert_eq!(ids, [[1], [2]]);
    }

    /// The property names of `schema`, sorted, and its required ones.
    fn properties(schema: &Value) -> (Vec<String>, Vec<String>) {
        let names = |member: &Value| -> Vec<String> {
            let mut names: Vec<String> = match member {
                Value::Object(map) => map.keys().cloned().collect(),
                Value::Array(items) => items
                    .iter()
                    .map(|name| name.as_str().expect("a name").to_owned())
                    .collect(),
                _ => panic!("no properties: {member}"),
            };
            names.sort();
            names
        };
        (names(&schema["properties"]), names(&schema["required"]))
    }

    #[test]
    fn the_schemas_require_exactly_the_fields_of_section_6_6() {
        let canteen_day = serde_json::to_value(CanteenDay::schema()).expect("serializes");
        let (names, required) = properties(&canteen_day);
        assert_eq!(names, ["date", "id", "menus"]);
        assert_eq!(required, names, "every field is always present (§2.1)");
        assert_eq!(
            canteen_day["properties"]["date"]["$ref"],
            "#/components/schemas/CalendarDate"
        );
        assert_eq!(
            canteen_day["properties"]["menus"]["items"]["$ref"],
            "#/components/schemas/CanteenMenu"
        );
        assert_eq!(canteen_day["properties"]["id"]["type"], "integer");

        let menu = serde_json::to_value(CanteenMenu::schema()).expect("serializes");
        let (names, required) = properties(&menu);
        assert_eq!(names, ["id", "menu", "type"]);
        assert_eq!(required, names);
        assert_eq!(menu["properties"]["menu"]["type"], "string");
        assert_eq!(menu["properties"]["type"]["type"], "integer");
        assert_eq!(menu["properties"]["type"]["minimum"], 0);
        assert_eq!(menu["properties"]["type"]["maximum"], 2);

        let week = serde_json::to_value(CanteenWeek::schema()).expect("serializes");
        let (names, required) = properties(&week);
        assert_eq!(names, ["days", "isoWeek", "isoYear"]);
        assert_eq!(required, names);
        assert_eq!(week["properties"]["isoYear"]["minimum"], 1);
        assert_eq!(week["properties"]["isoYear"]["maximum"], 9999);
        assert_eq!(week["properties"]["isoWeek"]["minimum"], 1);
        assert_eq!(week["properties"]["isoWeek"]["maximum"], 53);
        assert_eq!(
            week["properties"]["days"]["items"]["$ref"],
            "#/components/schemas/CanteenDay"
        );

        // §7.9: `weeks` always has exactly two entries.
        let current = serde_json::to_value(CurrentCanteenWeeks::schema()).expect("serializes");
        let (names, required) = properties(&current);
        assert_eq!(names, ["weeks"]);
        assert_eq!(required, names);
        let weeks = &current["properties"]["weeks"];
        assert_eq!(weeks["type"], "array");
        assert_eq!(weeks["minItems"], 2);
        assert_eq!(weeks["maxItems"], 2);
        assert_eq!(weeks["items"]["$ref"], "#/components/schemas/CanteenWeek");
    }

    #[test]
    fn the_path_parameters_are_the_two_of_section_7_8_with_their_ranges() {
        let parameters = CanteenWeekPath::into_params(|| None);
        let described: Vec<(String, Value)> = parameters
            .into_iter()
            .map(|parameter| {
                let value = serde_json::to_value(&parameter).expect("serializes");
                (parameter.name, value)
            })
            .collect();
        let names: Vec<&str> = described.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["isoYear", "isoWeek"]);
        for ((name, parameter), (minimum, maximum)) in described.iter().zip([(1, 9999), (1, 53)]) {
            assert_eq!(parameter["in"], "path", "{name}");
            assert_eq!(parameter["required"], json!(true), "{name}");
            assert_eq!(parameter["schema"]["type"], "integer", "{name}");
            assert_eq!(parameter["schema"]["minimum"], json!(minimum), "{name}");
            assert_eq!(parameter["schema"]["maximum"], json!(maximum), "{name}");
            assert!(
                parameter["description"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{name}"
            );
        }
    }

    /// A listed dish with an id, a name and any course.
    fn dishes() -> impl Strategy<Value = Vec<DayDish>> {
        proptest::collection::vec(
            (
                1_i64..=v1_params::MAX_ID,
                "[a-zA-Z0-9áéíóöőúüű \"\\\\|-]{0,20}",
                proptest::sample::select(DishCourse::ALL.to_vec()),
            )
                .prop_map(|(id, name, course)| DayDish { id, name, course }),
            0..8,
        )
    }

    proptest! {
        #[test]
        fn every_day_serializes_with_its_three_fields_and_its_dishes_in_order(
            id in 1_i64..=v1_params::MAX_ID,
            days_from_ce in 1_i32..=3_652_059,
            listed in dishes(),
        ) {
            let date = CalendarDate::new(
                NaiveDate::from_num_days_from_ce_opt(days_from_ce).expect("a day"),
            )
            .expect("a year from 1 to 9999");
            let value = serde_json::to_value(CanteenDay::new(id, date, listed.clone()))
                .expect("serializes");
            let menus: Vec<Value> = listed
                .iter()
                .map(|dish| json!({ "id": dish.id, "menu": dish.name, "type": dish.course.code() }))
                .collect();
            prop_assert_eq!(
                value,
                json!({ "id": id, "date": date.to_string(), "menus": menus })
            );
        }
    }
}
