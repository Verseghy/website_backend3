//! The school calendar's events in the public read API (public-api.md §6.7;
//! parity EVT-05, PUB-09; ADR 0010).
//!
//! [`Event`] is one event of the calendar, the item of
//! `GET /api/v1/events/{year}/{month}` (§7.10), whose answer is an array of
//! them. The names of the members are the public site's: `dateFrom` and
//! `dateTo` are the stored `starts_at` and `ends_at`. Both go out as the
//! Europe/Budapest wall time of `crate::dtos::shared::EventWallTime`, never as
//! an instant: the site's calendar reads a text without a zone as local time,
//! so an offset would move an evening event to another day (§4).
//!
//! The members are the allow-list of ADR 0005: never the audit columns, the
//! version or the trash state.
//!
//! The doc comments of the type and its fields are published as the schema's
//! descriptions, for API users (docs/design/openapi-spike.md §3, rule 5);
//! notes for the Rust reader are `//` comments. The path parameters are those
//! of every calendar month, `super::archive::MonthPath`.

use serde::Serialize;
use utoipa::ToSchema;

use crate::dtos::shared::EventWallTime;

/// One event of the school's calendar.
// Fields in the order of public-api.md §6.7, which serde writes them in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// The event's id.
    pub id: i64,
    /// When the event starts.
    pub date_from: EventWallTime,
    /// When the event ends. It never ends before it starts; it may end at the
    /// moment it starts. An event that lasts whole days usually ends at 23:59
    /// of its last day.
    // The table's CHECK `events_ends_after_start` compares the instants. The
    // texts have the same order for every event that a save stored, because a
    // save takes the first of the two instants of the repeated autumn hour
    // (`crate::domain::events`).
    pub date_to: EventWallTime,
    /// The event's title.
    pub title: String,
    /// The event's description, plain text, which can have line breaks;
    /// `null` for none.
    #[schema(required = true)]
    pub description: Option<String>,
    /// The event's colour on the calendar, `#rrggbb`, in the letter case that
    /// the editor gave it. Never `null`.
    // Never `null` by the table: `color` is NOT NULL, with the pattern of its
    // CHECK `events_color_format`, so no rule here fills in a missing one.
    #[schema(pattern = r"^#[0-9A-Fa-f]{6}$")]
    pub color: String,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;
    use utoipa::PartialSchema;

    use super::*;

    /// The wall time `text`, `YYYY-MM-DD HH:MM:SS`.
    fn wall(text: &str) -> EventWallTime {
        text.parse().expect("a wall time")
    }

    #[test]
    fn an_event_serializes_as_the_example_of_section_6_7() {
        let event = Event {
            id: 300,
            date_from: wall("2026-09-28 08:00:00"),
            date_to: wall("2026-10-02 14:00:00"),
            title: "Témahét".to_owned(),
            description: None,
            color: "#43a047".to_owned(),
        };
        // The exact bytes: the field order of §6.7, UTF-8 as it is
        // (public-api.md §2.1), a `null` for no description, and the wall
        // times with a space and no offset.
        assert_eq!(
            serde_json::to_string(&event).expect("serializes"),
            concat!(
                r#"{"id":300,"dateFrom":"2026-09-28 08:00:00","#,
                r#""dateTo":"2026-10-02 14:00:00","title":"Témahét","#,
                r##""description":null,"color":"#43a047"}"##
            )
        );
    }

    #[test]
    fn the_schema_requires_every_field_and_only_the_description_is_nullable() {
        let schema = serde_json::to_value(Event::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(["id", "dateFrom", "dateTo", "title", "description", "color"])
        );
        let properties = &schema["properties"];
        assert_eq!(
            properties["description"]["type"],
            json!(["string", "null"]),
            "{properties}"
        );
        for field in ["title", "color"] {
            assert_eq!(properties[field]["type"], "string", "{field}");
        }
        assert_eq!(properties["color"]["pattern"], r"^#[0-9A-Fa-f]{6}$");
        for field in ["dateFrom", "dateTo"] {
            assert_eq!(
                properties[field]["$ref"], "#/components/schemas/EventWallTime",
                "{field}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_text_goes_out_as_it_is_stored(
            id in 1_i64..=9_007_199_254_740_991,
            title in any::<String>(),
            description in any::<Option<String>>(),
            color in "#[0-9A-Fa-f]{6}",
        ) {
            let event = Event {
                id,
                date_from: wall("2026-01-15 00:00:52"),
                date_to: wall("2026-01-15 23:59:00"),
                title: title.clone(),
                description: description.clone(),
                color: color.clone(),
            };
            prop_assert_eq!(
                serde_json::to_value(&event).expect("serializes"),
                json!({
                    "id": id,
                    "dateFrom": "2026-01-15 00:00:52",
                    "dateTo": "2026-01-15 23:59:00",
                    "title": title,
                    "description": description,
                    "color": color,
                })
            );
        }
    }
}
