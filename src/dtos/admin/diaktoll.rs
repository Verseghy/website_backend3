//! Wire types of the issues of the student paper Diáktoll,
//! „Diáktoll-számok” (parity NEW-04; ADR 0019 §5).
//!
//! `GET /api/admin/diaktoll-issues` answers a
//! `ListResponse<DiaktollIssueResponse>` (`super::list`), and
//! `GET /api/admin/diaktoll-issues/{id}` one [`DiaktollIssueResponse`].
//! `POST /api/admin/diaktoll-issues` and `PUT /api/admin/diaktoll-issues/{id}`
//! read a [`DiaktollIssueRequest`], through the write contract of
//! `super::write` (only its declared members, from a JSON object only, parity
//! SHR-10), and answer the saved issue. A refused field is answered with the
//! shared field envelope (`super::write::field_error_envelope`), the PDF's
//! file that is missing or holds no PDF too.
//!
//! The list of the trash (`trashed=true`) sends each issue with `deleted`,
//! when and by whom it was deleted (`super::trash`); no other answer has the
//! member. The delete and the restore read no body and answer the issue.
//!
//! The files are named by their paths in the media library, which the
//! admin's picker hands over (`domain::library_refs`); each comes with its
//! root-relative address, which the admin opens and shows (ADR 0015 §3).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{trash::DeletionResponse, write::deserialize_object};
use crate::dtos::shared::CalendarDate;

/// A Diáktoll issue as the admin reads it, in the „Diáktoll-számok” list and
/// on the issue's own form.
///
/// Its field names are the ones the list sorts on (`sort=title`,
/// `sort=date`, `sort=published`, `sort=id`).
// The doc comment above is exported into the TypeScript binding. The other
// audit columns are left out: the history panel reads them from the
// revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DiaktollIssueResponse {
    /// The issue's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The issue's title, such as „2021 ősz”.
    pub title: String,
    /// The issue's day, `YYYY-MM-DD`.
    pub date: CalendarDate,
    /// The PDF's path in the media library, below `uploads/diaktoll/`: what
    /// a save sends back.
    pub pdf: String,
    /// The PDF's address on the admin's own host, `/storage/uploads/...`,
    /// which the admin opens; `null` only for a stored path that the media
    /// library cannot address, which no save writes.
    // Root-relative, never built from `media.public_base_url` (ADR 0015 §3).
    pub pdf_src: Option<String>,
    /// The cover image's path in the media library, or `null` for none: what
    /// a save sends back.
    pub cover_image: Option<String>,
    /// The cover image's address on the admin's own host, or `null` for none.
    pub cover_image_src: Option<String>,
    /// Whether the public site lists the issue.
    pub published: bool,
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

/// The body of a Diáktoll issue save, `POST /api/admin/diaktoll-issues`
/// (create) and `PUT /api/admin/diaktoll-issues/{id}` (edit): the issue's
/// five writable fields.
///
/// Read only from a JSON object with exactly these five members: any other
/// member, such as the record's `id` or `pdf_src`, is refused, so send only
/// these, `null` included. The server trims the title, which then has 1 to
/// 255 characters. The date is required: `null` is refused at the date. The
/// PDF is the path of a PDF of the media library below `uploads/diaktoll/`
/// whose content is a PDF; the cover is the path of an image of the media
/// library, or `null` for none. Paths are kept as sent, never trimmed.
// The doc comment above is exported into the TypeScript binding. The
// members are spelt as `domain::diaktoll::TITLE_FIELD` and the other field
// names, the `field` of a refusal; the tests below hold them together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DiaktollIssueRequest {
    /// The issue's title.
    pub title: String,
    /// The issue's day, or `null` for a form whose date is empty, which is
    /// refused at the date.
    pub date: Option<CalendarDate>,
    /// The PDF's path in the media library.
    pub pdf: String,
    /// The cover image's path in the media library, or `null` for none.
    pub cover_image: Option<String>,
    /// Whether the public site lists the issue.
    pub published: bool,
}

/// The members of a [`DiaktollIssueRequest`], read by serde's derive.
///
/// The derive refuses a missing, repeated or wrongly typed member, a date
/// that is not `YYYY-MM-DD`, and, through `deny_unknown_fields`, an unknown
/// member (parity SHR-10; research: DECISIONS R15 (D74)).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiaktollIssueFields {
    title: String,
    // Required, though they may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a script that does not
    // know the member never takes the cover off an issue, and a body without
    // a date is refused whole, as one that misspells it is. A `null` date is
    // read, and refused by the domain at the date.
    #[serde(deserialize_with = "Option::deserialize")]
    date: Option<CalendarDate>,
    pdf: String,
    #[serde(deserialize_with = "Option::deserialize")]
    cover_image: Option<String>,
    published: bool,
}

impl<'de> Deserialize<'de> for DiaktollIssueRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let DiaktollIssueFields {
            title,
            date,
            pdf,
            cover_image,
            published,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members title, date, pdf, cover_image and published",
        )?;
        Ok(Self {
            title,
            date,
            pdf,
            cover_image,
            published,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::diaktoll::{
            COVER_IMAGE_FIELD, DATE_FIELD, PDF_FIELD, PUBLISHED_FIELD, TITLE_FIELD,
        },
        dtos::admin::history::ActorResponse,
    };

    /// A stored issue as the admin reads it.
    fn issue() -> DiaktollIssueResponse {
        DiaktollIssueResponse {
            id: 7,
            title: "2021 ősz".to_owned(),
            date: "2021-11-15".parse().expect("a day"),
            pdf: "uploads/diaktoll/2021 ősz.pdf".to_owned(),
            pdf_src: Some("/storage/uploads/diaktoll/2021%20%C5%91sz.pdf".to_owned()),
            cover_image: None,
            cover_image_src: None,
            published: true,
            version: "2026-12-18T08:15:30.123456Z".parse().expect("RFC 3339"),
            deleted: None,
        }
    }

    #[test]
    fn an_issue_serializes_with_its_paths_addresses_and_version() {
        assert_eq!(
            serde_json::to_value(issue()).expect("serializes"),
            json!({
                "id": 7,
                "title": "2021 ősz",
                "date": "2021-11-15",
                "pdf": "uploads/diaktoll/2021 ősz.pdf",
                "pdf_src": "/storage/uploads/diaktoll/2021%20%C5%91sz.pdf",
                "cover_image": null,
                "cover_image_src": null,
                "published": true,
                "version": "2026-12-18T08:15:30.123456Z",
            })
        );
    }

    #[test]
    fn only_a_trashed_issue_says_when_it_was_deleted() {
        let trashed = DiaktollIssueResponse {
            deleted: Some(DeletionResponse {
                at: "2026-12-18T09:00:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..issue()
        };
        let value = serde_json::to_value(trashed).expect("serializes");
        assert_eq!(
            value["deleted"],
            json!({"at": "2026-12-18T09:00:00Z", "by": {"kind": "system"}})
        );
    }

    #[test]
    fn the_response_binding_has_numbers_strings_and_an_optional_deletion() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let declaration = DiaktollIssueResponse::decl(&ts_rs::Config::default());
        for member in [
            "id: number",
            "title: string",
            "date: CalendarDate",
            "pdf: string",
            "pdf_src: string | null",
            "cover_image: string | null",
            "cover_image_src: string | null",
            "published: boolean",
            "version: string",
            "deleted?: DeletionResponse",
        ] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
        assert!(!declaration.contains("bigint"), "{declaration}");
    }

    #[test]
    fn a_request_has_exactly_the_five_fields_read_as_sent() {
        let request: DiaktollIssueRequest = serde_json::from_value(json!({
            TITLE_FIELD: " 2021 ősz ",
            DATE_FIELD: "2021-11-15",
            PDF_FIELD: "uploads/diaktoll/a.pdf ",
            COVER_IMAGE_FIELD: "uploads/kep.jpg",
            PUBLISHED_FIELD: true,
        }))
        .expect("valid");
        // Read as sent: trimming and checking are the domain's
        // (`DiaktollInput::check`).
        assert_eq!(
            request,
            DiaktollIssueRequest {
                title: " 2021 ősz ".to_owned(),
                date: Some("2021-11-15".parse().expect("a day")),
                pdf: "uploads/diaktoll/a.pdf ".to_owned(),
                cover_image: Some("uploads/kep.jpg".to_owned()),
                published: true,
            }
        );
        // `null` date and cover are read; the domain refuses the first at its
        // field and stores the second as none.
        let nulls: DiaktollIssueRequest = serde_json::from_value(json!({
            "title": "Tavasz",
            "date": null,
            "pdf": "",
            "cover_image": null,
            "published": false,
        }))
        .expect("valid");
        assert_eq!(nulls.date, None);
        assert_eq!(nulls.cover_image, None);
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the five fields, the
        // audit and trash columns, the public API's names and a typo.
        for extra in [
            "id",
            "version",
            "pdf_src",
            "cover_image_src",
            "deleted",
            "created_by",
            "updated_at",
            "deleted_at",
            "issueDate",
            "pdfUrl",
            "coverImageUrl",
            "Title",
        ] {
            let mut body = json!({
                "title": "Tavasz",
                "date": "2026-05-04",
                "pdf": "uploads/diaktoll/a.pdf",
                "cover_image": null,
                "published": false,
            });
            body[extra] = json!(1);
            let error = serde_json::from_value::<DiaktollIssueRequest>(body).expect_err(extra);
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
        let full = r#""title":"T","date":"2026-05-04","pdf":"uploads/diaktoll/a.pdf","cover_image":null,"published":true"#;
        assert!(serde_json::from_str::<DiaktollIssueRequest>(&format!("{{{full}}}")).is_ok());
        for body in [
            r#"{"date":"2026-05-04","pdf":"p","cover_image":null,"published":true}"#,
            r#"{"title":"T","pdf":"p","cover_image":null,"published":true}"#,
            r#"{"title":"T","date":"2026-05-04","cover_image":null,"published":true}"#,
            r#"{"title":"T","date":"2026-05-04","pdf":"p","published":true}"#,
            r#"{"title":"T","date":"2026-05-04","pdf":"p","cover_image":null}"#,
            r#"{"title":null,"date":"2026-05-04","pdf":"p","cover_image":null,"published":true}"#,
            r#"{"title":"T","date":"2026-05-04","pdf":null,"cover_image":null,"published":true}"#,
            r#"{"title":"T","date":"2026-5-4","pdf":"p","cover_image":null,"published":true}"#,
            r#"{"title":"T","date":"2026-05-04T00:00:00Z","pdf":"p","cover_image":null,"published":true}"#,
            r#"{"title":"T","date":"2026-05-04","pdf":"p","cover_image":5,"published":true}"#,
            r#"{"title":"T","date":"2026-05-04","pdf":"p","cover_image":null,"published":"true"}"#,
            r#"{"title":"T","title":"U","date":"2026-05-04","pdf":"p","cover_image":null,"published":true}"#,
            r#"["T","2026-05-04","p",null,true]"#,
            r#""T""#,
            "null",
            "{}",
        ] {
            assert!(
                serde_json::from_str::<DiaktollIssueRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn the_request_binding_has_required_nullable_date_and_cover() {
        let declaration = DiaktollIssueRequest::decl(&ts_rs::Config::default());
        for member in [
            "title: string",
            "date: CalendarDate | null",
            "pdf: string",
            "cover_image: string | null",
            "published: boolean",
        ] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
        assert!(!declaration.contains("?:"), "{declaration}");
    }
}
