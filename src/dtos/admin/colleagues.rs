//! Wire types of the colleagues, „munkatársak” (parity COL-01, COL-02,
//! COL-04, COL-05, COL-06).
//!
//! `GET /api/admin/colleagues` answers a `ListResponse<ColleagueResponse>`
//! (`super::list`), and `GET /api/admin/colleagues/{id}` one
//! [`ColleagueResponse`]. `POST /api/admin/colleagues` reads a
//! [`ColleagueRequest`], and `PUT /api/admin/colleagues/{id}` a
//! [`ColleagueEditRequest`], the same fields and the image, beside the
//! `revert_of` and the `version` of every update, through the write contract
//! of `super::write` (ADR 0011 §4, ADR 0064). Both answer the saved colleague
//! as a [`ColleagueResponse`], and so does the image upload,
//! `POST /api/admin/colleagues/{id}/image`, whose body is no JSON.
//!
//! `DELETE /api/admin/colleagues/{id}` (into the trash) and
//! `POST /api/admin/colleagues/{id}/restore` read no body and answer the
//! colleague as a [`ColleagueResponse`]. The list of the trash
//! (`trashed=true`) sends each colleague with `deleted`, when and by whom it
//! was deleted (`super::trash`); no other answer has the member.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{trash::DeletionResponse, write::deserialize_object};
use crate::domain::colleagues;

/// The heading of the public „Munkatársak” page that a colleague is listed
/// under: `management` („Vezetőség”), `teachers` („Tanárok”), `lecturers`
/// („Óraadók”), `administration` („Nevelő, oktató munkát közvetlenül
/// segítők”) or `maintenance` („Karbantartók, portások, takarítók”).
// The doc comment above is exported into the TypeScript binding. The wire
// spells the category as a name, not as the stored code (ADR 0005: enums are
// strings on the wire). A request that names another category is refused
// whole as `invalid_body`, as a misspelt member is: the form offers only
// these five.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum ColleagueCategory {
    /// The school's management, code 0.
    Management,
    /// The teachers, code 1.
    Teachers,
    /// The part-time teachers, code 2.
    Lecturers,
    /// The staff who support the teaching directly, code 3.
    Administration,
    /// Maintenance, porters and cleaners, code 4.
    Maintenance,
}

impl From<colleagues::ColleagueCategory> for ColleagueCategory {
    /// The wire's category of the domain's.
    ///
    /// - `category`: the stored category.
    fn from(category: colleagues::ColleagueCategory) -> Self {
        match category {
            colleagues::ColleagueCategory::Management => Self::Management,
            colleagues::ColleagueCategory::Teachers => Self::Teachers,
            colleagues::ColleagueCategory::Lecturers => Self::Lecturers,
            colleagues::ColleagueCategory::Administration => Self::Administration,
            colleagues::ColleagueCategory::Maintenance => Self::Maintenance,
        }
    }
}

impl From<ColleagueCategory> for colleagues::ColleagueCategory {
    /// The domain's category of the wire's.
    ///
    /// - `category`: the category as the request sent it.
    fn from(category: ColleagueCategory) -> Self {
        match category {
            ColleagueCategory::Management => Self::Management,
            ColleagueCategory::Teachers => Self::Teachers,
            ColleagueCategory::Lecturers => Self::Lecturers,
            ColleagueCategory::Administration => Self::Administration,
            ColleagueCategory::Maintenance => Self::Maintenance,
        }
    }
}

/// A colleague as the admin reads it, in the „Munkatársak” list and on the
/// colleague's own form.
///
/// The list sorts on the fields of the same name: `name`, `jobs`, `image`,
/// `category` and `id`; it refuses a sort on any other field.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ColleagueResponse {
    /// The colleague's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The colleague's name, as the editors wrote it, a `Dr. ` included.
    pub name: String,
    /// The colleague's jobs, free text whose line breaks the public page
    /// keeps, or `null` for none.
    pub jobs: Option<String>,
    /// The subjects the colleague teaches, free text, or `null` for none.
    pub subjects: Option<String>,
    /// The colleague's other roles at the school, free text, or `null` for
    /// none.
    pub roles: Option<String>,
    /// The colleague's awards, one per line, or `null` for none.
    pub awards: Option<String>,
    /// The address of the colleague's image on the admin's own host,
    /// `/storage/colleagues_images/<file name>`, or `null` for none.
    // Root-relative, never built from `media.public_base_url` (ADR 0015 §3):
    // the admin's CSP loads images from its own host only.
    pub image: Option<String>,
    /// The heading of the public page that the colleague is listed under.
    pub category: ColleagueCategory,
    /// The version of the record that this answer shows, its `updated_at` as
    /// an RFC 3339 instant in UTC: an update and an image upload send it
    /// back unchanged as `version` (ADR 0064). Compare it only for equality,
    /// as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// The body of a colleague create: the fields that it writes, and no other.
/// An update sends them with the image (`ColleagueEditRequest`).
///
/// Read only from a JSON object with these members: any other member, such
/// as the record's `id` or `image`, is refused, so send only these. The
/// server trims every text and keeps its inner line breaks. The name has 1
/// to 255 characters; the jobs, the subjects, the roles and the awards at
/// most 2048 each, and one that is `null`, empty or only white space is
/// stored as none. The category is required: `null` is refused at its field.
/// A new colleague has no image: it is uploaded once the colleague exists.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as the field constants of `domain::colleagues` (`NAME_FIELD` and
// the others), the `field` of a refusal; the tests below hold the two
// together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ColleagueRequest {
    /// The colleague's name.
    pub name: String,
    /// The colleague's jobs, or `null` for none.
    // A body may also leave an optional text out, which counts as `null`, as
    // `domain::input::optional_text` says.
    pub jobs: Option<String>,
    /// The subjects the colleague teaches, or `null` for none.
    pub subjects: Option<String>,
    /// The colleague's other roles at the school, or `null` for none.
    pub roles: Option<String>,
    /// The heading of the public page that the colleague is listed under;
    /// `null` is refused as `field_required`.
    pub category: Option<ColleagueCategory>,
    /// The colleague's awards, one per line, or `null` for none.
    pub awards: Option<String>,
}

/// The members of a [`ColleagueRequest`], read by serde's derive, which
/// refuses a repeated or wrongly typed member, an unknown category, a missing
/// `name` or `category`, and, through `deny_unknown_fields`, an unknown member
/// (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColleagueFields {
    name: String,
    jobs: Option<String>,
    subjects: Option<String>,
    roles: Option<String>,
    // `deserialize_with` makes the member required, where serde reads a
    // missing `Option` as `None`: a body without it is refused whole, as one
    // without `name` is, and only an explicit `null` reaches the field rule.
    #[serde(deserialize_with = "Option::deserialize")]
    category: Option<ColleagueCategory>,
    awards: Option<String>,
}

impl<'de> Deserialize<'de> for ColleagueRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ColleagueFields {
            name,
            jobs,
            subjects,
            roles,
            category,
            awards,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, jobs, subjects, roles, category and awards",
        )?;
        Ok(Self {
            name,
            jobs,
            subjects,
            roles,
            category,
            awards,
        })
    }
}

/// The body of a colleague update: the fields of `ColleagueRequest`, under
/// the same rules, and the image.
///
/// The image is always sent: the address that the colleague's `image` has
/// keeps it, `null` clears it, and the address that one of the colleague's
/// revisions shows brings that image back. Any other address is refused with
/// `field_unknown_image`. A new image is uploaded on its own,
/// `POST /api/admin/colleagues/{id}/image`.
// The doc comment above is exported into the TypeScript binding. The members
// are those of `ColleagueRequest` and `IMAGE_FIELD` of `domain::colleagues`.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ColleagueEditRequest {
    /// The colleague's name.
    pub name: String,
    /// The colleague's jobs, or `null` for none.
    pub jobs: Option<String>,
    /// The subjects the colleague teaches, or `null` for none.
    pub subjects: Option<String>,
    /// The colleague's other roles at the school, or `null` for none.
    pub roles: Option<String>,
    /// The heading of the public page that the colleague is listed under;
    /// `null` is refused as `field_required`.
    pub category: Option<ColleagueCategory>,
    /// The colleague's awards, one per line, or `null` for none.
    pub awards: Option<String>,
    /// The address of the image to keep or to bring back, or `null` for none.
    pub image: Option<String>,
}

impl ColleagueEditRequest {
    /// The request split in two: the fields that a create sends, which are
    /// checked by the same rules (`ColleagueInput::check` of
    /// `domain::colleagues`), and the image's address.
    #[must_use]
    pub fn into_parts(self) -> (ColleagueRequest, Option<String>) {
        let Self {
            name,
            jobs,
            subjects,
            roles,
            category,
            awards,
            image,
        } = self;
        let fields = ColleagueRequest {
            name,
            jobs,
            subjects,
            roles,
            category,
            awards,
        };
        (fields, image)
    }
}

/// The members of a [`ColleagueEditRequest`], read as [`ColleagueFields`]
/// are.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColleagueEditFields {
    name: String,
    jobs: Option<String>,
    subjects: Option<String>,
    roles: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    category: Option<ColleagueCategory>,
    awards: Option<String>,
    // Required too, as `category` is: a client that does not know the
    // member, such as a tab that was open before this release, must not clear
    // the image.
    #[serde(deserialize_with = "Option::deserialize")]
    image: Option<String>,
}

impl<'de> Deserialize<'de> for ColleagueEditRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ColleagueEditFields {
            name,
            jobs,
            subjects,
            roles,
            category,
            awards,
            image,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, jobs, subjects, roles, category, awards \
             and image",
        )?;
        Ok(Self {
            name,
            jobs,
            subjects,
            roles,
            category,
            awards,
            image,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::colleagues::{
            AWARDS_FIELD, CATEGORY_FIELD, IMAGE_FIELD, JOBS_FIELD, NAME_FIELD, ROLES_FIELD,
            SUBJECTS_FIELD,
        },
        dtos::admin::history::ActorResponse,
    };

    #[test]
    fn every_category_goes_out_under_its_own_name_and_comes_back_as_itself() {
        let names: Vec<String> = colleagues::ColleagueCategory::ALL
            .into_iter()
            .map(|category| {
                serde_json::to_value(ColleagueCategory::from(category))
                    .expect("serialisable")
                    .as_str()
                    .expect("a string")
                    .to_owned()
            })
            .collect();
        assert_eq!(
            names,
            [
                "management",
                "teachers",
                "lecturers",
                "administration",
                "maintenance"
            ]
        );
        for category in colleagues::ColleagueCategory::ALL {
            let wire = ColleagueCategory::from(category);
            assert_eq!(colleagues::ColleagueCategory::from(wire), category);
            // A revision snapshot names it as the wire does, so a revert
            // fills the form with what the record route sends.
            assert_eq!(
                serde_json::to_value(wire).expect("serialisable"),
                serde_json::to_value(category).expect("serialisable")
            );
        }
    }

    #[test]
    fn a_colleague_serializes_with_its_fields_and_its_version_and_a_deletion_in_the_trash() {
        let colleague = ColleagueResponse {
            id: 7,
            name: "Dr. Alma Próba".to_owned(),
            jobs: Some("Igazgató".to_owned()),
            subjects: None,
            roles: None,
            awards: Some("Első díj\nMásodik díj".to_owned()),
            image: None,
            category: ColleagueCategory::Management,
            version: "2026-12-11T08:15:30.000001Z".parse().expect("RFC 3339"),
            deleted: None,
        };
        let mut json = json!({
            "id": 7,
            "name": "Dr. Alma Próba",
            "jobs": "Igazgató",
            "subjects": null,
            "roles": null,
            "awards": "Első díj\nMásodik díj",
            "image": null,
            "category": "management",
            "version": "2026-12-11T08:15:30.000001Z",
        });
        // Every answer but the list of the trash leaves `deleted` out.
        assert_eq!(serde_json::to_value(&colleague).expect("serializes"), json);
        let trashed = ColleagueResponse {
            deleted: Some(DeletionResponse {
                at: "2026-11-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..colleague
        };
        json["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), json);
    }

    #[test]
    fn the_response_binding_sends_the_deletion_only_where_it_has_one() {
        let response = ColleagueResponse::decl(&ts_rs::Config::default());
        for member in [
            "id: number",
            "version: string",
            "image: string | null",
            "category: ColleagueCategory",
            // Optional: only the list of the trash sends it.
            "deleted?: DeletionResponse",
        ] {
            assert!(response.contains(member), "{member}: {response}");
        }
    }

    #[test]
    fn a_request_has_exactly_the_six_fields_read_as_sent() {
        // Trimming and checking are the domain's (`ColleagueInput::check`).
        let body = json!({
            NAME_FIELD: " Dr. Alma Próba ",
            JOBS_FIELD: "Igazgató\n",
            SUBJECTS_FIELD: "",
            ROLES_FIELD: null,
            CATEGORY_FIELD: "lecturers",
            AWARDS_FIELD: "Első díj\r\nMásodik díj",
        });
        assert_eq!(
            serde_json::from_value::<ColleagueRequest>(body).expect("valid"),
            ColleagueRequest {
                name: " Dr. Alma Próba ".to_owned(),
                jobs: Some("Igazgató\n".to_owned()),
                subjects: Some(String::new()),
                roles: None,
                category: Some(ColleagueCategory::Lecturers),
                awards: Some("Első díj\r\nMásodik díj".to_owned()),
            }
        );
        // The free texts may be left out; the category may be `null`, which
        // the domain refuses at its field.
        assert_eq!(
            serde_json::from_value::<ColleagueRequest>(json!({
                NAME_FIELD: "Alma",
                CATEGORY_FIELD: null,
            }))
            .expect("valid"),
            ColleagueRequest {
                name: "Alma".to_owned(),
                jobs: None,
                subjects: None,
                roles: None,
                category: None,
                awards: None,
            }
        );
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the fields, the image
        // and the version among them, the audit and trash columns, and a
        // typo.
        for extra in [
            "id",
            "image",
            "version",
            "created_by",
            "deleted_at",
            "Name",
            "award",
        ] {
            let mut body = json!({"name": "Alma", "category": "teachers"});
            body[extra] = json!(null);
            let error = serde_json::from_value::<ColleagueRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_name_or_category_an_unknown_category_and_non_objects() {
        for (body, reason) in [
            (r#"{"category":"teachers"}"#, "missing field `name`"),
            (r#"{"name":"Alma"}"#, "missing field `category`"),
            (r#"{"name":null,"category":"teachers"}"#, "invalid type"),
            (r#"{"name":5,"category":"teachers"}"#, "invalid type"),
            // serde_json reads an enum only from a string or an object, and
            // names anything else as a missing value.
            (r#"{"name":"Alma","category":1}"#, "expected value"),
            (
                r#"{"name":"Alma","category":"Teachers"}"#,
                "unknown variant",
            ),
            (r#"{"name":"Alma","category":"brass"}"#, "unknown variant"),
            (r#"{"name":"Alma","category":""}"#, "unknown variant"),
            (
                r#"{"name":"Alma","category":"teachers","awards":["Díj"]}"#,
                "invalid type",
            ),
            (
                r#"{"name":"Alma","category":"teachers","jobs":null,"jobs":"Tanár"}"#,
                "duplicate field `jobs`",
            ),
            (
                r#"["Alma",null,null,null,"teachers",null]"#,
                "a JSON object",
            ),
            (r#""Alma""#, "a JSON object"),
            ("null", "a JSON object"),
        ] {
            let error = serde_json::from_str::<ColleagueRequest>(body).expect_err(body);
            assert!(error.to_string().contains(reason), "{body}: {error}");
        }
    }

    #[test]
    fn the_request_binding_has_a_name_four_nullable_texts_and_a_nullable_category() {
        let declaration = ColleagueRequest::decl(&ts_rs::Config::default());
        assert!(declaration.contains("name: string"), "{declaration}");
        for field in ["jobs", "subjects", "roles", "awards"] {
            assert!(
                declaration.contains(&format!("{field}: string | null")),
                "{declaration}"
            );
        }
        assert!(
            declaration.contains("category: ColleagueCategory | null"),
            "{declaration}"
        );
    }

    #[test]
    fn an_update_also_has_the_image_which_it_must_send() {
        for image in [None, Some("/storage/colleagues_images/a.png")] {
            let body = json!({
                NAME_FIELD: "Alma",
                CATEGORY_FIELD: "teachers",
                AWARDS_FIELD: "Díj",
                IMAGE_FIELD: image,
            });
            let request = serde_json::from_value::<ColleagueEditRequest>(body).expect("valid");
            assert_eq!(
                request,
                ColleagueEditRequest {
                    name: "Alma".to_owned(),
                    jobs: None,
                    subjects: None,
                    roles: None,
                    category: Some(ColleagueCategory::Teachers),
                    awards: Some("Díj".to_owned()),
                    image: image.map(str::to_owned),
                }
            );
            // The fields go to the create's rules, the image to the model.
            assert_eq!(
                request.into_parts(),
                (
                    ColleagueRequest {
                        name: "Alma".to_owned(),
                        jobs: None,
                        subjects: None,
                        roles: None,
                        category: Some(ColleagueCategory::Teachers),
                        awards: Some("Díj".to_owned()),
                    },
                    image.map(str::to_owned)
                )
            );
        }
        for (body, reason) in [
            // An older client's body, which must not clear the image.
            (
                r#"{"name":"Alma","category":"teachers"}"#,
                "missing field `image`",
            ),
            (
                r#"{"name":"Alma","image":null}"#,
                "missing field `category`",
            ),
            (
                r#"{"category":"teachers","image":null}"#,
                "missing field `name`",
            ),
            (
                r#"{"name":"Alma","category":"teachers","image":5}"#,
                "invalid type",
            ),
            (
                r#"{"name":"Alma","category":"teachers","image":{}}"#,
                "invalid type",
            ),
            (
                r#"{"name":"Alma","category":"teachers","image":null,"image":null}"#,
                "duplicate field `image`",
            ),
            (
                r#"{"name":"Alma","category":"teachers","image":null,"id":1}"#,
                "unknown field `id`",
            ),
            (
                r#"{"name":"Alma","category":"teachers","image":null,"version":null}"#,
                "unknown field `version`",
            ),
            (
                r#"["Alma",null,null,null,"teachers",null,null]"#,
                "a JSON object",
            ),
        ] {
            let error = serde_json::from_str::<ColleagueEditRequest>(body).expect_err(body);
            assert!(error.to_string().contains(reason), "{body}: {error}");
        }
        let declaration = ColleagueEditRequest::decl(&ts_rs::Config::default());
        for member in [
            "name: string",
            "jobs: string | null",
            "category: ColleagueCategory | null",
            "image: string | null",
        ] {
            assert!(declaration.contains(member), "{declaration}");
        }
    }
}
