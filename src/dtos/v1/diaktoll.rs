//! The issues of the student paper Diáktoll in the public read API
//! (public-api.md §6.14, §7.17; ADR 0019 §5; parity NEW-04).
//!
//! [`DiaktollIssue`] is one issue, the item of the array that
//! `GET /api/v1/diaktoll` answers. The members are the allow-list of ADR
//! 0005: the five fields of §6.14, and nothing else of the stored row. The
//! published flag is none of them: it decides whether an issue is listed, so
//! every issue that is sent has it. `crate::domain::public_diaktoll` says
//! which issues are listed and what their addresses are.
//!
//! Every `Option` field carries `#[schema(required = true)]`: serde always
//! writes it, as `null` when empty (public-api.md §2.1,
//! docs/design/openapi-spike.md §3, rule 1). The doc comments are published
//! as the schema's descriptions, for API users (rule 5); notes for the Rust
//! reader are `//` comments.

use serde::Serialize;
use utoipa::ToSchema;

use crate::dtos::shared::CalendarDate;

/// An issue of the student paper Diáktoll.
// Fields in the order of public-api.md §6.14, which serde writes them in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiaktollIssue {
    /// The issue's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The issue's title, such as `2021 ősz`, plain text. It is not HTML:
    /// show a `<` or a `&` in it as that character.
    pub title: String,
    /// The date of the issue.
    pub issue_date: CalendarDate,
    /// The absolute URL of the issue's cover image, or `null` when there is
    /// none.
    #[schema(required = true)]
    pub cover_image: Option<String>,
    /// The absolute URL of the issue's PDF file, which any origin may load.
    pub pdf: String,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;

    /// The members of §6.14, in its order.
    const MEMBERS: [&str; 5] = ["id", "title", "issueDate", "coverImage", "pdf"];

    /// An issue without a cover.
    fn issue() -> DiaktollIssue {
        DiaktollIssue {
            id: 3,
            title: "2021 ősz".to_owned(),
            issue_date: "2021-11-15".parse().expect("a day"),
            cover_image: None,
            pdf: "https://h/storage/uploads/diaktoll/a%20b.pdf".to_owned(),
        }
    }

    #[test]
    fn an_issue_serializes_exactly_with_its_null() {
        assert_eq!(
            serde_json::to_string(&issue()).expect("serializes"),
            concat!(
                r#"{"id":3,"title":"2021 ősz","issueDate":"2021-11-15","coverImage":null,"#,
                r#""pdf":"https://h/storage/uploads/diaktoll/a%20b.pdf"}"#
            )
        );
        let covered = DiaktollIssue {
            cover_image: Some("https://h/storage/uploads/a.png".to_owned()),
            ..issue()
        };
        assert_eq!(
            serde_json::to_value(covered).expect("serializes")["coverImage"],
            "https://h/storage/uploads/a.png"
        );
    }

    #[test]
    fn the_schema_requires_every_field_and_only_the_cover_is_nullable() {
        let schema = serde_json::to_value(DiaktollIssue::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(MEMBERS),
            "every field is always present (§2.1)"
        );
        let properties = &schema["properties"];
        assert_eq!(
            properties.as_object().expect("properties").len(),
            MEMBERS.len(),
            "{properties}"
        );
        for (member, kind) in [
            ("title", json!("string")),
            ("coverImage", json!(["string", "null"])),
            ("pdf", json!("string")),
        ] {
            assert_eq!(properties[member]["type"], kind, "{member}");
        }
        let id = &properties["id"];
        assert_eq!(id["minimum"], 1);
        assert_eq!(id["maximum"], 9_007_199_254_740_991_i64);
        // The day's form is the shared type's.
        assert!(
            properties["issueDate"]
                .to_string()
                .contains("#/components/schemas/CalendarDate"),
            "{properties}"
        );
    }

    proptest! {
        /// Whatever an issue holds, the five members of §6.14 are present
        /// and nothing else is, and each text arrives as it is.
        #[test]
        fn every_issue_has_exactly_the_members_of_section_6_14(
            id in 1..=9_007_199_254_740_991_i64,
            title in any::<String>(),
            cover_image in any::<Option<String>>(),
            pdf in any::<String>(),
        ) {
            let value = serde_json::to_value(DiaktollIssue {
                id,
                title: title.clone(),
                cover_image: cover_image.clone(),
                pdf: pdf.clone(),
                ..issue()
            })
            .expect("serializes");
            let expected: Value = json!({
                "id": id,
                "title": title,
                "issueDate": "2021-11-15",
                "coverImage": cover_image,
                "pdf": pdf,
            });
            prop_assert_eq!(value, expected);
        }
    }
}
