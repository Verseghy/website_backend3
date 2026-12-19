//! Wire types of the home page's notices, „értesítések” (parity NEW-01; ADR
//! 0019 §5).
//!
//! `GET /api/admin/notices` answers a `ListResponse<NoticeResponse>`
//! (`super::list`), and `GET /api/admin/notices/{id}` one
//! [`NoticeResponse`]. `POST /api/admin/notices` and
//! `PUT /api/admin/notices/{id}` read a [`NoticeRequest`], which the write
//! contract of `super::write` reads (only its declared members, from a JSON
//! object only, parity SHR-10; an update with the `version` that it is based
//! on, ADR 0064), and answer the saved notice as a [`NoticeResponse`]. A
//! refused field is answered with the shared field envelope
//! (`super::write::field_error_envelope`), a link of neither shape with
//! `field_invalid_link`.
//!
//! `DELETE /api/admin/notices/{id}` (into the trash) and
//! `POST /api/admin/notices/{id}/restore` read no body and answer the notice
//! as a [`NoticeResponse`]. The list of the trash (`trashed=true`) sends each
//! notice with `deleted`, when and by whom it was deleted (`super::trash`);
//! no other answer has the member.
//!
//! The end of a notice's visibility goes on the wire, both ways, as the
//! Europe/Budapest wall time `YYYY-MM-DD HH:MM:SS` of
//! `crate::dtos::shared::EventWallTime`, as an event's start and end do
//! (ADR 0010, as ADR 0097 §3 amends its "Wire formats"; the maintainer's
//! answer of 2026-12-18, research: DECISIONS R62 (D279)): the answer writes
//! the wall time of the stored instant, and the request reads only that form,
//! a value of another form being the body's refusal, `invalid_body`, as for
//! any malformed member. The server converts it to and from the stored
//! instant through `domain::budapest`
//! (`crate::domain::notices::stored_visible_until`); the admin converts
//! nothing.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{trash::DeletionResponse, write::deserialize_object};
use crate::{domain::notices, dtos::shared::EventWallTime};

/// How prominently the home page shows a notice: `low`, `medium` or `high`,
/// the most urgent first.
// The doc comment above is exported into the TypeScript binding. The column,
// the revisions and the public API (public-api.md §6.11) store and send the
// same three words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum NoticePriority {
    /// A notice in the plain colour.
    Low,
    /// A notice that stands out.
    Medium,
    /// An urgent notice, shown first.
    High,
}

impl From<NoticePriority> for notices::NoticePriority {
    /// The domain's priority of the wire's.
    ///
    /// - `priority`: the priority as the request sent it.
    fn from(priority: NoticePriority) -> Self {
        match priority {
            NoticePriority::Low => Self::Low,
            NoticePriority::Medium => Self::Medium,
            NoticePriority::High => Self::High,
        }
    }
}

impl From<notices::NoticePriority> for NoticePriority {
    /// The wire's priority of the domain's.
    ///
    /// - `priority`: the stored priority.
    fn from(priority: notices::NoticePriority) -> Self {
        match priority {
            notices::NoticePriority::Low => Self::Low,
            notices::NoticePriority::Medium => Self::Medium,
            notices::NoticePriority::High => Self::High,
        }
    }
}

/// A notice as the admin reads it: in the „Értesítések” list and on the
/// notice's own form.
///
/// The end of the visibility is the Europe/Budapest wall time that the
/// school's clocks show (`EventWallTime`), as an event's start and end:
/// show it as it is, never through a JavaScript `Date`. The list sorts on the
/// fields of the same name: `message`, `link`, `visible_until` and `id`; it
/// refuses a sort on any other field, the priority included. A sort on the
/// end goes by the instant, which in the repeated autumn hour differs from
/// the order of the wall times.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct NoticeResponse {
    /// The notice's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The notice's message, plain text.
    pub message: String,
    /// What the notice links to, a path of the public site (`/...`) or an
    /// absolute `http` or `https` address, or `null` for nothing.
    pub link: Option<String>,
    /// The notice's priority.
    pub priority: NoticePriority,
    /// When the home page stops showing the notice, a Europe/Budapest wall
    /// time, or `null` for never.
    pub visible_until: Option<EventWallTime>,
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

/// The body of a notice save, `POST /api/admin/notices` (create) and
/// `PUT /api/admin/notices/{id}` (edit): the notice's four writable fields.
///
/// Read only from a JSON object with these members: any other member, such
/// as the record's `id`, is refused, so send only these. The server trims
/// the texts; the message has 1 to 1024 characters. The link has at most
/// 2048 and is a path of the public site that starts with a single `/` or an
/// absolute `http://` or `https://` address, without white space
/// (`field_invalid_link`); a link that is `null`, empty or only white space
/// is stored as none. The priority is one of the three; `null` is refused at
/// the priority (`field_required`), and a body without the member is refused
/// whole. The end of the visibility is the Europe/Budapest wall time
/// `YYYY-MM-DD HH:MM:SS` that the editor typed, sent as it is, or `null` for
/// never; the server converts it, as an event's start and end: a time that
/// the clocks skip when summer time starts is refused at the field
/// (`field_invalid_time`), and a time of the repeated autumn hour means its
/// first occurrence, summer time.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as `domain::notices::MESSAGE_FIELD` and the other field
// constants, the `field` of a refusal; the tests below hold them together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct NoticeRequest {
    /// The notice's message, plain text.
    pub message: String,
    /// What the notice links to, or `null` for nothing.
    // A body may also leave the member out, which counts as `null`, as
    // `domain::input::optional_text` says.
    pub link: Option<String>,
    /// The notice's priority; `null` is refused at the priority.
    pub priority: Option<NoticePriority>,
    /// When the home page stops showing the notice, a Europe/Budapest wall
    /// time, or `null` for never.
    // A body may also leave the member out, which counts as `null`, as a
    // link's does.
    pub visible_until: Option<EventWallTime>,
}

/// The members of a [`NoticeRequest`], read by serde's derive, which refuses
/// a repeated or wrongly typed member, a missing message or priority, a
/// priority that is none of the three and not `null`, an end of the
/// visibility that is no wall time of the wire's form, and, through
/// `deny_unknown_fields`, an unknown member (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoticeFields {
    message: String,
    link: Option<String>,
    // Required, though it may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a body without the
    // member is refused whole, as one that misspells it is.
    #[serde(deserialize_with = "Option::deserialize")]
    priority: Option<NoticePriority>,
    visible_until: Option<EventWallTime>,
}

impl<'de> Deserialize<'de> for NoticeRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let NoticeFields {
            message,
            link,
            priority,
            visible_until,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members message, link, priority and visible_until",
        )?;
        Ok(Self {
            message,
            link,
            priority,
            visible_until,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::notices::{LINK_FIELD, MESSAGE_FIELD, PRIORITY_FIELD, VISIBLE_UNTIL_FIELD},
        dtos::admin::history::ActorResponse,
    };

    /// An instant of the tests, written in RFC 3339.
    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect(text)
    }

    /// A wall time of the tests, written as the wire writes it.
    fn wall(text: &str) -> EventWallTime {
        text.parse().expect(text)
    }

    #[test]
    fn a_notice_serializes_with_its_wall_time_and_a_deletion_in_the_trash() {
        let notice = NoticeResponse {
            id: 7,
            message: "Az iskola holnap zárva tart.".to_owned(),
            link: Some("/pages/zarva".to_owned()),
            priority: NoticePriority::High,
            visible_until: Some(wall("2026-10-22 06:00:00")),
            version: instant("2026-12-18T08:15:30.123456Z"),
            deleted: None,
        };
        let mut json = json!({
            "id": 7,
            "message": "Az iskola holnap zárva tart.",
            "link": "/pages/zarva",
            "priority": "high",
            "visible_until": "2026-10-22 06:00:00",
            "version": "2026-12-18T08:15:30.123456Z",
        });
        // Every answer but the list of the trash leaves `deleted` out.
        assert_eq!(serde_json::to_value(&notice).expect("serializes"), json);
        let trashed = NoticeResponse {
            link: None,
            visible_until: None,
            deleted: Some(DeletionResponse {
                at: instant("2026-11-15T08:30:00Z"),
                by: ActorResponse::System,
            }),
            ..notice
        };
        json["link"] = json!(null);
        json["visible_until"] = json!(null);
        json["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), json);
    }

    #[test]
    fn the_priorities_are_spelt_as_the_domain_spells_them() {
        // The wire, the column, the revisions and the form's input hold one
        // spelling.
        for priority in notices::NoticePriority::ALL {
            let wire = NoticePriority::from(priority);
            assert_eq!(
                serde_json::to_value(wire).expect("serializes"),
                json!(priority.as_str())
            );
            assert_eq!(notices::NoticePriority::from(wire), priority);
        }
    }

    #[test]
    fn the_bindings_have_numbers_strings_and_a_union_of_three_priorities() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let response = NoticeResponse::decl(&ts_rs::Config::default());
        for member in [
            "id: number",
            "message: string",
            "link: string | null",
            "priority: NoticePriority",
            "visible_until: EventWallTime | null",
            "version: string",
            // Optional: only the list of the trash sends it.
            "deleted?: DeletionResponse",
        ] {
            assert!(response.contains(member), "{member}: {response}");
        }
        assert!(!response.contains("bigint"), "{response}");
        let request = NoticeRequest::decl(&ts_rs::Config::default());
        for member in [
            "message: string",
            "link: string | null",
            "priority: NoticePriority | null",
            "visible_until: EventWallTime | null",
        ] {
            assert!(request.contains(member), "{member}: {request}");
        }
        assert!(!request.contains("number"), "{request}");
        assert!(!request.contains("priority?"), "{request}");
        let priority = NoticePriority::decl(&ts_rs::Config::default());
        assert!(
            priority.contains(r#""low" | "medium" | "high""#),
            "{priority}"
        );
    }

    #[test]
    fn a_request_has_exactly_the_four_fields_as_sent() {
        let request: NoticeRequest = serde_json::from_value(json!({
            MESSAGE_FIELD: " Zárva ",
            LINK_FIELD: " zarva ",
            PRIORITY_FIELD: "medium",
            VISIBLE_UNTIL_FIELD: "2026-10-22 06:00:00",
        }))
        .expect("valid");
        // Read as sent: trimming and the link's shape are the domain's
        // (`NoticeInput::check`), and so is the conversion of the wall time
        // (`domain::notices::stored_visible_until`).
        assert_eq!(
            request,
            NoticeRequest {
                message: " Zárva ".to_owned(),
                link: Some(" zarva ".to_owned()),
                priority: Some(NoticePriority::Medium),
                visible_until: Some(wall("2026-10-22 06:00:00")),
            }
        );
        // A link and an end that are `null` or left out are none; a `null`
        // priority is read, and refused by the domain at the priority, so
        // the refusal names the field to fix.
        for body in [
            json!({"message": "A", "link": null, "priority": null, "visible_until": null}),
            json!({"message": "A", "priority": null}),
        ] {
            let request: NoticeRequest = serde_json::from_value(body.clone()).expect("valid");
            assert_eq!(
                request,
                NoticeRequest {
                    message: "A".to_owned(),
                    link: None,
                    priority: None,
                    visible_until: None,
                },
                "{body}"
            );
        }
        // A time that the spring change skips has the form, so it is read:
        // the domain refuses it on its field, which names it (ADR 0010
        // point 6).
        let skipped: NoticeRequest = serde_json::from_value(json!({
            "message": "A", "priority": "low", "visible_until": "2026-03-29 02:30:00",
        }))
        .expect("valid");
        assert_eq!(skipped.visible_until, Some(wall("2026-03-29 02:30:00")));
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the fields (`id`,
        // `version`), the audit and trash columns, and a typo.
        for extra in [
            "id",
            "version",
            "created_by",
            "updated_at",
            "deleted_at",
            "visibleUntil",
            "Message",
            "url",
        ] {
            let mut body = json!({"message": "Zárva", "priority": "low"});
            body[extra] = json!(1);
            let error = serde_json::from_value::<NoticeRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_mistyped_or_malformed_member_and_non_objects() {
        for body in [
            r#"{"priority":"low"}"#,
            r#"{"message":"Zárva"}"#,
            r#"{"message":null,"priority":"low"}"#,
            r#"{"message":5,"priority":"low"}"#,
            r#"{"message":"Zárva","link":["/a"],"priority":"low"}"#,
            // The priority is one of the three words, never a code or a
            // Hungarian name.
            r#"{"message":"Zárva","priority":0}"#,
            r#"{"message":"Zárva","priority":"High"}"#,
            r#"{"message":"Zárva","priority":"magas"}"#,
            r#"{"message":"Zárva","priority":"urgent"}"#,
            // A Budapest wall time in the events' form, and nothing else: no
            // RFC 3339 instant, no `T`, no fraction, no day alone, no number.
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-10-22T04:00:00Z"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-10-22T06:00:00+02:00"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-10-22T06:00:00"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-10-22 06:00:00.5"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-10-22 06:00"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-10-22"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026. 10. 22. 06:00"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":1792641600}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"2026-02-30 06:00:00"}"#,
            r#"{"message":"Zárva","priority":"low","visible_until":"10000-01-01 00:00:00"}"#,
            r#"{"message":"A","message":"B","priority":"low"}"#,
            r#"{"message":"A","priority":"low","priority":"high"}"#,
            r#"["Zárva","low"]"#,
            r#""Zárva""#,
            "null",
            "{}",
        ] {
            assert!(
                serde_json::from_str::<NoticeRequest>(body).is_err(),
                "{body}"
            );
        }
    }
}
