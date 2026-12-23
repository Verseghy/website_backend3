//! The labels of the public read API (public-api.md §6.4): the `Label` that
//! `GET /api/v1/labels/{id}` answers (§7.5) and that a post's `labels` list
//! holds (§6.1, §6.2, where it is called `LabelRef`); and `LabelPath`, the
//! path parameter of the two label routes as the document describes it.
//!
//! The members are the allow-list of ADR 0005: the id, the name and the
//! colour, and nothing else of the stored row (neither its audit columns nor
//! its trash state). A label in the trash is never sent at all (§3).
//!
//! The doc comments are published as the schema's descriptions, for API
//! users (docs/design/openapi-spike.md §3, rule 5); notes for the Rust
//! reader are `//` comments.

use serde::Serialize;
use utoipa::{IntoParams, ToSchema};

/// A label, such as „Hírek”: a topic that posts are filed under, with the
/// colour of its chip.
// `LabelRef` of public-api.md §6.1 has exactly these members, so the document
// has one schema for both, named after §6.4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Label {
    /// The label's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The label's name, never empty.
    pub name: String,
    /// The colour of the label's chip, `#rrggbb`.
    // The pattern of the table's CHECK `labels_color_format`.
    #[schema(pattern = r"^#[0-9A-Fa-f]{6}$")]
    pub color: String,
}

/// The path parameter of `GET /api/v1/labels/{id}` and
/// `GET /api/v1/labels/{id}/posts` (public-api.md §2.5, §7.5).
// For the document only: the handlers read the segment as text and check it
// with `v1_params::id`, so that every refused value is the documented
// `400 invalid_id`, never axum's own rejection. `authors::AuthorPath` is the
// same number under another published description, which utoipa takes from
// the field's doc comment, so each has its own type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Path)]
pub struct LabelPath {
    /// The label's id: ASCII digits, from 1 to 2^53 − 1; leading zeros are
    /// allowed.
    #[param(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::{IntoParams, PartialSchema};

    use super::*;

    #[test]
    fn a_label_serializes_exactly() {
        assert_eq!(
            serde_json::to_string(&Label {
                id: 12,
                name: "Ünnepségek".to_owned(),
                color: "#8e24aa".to_owned(),
            })
            .expect("serializes"),
            r##"{"id":12,"name":"Ünnepségek","color":"#8e24aa"}"##
        );
    }

    #[test]
    fn the_schema_requires_exactly_the_three_fields_with_their_ranges() {
        let schema = serde_json::to_value(Label::schema()).expect("serializes");
        let mut names: Vec<&String> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .collect();
        names.sort();
        assert_eq!(names, ["color", "id", "name"]);
        assert_eq!(schema["required"], json!(["id", "name", "color"]));
        assert_eq!(schema["properties"]["id"]["minimum"], 1);
        assert_eq!(
            schema["properties"]["id"]["maximum"],
            9_007_199_254_740_991_i64
        );
        assert_eq!(
            schema["properties"]["color"]["pattern"],
            r"^#[0-9A-Fa-f]{6}$"
        );
        assert_eq!(schema["properties"]["name"]["type"], "string");
    }

    #[test]
    fn the_path_parameter_is_the_required_id_with_its_range() {
        let parameters = serde_json::to_value(LabelPath::into_params(|| None)).expect("serializes");
        let parameters = parameters.as_array().expect("a list");
        assert_eq!(parameters.len(), 1);
        let id = &parameters[0];
        assert_eq!(
            (&id["name"], &id["in"], &id["required"]),
            (&json!("id"), &json!("path"), &json!(true))
        );
        assert_eq!(id["schema"]["minimum"], 1);
        assert_eq!(id["schema"]["maximum"], 9_007_199_254_740_991_i64);
        assert!(
            id["description"]
                .as_str()
                .is_some_and(|text| text.starts_with("The label's id")),
            "{id}"
        );
    }

    proptest! {
        #[test]
        fn every_label_serializes_with_its_three_fields(
            id in 1..=9_007_199_254_740_991_i64,
            name in "[a-zA-Z0-9áéőű \"\\\\-]{1,20}",
            color in "#[0-9A-Fa-f]{6}",
        ) {
            let value = serde_json::to_value(Label { id, name: name.clone(), color: color.clone() })
                .expect("serializes");
            prop_assert_eq!(value, json!({ "id": id, "name": name, "color": color }));
        }
    }

    // A label's id reaches every JSON client exactly (§2.5).
    #[test]
    fn the_largest_id_is_written_as_an_integer() {
        let value = serde_json::to_value(Label {
            id: 9_007_199_254_740_991,
            name: "x".to_owned(),
            color: "#000000".to_owned(),
        })
        .expect("serializes");
        assert_eq!(value["id"], Value::from(9_007_199_254_740_991_i64));
    }
}
