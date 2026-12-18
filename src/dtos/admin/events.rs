//! Wire types of the school calendar's events, „események” (parity EVT-01
//! to EVT-04).
//!
//! `GET /api/admin/events` answers a `ListResponse<EventResponse>`
//! (`super::list`), and `GET /api/admin/events/{id}` one [`EventResponse`].
//! `POST /api/admin/events` and `PUT /api/admin/events/{id}` read an
//! [`EventRequest`], which the write contract of `super::write` reads (only
//! its declared members, from a JSON object only, parity SHR-10; an update
//! with the `version` that it is based on, ADR 0064), and answer the saved
//! event as an [`EventResponse`]. [`event_input_envelope`] is the answer to
//! a save that cannot be stored.
//!
//! `DELETE /api/admin/events/{id}` (into the trash) and
//! `POST /api/admin/events/{id}/restore` read no body and answer the event as
//! an [`EventResponse`]. The list of the trash (`trashed=true`) sends each
//! event with `deleted`, when and by whom it was deleted (`super::trash`); no
//! other answer has the member.
//!
//! Every start and end on the wire, both ways, is the Europe/Budapest wall
//! time `YYYY-MM-DD HH:MM:SS` of `crate::dtos::shared::EventWallTime`
//! (ADR 0010): the request reads only that form, and a value of another form
//! is the body's refusal, `invalid_body`, as for any malformed member.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope},
    trash::DeletionResponse,
    write::{deserialize_object, field_error_envelope},
};
use crate::{
    domain::events::{ENDS_AT_FIELD, EventInputError},
    dtos::shared::EventWallTime,
};

/// An event as the admin reads it: in the „Események” list and on the
/// event's own form.
///
/// The start and the end are the Europe/Budapest wall times that the
/// school's clocks show (`EventWallTime`): show them as they are, never
/// through a JavaScript `Date`. The list sorts on the fields of the same
/// name: `title`, `description`, `starts_at`, `ends_at` and `id`; it refuses
/// a sort on any other field. A sort on the start or the end goes by the
/// instant, which in the repeated autumn hour differs from the order of the
/// wall times.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct EventResponse {
    /// The event's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The event's title.
    pub title: String,
    /// The event's description, plain text, or `null` for none.
    pub description: Option<String>,
    /// The event's colour on the public calendar, `#rrggbb`.
    pub color: String,
    /// When the event starts, as a Europe/Budapest wall time
    /// `YYYY-MM-DD HH:MM:SS`.
    pub starts_at: EventWallTime,
    /// When the event ends, as a Europe/Budapest wall time
    /// `YYYY-MM-DD HH:MM:SS`. It never ends before it starts, although in
    /// the repeated autumn hour an end in winter time may read earlier than
    /// a start in summer time. A whole-day event ends at 23:59 of its last
    /// day (parity EVT-03).
    pub ends_at: EventWallTime,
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

/// The body of an event save, `POST /api/admin/events` (create) and
/// `PUT /api/admin/events/{id}` (edit): the event's five writable fields.
///
/// Read only from a JSON object with these members: any other member, such
/// as the record's `id`, is refused, so send only these. The server trims
/// the texts; the title has 1 to 255 characters and the description at most
/// 1024, and a description that is `null`, empty or only white space is
/// stored as none. The colour is `#rrggbb`. The start and the end are
/// Europe/Budapest wall times `YYYY-MM-DD HH:MM:SS`, sent as the editor
/// typed them, never converted through a JavaScript `Date`: a time that the
/// clocks skip when summer time starts is refused on its field
/// (`field_invalid_time`), one of the hour that the clocks repeat when it
/// ends counts as the first, summer time, and an end before the start is
/// refused on the end (`event.ends_before_start`). A whole-day event is
/// 00:00 of its first day to 23:59 of its last (parity EVT-03).
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as `domain::events::TITLE_FIELD` and the other field constants,
// the `field` of a refusal; the tests below hold them together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct EventRequest {
    /// The event's title.
    pub title: String,
    /// The event's description, plain text, or `null` for none.
    // A body may also leave the member out, which counts as `null`, as
    // `domain::input::optional_text` says.
    pub description: Option<String>,
    /// The event's colour on the public calendar, `#rrggbb`.
    pub color: String,
    /// When the event starts, as a Europe/Budapest wall time
    /// `YYYY-MM-DD HH:MM:SS`.
    pub starts_at: EventWallTime,
    /// When the event ends, as a Europe/Budapest wall time
    /// `YYYY-MM-DD HH:MM:SS`, not before the start.
    pub ends_at: EventWallTime,
}

/// The members of an [`EventRequest`], read by serde's derive, which refuses
/// a repeated or wrongly typed member, a missing one other than
/// `description`, a wall time of another form, and, through
/// `deny_unknown_fields`, an unknown member (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventFields {
    title: String,
    description: Option<String>,
    color: String,
    starts_at: EventWallTime,
    ends_at: EventWallTime,
}

impl<'de> Deserialize<'de> for EventRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let EventFields {
            title,
            description,
            color,
            starts_at,
            ends_at,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members title, description, color, starts_at and ends_at",
        )?;
        Ok(Self {
            title,
            description,
            color,
            starts_at,
            ends_at,
        })
    }
}

/// The admin error envelope for an event save that was refused before the
/// database was asked (ADR 0021 §4): a `422` on the refused field.
///
/// - `error`: the refusal.
///
/// An end before the start is the events' own `event.ends_before_start`, on
/// `ends_at`, so the form shows it at the end's input; every other rule is a
/// shared one ([`field_error_envelope`]), a time that the spring change
/// skips included (`field_invalid_time`).
#[must_use]
pub fn event_input_envelope(error: &EventInputError) -> ErrorEnvelope {
    match error {
        EventInputError::Field(error) => field_error_envelope(error),
        EventInputError::EndsBeforeStart => ErrorEnvelope {
            description: error.to_string(),
            field: Some(ENDS_AT_FIELD.to_owned()),
            ..ErrorEnvelope::new(ErrorCode::EventEndsBeforeStart)
        },
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::{
            events::{COLOR_FIELD, DESCRIPTION_FIELD, STARTS_AT_FIELD, TITLE_FIELD},
            input::{FieldError, FieldRule},
        },
        dtos::admin::history::ActorResponse,
    };

    /// A wall time of the tests, in the wire's form.
    fn wall(text: &str) -> EventWallTime {
        text.parse().expect(text)
    }

    #[test]
    fn an_event_serializes_with_its_wall_times_and_version_and_a_deletion_in_the_trash() {
        let event = EventResponse {
            id: 7,
            title: "Tanévnyitó".to_owned(),
            description: None,
            color: "#1E88E5".to_owned(),
            starts_at: wall("2026-09-01 08:00:00"),
            ends_at: wall("2026-09-01 09:30:00"),
            version: "2026-12-09T08:15:30.123456Z".parse().expect("RFC 3339"),
            deleted: None,
        };
        let mut json = json!({
            "id": 7,
            "title": "Tanévnyitó",
            "description": null,
            "color": "#1E88E5",
            "starts_at": "2026-09-01 08:00:00",
            "ends_at": "2026-09-01 09:30:00",
            "version": "2026-12-09T08:15:30.123456Z",
        });
        // Every answer but the list of the trash leaves `deleted` out.
        assert_eq!(serde_json::to_value(&event).expect("serializes"), json);
        let trashed = EventResponse {
            deleted: Some(DeletionResponse {
                at: "2026-11-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..event
        };
        json["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(trashed).expect("serializes"), json);
    }

    #[test]
    fn the_bindings_have_numbers_strings_and_wall_time_strings() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let response = EventResponse::decl(&ts_rs::Config::default());
        for member in [
            "id: number",
            "version: string",
            "starts_at: EventWallTime",
            "description: string | null",
            // Optional: only the list of the trash sends it.
            "deleted?: DeletionResponse",
        ] {
            assert!(response.contains(member), "{member}: {response}");
        }
        assert!(!response.contains("bigint"), "{response}");
        let request = EventRequest::decl(&ts_rs::Config::default());
        for member in [
            "title: string",
            "description: string | null",
            "color: string",
            "starts_at: EventWallTime",
            "ends_at: EventWallTime",
        ] {
            assert!(request.contains(member), "{member}: {request}");
        }
        assert!(!request.contains("number"), "{request}");
    }

    #[test]
    fn a_request_has_exactly_the_five_fields_as_sent() {
        let request: EventRequest = serde_json::from_value(json!({
            TITLE_FIELD: " Tanévnyitó ",
            DESCRIPTION_FIELD: " A tornateremben. ",
            COLOR_FIELD: "#1e88e5",
            STARTS_AT_FIELD: "2026-09-01 08:00:00",
            ENDS_AT_FIELD: "2026-09-01 09:30:00",
        }))
        .expect("valid");
        // Read as sent: trimming, checking and the conversion to instants
        // are the domain's (`EventInput::check`).
        assert_eq!(
            request,
            EventRequest {
                title: " Tanévnyitó ".to_owned(),
                description: Some(" A tornateremben. ".to_owned()),
                color: "#1e88e5".to_owned(),
                starts_at: wall("2026-09-01 08:00:00"),
                ends_at: wall("2026-09-01 09:30:00"),
            }
        );
        // A description that is `null` or left out is none. A time that the
        // spring change skips is read: the domain refuses it on its field.
        for body in [
            json!({"title": "A", "description": null, "color": "#000000",
                   "starts_at": "2026-03-29 02:30:00", "ends_at": "2026-03-29 02:30:00"}),
            json!({"title": "A", "color": "#000000",
                   "starts_at": "2026-03-29 02:30:00", "ends_at": "2026-03-29 02:30:00"}),
        ] {
            let request: EventRequest = serde_json::from_value(body.clone()).expect("valid");
            assert_eq!(request.description, None, "{body}");
            assert_eq!(request.starts_at, wall("2026-03-29 02:30:00"), "{body}");
        }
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
            "colour",
            "Title",
            "all_day",
        ] {
            let mut body = json!({
                "title": "Tanévnyitó",
                "color": "#1E88E5",
                "starts_at": "2026-09-01 08:00:00",
                "ends_at": "2026-09-01 09:00:00",
            });
            body[extra] = json!(1);
            let error = serde_json::from_value::<EventRequest>(body).expect_err(extra);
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
        let valid = json!({
            "title": "Tanévnyitó",
            "description": "Szöveg",
            "color": "#1E88E5",
            "starts_at": "2026-09-01 08:00:00",
            "ends_at": "2026-09-01 09:00:00",
        });
        let mut bodies = Vec::new();
        for member in ["title", "color", "starts_at", "ends_at"] {
            let mut missing = valid.clone();
            missing.as_object_mut().expect("an object").remove(member);
            bodies.push(missing.to_string());
            let mut null = valid.clone();
            null[member] = json!(null);
            bodies.push(null.to_string());
        }
        for (member, value) in [
            ("title", json!(5)),
            ("description", json!(["Szöveg"])),
            ("color", json!({"hex": "#1E88E5"})),
            // The wire's one form of a wall time, and nothing else: an
            // instant, an offset, no seconds, a fraction, a `T`, a number.
            ("starts_at", json!("2026-09-01T06:00:00Z")),
            ("starts_at", json!("2026-09-01 08:00:00+02:00")),
            ("starts_at", json!("2026-09-01 08:00")),
            ("ends_at", json!("2026-09-01 09:00:00.5")),
            ("ends_at", json!("2026-09-01T09:00:00")),
            ("ends_at", json!(1_788_253_200)),
            ("ends_at", json!("2026. 09. 01. 09:00")),
        ] {
            let mut body = valid.clone();
            body[member] = value;
            bodies.push(body.to_string());
        }
        bodies.extend(
            [
                r##"{"title":"A","title":"B","color":"#000000","starts_at":"2026-09-01 08:00:00","ends_at":"2026-09-01 09:00:00"}"##,
                r#"["Tanévnyitó"]"#,
                "null",
                "{}",
            ]
            .map(str::to_owned),
        );
        for body in bodies {
            assert!(
                serde_json::from_str::<EventRequest>(&body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn an_end_before_the_start_is_a_422_on_the_end_and_other_rules_are_shared() {
        let error = EventInputError::EndsBeforeStart;
        let envelope = event_input_envelope(&error);
        assert_eq!(envelope.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "event.ends_before_start",
                "description": "ends_at is before starts_at: an event cannot end before it starts",
                "field": "ends_at",
                "params": {},
            })
        );
        for error in [
            FieldError::new(STARTS_AT_FIELD, FieldRule::InvalidTime),
            FieldError::new(TITLE_FIELD, FieldRule::TooLong { max: 255 }),
            FieldError::new(COLOR_FIELD, FieldRule::InvalidColor),
        ] {
            assert_eq!(
                event_input_envelope(&EventInputError::Field(error)),
                field_error_envelope(&error)
            );
        }
        let gap = event_input_envelope(&EventInputError::Field(FieldError::new(
            ENDS_AT_FIELD,
            FieldRule::InvalidTime,
        )));
        assert_eq!(
            serde_json::to_value(&gap).expect("serializes")["error"],
            json!("field_invalid_time")
        );
    }
}
