//! Wire types of the canteen's dishes, „ételek” (parity DSH-01 to DSH-04;
//! ADR 0018 §4).
//!
//! `GET /api/admin/dishes` answers a `ListResponse<DishResponse>`
//! (`super::list`), and `GET /api/admin/dishes/{id}` one [`DishResponse`].
//! `POST /api/admin/dishes` and `PUT /api/admin/dishes/{id}` read a
//! [`DishRequest`], which the write contract of `super::write` reads (only
//! its declared members, from a JSON object only, parity SHR-10), and answer
//! the saved dish as a [`DishResponse`]. A refused field, the name or a course
//! that is `null`, is answered with the shared field envelope
//! (`super::write::field_error_envelope`). Names are not unique (DSH-03), so
//! neither save is refused for a name that another dish has.
//!
//! `DELETE /api/admin/dishes/{id}` (into the trash) and
//! `POST /api/admin/dishes/{id}/restore` read no body and answer the dish as
//! a [`DishResponse`]. The list of the trash (`trashed=true`) sends each dish
//! with `deleted`, when and by whom it was deleted (`super::trash`); no other
//! answer has the member. A delete while a live canteen day uses the dish,
//! and a purge while any day does, are refused with
//! [`has_days_envelope`], which names the days by their dates (DSH-04).
//!
//! The dish picker of a canteen day's slots (parity CAN-03, DSH-03; ADR
//! 0018 §4.3): `GET /api/admin/dishes/picker?q=&course=` answers a
//! [`DishPickerResponse`], the dishes grouped by course with their usage
//! counts and, for a repeated name, the last day each was used, as a
//! calendar day (`CalendarDate`); a refused query is a `422` that names the
//! parameter ([`picker_query_error_envelope`]). Its inline create, „Új étel”,
//! `POST /api/admin/dishes/picker`, reads a [`DishRequest`] and answers the
//! new dish as a [`DishResponse`], or refuses a name that a live dish of the
//! course has after case and accent folding with [`name_taken_envelope`],
//! whose `id` names that dish.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::DeletionResponse,
    write::deserialize_object,
};
use crate::{
    domain::{
        dish_picker::{PickerGroup, PickerQueryError},
        dishes,
        search_term::SearchTermError,
        trash::Dependents,
    },
    dtos::shared::{CalendarDate, WireTimeError},
};

/// The course of a dish: `soup` („Leves”), `main_dish` („Főétel”) or
/// `dessert` („Desszert”).
// The doc comment above is exported into the TypeScript binding. The
// database stores the course as the code 0, 1 or 2 of backend1, which the
// public API sends (public-api.md §6.6); the admin API names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum DishCourse {
    /// Soup, „Leves”.
    Soup,
    /// Main dish, „Főétel”.
    MainDish,
    /// Dessert, „Desszert”.
    Dessert,
}

impl From<DishCourse> for dishes::DishCourse {
    /// The domain's course of the wire's.
    ///
    /// - `course`: the course as the request sent it.
    fn from(course: DishCourse) -> Self {
        match course {
            DishCourse::Soup => Self::Soup,
            DishCourse::MainDish => Self::MainDish,
            DishCourse::Dessert => Self::Dessert,
        }
    }
}

impl From<dishes::DishCourse> for DishCourse {
    /// The wire's course of the domain's.
    ///
    /// - `course`: the stored course.
    fn from(course: dishes::DishCourse) -> Self {
        match course {
            dishes::DishCourse::Soup => Self::Soup,
            dishes::DishCourse::MainDish => Self::MainDish,
            dishes::DishCourse::Dessert => Self::Dessert,
        }
    }
}

/// A dish as the admin reads it, in the „Ételek” list and on the dish's own
/// form.
///
/// Its field names are the ones the list sorts on (`sort=name`,
/// `sort=course`, `sort=id`).
// The doc comment above is exported into the TypeScript binding. The other
// audit columns are left out: the history panel reads them from the
// revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DishResponse {
    /// The dish's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The dish's name, as the editors wrote it. Other dishes may have the
    /// same name.
    pub name: String,
    /// The dish's course.
    pub course: DishCourse,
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

/// The admin error envelope for a delete or a purge of a dish that canteen
/// days use (ADR 0011 §3, §6, ADR 0018 §4.1).
///
/// - `error`: [`ErrorCode::DishHasLiveDays`] for the delete,
///   [`ErrorCode::DishHasDays`] for the purge.
/// - `days`: the days, which the Hungarian message names by their dates
///   (`crate::domain::dishes::listed_days`), and how many there are.
///
/// `field` is `null`: neither step sends a field, so the admin shows the
/// message as a notification.
#[must_use]
pub fn has_days_envelope(error: ErrorCode, days: &Dependents) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([
            ("count".to_owned(), ErrorParam::Number(days.total)),
            (
                "days".to_owned(),
                ErrorParam::Text(dishes::listed_days(days)),
            ),
        ]),
        ..ErrorEnvelope::new(error)
    }
}

/// The admin error envelope of the picker's inline create of a dish whose
/// name a live dish of the course has, compared without regard to case and
/// accents (ADR 0018 §4.3): `409 dish.name_taken` on `name`.
///
/// - `id`: the id of that dish, which the picker offers instead.
/// - `name`: its name as stored, which the Hungarian message quotes; its
///   case and accents may differ from the name that was sent.
#[must_use]
pub fn name_taken_envelope(id: i64, name: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(dishes::NAME_FIELD.to_owned()),
        params: BTreeMap::from([
            ("id".to_owned(), ErrorParam::Number(id)),
            ("name".to_owned(), ErrorParam::Text(name.to_owned())),
        ]),
        ..ErrorEnvelope::new(ErrorCode::DishNameTaken)
    }
}

/// The dish picker's answer, `GET /api/admin/dishes/picker?q=&course=`: at
/// most 20 live dishes whose name contains the term, grouped by course, the
/// slot's course first and then the others in the order of a meal. A group
/// without a dish is left out, so no dish matched when `groups` is empty.
// The doc comment above is exported into the TypeScript binding. The limit
// is `domain::search_term::TYPE_AHEAD_LIMIT` (ADR 0020 §3) and the rules
// are `domain::dish_picker`'s (ADR 0018 §4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DishPickerResponse {
    /// The groups, in the picker's order of the courses.
    pub groups: Vec<DishPickerGroup>,
}

/// One course of the dish picker's answer.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DishPickerGroup {
    /// The course of every dish of the group.
    pub course: DishCourse,
    /// The dishes, the most used first, then by name in the Hungarian
    /// alphabet, then the newer first.
    pub dishes: Vec<DishPickerOption>,
}

/// One dish that the picker offers.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DishPickerOption {
    /// The dish's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The dish's name, as the editors wrote it.
    pub name: String,
    /// On how many canteen days the dish is, those in the trash left out:
    /// its usage count („12 napon”).
    #[ts(type = "number")]
    pub days: i64,
    /// The latest of those days, only where another dish of the course has
    /// the same name (compared without regard to case and accents), so that
    /// the two can be told apart; `null` otherwise, and for a dish on no day.
    pub last_used: Option<CalendarDate>,
    /// Whether the dish's name is the typed term, compared as the server
    /// compares names (without regard to case and accents); `false` for
    /// every dish while no term is typed. The picker offers „Új étel” for
    /// the term unless a dish of the slot's course has it, whose inline
    /// create the server would refuse (`dish.name_taken`).
    pub exact: bool,
}

impl DishPickerResponse {
    /// The wire form of the picker's groups.
    ///
    /// - `groups`: the groups as `crate::domain::dish_picker::picker_groups`
    ///   built them.
    ///
    /// # Errors
    ///
    /// The id of the first dish whose last day is no stored calendar day (no
    /// Budapest midnight, or a year outside 0001 to 9999), with the error: a
    /// defect in the stored data, which the caller reports as a server error.
    pub fn from_groups(groups: Vec<PickerGroup>) -> Result<Self, (i64, WireTimeError)> {
        let groups = groups
            .into_iter()
            .map(|group| {
                let dishes = group
                    .options
                    .into_iter()
                    .map(|option| {
                        let last_used = option
                            .last_used
                            .map(CalendarDate::from_midnight)
                            .transpose()
                            .map_err(|error| (option.id, error))?;
                        Ok(DishPickerOption {
                            id: option.id,
                            name: option.name,
                            days: option.days,
                            last_used,
                            exact: option.exact,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(DishPickerGroup {
                    course: group.course.into(),
                    dishes,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { groups })
    }
}

/// The admin error envelope of a refused picker query, a `422` that names
/// the parameter in `field`, with the codes of the list contract's query
/// (`super::list::list_query_error_envelope`): `unknown_filter` for a
/// parameter that the picker does not take, `invalid_filter` for a repeated
/// one and for a missing or unknown course, and `search.term_too_long` and
/// `search.invalid_term` for the term (ADR 0020 §3). The admin always sends
/// a valid query, so these meet only a hand-made request.
///
/// - `error`: the refusal of `crate::domain::dish_picker::PickerQuery::parse`.
#[must_use]
pub fn picker_query_error_envelope(error: &PickerQueryError) -> ErrorEnvelope {
    let code = match error {
        PickerQueryError::UnknownParameter(_) => ErrorCode::UnknownFilter,
        PickerQueryError::Repeated(_) | PickerQueryError::Course => ErrorCode::InvalidFilter,
        PickerQueryError::Term(SearchTermError::TooLong) => ErrorCode::SearchTermTooLong,
        PickerQueryError::Term(SearchTermError::InvalidCharacter) => ErrorCode::SearchInvalidTerm,
    };
    ErrorEnvelope {
        description: format!("the parameter {:?} {error}", error.parameter()),
        field: Some(error.parameter().to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The body of a dish save, `POST /api/admin/dishes` (create) and
/// `PUT /api/admin/dishes/{id}` (edit): the dish's two writable fields.
///
/// Read only from a JSON object with exactly these two members: any other
/// member, such as the record's `id`, is refused, so send only these. The
/// server trims the name, which then has 1 to 64 characters. The course is
/// one of the three; `null` is refused at the course (`field_required`), and
/// a body without the member is refused whole.
// The doc comment above is exported into the TypeScript binding. The
// members are spelt as `domain::dishes::NAME_FIELD` and `COURSE_FIELD`, the
// `field` of a refusal; the tests below hold the two together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DishRequest {
    /// The dish's name.
    pub name: String,
    /// The dish's course; `null` is refused at the course.
    pub course: Option<DishCourse>,
}

/// The members of a [`DishRequest`], read by serde's derive.
///
/// The derive refuses a missing, repeated or wrongly typed member, a course
/// that is none of the three and not `null`, and, through
/// `deny_unknown_fields`, an unknown member (parity SHR-10; research:
/// DECISIONS R15 (D74)).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DishFields {
    name: String,
    // Required, though it may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a body without the
    // member is refused whole, as one that misspells it is.
    #[serde(deserialize_with = "Option::deserialize")]
    course: Option<DishCourse>,
}

impl<'de> Deserialize<'de> for DishRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let DishFields { name, course } = deserialize_object(
            deserializer,
            "a JSON object with the members name and course",
        )?;
        Ok(Self { name, course })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::{
            dish_picker::{PickerOption, PickerQuery},
            dishes::{COURSE_FIELD, NAME_FIELD},
        },
        dtos::admin::history::ActorResponse,
    };

    #[test]
    fn a_dish_serializes_with_its_fields_and_version_and_a_deletion_in_the_trash() {
        let dish = DishResponse {
            id: 7,
            name: "Rántott sajt".to_owned(),
            course: DishCourse::MainDish,
            version: "2026-12-11T08:15:30.123456Z".parse().expect("RFC 3339"),
            deleted: None,
        };
        let mut json = json!({
            "id": 7,
            "name": "Rántott sajt",
            "course": "main_dish",
            "version": "2026-12-11T08:15:30.123456Z",
        });
        // Every answer but the list of the trash leaves `deleted` out.
        assert_eq!(serde_json::to_value(&dish).expect("serializes"), json);
        let trashed = DishResponse {
            deleted: Some(DeletionResponse {
                at: "2026-12-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..dish
        };
        json["deleted"] = json!({"at": "2026-12-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), json);
    }

    #[test]
    fn days_in_the_way_are_a_409_with_their_dates_and_their_number() {
        let days = Dependents {
            total: 7,
            names: vec!["2026. 12. 14.".to_owned(), "2026. 09. 01.".to_owned()],
        };
        for (code, wire) in [
            (ErrorCode::DishHasLiveDays, "dish.has_live_days"),
            (ErrorCode::DishHasDays, "dish.has_days"),
        ] {
            assert_eq!(code.status(), 409);
            assert_eq!(
                serde_json::to_value(has_days_envelope(code, &days)).expect("serializes"),
                json!({
                    "error": wire,
                    "description": code.default_description(),
                    "field": null,
                    "params": {"count": 7, "days": "2026. 12. 14., 2026. 09. 01., …"},
                })
            );
        }
    }

    #[test]
    fn the_courses_are_spelt_as_the_domain_spells_them() {
        // The wire, the revisions and the form's input hold one spelling.
        for course in dishes::DishCourse::ALL {
            let wire = DishCourse::from(course);
            assert_eq!(
                serde_json::to_value(wire).expect("serializes"),
                json!(course.as_str())
            );
            assert_eq!(dishes::DishCourse::from(wire), course);
        }
    }

    #[test]
    fn the_id_is_a_number_and_the_course_a_union_of_three_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let declaration = DishResponse::decl(&ts_rs::Config::default());
        assert!(declaration.contains("id: number"), "{declaration}");
        assert!(declaration.contains("course: DishCourse"), "{declaration}");
        // Optional: only the list of the trash sends it.
        assert!(
            declaration.contains("deleted?: DeletionResponse"),
            "{declaration}"
        );
        assert!(!declaration.contains("bigint"), "{declaration}");
        let course = DishCourse::decl(&ts_rs::Config::default());
        assert!(
            course.contains(r#""soup" | "main_dish" | "dessert""#),
            "{course}"
        );
    }

    #[test]
    fn a_request_has_exactly_the_name_and_the_course() {
        let request: DishRequest =
            serde_json::from_value(json!({ NAME_FIELD: " Gulyásleves ", COURSE_FIELD: "soup" }))
                .expect("valid");
        // Read as sent: trimming and checking are the domain's
        // (`DishInput::check`).
        assert_eq!(
            request,
            DishRequest {
                name: " Gulyásleves ".to_owned(),
                course: Some(DishCourse::Soup),
            }
        );
        // A `null` course is read, and refused by the domain at the course,
        // so the refusal names the field to fix.
        let no_course: DishRequest =
            serde_json::from_value(json!({ NAME_FIELD: "Gulyásleves", COURSE_FIELD: null }))
                .expect("valid");
        assert_eq!(no_course.course, None);
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the two fields (`id`,
        // `version` outside an update), the audit and trash columns,
        // backend1's names and a typo.
        for extra in [
            "id",
            "version",
            "created_by",
            "updated_at",
            "deleted_at",
            "menu",
            "type",
            "Name",
        ] {
            let mut body = json!({"name": "Gulyásleves", "course": "soup"});
            body[extra] = json!(1);
            let error = serde_json::from_value::<DishRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_repeated_or_mistyped_member_an_unknown_course_and_non_objects() {
        for body in [
            r#"{"name":"Gulyásleves"}"#,
            r#"{"course":"soup"}"#,
            r#"{"name":null,"course":"soup"}"#,
            r#"{"name":5,"course":"soup"}"#,
            // The course is never a code, backend1's English or Hungarian.
            r#"{"name":"Gulyásleves","course":0}"#,
            r#"{"name":"Gulyásleves","course":"Soup"}"#,
            r#"{"name":"Gulyásleves","course":"leves"}"#,
            r#"{"name":"Gulyásleves","course":["soup"]}"#,
            r#"{"name":"Gulyásleves","name":"Lencseleves","course":"soup"}"#,
            r#"{"name":"Gulyásleves","course":"soup","course":"dessert"}"#,
            r#"["Gulyásleves","soup"]"#,
            r#""Gulyásleves""#,
            "null",
            "{}",
        ] {
            assert!(serde_json::from_str::<DishRequest>(body).is_err(), "{body}");
        }
    }

    #[test]
    fn the_request_binding_has_a_string_and_a_required_nullable_course() {
        let declaration = DishRequest::decl(&ts_rs::Config::default());
        assert!(declaration.contains("name: string"), "{declaration}");
        assert!(
            declaration.contains("course: DishCourse | null"),
            "{declaration}"
        );
        assert!(!declaration.contains("number"), "{declaration}");
        assert!(!declaration.contains("course?"), "{declaration}");
    }

    #[test]
    fn a_name_that_a_dish_of_the_course_has_is_a_409_on_the_name_with_that_dish() {
        assert_eq!(ErrorCode::DishNameTaken.status(), 409);
        assert_eq!(
            serde_json::to_value(name_taken_envelope(12, "Rántott HÚS")).expect("serializes"),
            json!({
                "error": "dish.name_taken",
                "description": ErrorCode::DishNameTaken.default_description(),
                "field": "name",
                "params": {"id": 12, "name": "Rántott HÚS"},
            })
        );
    }

    /// A picker option of the domain, whose name is not the term.
    fn option(id: i64, name: &str, days: i64, last_used: Option<&str>) -> PickerOption {
        PickerOption {
            id,
            name: name.to_owned(),
            days,
            last_used: last_used.map(|instant| instant.parse().expect("RFC 3339")),
            exact: false,
        }
    }

    #[test]
    fn the_picker_sends_its_groups_with_each_last_day_as_a_calendar_day() {
        let groups = vec![
            PickerGroup {
                course: dishes::DishCourse::MainDish,
                options: vec![
                    // Budapest midnights in winter and in summer time; the
                    // term is the first two's name.
                    PickerOption {
                        exact: true,
                        ..option(4, "Rántott sajt", 12, Some("2026-12-13T23:00:00Z"))
                    },
                    PickerOption {
                        exact: true,
                        ..option(9, "rántott sajt", 3, Some("2026-03-29T22:00:00Z"))
                    },
                    option(2, "Pörkölt", 0, None),
                ],
            },
            PickerGroup {
                course: dishes::DishCourse::Soup,
                options: vec![option(7, "Gulyásleves", 1, None)],
            },
        ];
        let response = DishPickerResponse::from_groups(groups).expect("stored midnights");
        assert_eq!(
            serde_json::to_value(response).expect("serializes"),
            json!({"groups": [
                {"course": "main_dish", "dishes": [
                    {"id": 4, "name": "Rántott sajt", "days": 12, "last_used": "2026-12-14", "exact": true},
                    {"id": 9, "name": "rántott sajt", "days": 3, "last_used": "2026-03-30", "exact": true},
                    {"id": 2, "name": "Pörkölt", "days": 0, "last_used": null, "exact": false},
                ]},
                {"course": "soup", "dishes": [
                    {"id": 7, "name": "Gulyásleves", "days": 1, "last_used": null, "exact": false},
                ]},
            ]})
        );
        let nothing = DishPickerResponse::from_groups(Vec::new()).expect("no dish");
        assert_eq!(
            serde_json::to_value(nothing).expect("serializes"),
            json!({"groups": []})
        );
    }

    #[test]
    fn a_last_day_that_is_no_budapest_midnight_names_its_dish() {
        let groups = vec![PickerGroup {
            course: dishes::DishCourse::Dessert,
            options: vec![
                option(3, "Palacsinta", 2, Some("2026-12-13T23:00:00Z")),
                option(5, "Palacsinta", 1, Some("2026-12-14T08:00:00Z")),
            ],
        }];
        let (id, error) = DishPickerResponse::from_groups(groups).expect_err("not a midnight");
        assert_eq!(id, 5);
        assert!(error.to_string().contains("midnight"), "{error}");
    }

    #[test]
    fn a_refused_picker_query_names_its_parameter_with_the_list_contracts_codes() {
        for (raw, code, field) in [
            ("course=soup&page=1", ErrorCode::UnknownFilter, "page"),
            ("course=soup&q=a&q=b", ErrorCode::InvalidFilter, "q"),
            (
                "course=soup&course=dessert",
                ErrorCode::InvalidFilter,
                "course",
            ),
            ("q=leves", ErrorCode::InvalidFilter, "course"),
            ("course=leves", ErrorCode::InvalidFilter, "course"),
            ("course=soup&q=%00", ErrorCode::SearchInvalidTerm, "q"),
        ] {
            let error = PickerQuery::parse(Some(raw)).expect_err(raw);
            let envelope = picker_query_error_envelope(&error);
            assert_eq!(envelope.error, code, "{raw}");
            assert_eq!(code.status(), 422, "{raw}");
            assert_eq!(envelope.field.as_deref(), Some(field), "{raw}");
            assert!(
                envelope
                    .description
                    .starts_with(&format!("the parameter {field:?} ")),
                "{raw}: {}",
                envelope.description
            );
        }
        let long = format!("course=soup&q={}", "a".repeat(201));
        let error = PickerQuery::parse(Some(&long)).expect_err("too long");
        let envelope = picker_query_error_envelope(&error);
        assert_eq!(envelope.error, ErrorCode::SearchTermTooLong);
        assert_eq!(envelope.field.as_deref(), Some("q"));
    }

    #[test]
    fn the_picker_binding_has_numbers_and_a_nullable_calendar_day() {
        let option = DishPickerOption::decl(&ts_rs::Config::default());
        assert!(option.contains("id: number"), "{option}");
        assert!(option.contains("days: number"), "{option}");
        assert!(
            option.contains("last_used: CalendarDate | null"),
            "{option}"
        );
        assert!(option.contains("exact: boolean"), "{option}");
        assert!(!option.contains("bigint"), "{option}");
        let group = DishPickerGroup::decl(&ts_rs::Config::default());
        assert!(group.contains("course: DishCourse"), "{group}");
        assert!(group.contains("dishes: Array<DishPickerOption>"), "{group}");
        let response = DishPickerResponse::decl(&ts_rs::Config::default());
        assert!(
            response.contains("groups: Array<DishPickerGroup>"),
            "{response}"
        );
    }
}
