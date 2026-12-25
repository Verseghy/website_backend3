//! The home page's notices in the public read API (public-api.md §6.11,
//! §7.14; ADR 0019 §5; parity NEW-01).
//!
//! [`Notice`] is one notice, the item of the array that `GET /api/v1/notices`
//! answers. The members are the allow-list of ADR 0005: the five fields of
//! §6.11, and nothing else of the stored row, no audit column among them.
//! `crate::domain::public_notices` decides which notices are listed, and in
//! which order.
//!
//! The end of a notice's visibility goes out as the stored instant, RFC 3339
//! in UTC with `Z` (§2.2, §4), as chrono writes a `DateTime<Utc>`. The admin
//! API sends the same end as a Budapest wall time
//! (`crate::dtos::admin::notices`, ADR 0097 §3); the public one must not,
//! because the site makes a JavaScript `Date` of it, which reads a text
//! without a zone in the reader's own.
//!
//! The doc comments of the types and their fields are published as the
//! schema's descriptions, for API users (docs/design/openapi-spike.md §3,
//! rule 5); notes for the Rust reader are `//` comments.

use chrono::{DateTime, Utc};
use serde::Serialize;
use utoipa::ToSchema;

use crate::domain::{notices, public_notices::PublicNotice};

/// How prominently the site shows a notice, from `low` to `high`, the most
/// urgent.
// The spellings of `domain::notices::NoticePriority`, which the tests hold.
// The admin API has a type of its own (`dtos::admin::notices`), because each
// API publishes its descriptions for its own readers (ADR 0005 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoticePriority {
    /// A notice in the plain colour.
    Low,
    /// A notice that stands out.
    Medium,
    /// An urgent notice, listed first.
    High,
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

/// One notice of the home page.
// Fields in the order of public-api.md §6.11, which serde writes them in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// The notice's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The message to show, plain text, which can have line breaks. It is not
    /// HTML: show a `<` or a `&` in it as that character.
    pub message: String,
    /// Where the notice leads: a path of the site that starts with one `/`,
    /// or an absolute `http://` or `https://` address. `null` for a notice
    /// without a link.
    #[schema(required = true)]
    pub link: Option<String>,
    /// How prominently to show the notice.
    pub priority: NoticePriority,
    /// When the site stops showing the notice, an instant in UTC, written
    /// `YYYY-MM-DDTHH:MM:SSZ` (RFC 3339), with a fraction of a second before
    /// the `Z` only if the stored end has one. From that moment on the notice
    /// is not listed. `null` for a notice without an end.
    // The pattern beside the format says the `Z`, because `date-time` alone
    // allows any offset. It allows the fraction too: no save stores one, and
    // a stored one is sent as it is (`domain::public_notices::has_wire_form`).
    // `value_type`, because utoipa knows no chrono type without its `chrono`
    // feature (rule 3).
    #[schema(
        value_type = Option<String>,
        required = true,
        format = DateTime,
        pattern = r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$",
        example = "2026-10-22T04:00:00Z"
    )]
    pub visible_until: Option<DateTime<Utc>>,
}

impl From<PublicNotice> for Notice {
    /// The wire form of a listed notice.
    ///
    /// - `notice`: the notice.
    fn from(notice: PublicNotice) -> Self {
        Self {
            id: notice.id,
            message: notice.message,
            link: notice.link,
            priority: notice.priority.into(),
            visible_until: notice.visible_until,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;
    use utoipa::PartialSchema;

    use super::*;

    /// The JSON of a notice that ends at `end`, RFC 3339.
    fn json_of_end(end: &str) -> serde_json::Value {
        let notice = Notice {
            id: 1,
            message: "Próba".to_owned(),
            link: None,
            priority: NoticePriority::Low,
            visible_until: Some(end.parse().expect(end)),
        };
        serde_json::to_value(notice).expect("serializes")["visibleUntil"].clone()
    }

    #[test]
    fn a_notice_serializes_as_the_example_of_section_6_11() {
        let notice = Notice::from(PublicNotice {
            id: 4,
            message: "Az iskola holnap zárva tart.".to_owned(),
            link: None,
            priority: notices::NoticePriority::High,
            visible_until: Some("2026-10-22T04:00:00Z".parse().expect("an instant")),
        });
        // The exact bytes: the field order of §6.11, UTF-8 as it is
        // (public-api.md §2.1), a `null` for no link, and the end in UTC.
        assert_eq!(
            serde_json::to_string(&notice).expect("serializes"),
            concat!(
                r#"{"id":4,"message":"Az iskola holnap zárva tart.","link":null,"#,
                r#""priority":"high","visibleUntil":"2026-10-22T04:00:00Z"}"#
            )
        );
        // §2.1: a field without a value is `null`, never left out.
        let endless = Notice {
            visible_until: None,
            ..notice
        };
        let endless = serde_json::to_value(endless).expect("serializes");
        assert_eq!(endless.get("visibleUntil"), Some(&json!(null)));
    }

    #[test]
    fn the_end_is_written_in_utc_with_z_whatever_its_season_and_only_with_a_stored_fraction() {
        // ADR 0005 §3: a unit test pins the form.
        for (end, sent) in [
            ("2027-01-31T23:59:00+01:00", "2027-01-31T22:59:00Z"),
            ("2027-07-15T12:00:00+02:00", "2027-07-15T10:00:00Z"),
            ("9999-12-31T23:59:59Z", "9999-12-31T23:59:59Z"),
            ("2026-10-22T04:00:00.5Z", "2026-10-22T04:00:00.500Z"),
        ] {
            assert_eq!(json_of_end(end), sent);
        }
    }

    #[test]
    fn the_priorities_are_spelt_as_the_column_spells_them() {
        for priority in notices::NoticePriority::ALL {
            assert_eq!(
                serde_json::to_value(NoticePriority::from(priority)).expect("serializes"),
                priority.as_str()
            );
        }
        let schema = serde_json::to_value(NoticePriority::schema()).expect("serializes");
        assert_eq!(schema["enum"], json!(["low", "medium", "high"]), "{schema}");
    }

    #[test]
    fn the_schema_requires_every_field_and_only_the_link_and_the_end_are_nullable() {
        let schema = serde_json::to_value(Notice::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(["id", "message", "link", "priority", "visibleUntil"])
        );
        let properties = &schema["properties"];
        assert_eq!(properties["message"]["type"], "string", "{properties}");
        for field in ["link", "visibleUntil"] {
            assert_eq!(
                properties[field]["type"],
                json!(["string", "null"]),
                "{field}"
            );
        }
        assert_eq!(properties["visibleUntil"]["format"], "date-time");
        assert_eq!(
            properties["priority"]["$ref"],
            "#/components/schemas/NoticePriority"
        );
    }

    proptest! {
        #[test]
        fn every_text_goes_out_as_it_is_stored(
            id in 1_i64..=9_007_199_254_740_991,
            message in any::<String>(),
            link in any::<Option<String>>(),
        ) {
            let notice = Notice {
                id,
                message: message.clone(),
                link: link.clone(),
                priority: NoticePriority::Medium,
                visible_until: None,
            };
            prop_assert_eq!(
                serde_json::to_value(&notice).expect("serializes"),
                json!({
                    "id": id,
                    "message": message,
                    "link": link,
                    "priority": "medium",
                    "visibleUntil": null,
                })
            );
        }
    }
}
