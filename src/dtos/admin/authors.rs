//! Wire types of the authors, „szerzők” (parity AUT-01 to AUT-04).
//!
//! `GET /api/admin/authors` answers a `ListResponse<AuthorResponse>`
//! (`super::list`), and `GET /api/admin/authors/{id}` one
//! [`AuthorResponse`]. `POST /api/admin/authors` reads an [`AuthorRequest`]
//! and `PUT /api/admin/authors/{id}` an [`AuthorEditRequest`], through the
//! write contract of `super::write`. Both answer the saved author as an
//! [`AuthorResponse`], and so does the image upload,
//! `POST /api/admin/authors/{id}/image`, whose body is no JSON.
//!
//! The list of the trash (`trashed=true`) sends each author with `deleted`,
//! when and by whom it was deleted (`super::trash`); no other answer has the
//! member. The delete and the restore read no body and answer the author; a
//! delete or a purge that posts stand in the way of is answered with
//! [`has_posts_envelope`].

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::DeletionResponse,
    write::deserialize_object,
};
use crate::domain::trash::Dependents;

/// An author as the admin reads it: in the author list, in the author picker
/// of the post form, and on the author's own form.
///
/// Its field names are the ones the author list sorts on (`sort=name`,
/// `sort=description`, `sort=id`).
// The doc comment above is exported into the TypeScript binding. The other
// audit columns are left out: the history panel reads them from the revisions
// (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct AuthorResponse {
    /// The author's id, which public links to the author's posts carry.
    #[ts(type = "number")]
    pub id: i64,
    /// The author's name, as the editors wrote it.
    pub name: String,
    /// The author's short description, or `null` for none.
    pub description: Option<String>,
    /// The address of the author's image on the admin's own host,
    /// `/storage/authors_images/<file name>`, or `null` for none.
    // Root-relative, never built from `media.public_base_url` (ADR 0015 §3):
    // the admin's CSP loads images from its own host only.
    pub image: Option<String>,
    /// The version of the record that this answer shows, its `updated_at` as an
    /// RFC 3339 instant in UTC: an update and an upload of the author's image
    /// send it back unchanged as `version` (ADR 0064). Compare it only for
    /// equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// The body of an author create: the fields that it writes, and no other.
///
/// Read only from a JSON object with these members: any other member, such
/// as the record's `id` or `image`, is refused, so send only these. The
/// server trims both; the name has 1 to 255 characters and the description at
/// most 1024, and a description that is `null`, empty or only white space is
/// stored as none.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as `domain::authors::NAME_FIELD` and `DESCRIPTION_FIELD`, the
// `field` of a refusal; the tests below hold the two together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct AuthorRequest {
    /// The author's name.
    pub name: String,
    /// The author's short description, or `null` for none.
    // A body may also leave the member out, which counts as `null`, as
    // `domain::input::optional_text` says.
    pub description: Option<String>,
}

/// The members of an [`AuthorRequest`], read by serde's derive, which refuses
/// a repeated or wrongly typed member, a missing `name`, and, through
/// `deny_unknown_fields`, an unknown one (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorFields {
    name: String,
    description: Option<String>,
}

impl<'de> Deserialize<'de> for AuthorRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let AuthorFields { name, description } = deserialize_object(
            deserializer,
            "a JSON object with the members name and description",
        )?;
        Ok(Self { name, description })
    }
}

/// The body of an author update: the fields of `AuthorRequest`, under the
/// same rules, and the image.
///
/// The image is always sent: the address that the author's `image` has keeps
/// it, `null` clears it, and the address that one of the author's revisions
/// shows brings that image back. Any other address is refused with
/// `field_unknown_image`. A new image is uploaded on its own,
/// `POST /api/admin/authors/{id}/image`.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct AuthorEditRequest {
    /// The author's name.
    pub name: String,
    /// The author's short description, or `null` for none.
    pub description: Option<String>,
    /// The address of the image to keep or to bring back, or `null` for none.
    pub image: Option<String>,
}

/// The members of an [`AuthorEditRequest`], read as [`AuthorFields`] are.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorEditFields {
    name: String,
    description: Option<String>,
    // `deserialize_with` makes the member required, where serde reads a
    // missing `Option` as `None`: a client that does not know the member, such
    // as a tab that was open before this release, must not clear the image.
    #[serde(deserialize_with = "Option::deserialize")]
    image: Option<String>,
}

impl<'de> Deserialize<'de> for AuthorEditRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let AuthorEditFields {
            name,
            description,
            image,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, description and image",
        )?;
        Ok(Self {
            name,
            description,
            image,
        })
    }
}

/// The admin error envelope for a delete or a purge of an author that posts
/// still have (ADR 0011 §3, §6).
///
/// - `error`: [`ErrorCode::AuthorHasLivePosts`] for the delete,
///   [`ErrorCode::AuthorHasPosts`] for the purge.
/// - `posts`: the posts, which the Hungarian message names.
///
/// `field` is `null`: neither step sends a field, so the admin shows the
/// message as a notification.
#[must_use]
pub fn has_posts_envelope(error: ErrorCode, posts: &Dependents) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([
            ("count".to_owned(), ErrorParam::Number(posts.total)),
            ("posts".to_owned(), ErrorParam::Text(posts.named())),
        ]),
        ..ErrorEnvelope::new(error)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::authors::{DESCRIPTION_FIELD, IMAGE_FIELD, NAME_FIELD},
        dtos::admin::history::ActorResponse,
    };

    #[test]
    fn an_author_serializes_with_its_fields_and_version_and_a_trashed_one_with_its_deletion() {
        let author = AuthorResponse {
            id: 7,
            name: "Alma szakkör".to_owned(),
            description: None,
            image: Some("/storage/authors_images/a.png".to_owned()),
            version: "2026-12-09T08:15:30Z".parse().expect("RFC 3339"),
            deleted: None,
        };
        let mut json = json!({
            "id": 7,
            "name": "Alma szakkör",
            "description": null,
            "image": "/storage/authors_images/a.png",
            "version": "2026-12-09T08:15:30Z",
        });
        assert_eq!(serde_json::to_value(&author).expect("serializes"), json);
        let trashed = AuthorResponse {
            deleted: Some(DeletionResponse {
                at: "2026-11-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..author
        };
        json["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), json);
    }

    #[test]
    fn posts_in_the_way_are_a_409_with_their_titles_and_their_number() {
        let posts = Dependents {
            total: 12,
            names: vec!["Őszi hír".to_owned(), "Téli hír".to_owned()],
        };
        for (code, wire) in [
            (ErrorCode::AuthorHasLivePosts, "author.has_live_posts"),
            (ErrorCode::AuthorHasPosts, "author.has_posts"),
        ] {
            assert_eq!(code.status(), 409);
            assert_eq!(
                serde_json::to_value(has_posts_envelope(code, &posts)).expect("serializes"),
                json!({
                    "error": wire,
                    "description": code.default_description(),
                    "field": null,
                    "params": {"count": 12, "posts": "„Őszi hír”, „Téli hír”, …"},
                })
            );
        }
    }

    #[test]
    fn a_request_has_exactly_the_name_and_the_description() {
        // Read as sent: trimming and checking are the domain's
        // (`AuthorInput::check`).
        for (body, description) in [
            (
                json!({ NAME_FIELD: " Alma ", DESCRIPTION_FIELD: " Diákok" }),
                Some(" Diákok"),
            ),
            (
                json!({ NAME_FIELD: " Alma ", DESCRIPTION_FIELD: "" }),
                Some(""),
            ),
            (
                json!({ NAME_FIELD: " Alma ", DESCRIPTION_FIELD: null }),
                None,
            ),
            (json!({ NAME_FIELD: " Alma " }), None),
        ] {
            let expected = AuthorRequest {
                name: " Alma ".to_owned(),
                description: description.map(str::to_owned),
            };
            assert_eq!(
                serde_json::from_value::<AuthorRequest>(body).expect("valid"),
                expected
            );
        }
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the two fields, the
        // audit and trash columns, and a typo.
        for extra in ["id", "image", "created_by", "deleted_at", "Name", "leiras"] {
            let mut body = json!({"name": "Alma", "description": null});
            body[extra] = json!(null);
            let error = serde_json::from_value::<AuthorRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_name_a_repeated_or_mistyped_member_and_non_objects() {
        for body in [
            "{}",
            r#"{"description":"Diákok"}"#,
            r#"{"name":null,"description":null}"#,
            r#"{"name":5,"description":null}"#,
            r#"{"name":"Alma","description":5}"#,
            r#"{"name":"Alma","description":["Diákok"]}"#,
            r#"{"name":"Alma","description":null,"description":"Diákok"}"#,
            r#"["Alma","Diákok"]"#,
            r#""Alma""#,
            "null",
        ] {
            assert!(
                serde_json::from_str::<AuthorRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn an_update_also_has_the_image_which_it_must_send() {
        for image in [None, Some("/storage/authors_images/a.png")] {
            let body = json!({ NAME_FIELD: "Alma", IMAGE_FIELD: image });
            assert_eq!(
                serde_json::from_value::<AuthorEditRequest>(body).expect("valid"),
                AuthorEditRequest {
                    name: "Alma".to_owned(),
                    description: None,
                    image: image.map(str::to_owned),
                }
            );
        }
        for (body, reason) in [
            // An older client's body, which must not clear the image.
            (
                r#"{"name":"Alma","description":null}"#,
                "missing field `image`",
            ),
            (r#"{"name":"Alma","image":5}"#, "invalid type"),
            (r#"{"name":"Alma","image":{}}"#, "invalid type"),
            (
                r#"{"name":"Alma","image":null,"image":null}"#,
                "duplicate field `image`",
            ),
            (
                r#"{"name":"Alma","image":null,"id":1}"#,
                "unknown field `id`",
            ),
            (r#"{"image":null}"#, "missing field `name`"),
            (r#"["Alma",null,null]"#, "a JSON object"),
        ] {
            let error = serde_json::from_str::<AuthorEditRequest>(body).expect_err(body);
            assert!(error.to_string().contains(reason), "{body}: {error}");
        }
        let declaration = AuthorEditRequest::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("image: string | null"),
            "{declaration}"
        );
    }

    #[test]
    fn the_request_binding_has_a_string_and_a_nullable_string() {
        let declaration = AuthorRequest::decl(&ts_rs::Config::default());
        assert!(declaration.contains("name: string"), "{declaration}");
        assert!(
            declaration.contains("description: string | null"),
            "{declaration}"
        );
    }
}
