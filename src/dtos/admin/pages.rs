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
//!
//! The trash (ADR 0011 §3, §6, §8): the list of the trash (`trashed=true`)
//! sends each page with `deleted`, when and by whom it was deleted
//! (`super::trash`); no other answer has the member. `DELETE
//! /api/admin/pages/{id}` and `POST /api/admin/pages/{id}/restore` read no
//! body and answer the page. A delete or a purge that menu items stand in the
//! way of is answered with [`has_menu_items_envelope`], and a restore whose
//! slug a live page has taken with [`restore_slug_taken_envelope`]. Before
//! the editor hides a page, the form asks `GET
//! /api/admin/pages/{id}/menu-items`, a [`PageMenuItemsResponse`], which
//! live menu items link it and which live items are under those, so that
//! its warning names every item that leaves the public menu (ADR 0018 §2.5,
//! §3.5).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::DeletionResponse,
    write::{deserialize_object, field_error_envelope},
};
use crate::domain::{
    pages::{PageInputError, SLUG_FIELD},
    trash::Dependents,
};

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
    /// Whether a menu item that is not in the trash links the page, the
    /// list's „Menüpont” (ADR 0018 §2.5). While one does, the page cannot be
    /// moved to the trash, and hiding it takes the item off the public menu.
    pub has_menu_item: bool,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// The menu items that are not in the trash and leave the public menu while
/// a page is hidden, which the page form's warning names before the editor
/// hides the page: those that link the page, and the items under them, which
/// the public menu leaves out with them (ADR 0018 §2.5, §3.5). The answer of
/// `GET /api/admin/pages/{id}/menu-items`.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PageMenuItemsResponse {
    /// How many menu items link the page; `0` for none.
    #[ts(type = "number")]
    pub count: i64,
    /// The names of the newest few of them, each in „…” quotation marks and
    /// joined with `, `, with `, …` at the end when there are more: the same
    /// text as the `items` of a delete's `page.has_live_menu_items`, so that
    /// the warning and the refusal name them alike. Empty for none.
    pub items: String,
    /// How many menu items are under those that link the page, without the
    /// ones that link it themselves; `0` for none.
    #[ts(type = "number")]
    pub under_count: i64,
    /// Their names, written as `items` is. Empty for none.
    pub under_items: String,
}

impl PageMenuItemsResponse {
    /// The wire form of the menu items that leave the public menu with a
    /// hidden page.
    ///
    /// - `linking`: the items that link the page, as the model read them.
    /// - `under`: the items under those, as the model read them.
    #[must_use]
    pub fn new(linking: &Dependents, under: &Dependents) -> Self {
        Self {
            count: linking.total,
            items: linking.named(),
            under_count: under.total,
            under_items: under.named(),
        }
    }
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

/// The admin error envelope for a delete or a purge of a page that menu items
/// still link (ADR 0011 §3, §6, ADR 0018 §2.5).
///
/// - `error`: [`ErrorCode::PageHasLiveMenuItems`] for the delete,
///   [`ErrorCode::PageHasMenuItems`] for the purge.
/// - `items`: the menu items, which the Hungarian message names.
///
/// `field` is `null`: neither step sends a field, so the admin shows the
/// message as a notification.
#[must_use]
pub fn has_menu_items_envelope(error: ErrorCode, items: &Dependents) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([
            ("count".to_owned(), ErrorParam::Number(items.total)),
            ("items".to_owned(), ErrorParam::Text(items.named())),
        ]),
        ..ErrorEnvelope::new(error)
    }
}

/// The admin error envelope for a restore of a page in the trash whose slug a
/// live page has taken meanwhile (`409 page.restore_slug_taken`, ADR 0011 §3),
/// which names the live page (ADR 0018 §2.1).
///
/// - `slug`: the trashed page's slug, which the live page has.
/// - `live_title`: the live page's title, as stored, so that the editor finds
///   the page in the way. The caller reads it after the index's refusal,
///   when the page may have moved to another slug or to the trash; the slug
///   then stands for it.
///
/// `field` is `null`: a restore sends no field, so the admin shows the
/// message as a notification.
#[must_use]
pub fn restore_slug_taken_envelope(slug: &str, live_title: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([
            ("slug".to_owned(), ErrorParam::Text(slug.to_owned())),
            ("title".to_owned(), ErrorParam::Text(live_title.to_owned())),
        ]),
        ..ErrorEnvelope::new(ErrorCode::PageRestoreSlugTaken)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::{
            input::{FieldError, FieldRule},
            pages::{INTERNAL_NOTE_FIELD, PUBLISHED_FIELD, SEO_DESCRIPTION_FIELD, TITLE_FIELD},
        },
        dtos::admin::history::ActorResponse,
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
            has_menu_item: true,
            deleted: None,
        };
        let mut json = json!({
            "id": 7,
            "title": "Felvételi",
            "slug": "felveteli",
            "internal_note": "Régi név",
            "seo_description": null,
            "published": false,
            "public_url": "https://example.org/information/felveteli",
            "version": "2026-12-09T08:15:30.123456Z",
            "updated_at": "2026-12-09T08:15:30.123456Z",
            "has_menu_item": true,
        });
        assert_eq!(serde_json::to_value(&page).expect("serializes"), json);
        // Only the list of the trash sends `deleted`.
        let trashed = PageResponse {
            has_menu_item: false,
            deleted: Some(DeletionResponse {
                at: "2026-11-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..page
        };
        json["has_menu_item"] = json!(false);
        json["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), json);
    }

    #[test]
    fn the_menu_items_of_a_page_are_their_number_and_their_names_as_a_refusal_shows_them() {
        let none = Dependents {
            total: 0,
            names: Vec::new(),
        };
        let many = Dependents {
            total: 7,
            names: vec!["Rólunk".to_owned(), "Felvételi".to_owned()],
        };
        let under = Dependents {
            total: 2,
            names: vec!["Tablók".to_owned(), "Archívum".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(PageMenuItemsResponse::new(&none, &none)).expect("serializes"),
            json!({"count": 0, "items": "", "under_count": 0, "under_items": ""})
        );
        let answer = PageMenuItemsResponse::new(&many, &under);
        assert_eq!(
            serde_json::to_value(&answer).expect("serializes"),
            json!({
                "count": 7,
                "items": "„Rólunk”, „Felvételi”, …",
                "under_count": 2,
                "under_items": "„Tablók”, „Archívum”",
            })
        );
        // The delete's refusal names the linking ones with the same text.
        let refusal = has_menu_items_envelope(ErrorCode::PageHasLiveMenuItems, &many);
        assert_eq!(
            refusal.params.get("items"),
            Some(&ErrorParam::Text(answer.items))
        );
        let declaration = PageMenuItemsResponse::decl(&ts_rs::Config::default());
        for member in [
            "count: number",
            "items: string",
            "under_count: number",
            "under_items: string",
        ] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
    }

    #[test]
    fn menu_items_in_the_way_are_a_409_with_their_names_and_their_number() {
        let items = Dependents {
            total: 2,
            names: vec!["Rólunk".to_owned(), "Régi rólunk".to_owned()],
        };
        for (code, wire) in [
            (ErrorCode::PageHasLiveMenuItems, "page.has_live_menu_items"),
            (ErrorCode::PageHasMenuItems, "page.has_menu_items"),
        ] {
            assert_eq!(code.status(), 409);
            assert_eq!(
                serde_json::to_value(has_menu_items_envelope(code, &items)).expect("serializes"),
                json!({
                    "error": wire,
                    "description": code.default_description(),
                    "field": null,
                    "params": {"count": 2, "items": "„Rólunk”, „Régi rólunk”"},
                })
            );
        }
    }

    #[test]
    fn a_restore_whose_slug_a_live_page_has_is_a_409_without_a_field_that_names_the_page() {
        let envelope = restore_slug_taken_envelope("menza", "Őszi menza");
        assert_eq!(envelope.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "page.restore_slug_taken",
                "description": ErrorCode::PageRestoreSlugTaken.default_description(),
                "field": null,
                "params": {"slug": "menza", "title": "Őszi menza"},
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
