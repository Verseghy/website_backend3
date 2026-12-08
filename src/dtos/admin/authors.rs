//! Wire types of the authors, „szerzők” (parity AUT-01, AUT-02).
//!
//! `GET /api/admin/authors` answers a `ListResponse<AuthorResponse>`
//! (`super::list`), and `GET /api/admin/authors/{id}` one
//! [`AuthorResponse`]. `POST /api/admin/authors` and
//! `PUT /api/admin/authors/{id}` read an [`AuthorRequest`] through the write
//! contract of `super::write` and answer the saved author as an
//! [`AuthorResponse`].

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::write::deserialize_object;

/// An author as the admin reads it: in the author list, in the author picker
/// of the post form, and on the author's own form.
///
/// Its field names are the ones the author list sorts on (`sort=name`,
/// `sort=description`, `sort=id`).
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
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
}

/// The body of an author create and of an author update: the fields that a
/// save writes, and no other.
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
    // `domain::input::optional_text` says: an update replaces both fields.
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::authors::{DESCRIPTION_FIELD, NAME_FIELD};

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
    fn the_request_binding_has_a_string_and_a_nullable_string() {
        let declaration = AuthorRequest::decl(&ts_rs::Config::default());
        assert!(declaration.contains("name: string"), "{declaration}");
        assert!(
            declaration.contains("description: string | null"),
            "{declaration}"
        );
    }
}
