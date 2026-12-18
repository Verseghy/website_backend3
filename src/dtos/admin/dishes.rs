//! Wire types of the canteen's dishes, „ételek” (parity DSH-01, DSH-02,
//! DSH-03; ADR 0018 §4).
//!
//! `GET /api/admin/dishes` answers a `ListResponse<DishResponse>`
//! (`super::list`), and `GET /api/admin/dishes/{id}` one [`DishResponse`].
//! `POST /api/admin/dishes` and `PUT /api/admin/dishes/{id}` read a
//! [`DishRequest`], which the write contract of `super::write` reads (only
//! its declared members, from a JSON object only, parity SHR-10), and answer
//! the saved dish as a [`DishResponse`]. A refused field, the name or a course
//! that is `null`, is answered with the shared field envelope
//! (`super::write::field_error_envelope`). Names are not unique (DSH-03), so
//! no save is refused for a name that another dish has.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::write::deserialize_object;
use crate::domain::dishes;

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
    use crate::domain::dishes::{COURSE_FIELD, NAME_FIELD};

    #[test]
    fn a_dish_serializes_with_its_fields_and_version() {
        let dish = DishResponse {
            id: 7,
            name: "Rántott sajt".to_owned(),
            course: DishCourse::MainDish,
            version: "2026-12-11T08:15:30.123456Z".parse().expect("RFC 3339"),
        };
        assert_eq!(
            serde_json::to_value(&dish).expect("serializes"),
            json!({
                "id": 7,
                "name": "Rántott sajt",
                "course": "main_dish",
                "version": "2026-12-11T08:15:30.123456Z",
            })
        );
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
}
