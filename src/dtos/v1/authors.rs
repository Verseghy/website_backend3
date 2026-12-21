//! The authors of the public read API (public-api.md §6.4): the `Author`
//! that a post's detail names (§6.2, where it is called `AuthorDetail`), and
//! that the author endpoint of a later slice answers (§7.4).
//!
//! The members are the allow-list of ADR 0005: the id, the name, the
//! description and the absolute URL of the picture, and nothing else of the
//! stored row. An author in the trash is never sent at all (§3).
//!
//! Every `Option` field carries `#[schema(required = true)]`: serde always
//! writes it, as `null` when empty (public-api.md §2.1,
//! docs/design/openapi-spike.md §3, rule 1). The doc comments are published
//! as the schema's descriptions, for API users (rule 5).

use serde::Serialize;
use utoipa::ToSchema;

/// An author: the person or group that posts are published under, such as
/// a club or the editorial team, with a short introduction and a picture.
// `AuthorDetail` of public-api.md §6.2 has exactly these members, so the
// document has one schema for both, named after §6.4. The list items of §6.1
// carry `AuthorRef`, without the description, which comes with the lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Author {
    /// The author's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The author's name, never empty.
    pub name: String,
    /// A short introduction of the author, plain text that may contain line
    /// breaks, or `null` when there is none.
    #[schema(required = true)]
    pub description: Option<String>,
    /// The absolute URL of the author's picture, or `null` when there is
    /// none.
    #[schema(required = true)]
    pub image: Option<String>,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;
    use utoipa::PartialSchema;

    use super::*;

    #[test]
    fn an_author_serializes_exactly_with_its_nulls() {
        assert_eq!(
            serde_json::to_string(&Author {
                id: 3,
                name: "Szerkesztőség".to_owned(),
                description: None,
                image: None,
            })
            .expect("serializes"),
            r#"{"id":3,"name":"Szerkesztőség","description":null,"image":null}"#
        );
    }

    #[test]
    fn the_schema_requires_every_field_and_lets_two_be_null() {
        let schema = serde_json::to_value(Author::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(["id", "name", "description", "image"]),
            "every field is always present (§2.1)"
        );
        let mut names: Vec<&String> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .collect();
        names.sort();
        assert_eq!(names, ["description", "id", "image", "name"]);
        for nullable in ["description", "image"] {
            assert_eq!(
                schema["properties"][nullable]["type"],
                json!(["string", "null"]),
                "{nullable}"
            );
        }
        assert_eq!(schema["properties"]["id"]["minimum"], 1);
        assert_eq!(
            schema["properties"]["id"]["maximum"],
            9_007_199_254_740_991_i64
        );
    }

    proptest! {
        #[test]
        fn every_author_serializes_with_its_four_fields(
            id in 1..=9_007_199_254_740_991_i64,
            name in "[a-zA-Z0-9áéőű \"-]{1,20}",
            description in proptest::option::of("[a-zA-Z0-9áéőű \n\"-]{0,30}"),
            image in proptest::option::of("https://[a-z.]{1,10}/storage/authors_images/[a-z0-9%]{1,12}"),
        ) {
            let value = serde_json::to_value(Author {
                id,
                name: name.clone(),
                description: description.clone(),
                image: image.clone(),
            })
            .expect("serializes");
            prop_assert_eq!(
                value,
                json!({ "id": id, "name": name, "description": description, "image": image })
            );
        }
    }
}
