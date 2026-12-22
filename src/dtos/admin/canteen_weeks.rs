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
//! 0064, ADR 0018 §4.4). The calendar days are `CalendarDate`s, `YYYY-MM-DD`
//! (ADR 0010), and the week is its ISO year and number, never a text that
//! the server formats; the admin writes the label „2026. 44. hét (okt. 26. –
//! okt. 30.)” itself (ADR 0021 §5).
//!
//! `PUT /api/admin/canteen-weeks/{isoYear}/{isoWeek}`, the week save (ADR
//! 0018 §4.4), takes a [`CanteenWeekRequest`]: one [`CanteenWeekDayRequest`]
//! per row of the grid, each with its date, the day that the page loaded on
//! it with that day's `version` ([`LoadedCanteenDay`]), and the dishes of its
//! three slots, and answers the saved week as a [`CanteenWeekResponse`]. Its
//! refusals name the row's field by its path in the request,
//! `days.<row>.<field>` ([`week_save_envelope`], [`unavailable_dish_envelope`]),
//! and a week that changed since it was loaded is `409 record_changed`
//! without a field ([`week_changed_envelope`], ADR 0064 §6). The week has no
//! `overwrite` and no `revert_of`: its `409` reloads the week, and a day's
//! revisions are its single-day form's.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    canteen_days::{CanteenDayResponse, Weekday, canteen_day_input_envelope},
    error::{ErrorCode, ErrorEnvelope},
    write::deserialize_object,
};
use crate::{
    domain::canteen::{
        week::CanteenWeek,
        week_save::{LoadedDay, UnavailableDish, WeekChanged, WeekRow, WeekSaveError},
    },
    dtos::shared::CalendarDate,
};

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

/// A week save: the rows of the week's Monday to Friday that the grid
/// holds, in any order.
///
/// Read only from a JSON object with exactly the member `days`. Each date
/// is a Monday to Friday of the week that the path names, each at most
/// once; a date that the request leaves out is left as it is. The whole
/// save is one transaction: it is refused or written as a whole.
// The doc comment above is exported into the TypeScript binding. The member
// is spelt as `domain::canteen::week_save::DAYS_FIELD`, the first segment of
// a refusal's `field`; the tests below hold them together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenWeekRequest {
    /// The rows; `field` names one by its index here, as `days.2.date`.
    pub days: Vec<CanteenWeekDayRequest>,
}

impl CanteenWeekRequest {
    /// The rows as the domain checks them
    /// (`domain::canteen::week_save::CheckedWeek::check`), in the request's
    /// order.
    #[must_use]
    pub fn rows(&self) -> Vec<WeekRow> {
        self.days
            .iter()
            .map(|day| WeekRow {
                date: day.date.date(),
                loaded: day.loaded.map(|loaded| LoadedDay {
                    id: loaded.id,
                    version: loaded.version,
                }),
                dish_ids: day.dish_ids.clone(),
            })
            .collect()
    }
}

/// The members of a [`CanteenWeekRequest`], read by serde's derive, which
/// refuses a missing, repeated or unknown member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CanteenWeekFields {
    days: Vec<CanteenWeekDayRequest>,
}

impl<'de> Deserialize<'de> for CanteenWeekRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let CanteenWeekFields { days } =
            deserialize_object(deserializer, "a JSON object with the member days")?;
        Ok(Self { days })
    }
}

/// One row of a week save: a Monday to Friday of the week with the dishes
/// of its three slots.
///
/// Read only from a JSON object with exactly these three members. A row
/// whose slots are all `null` has no menu: its loaded day moves to the
/// trash when it stores a dish, and a row without one writes nothing. A row
/// whose slots hold the dishes that its loaded day stores, in their order,
/// writes nothing either and is held to no rule of the dishes, so a day
/// stored with one dish, or with a dish that is in the trash now, may stay
/// as it is, and so does a day stored without a dish whose slots are all
/// `null`. Any other row holds 2 or 3 dishes in at most three slots, each
/// dish once, as the single-day form's `CanteenDayRequest`, and every dish
/// is live.
// The doc comment above is exported into the TypeScript binding. The members
// `date` and `dish_ids` are spelt as `domain::canteen::DATE_FIELD` and
// `DISH_IDS_FIELD`, the `field` of a refusal; the tests below hold them
// together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenWeekDayRequest {
    /// The row's calendar day, `YYYY-MM-DD`.
    pub date: CalendarDate,
    /// The day that the row showed when the page loaded the week, with its
    /// `version`, or `null` for a row that had none. Required: a save whose
    /// loaded day was saved again, moved to the trash or deleted meanwhile
    /// is refused as a whole with `409 record_changed`.
    pub loaded: Option<LoadedCanteenDay>,
    /// The ids of the slots' dishes, in the slots' order; `null` for an
    /// empty slot.
    #[ts(type = "Array<number | null>")]
    pub dish_ids: Vec<Option<i64>>,
}

/// The members of a [`CanteenWeekDayRequest`], read by serde's derive,
/// which refuses a missing, repeated, wrongly typed or unknown member and a
/// date that is not `YYYY-MM-DD`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CanteenWeekDayFields {
    date: CalendarDate,
    // Required, though it may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a row that forgot its
    // loaded day is refused whole instead of being taken for a new day.
    #[serde(deserialize_with = "Option::deserialize")]
    loaded: Option<LoadedCanteenDay>,
    dish_ids: Vec<Option<i64>>,
}

impl<'de> Deserialize<'de> for CanteenWeekDayRequest {
    /// Reads a row from a JSON object only ([`deserialize_object`] says
    /// why).
    ///
    /// - `deserializer`: the row's JSON value.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let CanteenWeekDayFields {
            date,
            loaded,
            dish_ids,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members date, loaded and dish_ids",
        )?;
        Ok(Self {
            date,
            loaded,
            dish_ids,
        })
    }
}

/// The canteen day that a row of the week held when the page loaded it.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct LoadedCanteenDay {
    /// The day's id, as the week sent it.
    #[ts(type = "number")]
    pub id: i64,
    /// The day's `version` as the week sent it, which the save compares
    /// with the stored one (ADR 0064): equal, or the whole save is refused.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
}

/// The members of a [`LoadedCanteenDay`], read by serde's derive.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoadedCanteenDayFields {
    id: i64,
    version: DateTime<Utc>,
}

impl<'de> Deserialize<'de> for LoadedCanteenDay {
    /// Reads a loaded day from a JSON object only ([`deserialize_object`]
    /// says why).
    ///
    /// - `deserializer`: the loaded day's JSON value.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let LoadedCanteenDayFields { id, version } = deserialize_object(
            deserializer,
            "a JSON object with the members id and version",
        )?;
        Ok(Self { id, version })
    }
}

/// The admin error envelope for a week save that was refused for a rule of
/// one of its rows (ADR 0021 §4): a `422` on the refused row's field, named
/// by its path in the request. Most are refused before the database is
/// asked; a loaded day's row with a single dish that is not the day's stored
/// one, once the stored day has been read.
///
/// - `error`: the refusal.
///
/// A date outside the week's Monday to Friday is
/// `canteen.date_outside_week` and a date of an earlier row
/// `canteen.date_repeated`, each on the row's `date`, such as
/// `days.2.date`. A row's dishes answer the single-day form's codes
/// ([`canteen_day_input_envelope`]) on the row's paths: `canteen.dish_count`
/// on `days.2.dish_ids` and `canteen.dish_repeated` on the later slot,
/// `days.2.dish_ids.1`. None has `params`.
#[must_use]
pub fn week_save_envelope(error: &WeekSaveError) -> ErrorEnvelope {
    let envelope = match error {
        WeekSaveError::DateOutsideWeek { .. } => {
            ErrorEnvelope::new(ErrorCode::CanteenDateOutsideWeek)
        }
        WeekSaveError::DateRepeated { .. } => ErrorEnvelope::new(ErrorCode::CanteenDateRepeated),
        WeekSaveError::Day { error, .. } => canteen_day_input_envelope(error),
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(error.field()),
        ..envelope
    }
}

/// The admin error envelope for a dish of a week save that is not live: the
/// shared `422 field_unavailable_record` on the slot's path in the request,
/// such as `days.2.dish_ids.1`, as the single-day form names its slot.
///
/// - `dish`: the first such dish, by row and slot.
#[must_use]
pub fn unavailable_dish_envelope(dish: UnavailableDish) -> ErrorEnvelope {
    let field = dish.field();
    ErrorEnvelope {
        description: format!("{field} names a dish that is not live: it is in the trash or gone"),
        field: Some(field),
        ..ErrorEnvelope::new(ErrorCode::FieldUnavailableRecord)
    }
}

/// The admin error envelope for a week save based on a week that changed
/// since it was loaded: the shared `409 record_changed` (ADR 0064 §6),
/// without a field or `params`, so the admin reads the week again and
/// shows the message. The description names the date.
///
/// - `error`: the refusal, with the first changed row's date.
#[must_use]
pub fn week_changed_envelope(error: WeekChanged) -> ErrorEnvelope {
    ErrorEnvelope {
        description: error.to_string(),
        ..ErrorEnvelope::new(ErrorCode::RecordChanged)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, TimeZone};
    use serde_json::json;

    use super::*;
    use crate::domain::canteen::{
        CanteenDayInputError, DATE_FIELD, DISH_IDS_FIELD, week_save::DAYS_FIELD,
    };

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

    /// A calendar day of the tests.
    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a calendar day")
    }

    /// The week save of `body`, or serde's refusal.
    fn read(body: &serde_json::Value) -> Result<CanteenWeekRequest, serde_json::Error> {
        serde_json::from_value(body.clone())
    }

    #[test]
    fn a_week_save_reads_its_rows_with_their_loaded_days() {
        // The members are spelt as the refusals' paths name them.
        assert_eq!(DAYS_FIELD, "days");
        assert_eq!((DATE_FIELD, DISH_IDS_FIELD), ("date", "dish_ids"));
        let body = json!({
            DAYS_FIELD: [
                {
                    DATE_FIELD: "2026-12-28",
                    "loaded": { "id": 7, "version": "2026-12-11T08:00:00.000001Z" },
                    DISH_IDS_FIELD: [12, null, 10],
                },
                { DATE_FIELD: "2026-12-29", "loaded": null, DISH_IDS_FIELD: [] },
            ],
        });
        let request = read(&body).expect("a valid body");
        let version = Utc
            .with_ymd_and_hms(2026, 12, 11, 8, 0, 0)
            .single()
            .expect("an instant")
            + chrono::TimeDelta::microseconds(1);
        assert_eq!(
            request.rows(),
            [
                WeekRow {
                    date: day(2026, 12, 28),
                    loaded: Some(LoadedDay { id: 7, version }),
                    dish_ids: vec![Some(12), None, Some(10)],
                },
                WeekRow {
                    date: day(2026, 12, 29),
                    loaded: None,
                    dish_ids: Vec::new(),
                },
            ]
        );
        assert_eq!(
            read(&json!({ "days": [] })).expect("an empty save").rows(),
            Vec::new()
        );
    }

    #[test]
    fn a_week_save_reads_only_objects_with_exactly_their_members() {
        let row = json!({ "date": "2026-12-28", "loaded": null, "dish_ids": [1, 2, null] });
        for body in [
            // Not an object, or an object read from an array.
            json!([[row]]),
            json!({ "days": [["2026-12-28", null, [1, 2]]] }),
            json!({ "days": [{ "date": "2026-12-28", "loaded": [7, "2026-12-11T08:00:00Z"], "dish_ids": [] }] }),
            // A missing member: `loaded` is required, though it may be null.
            json!({}),
            json!({ "days": [{ "date": "2026-12-28", "dish_ids": [1, 2] }] }),
            json!({ "days": [{ "date": "2026-12-28", "loaded": { "id": 7 }, "dish_ids": [] }] }),
            // An unknown or repeated member.
            json!({ "days": [], "overwrite": true }),
            json!({ "days": [{ "date": "2026-12-28", "loaded": null, "dish_ids": [], "id": 7 }] }),
            json!({ "days": [{ "date": "2026-12-28", "loaded": { "id": 7, "version": "2026-12-11T08:00:00Z", "updated_at": "x" }, "dish_ids": [] }] }),
            // A date or a version that is not in its form, an id that is not
            // a whole number.
            json!({ "days": [{ "date": "2026-12-28T00:00:00Z", "loaded": null, "dish_ids": [] }] }),
            json!({ "days": [{ "date": null, "loaded": null, "dish_ids": [] }] }),
            json!({ "days": [{ "date": "2026-12-28", "loaded": { "id": 7, "version": "tegnap" }, "dish_ids": [] }] }),
            json!({ "days": [{ "date": "2026-12-28", "loaded": null, "dish_ids": [1.5, 2] }] }),
        ] {
            assert!(read(&body).is_err(), "{body}");
        }
        let repeated = r#"{"days":[],"days":[]}"#;
        assert!(serde_json::from_str::<CanteenWeekRequest>(repeated).is_err());
        assert!(read(&json!({ "days": [row] })).is_ok());
    }

    #[test]
    fn a_refused_row_is_named_by_its_path_in_the_request() {
        let outside = week_save_envelope(&WeekSaveError::DateOutsideWeek { row: 2 });
        assert_eq!(
            serde_json::to_value(&outside).expect("serialisable"),
            json!({
                "error": "canteen.date_outside_week",
                "description": "days.2.date is not a Monday to Friday of the week that the path names",
                "field": "days.2.date",
                "params": {},
            })
        );
        let repeated = week_save_envelope(&WeekSaveError::DateRepeated { row: 4 });
        assert_eq!(repeated.error, ErrorCode::CanteenDateRepeated);
        assert_eq!(repeated.field.as_deref(), Some("days.4.date"));
        let count = week_save_envelope(&WeekSaveError::Day {
            row: 1,
            error: CanteenDayInputError::DishCount,
        });
        assert_eq!(count.error, ErrorCode::CanteenDishCount);
        assert_eq!(count.field.as_deref(), Some("days.1.dish_ids"));
        assert!(count.params.is_empty());
        let twice = week_save_envelope(&WeekSaveError::Day {
            row: 0,
            error: CanteenDayInputError::DishRepeated { slot: 2 },
        });
        assert_eq!(twice.error, ErrorCode::CanteenDishRepeated);
        assert_eq!(twice.field.as_deref(), Some("days.0.dish_ids.2"));
        assert_eq!(
            twice.description,
            "days.0: dish_ids.2 holds a dish of an earlier slot: a dish is on a day once"
        );
    }

    #[test]
    fn a_dish_that_is_not_live_is_refused_at_its_slot_s_path() {
        let envelope = unavailable_dish_envelope(UnavailableDish { row: 3, slot: 1 });
        assert_eq!(envelope.error, ErrorCode::FieldUnavailableRecord);
        assert_eq!(envelope.error.status(), 422);
        assert_eq!(envelope.field.as_deref(), Some("days.3.dish_ids.1"));
        assert!(envelope.params.is_empty());
    }

    #[test]
    fn a_changed_week_is_the_shared_record_changed_without_a_field() {
        // ADR 0064 §6: the week save answers the same 409 record_changed.
        let envelope = week_changed_envelope(WeekChanged {
            date: day(2026, 12, 30),
        });
        assert_eq!(
            serde_json::to_value(&envelope).expect("serialisable"),
            json!({
                "error": "record_changed",
                "description": "the canteen day of 2026-12-30 was saved, deleted or entered again \
                                since the week was loaded: read the week again",
                "field": null,
                "params": {},
            })
        );
        assert_eq!(envelope.error.status(), 409);
    }
}
