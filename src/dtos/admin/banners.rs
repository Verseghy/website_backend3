//! Wire types of the partner banners of the home page, „partnerbannerek”
//! (parity NEW-02; ADR 0019 §5, ADR 0082).
//!
//! `GET /api/admin/banners` answers a `ListResponse<BannerResponse>`
//! (`super::list`), and `GET /api/admin/banners/{id}` one [`BannerResponse`].
//! `POST /api/admin/banners` and `PUT /api/admin/banners/{id}` read a
//! [`BannerRequest`], which the write contract of `super::write` reads (only
//! its declared members, from a JSON object only, parity SHR-10), and answer
//! the saved banner as a [`BannerResponse`]. A refused field is answered with
//! the shared field envelope (`super::write::field_error_envelope`).
//!
//! `POST /api/admin/banners/{id}/move` reads a [`BannerMoveRequest`], the
//! banner's new index in the list, and answers the moved banner as a
//! [`BannerResponse`].
//!
//! The list of the trash (`trashed=true`) sends each banner with `deleted`,
//! when and by whom it was deleted (`super::trash`); no other answer has the
//! member. `DELETE /api/admin/banners/{id}` (into the trash) and
//! `POST /api/admin/banners/{id}/restore` read no body and answer the banner
//! as a [`BannerResponse`].

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{trash::DeletionResponse, write::deserialize_object};

/// A partner banner as the admin reads it, in the „Partnerbannerek” list and
/// on the banner's own form.
///
/// The list sorts on the fields of the same name: `position`, `alt`, `link`,
/// `height`, `visible` and `id`; it refuses a sort on any other field. By
/// default it comes in the order of the home page, by `position`.
// The doc comment above is exported into the TypeScript binding. The other
// audit columns are left out: the history panel reads them from the
// revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct BannerResponse {
    /// The banner's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The image's path in the media library, `uploads/...`: the `id` of the
    /// library's entry, which a save sends back as `image`.
    pub image: String,
    /// The address of the image on the admin's own host,
    /// `/storage/uploads/...`, or `null` for a stored path that names no file
    /// of the library, which no save writes.
    // Root-relative, never built from `media.public_base_url` (ADR 0015 §3):
    // the admin's CSP loads images from its own host only.
    pub image_src: Option<String>,
    /// The image's alternative text, as the editors wrote it.
    pub alt: String,
    /// What the banner links: a path of the public site (`/pages/...`) or
    /// an absolute `http(s)` address.
    pub link: String,
    /// The display height in CSS pixels, from 1 to 1000, or `null` for the
    /// image's natural height.
    pub height: Option<i32>,
    /// Whether the home page shows the banner.
    pub visible: bool,
    /// The banner's place in the list, from 0: the live banners hold
    /// `0..n-1`. A banner in the trash keeps the place that it had, which
    /// its restore replaces with the last one.
    pub position: i32,
    /// The version of the record that this answer shows, its `updated_at` as
    /// an RFC 3339 instant in UTC: an update sends it back unchanged as
    /// `version` (ADR 0064). Compare it only for equality, as text. A move
    /// leaves it as it is.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// The body of a banner create, and of an update beside its `version`: the
/// five fields of the banner form, and no other.
///
/// Read only from a JSON object with exactly these members: any other
/// member, such as the record's `id`, `image_src` or `position`, is refused,
/// so send only these. The image is the media library's path of an image,
/// `uploads/...`, kept as sent. The server trims the alternative text, 1 to
/// 255 characters, and the link, 1 to 2048 characters, a path of the public
/// site that starts with a single `/` or an absolute `http://` or `https://`
/// address. The height is a whole number from 1 to 1000, or `null` for the
/// image's natural height; the member is required either way. A save never
/// moves the banner.
// The doc comment above is exported into the TypeScript binding. The
// members are spelt as the field constants of `domain::banners`
// (`IMAGE_FIELD` and the others), the `field` of a refusal; the tests below
// hold the two together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct BannerRequest {
    /// The image's path in the media library.
    pub image: String,
    /// The image's alternative text.
    pub alt: String,
    /// What the banner links.
    pub link: String,
    /// The display height in CSS pixels, or `null`.
    #[ts(type = "number | null")]
    pub height: Option<i64>,
    /// Whether the home page shows the banner.
    pub visible: bool,
}

/// The members of a [`BannerRequest`], read by serde's derive.
///
/// The derive refuses a missing, repeated or wrongly typed member, a height
/// that is no whole number that an `i64` holds, and, through
/// `deny_unknown_fields`, an unknown member (parity SHR-10; research:
/// DECISIONS R15 (D74)).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BannerFields {
    image: String,
    alt: String,
    link: String,
    // Required, though it may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a script that misspells
    // the member is refused whole rather than clearing the height.
    #[serde(deserialize_with = "Option::deserialize")]
    height: Option<i64>,
    visible: bool,
}

impl<'de> Deserialize<'de> for BannerRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let BannerFields {
            image,
            alt,
            link,
            height,
            visible,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members image, alt, link, height and visible",
        )?;
        Ok(Self {
            image,
            alt,
            link,
            height,
            visible,
        })
    }
}

/// The body of `POST /api/admin/banners/{id}/move`, „Fel” and „Le”: where
/// the banner goes in the list.
///
/// Read only from a JSON object with exactly the member `index`, the
/// banner's new place from 0, any whole number: the server clamps it to the
/// list, so one below 0 puts the banner first and one past the end puts it
/// last.
// The doc comment above is exported into the TypeScript binding. The member
// is spelt as `domain::banners::MOVE_INDEX_FIELD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct BannerMoveRequest {
    /// The banner's new place in the list, from 0, clamped to the list.
    #[ts(type = "number")]
    pub index: i64,
}

/// The members of a [`BannerMoveRequest`], read by serde's derive, which
/// refuses a repeated, missing or wrongly typed member, an index that is no
/// integer, and, through `deny_unknown_fields`, an unknown member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BannerMoveFields {
    index: i64,
}

impl<'de> Deserialize<'de> for BannerMoveRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let BannerMoveFields { index } =
            deserialize_object(deserializer, "a JSON object with the member index")?;
        Ok(Self { index })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::banners::{
            ALT_FIELD, HEIGHT_FIELD, IMAGE_FIELD, LINK_FIELD, MOVE_INDEX_FIELD, VISIBLE_FIELD,
        },
        dtos::admin::history::ActorResponse,
    };

    /// A banner answer with invented values.
    fn banner() -> BannerResponse {
        BannerResponse {
            id: 3,
            image: "uploads/partnerek/logó.png".to_owned(),
            image_src: Some("/storage/uploads/partnerek/log%C3%B3.png".to_owned()),
            alt: "Partner iskola".to_owned(),
            link: "/pages/partner".to_owned(),
            height: Some(120),
            visible: true,
            position: 0,
            version: "2026-12-11T08:15:30.123456Z".parse().expect("RFC 3339"),
            deleted: None,
        }
    }

    #[test]
    fn a_banner_serializes_with_its_fields_place_and_version() {
        assert_eq!(
            serde_json::to_value(banner()).expect("serializes"),
            json!({
                "id": 3,
                "image": "uploads/partnerek/logó.png",
                "image_src": "/storage/uploads/partnerek/log%C3%B3.png",
                "alt": "Partner iskola",
                "link": "/pages/partner",
                "height": 120,
                "visible": true,
                "position": 0,
                "version": "2026-12-11T08:15:30.123456Z",
            })
        );
        let natural = BannerResponse {
            height: None,
            image_src: None,
            ..banner()
        };
        let json = serde_json::to_value(natural).expect("serializes");
        assert_eq!(json["height"], json!(null));
        assert_eq!(json["image_src"], json!(null));
    }

    #[test]
    fn a_trashed_banner_carries_its_deletion() {
        let trashed = BannerResponse {
            deleted: Some(DeletionResponse {
                at: "2026-11-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..banner()
        };
        let json = serde_json::to_value(trashed).expect("serializes");
        assert_eq!(
            json["deleted"],
            json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}})
        );
    }

    #[test]
    fn the_numbers_are_numbers_and_the_nullable_ones_say_so_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let response = BannerResponse::decl(&ts_rs::Config::default());
        for member in [
            "id: number",
            "image: string",
            "image_src: string | null",
            "height: number | null",
            "visible: boolean",
            "position: number",
            "deleted?: DeletionResponse",
        ] {
            assert!(response.contains(member), "{member}: {response}");
        }
        assert!(!response.contains("bigint"), "{response}");
        let request = BannerRequest::decl(&ts_rs::Config::default());
        assert!(request.contains("height: number | null"), "{request}");
        assert!(!request.contains("height?"), "{request}");
        assert!(!request.contains("bigint"), "{request}");
        let moved = BannerMoveRequest::decl(&ts_rs::Config::default());
        assert!(moved.contains("index: number"), "{moved}");
    }

    #[test]
    fn a_request_has_exactly_the_five_form_fields_spelt_as_the_domain() {
        let request: BannerRequest = serde_json::from_value(json!({
            IMAGE_FIELD: "uploads/a.png",
            ALT_FIELD: " Partner ",
            LINK_FIELD: "/pages/partner",
            HEIGHT_FIELD: 90,
            VISIBLE_FIELD: false,
        }))
        .expect("valid");
        // Read as sent: trimming and checking are the domain's
        // (`BannerInput::check`).
        assert_eq!(
            request,
            BannerRequest {
                image: "uploads/a.png".to_owned(),
                alt: " Partner ".to_owned(),
                link: "/pages/partner".to_owned(),
                height: Some(90),
                visible: false,
            }
        );
        // A `null` height is the natural height; an out-of-range one is read
        // and refused by the domain at its field.
        let natural: BannerRequest = serde_json::from_value(json!({
            "image": "uploads/a.png", "alt": "a", "link": "/", "height": null, "visible": true,
        }))
        .expect("valid");
        assert_eq!(natural.height, None);
        let zero: BannerRequest = serde_json::from_value(json!({
            "image": "uploads/a.png", "alt": "a", "link": "/", "height": 0, "visible": true,
        }))
        .expect("valid");
        assert_eq!(zero.height, Some(0));
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the five fields, the
        // audit and trash columns, the place, and a typo.
        for extra in [
            "id",
            "version",
            "image_src",
            "position",
            "created_by",
            "updated_at",
            "deleted_at",
            "deleted",
            "Alt",
        ] {
            let mut body = json!({
                "image": "uploads/a.png", "alt": "a", "link": "/", "height": null, "visible": true,
            });
            body[extra] = json!(1);
            let error = serde_json::from_value::<BannerRequest>(body).expect_err(extra);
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
            r#"{"alt":"a","link":"/","height":null,"visible":true}"#,
            r#"{"image":"uploads/a.png","link":"/","height":null,"visible":true}"#,
            r#"{"image":"uploads/a.png","alt":"a","height":null,"visible":true}"#,
            // A missing height is refused, `null` is not.
            r#"{"image":"uploads/a.png","alt":"a","link":"/","visible":true}"#,
            r#"{"image":"uploads/a.png","alt":"a","link":"/","height":null}"#,
            r#"{"image":null,"alt":"a","link":"/","height":null,"visible":true}"#,
            r#"{"image":"uploads/a.png","alt":"a","link":"/","height":"90","visible":true}"#,
            r#"{"image":"uploads/a.png","alt":"a","link":"/","height":90.5,"visible":true}"#,
            r#"{"image":"uploads/a.png","alt":"a","link":"/","height":1e30,"visible":true}"#,
            r#"{"image":"uploads/a.png","alt":"a","link":"/","height":null,"visible":"true"}"#,
            r#"{"image":"uploads/a.png","alt":"a","link":"/","height":null,"visible":null}"#,
            r#"{"image":"a","image":"b","alt":"a","link":"/","height":null,"visible":true}"#,
            r#"["uploads/a.png","a","/",null,true]"#,
            "null",
            "{}",
        ] {
            assert!(
                serde_json::from_str::<BannerRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn a_move_request_is_the_index_alone() {
        let request: BannerMoveRequest =
            serde_json::from_value(json!({ MOVE_INDEX_FIELD: -3 })).expect("valid");
        assert_eq!(request, BannerMoveRequest { index: -3 });
        for body in [
            r"{}",
            r#"{"index":"1"}"#,
            r#"{"index":1.5}"#,
            r#"{"index":null}"#,
            r#"{"index":1,"index":2}"#,
            r#"{"index":1,"parentId":null}"#,
            r#"{"index":1,"position":1}"#,
            "[1]",
            "1",
            "null",
        ] {
            assert!(
                serde_json::from_str::<BannerMoveRequest>(body).is_err(),
                "{body}"
            );
        }
    }
}
