//! Wire types of the information pages, „oldalak” (parity PAGE-01, PAGE-02).
//!
//! `GET /api/admin/pages` answers a `ListResponse<PageResponse>`
//! (`super::list`), and `GET /api/admin/pages/{id}` one [`PageResponse`].
//! `POST /api/admin/pages` and `PUT /api/admin/pages/{id}` read a
//! [`PageRequest`], which the write contract of `super::write` reads (only its
//! declared members, from a JSON object only, parity SHR-10), and answer the
//! saved page as a [`PageResponse`]. A refused field is answered with
//! [`page_input_envelope`], and a slug that a live page already has with
//! [`slug_taken_envelope`], the `409` of ADR 0021 §4.
//!
//! `POST /api/admin/pages/{id}/clone` (Clone, ADR 0018 §2.4) reads no body
//! and answers the new copy as a [`PageResponse`]; a copy whose made slug
//! other saves took meanwhile is answered with [`clone_slug_taken_envelope`].

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    write::{deserialize_object, field_error_envelope},
};
use crate::domain::pages::{PageInputError, SLUG_FIELD};

/// A page as the admin reads it, in the page list and on the page's own form:
/// its properties, without its body.
///
/// Its field names are the ones the page list sorts on (`sort=title`,
/// `sort=updated_at`).
// The doc comment above is exported into the TypeScript binding. The content
// comes with the content slice; the other audit columns are left out, as the
// history panel reads them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PageResponse {
    /// The page's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The page's title, as the editors wrote it.
    pub title: String,
    /// The last part of the page's public address, `/information/<slug>`.
    pub slug: String,
    /// The note that only the admin shows, or `null` for none.
    pub internal_note: Option<String>,
    /// The description that search engines show, or `null` for none.
    pub seo_description: Option<String>,
    /// Whether the public site serves the page; one that it does not is
    /// hidden.
    pub published: bool,
    /// The page's address on the public site, `{public_site_url}/information/
    /// {slug}`, which „Megnyitás a honlapon” opens. The public site serves it
    /// only while the page is published, so the admin offers it only then.
    pub public_url: String,
    /// The version of the record that this answer shows, its `updated_at` as an
    /// RFC 3339 instant in UTC: an update sends it back unchanged as
    /// `version` (ADR 0064). Compare it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// The last change, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub updated_at: DateTime<Utc>,
}

/// The body of a page save, `POST /api/admin/pages` (create) and
/// `PUT /api/admin/pages/{id}` (edit): the page's writable properties.
///
/// Read only from a JSON object with these members: any other member, such as
/// the record's `id`, is refused, so send only these. The server trims the
/// texts. The title has 2 to 255 characters. The slug has up to 191 of the
/// characters `a`-`z`, `0`-`9` and `-`, and no live page may have it; on a
/// create it may be `null` or empty to have the server make it from the title,
/// while an edit refuses an empty one (`field_required`). A changed title
/// never changes the slug. The internal note has up to 255 characters, the SEO
/// description up to 300, and an empty one is stored as none.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as the `*_FIELD` constants of `domain::pages`, the `field` of a
// refusal; the tests below hold the two together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PageRequest {
    /// The page's title.
    pub title: String,
    /// The page's slug; on a create, `null` (or empty) to make it from the
    /// title.
    pub slug: Option<String>,
    /// The page's internal note, or `null` for none.
    // A body may also leave the member out, which counts as `null`, as
    // `domain::input::optional_text` says: an update replaces every field.
    pub internal_note: Option<String>,
    /// The page's SEO description, or `null` for none.
    pub seo_description: Option<String>,
    /// Whether the page is published; `false` hides it.
    pub published: bool,
}

/// The members of a [`PageRequest`], read by serde's derive, which refuses a
/// repeated or wrongly typed member, a missing `title`, `slug` or
/// `published`, and, through `deny_unknown_fields`, an unknown member (parity
/// SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageFields {
    title: String,
    // Required, though it may be `null`: a create's empty slug is made from
    // the title, and an edit's is refused, so a script that does not know the
    // member is told so instead of getting an address it did not ask for. serde reads a missing
    // `Option` as `None`; `deserialize_with` refuses it.
    #[serde(deserialize_with = "Option::deserialize")]
    slug: Option<String>,
    internal_note: Option<String>,
    seo_description: Option<String>,
    // Required too: a script that does not know it must not hide a page.
    published: bool,
}

impl<'de> Deserialize<'de> for PageRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let PageFields {
            title,
            slug,
            internal_note,
            seo_description,
            published,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members title, slug, internal_note, seo_description and \
             published",
        )?;
        Ok(Self {
            title,
            slug,
            internal_note,
            seo_description,
            published,
        })
    }
}

/// The admin error envelope for a page save that was refused before the
/// database was asked (ADR 0021 §4): a `422` on the refused field.
///
/// - `error`: the refusal of `domain::pages::PageInput::check`.
///
/// A typed slug of other characters is the page's own `page.slug_invalid`;
/// every other rule is a shared one ([`field_error_envelope`]).
#[must_use]
pub fn page_input_envelope(error: &PageInputError) -> ErrorEnvelope {
    match error {
        PageInputError::Field(error) => field_error_envelope(error),
        PageInputError::SlugInvalid => ErrorEnvelope {
            description: error.to_string(),
            field: Some(SLUG_FIELD.to_owned()),
            ..ErrorEnvelope::new(ErrorCode::PageSlugInvalid)
        },
    }
}

/// The admin error envelope for a slug that a live page already has
/// (`409 page.slug_taken`, ADR 0021 §4).
///
/// - `slug`: the slug the save would have stored, typed or made from the
///   title, which the Hungarian message shows.
///
/// `field` is `slug`, so the form shows the message at the slug input, also
/// when the editor left it empty: a made slug is taken only when another save
/// took it meanwhile, twice, and typing one solves it. A page in the trash does
/// not count: the unique index `pages_live_slug_key` decides (ADR 0009,
/// "Constraints"; ADR 0018 §2.1).
#[must_use]
pub fn slug_taken_envelope(slug: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(SLUG_FIELD.to_owned()),
        params: BTreeMap::from([("slug".to_owned(), ErrorParam::Text(slug.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::PageSlugTaken)
    }
}

/// The admin error envelope for a copy of a page whose made slug other saves
/// took meanwhile, after the one retry of ADR 0018 §2.4
/// (`409 page.clone_slug_taken`, ADR 0021 §4).
///
/// - `slug`: the slug that the copy would have stored last, which the
///   Hungarian message shows.
///
/// `field` is `null`: the copy's request has no slug, so the admin shows the
/// message as a notification, which asks to copy again; the next copy takes
/// the next free number.
#[must_use]
pub fn clone_slug_taken_envelope(slug: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([("slug".to_owned(), ErrorParam::Text(slug.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::PageCloneSlugTaken)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::{
        input::{FieldError, FieldRule},
        pages::{INTERNAL_NOTE_FIELD, PUBLISHED_FIELD, SEO_DESCRIPTION_FIELD, TITLE_FIELD},
    };

    #[test]
    fn a_page_serializes_with_its_properties_address_and_version() {
        let page = PageResponse {
            id: 7,
            title: "Felvételi".to_owned(),
            slug: "felveteli".to_owned(),
            internal_note: Some("Régi név".to_owned()),
            seo_description: None,
            published: false,
            public_url: "https://example.org/information/felveteli".to_owned(),
            version: "2026-12-09T08:15:30.123456Z".parse().expect("RFC 3339"),
            updated_at: "2026-12-09T08:15:30.123456Z".parse().expect("RFC 3339"),
        };
        assert_eq!(
            serde_json::to_value(&page).expect("serializes"),
            json!({
                "id": 7,
                "title": "Felvételi",
                "slug": "felveteli",
                "internal_note": "Régi név",
                "seo_description": null,
                "published": false,
                "public_url": "https://example.org/information/felveteli",
                "version": "2026-12-09T08:15:30.123456Z",
                "updated_at": "2026-12-09T08:15:30.123456Z",
            })
        );
    }

    #[test]
    fn the_id_is_a_number_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let declaration = PageResponse::decl(&ts_rs::Config::default());
        assert!(declaration.contains("id: number"), "{declaration}");
        assert!(!declaration.contains("bigint"), "{declaration}");
        assert!(
            declaration.contains("internal_note: string | null"),
            "{declaration}"
        );
    }

    #[test]
    fn a_request_has_exactly_the_five_properties() {
        // Read as sent: trimming and checking are the domain's
        // (`PageInput::check`).
        for (body, slug, note, description) in [
            (
                json!({
                    TITLE_FIELD: " Felvételi ",
                    SLUG_FIELD: " felveteli",
                    INTERNAL_NOTE_FIELD: "Régi",
                    SEO_DESCRIPTION_FIELD: "",
                    PUBLISHED_FIELD: true,
                }),
                Some(" felveteli"),
                Some("Régi"),
                Some(""),
            ),
            (
                json!({
                    "title": " Felvételi ",
                    "slug": null,
                    "internal_note": null,
                    "seo_description": null,
                    "published": true,
                }),
                None,
                None,
                None,
            ),
            // The two optional texts may be left out.
            (
                json!({"title": " Felvételi ", "slug": null, "published": true}),
                None,
                None,
                None,
            ),
        ] {
            assert_eq!(
                serde_json::from_value::<PageRequest>(body).expect("valid"),
                PageRequest {
                    title: " Felvételi ".to_owned(),
                    slug: slug.map(str::to_owned),
                    internal_note: note.map(str::to_owned),
                    seo_description: description.map(str::to_owned),
                    published: true,
                }
            );
        }
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the five properties, the
        // columns of other slices, the audit and trash columns, and a typo.
        for extra in [
            "id",
            "public_url",
            "version",
            "updated_at",
            "content",
            "content_policy",
            "created_by",
            "deleted_at",
            "Slug",
        ] {
            let mut body = json!({"title": "Menza", "slug": null, "published": false});
            body[extra] = json!(null);
            let error = serde_json::from_value::<PageRequest>(body).expect_err(extra);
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
        const VALID: &str = r#"{"title":"Menza","slug":"menza","internal_note":null,"seo_description":"Ebéd","published":true}"#;
        serde_json::from_str::<PageRequest>(VALID).expect("valid");
        // One member of the valid body replaced at a time.
        for (member, replacement) in [
            (r#""title":"Menza","#, ""),
            (r#""title":"Menza""#, r#""title":null"#),
            (r#""title":"Menza""#, r#""title":5"#),
            (r#""title":"Menza""#, r#""title":"Menza","title":"Más""#),
            // Left out, it would move the page to the title's address.
            (r#""slug":"menza","#, ""),
            (r#""slug":"menza""#, r#""slug":5"#),
            (r#""slug":"menza""#, r#""slug":["menza"]"#),
            (r#""internal_note":null"#, r#""internal_note":false"#),
            (r#""seo_description":"Ebéd""#, r#""seo_description":{}"#),
            // Left out, it would hide the page.
            (r#","published":true"#, ""),
            (r#""published":true"#, r#""published":null"#),
            (r#""published":true"#, r#""published":"true""#),
            (r#""published":true"#, r#""published":1"#),
        ] {
            assert!(VALID.contains(member), "{member}");
            let body = VALID.replacen(member, replacement, 1);
            assert!(
                serde_json::from_str::<PageRequest>(&body).is_err(),
                "{body}"
            );
        }
        for body in [r#"["Menza"]"#, r#""Menza""#, "null", "{}", "5"] {
            assert!(serde_json::from_str::<PageRequest>(body).is_err(), "{body}");
        }
    }

    #[test]
    fn the_request_binding_takes_a_null_slug_note_and_description() {
        let declaration = PageRequest::decl(&ts_rs::Config::default());
        for member in [
            "title: string",
            "slug: string | null",
            "internal_note: string | null",
            "seo_description: string | null",
            "published: boolean",
        ] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
    }

    #[test]
    fn a_refused_field_is_a_422_on_its_field() {
        let shared = page_input_envelope(&PageInputError::Field(FieldError::new(
            TITLE_FIELD,
            FieldRule::TooShort { min: 2 },
        )));
        assert_eq!(shared.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&shared).expect("serializes"),
            json!({
                "error": "field_too_short",
                "description": "title is shorter than 2 characters once trimmed",
                "field": "title",
                "params": {"min": 2},
            })
        );
        let invalid = page_input_envelope(&PageInputError::SlugInvalid);
        assert_eq!(invalid.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&invalid).expect("serializes"),
            json!({
                "error": "page.slug_invalid",
                "description": PageInputError::SlugInvalid.to_string(),
                "field": "slug",
                "params": {},
            })
        );
    }

    #[test]
    fn a_taken_slug_is_a_409_on_the_slug_with_the_slug() {
        let envelope = slug_taken_envelope("menza-1");
        assert_eq!(envelope.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "page.slug_taken",
                "description": ErrorCode::PageSlugTaken.default_description(),
                "field": "slug",
                "params": {"slug": "menza-1"},
            })
        );
    }

    #[test]
    fn a_copy_whose_slug_was_taken_twice_is_a_409_without_a_field() {
        let envelope = clone_slug_taken_envelope("menza-2");
        assert_eq!(envelope.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "page.clone_slug_taken",
                "description": ErrorCode::PageCloneSlugTaken.default_description(),
                "field": null,
                "params": {"slug": "menza-2"},
            })
        );
    }
}
