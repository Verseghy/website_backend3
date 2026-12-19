//! Wire types of the canteen's days, „menzanapok” (parity CAN-01, CAN-02,
//! CAN-04; ADR 0018 §4.5, §4.6).
//!
//! `GET /api/admin/canteen-days` answers a
//! `ListResponse<CanteenDayResponse>` (`super::list`), whose rows carry
//! `deleted` only in the list of the trash (`trashed=true`, ADR 0011 §8),
//! and `GET /api/admin/canteen-days/{id}` one [`CanteenDayResponse`]. The
//! delete and the restore answer the day too; a restore that the date of
//! another live day or the day's dishes refuse is answered with
//! [`restore_refusal_envelope`] (ADR 0011 §3, ADR 0018 §4.1).
//! `POST /api/admin/canteen-days` and `PUT /api/admin/canteen-days/{id}`, the
//! single-day form's saves, read a [`CanteenDayRequest`], which the write
//! contract of `super::write` reads (only its declared members, from a JSON
//! object only, parity SHR-10), and answer the saved day as a
//! [`CanteenDayResponse`] with the `version` that the next edit states (ADR
//! 0064). A refused save is answered with [`canteen_day_input_envelope`]:
//! the shared field envelope for the date, `canteen.dish_count` on the
//! dishes and `canteen.dish_repeated` on a slot; a date that another live
//! day has with [`date_taken_envelope`]. The week editor's routes come with
//! their own slice.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    dishes::DishCourse,
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::DeletionResponse,
    write::{deserialize_object, field_error_envelope},
};
use crate::{
    domain::{
        canteen::{CanteenDayInputError, DATE_FIELD, DayDish, RestoreRefusal},
        dishes::day_label,
    },
    dtos::shared::CalendarDate,
};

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

/// A canteen day as the admin reads it, in the „Menzanapok” list and on the
/// day's own form.
///
/// The list sorts on `date` and `id` only; it refuses a sort on any other
/// field, the weekday and the dishes included.
// The doc comment above is exported into the TypeScript binding. The other
// audit columns are left out: the history panel reads them from the
// revisions (ADR 0011 §8).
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
    /// The ids of the same dishes in the order of the day's slots, which the
    /// form's slots show: the first is in the first slot. A save sends them
    /// back as its `dish_ids`.
    #[ts(type = "Array<number>")]
    pub dish_ids: Vec<i64>,
    /// The version of the record that this answer shows, its `updated_at` as
    /// an RFC 3339 instant in UTC: an update sends it back unchanged as
    /// `version` (ADR 0064). Compare it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// The body of a canteen day save, `POST /api/admin/canteen-days` (create)
/// and `PUT /api/admin/canteen-days/{id}` (edit): the day and the dishes of
/// the single-day form's slots.
///
/// Read only from a JSON object with exactly these two members: any other
/// member, such as the record's `id` or its `dishes`, is refused, so send
/// only these. The date is required: `null` is refused at the date. The
/// dishes are the ids of the slots' dishes in the slots' order, `null` for an
/// empty slot, at most three entries, of which 2 or 3 name a dish, each
/// dish once; the day keeps them in that order, the empty slots skipped.
// The doc comment above is exported into the TypeScript binding. The
// members are spelt as `domain::canteen::DATE_FIELD` and `DISH_IDS_FIELD`,
// the `field` of a refusal; the tests below hold them together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenDayRequest {
    /// The calendar day, or `null` for a form whose date is empty, which is
    /// refused at the date.
    pub date: Option<CalendarDate>,
    /// The ids of the slots' dishes, in the slots' order; `null` for an
    /// empty slot.
    #[ts(type = "Array<number | null>")]
    pub dish_ids: Vec<Option<i64>>,
}

/// The members of a [`CanteenDayRequest`], read by serde's derive.
///
/// The derive refuses a missing, repeated or wrongly typed member, a date
/// that is not `YYYY-MM-DD`, an id that is not a whole number, and, through
/// `deny_unknown_fields`, an unknown member (parity SHR-10; research:
/// DECISIONS R15 (D74)).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CanteenDayFields {
    // Required, though it may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a body without a date is
    // refused whole, as one that misspells it is. A `null` date is read, and
    // refused by the domain at the date.
    #[serde(deserialize_with = "Option::deserialize")]
    date: Option<CalendarDate>,
    dish_ids: Vec<Option<i64>>,
}

impl<'de> Deserialize<'de> for CanteenDayRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let CanteenDayFields { date, dish_ids } = deserialize_object(
            deserializer,
            "a JSON object with the members date and dish_ids",
        )?;
        Ok(Self { date, dish_ids })
    }
}

/// The admin error envelope for a canteen day save that was refused before
/// the database was asked (ADR 0021 §4): a `422` on the refused field.
///
/// - `error`: the refusal.
///
/// A date that is missing or cannot be stored is a shared rule
/// ([`field_error_envelope`]) on `date`. A save without 2 or 3 dishes is the
/// canteen's own `canteen.dish_count` on `dish_ids` (ADR 0018 §4.1), which
/// the form shows below its slots, and a dish in two slots
/// `canteen.dish_repeated` on the later slot's path, such as `dish_ids.2`.
/// Neither has `params`: the message says the rule.
#[must_use]
pub fn canteen_day_input_envelope(error: &CanteenDayInputError) -> ErrorEnvelope {
    let code = match error {
        CanteenDayInputError::Field(error) => return field_error_envelope(error),
        CanteenDayInputError::DishCount => ErrorCode::CanteenDishCount,
        CanteenDayInputError::DishRepeated { .. } => ErrorCode::CanteenDishRepeated,
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(error.field().to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The admin error envelope for a date that another live canteen day has
/// (`409 canteen.date_taken`, ADR 0018 §4.1).
///
/// `field` is `date`, so the form shows the message at the date input,
/// which shows the date too; so the envelope has no `params`, and the
/// message is ADR 0018's „Erre a napra már van étlap.” A day in the trash
/// does not hold its date: the unique index `canteen_days_live_date`
/// decides.
#[must_use]
pub fn date_taken_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(DATE_FIELD.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::CanteenDateTaken)
    }
}

/// The admin error envelope for a restore of a canteen day in the trash
/// whose date another live day has (`409 canteen.restore_date_taken`, ADR
/// 0011 §3, ADR 0018 §4.1).
///
/// - `date`: the trashed day's calendar day, which the live day has too.
///
/// `field` is `null`: a restore sends no field, so the admin shows the
/// message as a notification, which names the date, `date`, as ADR 0021 §5
/// writes a day (`crate::domain::dishes::day_label`). The date is what names
/// the live day in the way, so nothing is read after the index's refusal.
fn restore_date_taken_envelope(date: NaiveDate) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([("date".to_owned(), ErrorParam::Text(day_label(date)))]),
        ..ErrorEnvelope::new(ErrorCode::CanteenRestoreDateTaken)
    }
}

/// The admin error envelope for a restore of a canteen day that its date
/// or its dishes refuse (ADR 0011 §3, ADR 0018 §4.1).
///
/// - `refusal`: why: another live day has the date
///   (`409 canteen.restore_date_taken`, with `date`, the day as ADR 0021 §5
///   writes it), the day does not hold 2 or 3 dishes
///   (`409 canteen.restore_dish_count`, with `count`, the number it holds),
///   or dishes of the day are in the trash (`409
///   canteen.restore_dish_trashed`, with `dishes`, their names in quotation
///   marks in the order of the day's slots,
///   `domain::trash::Dependents::named`).
///
/// `field` is `null`: a restore sends no field.
#[must_use]
pub fn restore_refusal_envelope(refusal: &RestoreRefusal) -> ErrorEnvelope {
    match refusal {
        RestoreRefusal::DateTaken { date } => restore_date_taken_envelope(*date),
        RestoreRefusal::DishCount { count } => ErrorEnvelope {
            params: BTreeMap::from([(
                "count".to_owned(),
                // At most a handful: a day has at most three slots.
                ErrorParam::Number(i64::try_from(*count).unwrap_or(i64::MAX)),
            )]),
            ..ErrorEnvelope::new(ErrorCode::CanteenRestoreDishCount)
        },
        RestoreRefusal::DishesTrashed { dishes } => ErrorEnvelope {
            params: BTreeMap::from([("dishes".to_owned(), ErrorParam::Text(dishes.named()))]),
            ..ErrorEnvelope::new(ErrorCode::CanteenRestoreDishTrashed)
        },
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, NaiveDate};
    use serde_json::json;

    use super::*;
    use crate::domain::{
        budapest::CHRONO_TZ_LAST_CHANGE_YEAR,
        canteen::DISH_IDS_FIELD,
        dishes,
        input::{FieldError, FieldRule},
        trash::Dependents,
    };
    use crate::dtos::admin::history::ActorResponse;

    #[test]
    fn a_canteen_day_serializes_with_its_date_weekday_dishes_slots_and_version() {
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
            // The main dish is in the first slot, the soup in the second.
            dish_ids: vec![8, 3],
            version: "2026-12-11T08:15:30.123456Z".parse().expect("RFC 3339"),
            deleted: None,
        };
        let mut sent = json!({
            "id": 12,
            "date": "2026-09-01",
            "weekday": "tuesday",
            "dishes": [
                {"id": 3, "name": "Gulyásleves", "course": "soup"},
                {"id": 8, "name": "Rántott sajt", "course": "main_dish"},
            ],
            "dish_ids": [8, 3],
            "version": "2026-12-11T08:15:30.123456Z",
        });
        // Every answer but the list of the trash leaves `deleted` out.
        assert_eq!(serde_json::to_value(&day).expect("serializes"), sent);
        let trashed = CanteenDayResponse {
            deleted: Some(DeletionResponse {
                at: "2026-12-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..day
        };
        sent["deleted"] = json!({"at": "2026-12-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), sent);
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
        assert!(day.contains("dish_ids: Array<number>"), "{day}");
        assert!(day.contains("version: string"), "{day}");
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

    #[test]
    fn a_request_has_exactly_the_date_and_the_slots() {
        let request: CanteenDayRequest = serde_json::from_value(json!({
            DATE_FIELD: "2026-09-05",
            DISH_IDS_FIELD: [4, null, 9],
        }))
        .expect("valid");
        // Read as sent: the slots and their order are the domain's
        // (`CanteenDayInput::check`).
        assert_eq!(
            request,
            CanteenDayRequest {
                date: Some("2026-09-05".parse().expect("a day")),
                dish_ids: vec![Some(4), None, Some(9)],
            }
        );
        // A `null` date is read, and refused by the domain at the date, so
        // the refusal names the field to fix; so are lists of any length.
        let no_date: CanteenDayRequest =
            serde_json::from_value(json!({ DATE_FIELD: null, DISH_IDS_FIELD: [] })).expect("valid");
        assert_eq!(no_date.date, None);
        assert_eq!(no_date.dish_ids, Vec::<Option<i64>>::new());
        let four: CanteenDayRequest = serde_json::from_value(
            json!({ DATE_FIELD: "2026-09-05", DISH_IDS_FIELD: [1, 2, 3, 4] }),
        )
        .expect("valid");
        assert_eq!(four.dish_ids.len(), 4);
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the two fields (`id`,
        // `weekday`, `dishes`, `version` outside an update), the audit and
        // trash columns, backend1's name of the dishes and a typo.
        for extra in [
            "id",
            "weekday",
            "dishes",
            "version",
            "updated_at",
            "deleted_at",
            "menus",
            "Date",
        ] {
            let mut body = json!({"date": "2026-09-05", "dish_ids": [1, 2, null]});
            body[extra] = json!(1);
            let error = serde_json::from_value::<CanteenDayRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_repeated_or_mistyped_member_and_non_objects() {
        for body in [
            r#"{"date":"2026-09-05"}"#,
            r#"{"dish_ids":[1,2]}"#,
            r#"{"date":"2026-09-05","dish_ids":null}"#,
            r#"{"date":"2026-09-05","dish_ids":[1,"2"]}"#,
            r#"{"date":"2026-09-05","dish_ids":[1,2.5]}"#,
            r#"{"date":"2026-09-05","dish_ids":[1,[2]]}"#,
            r#"{"date":"2026-09-05","dish_ids":{"0":1,"1":2}}"#,
            r#"{"date":"2026-09-05","dish_ids":[1,9223372036854775808]}"#,
            // The date is only the calendar day `YYYY-MM-DD`.
            r#"{"date":"2026. 09. 05.","dish_ids":[1,2]}"#,
            r#"{"date":"2026-09-05T00:00:00+02:00","dish_ids":[1,2]}"#,
            r#"{"date":"2026-02-30","dish_ids":[1,2]}"#,
            r#"{"date":20260905,"dish_ids":[1,2]}"#,
            r#"{"date":"2026-09-05","date":"2026-09-06","dish_ids":[1,2]}"#,
            r#"{"date":"2026-09-05","dish_ids":[1,2],"dish_ids":[3,4]}"#,
            r#"["2026-09-05",[1,2]]"#,
            r#""2026-09-05""#,
            "null",
            "{}",
        ] {
            assert!(
                serde_json::from_str::<CanteenDayRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn the_request_binding_has_a_nullable_day_and_nullable_slots() {
        let declaration = CanteenDayRequest::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("date: CalendarDate | null"),
            "{declaration}"
        );
        assert!(
            declaration.contains("dish_ids: Array<number | null>"),
            "{declaration}"
        );
        assert!(!declaration.contains("bigint"), "{declaration}");
        assert!(!declaration.contains("date?"), "{declaration}");
    }

    #[test]
    fn a_refused_dish_list_is_the_canteens_own_and_the_date_a_shared_rule() {
        let count = canteen_day_input_envelope(&CanteenDayInputError::DishCount);
        assert_eq!(count.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&count).expect("serializes"),
            json!({
                "error": "canteen.dish_count",
                "description": "dish_ids holds a day's dishes in at most 3 slots, of which 2 or 3 \
                                hold a dish",
                "field": "dish_ids",
                "params": {},
            })
        );
        let repeated = canteen_day_input_envelope(&CanteenDayInputError::DishRepeated { slot: 2 });
        assert_eq!(repeated.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&repeated).expect("serializes"),
            json!({
                "error": "canteen.dish_repeated",
                "description": "dish_ids.2 holds a dish of an earlier slot: a dish is on a day once",
                "field": "dish_ids.2",
                "params": {},
            })
        );
        for error in [
            FieldError::new(DATE_FIELD, FieldRule::Required),
            FieldError::new(
                DATE_FIELD,
                FieldRule::InvalidDay {
                    max_year: CHRONO_TZ_LAST_CHANGE_YEAR,
                },
            ),
        ] {
            assert_eq!(
                canteen_day_input_envelope(&CanteenDayInputError::Field(error)),
                field_error_envelope(&error)
            );
        }
    }

    #[test]
    fn a_taken_date_is_a_409_at_the_date_without_params() {
        let envelope = date_taken_envelope();
        assert_eq!(envelope.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "canteen.date_taken",
                "description": "Another canteen day has this date",
                "field": "date",
                "params": {},
            })
        );
    }

    #[test]
    fn a_restore_on_a_taken_date_is_a_409_that_names_the_date_and_no_field() {
        // ADR 0011 §3: a restore has no field, so the message names the
        // date, as ADR 0021 §5 writes a day.
        let date = NaiveDate::from_ymd_opt(2027, 1, 4).expect("a day");
        let envelope = restore_refusal_envelope(&RestoreRefusal::DateTaken { date });
        assert_eq!(envelope.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "canteen.restore_date_taken",
                "description": ErrorCode::CanteenRestoreDateTaken.default_description(),
                "field": null,
                "params": {"date": "2027. 01. 04."},
            })
        );
    }

    #[test]
    fn a_restore_that_its_dishes_refuse_is_a_409_with_the_count_or_the_dishes() {
        let count = restore_refusal_envelope(&RestoreRefusal::DishCount { count: 1 });
        assert_eq!(count.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&count).expect("serializes"),
            json!({
                "error": "canteen.restore_dish_count",
                "description": ErrorCode::CanteenRestoreDishCount.default_description(),
                "field": null,
                "params": {"count": 1},
            })
        );
        let trashed = restore_refusal_envelope(&RestoreRefusal::DishesTrashed {
            dishes: Dependents {
                total: 2,
                names: vec!["Gulyásleves".to_owned(), "Almás pite".to_owned()],
            },
        });
        assert_eq!(trashed.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&trashed).expect("serializes"),
            json!({
                "error": "canteen.restore_dish_trashed",
                "description": ErrorCode::CanteenRestoreDishTrashed.default_description(),
                "field": null,
                "params": {"dishes": "„Gulyásleves”, „Almás pite”"},
            })
        );
    }
}
