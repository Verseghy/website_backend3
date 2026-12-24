//! The colleagues of the public read API (public-api.md §6.10, §7.13; parity
//! COL-06, PUB-12): [`Colleague`], the item of `GET /api/v1/colleagues`,
//! whose answer is an array of them.
//!
//! The members are the allow-list of ADR 0005 for a person's row: what the
//! school's staff directory shows of a colleague, the name, the four free
//! texts, the photo and the heading, with the id, and nothing else of the
//! stored row. When and by whom the row was written, its version and its
//! trash state stay in the admin. A colleague in the trash is never sent at
//! all (§3).
//!
//! Every `Option` field carries `#[schema(required = true)]`: serde always
//! writes it, as `null` when empty (public-api.md §2.1,
//! docs/design/openapi-spike.md §3, rule 1). The doc comments are published
//! as the schema's descriptions, for API users (rule 5); notes for the Rust
//! reader are `//` comments.

use serde::Serialize;
use utoipa::ToSchema;

/// A colleague: one person of the school's staff directory.
// Fields in the order of public-api.md §6.10, which serde writes them in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Colleague {
    /// The colleague's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The colleague's name, never empty, with a title such as `Dr.` when
    /// there is one.
    pub name: String,
    /// The colleague's jobs at the school, plain text that may contain line
    /// breaks, or `null` when there are none.
    #[schema(required = true)]
    pub jobs: Option<String>,
    /// The subjects the colleague teaches, plain text that may contain line
    /// breaks, or `null` when there are none.
    #[schema(required = true)]
    pub subjects: Option<String>,
    /// The colleague's other roles at the school, plain text that may
    /// contain line breaks, or `null` when there are none.
    #[schema(required = true)]
    pub roles: Option<String>,
    /// The colleague's awards, one on each line, or `null` when there are
    /// none. Split the text on `\n`; ignore a `\r` at the end of a line and
    /// a line without text.
    #[schema(required = true)]
    pub awards: Option<String>,
    /// The absolute URL of the colleague's photo, or `null` when there is
    /// none.
    #[schema(required = true)]
    pub image: Option<String>,
    /// The heading that the colleague is listed under: 0 management
    /// (Vezetőség), 1 teachers (Tanárok), 2 part-time teachers (Óraadók),
    /// 3 staff who support the teaching (Nevelő, oktató munkát közvetlenül
    /// segítők), 4 maintenance, porters and cleaners (Karbantartók, portások,
    /// takarítók).
    // The codes of `domain::colleagues::ColleagueCategory`, the only ones
    // that the table's CHECK takes.
    #[schema(minimum = 0, maximum = 4)]
    pub category: i16,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;
    use crate::domain::colleagues::ColleagueCategory;

    /// The members of §6.10, in its order.
    const MEMBERS: [&str; 8] = [
        "id", "name", "jobs", "subjects", "roles", "awards", "image", "category",
    ];

    /// The members that can be `null`.
    const NULLABLE: [&str; 5] = ["jobs", "subjects", "roles", "awards", "image"];

    /// A colleague of whom only the name and the heading are known.
    fn bare() -> Colleague {
        Colleague {
            id: 102,
            name: "Cukor Dénes".to_owned(),
            jobs: None,
            subjects: None,
            roles: None,
            awards: None,
            image: None,
            category: ColleagueCategory::Management.code(),
        }
    }

    #[test]
    fn a_colleague_serializes_exactly_with_its_nulls() {
        assert_eq!(
            serde_json::to_string(&bare()).expect("serializes"),
            "{\"id\":102,\"name\":\"Cukor Dénes\",\"jobs\":null,\"subjects\":null,\
             \"roles\":null,\"awards\":null,\"image\":null,\"category\":0}"
        );
        assert_eq!(
            serde_json::to_string(&Colleague {
                jobs: Some("igazgató".to_owned()),
                subjects: Some("magyar".to_owned()),
                roles: Some("osztályfőnök".to_owned()),
                awards: Some("Első díj\nMásodik díj".to_owned()),
                image: Some("https://h/storage/colleagues_images/a%20b.jpg".to_owned()),
                category: ColleagueCategory::Maintenance.code(),
                ..bare()
            })
            .expect("serializes"),
            "{\"id\":102,\"name\":\"Cukor Dénes\",\"jobs\":\"igazgató\",\
             \"subjects\":\"magyar\",\"roles\":\"osztályfőnök\",\
             \"awards\":\"Első díj\\nMásodik díj\",\
             \"image\":\"https://h/storage/colleagues_images/a%20b.jpg\",\"category\":4}"
        );
    }

    #[test]
    fn the_schema_requires_every_field_and_lets_five_be_null() {
        let schema = serde_json::to_value(Colleague::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(MEMBERS),
            "every field is always present (§2.1)"
        );
        let mut names: Vec<&str> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        let mut members = MEMBERS;
        members.sort_unstable();
        assert_eq!(names, members);
        for nullable in NULLABLE {
            assert_eq!(
                schema["properties"][nullable]["type"],
                json!(["string", "null"]),
                "{nullable}"
            );
        }
        let id = &schema["properties"]["id"];
        assert_eq!(id["minimum"], 1);
        assert_eq!(id["maximum"], 9_007_199_254_740_991_i64);
    }

    #[test]
    fn the_schema_bounds_the_category_to_the_five_stored_codes() {
        let schema = serde_json::to_value(Colleague::schema()).expect("serializes");
        let category = &schema["properties"]["category"];
        let codes = ColleagueCategory::ALL.map(ColleagueCategory::code);
        assert_eq!(category["type"], "integer");
        assert_eq!(category["minimum"], json!(codes.iter().min()));
        assert_eq!(category["maximum"], json!(codes.iter().max()));
        // No gap between them, so the two bounds say it all.
        assert_eq!(codes.len(), 5);
        assert!(codes.windows(2).all(|pair| pair[0] + 1 == pair[1]));
    }

    proptest! {
        /// Whatever a colleague holds, all eight members of §6.10 are
        /// present and nothing else is, and each text arrives as it is, its
        /// line breaks included.
        #[test]
        fn every_colleague_has_exactly_the_members_of_section_6_10(
            id in 1..=9_007_199_254_740_991_i64,
            name in ".{1,40}",
            texts in proptest::array::uniform5(proptest::option::of("(?s).{0,40}")),
            category in proptest::sample::select(ColleagueCategory::ALL.to_vec()),
        ) {
            let [jobs, subjects, roles, awards, image] = texts.clone();
            let value = serde_json::to_value(Colleague {
                id,
                name: name.clone(),
                jobs,
                subjects,
                roles,
                awards,
                image,
                category: category.code(),
            })
            .expect("serializes");
            let object = value.as_object().expect("an object");
            prop_assert_eq!(object.len(), MEMBERS.len());
            prop_assert_eq!(&value["id"], &json!(id));
            prop_assert_eq!(&value["name"], &json!(name));
            prop_assert_eq!(&value["category"], &json!(category.code()));
            for (member, text) in NULLABLE.iter().zip(texts) {
                prop_assert_eq!(object.get(*member), Some(&text.map_or(Value::Null, Value::from)));
            }
        }
    }
}
