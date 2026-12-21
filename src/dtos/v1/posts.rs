//! The posts of the public read API: `PostDetail`, the answer of
//! `GET /api/v1/posts/{id}` (public-api.md §6.2, §7.3).
//!
//! The members are the allow-list of ADR 0005: the fields of §6.1 and §6.2,
//! in the order of §6.2's example, and nothing else of the stored row.
//! `featured`, `published`, the preview token, the body's search text, policy
//! and integrity tag, and every audit column stay off the wire (§6.2).
//!
//! The values are made by the controller (`crate::controllers::v1::posts`):
//! the media URLs by `crate::domain::public_media` (§2.3), the description,
//! the gallery and the visibility rule by `crate::domain::public_posts`, the
//! date by [`CalendarDate`], and the body by the read path of stored rich text
//! (`crate::models::content_serve`, editor.md §8.2), so this module holds only
//! the shapes.
//!
//! Every `Option` field carries `#[schema(required = true)]`: serde always
//! writes it, as `null` when empty (public-api.md §2.1,
//! docs/design/openapi-spike.md §3, rule 1). The doc comments are published
//! as the schema's descriptions, for API users (rule 5).

use serde::Serialize;
use utoipa::ToSchema;

use super::{authors::Author, labels::Label};
use crate::dtos::shared::CalendarDate;

/// A published post with everything its page shows: the card's fields, the
/// body, the gallery and the author's introduction.
// The members are in the order of public-api.md §6.2's example, the order
// serde writes them in; the schema lists properties by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PostDetail {
    /// The post's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The title, never empty.
    pub title: String,
    /// The short description that the post's card shows, plain text that may
    /// contain line breaks, or `null` when there is none.
    #[schema(required = true)]
    pub description: Option<String>,
    /// The post's colour, `#rrggbb`.
    // The pattern of the table's CHECK `posts_color_format`.
    #[schema(pattern = r"^#[0-9A-Fa-f]{6}$")]
    pub color: String,
    /// The post's date.
    pub date: CalendarDate,
    /// The absolute URL of the post's index image, the picture of its card.
    /// A published post always has one.
    // §6.1: `null` only in a draft's preview, which comes with its own slice.
    #[schema(required = true)]
    pub index_image: Option<String>,
    /// The absolute URLs of the gallery's files, in the order the editor gave
    /// them; `[]` when the post has no gallery. Each URL is percent-encoded,
    /// so it can be put into a CSS `url()` as it is.
    pub images: Vec<String>,
    /// The body, HTML that the server has sanitised: show it as it is. `""`
    /// when the post has no body.
    pub content: String,
    /// The author the post is published under. A published post always has
    /// one.
    // §6.1, DEC-5e: `null` only in a draft's preview without an author, or
    // with a warning in the log for a row that breaks the rule.
    #[schema(required = true)]
    pub author: Option<Author>,
    /// The post's labels, the label with the highest id first; `[]` when it
    /// has none.
    pub labels: Vec<Label>,
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;

    fn date(text: &str) -> CalendarDate {
        text.parse().expect("a test day")
    }

    /// The example of public-api.md §6.2.
    fn example() -> PostDetail {
        let storage = "https://backend.microshift.verseghy-gimnazium.net/storage";
        PostDetail {
            id: 612,
            title: "Tanévnyitó ünnepség".to_owned(),
            description: Some("Ünnepélyesen megnyitottuk a tanévet.".to_owned()),
            color: "#1e88e5".to_owned(),
            date: date("2026-09-01"),
            index_image: Some(format!(
                "{storage}/posts_images/index/0123456789abcdef0123456789abcdef.jpg"
            )),
            images: vec![format!(
                "{storage}/posts_images/fedcba9876543210fedcba9876543210.jpg"
            )],
            content: "<p>Az ünnepségen a diákok műsorral készültek.</p>".to_owned(),
            author: Some(Author {
                id: 3,
                name: "Szerkesztőség".to_owned(),
                description: None,
                image: None,
            }),
            labels: vec![
                Label {
                    id: 12,
                    name: "Ünnepségek".to_owned(),
                    color: "#8e24aa".to_owned(),
                },
                Label {
                    id: 1,
                    name: "Hírek".to_owned(),
                    color: "#43a047".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn the_example_of_section_6_2_serializes_field_by_field_in_its_order() {
        let text = serde_json::to_string(&example()).expect("serializes");
        let storage = "https://backend.microshift.verseghy-gimnazium.net/storage";
        let expected = json!({
            "id": 612,
            "title": "Tanévnyitó ünnepség",
            "description": "Ünnepélyesen megnyitottuk a tanévet.",
            "color": "#1e88e5",
            "date": "2026-09-01",
            "indexImage": format!("{storage}/posts_images/index/0123456789abcdef0123456789abcdef.jpg"),
            "images": [format!("{storage}/posts_images/fedcba9876543210fedcba9876543210.jpg")],
            "content": "<p>Az ünnepségen a diákok műsorral készültek.</p>",
            "author": { "id": 3, "name": "Szerkesztőség", "description": null, "image": null },
            "labels": [
                { "id": 12, "name": "Ünnepségek", "color": "#8e24aa" },
                { "id": 1, "name": "Hírek", "color": "#43a047" }
            ]
        });
        assert_eq!(
            serde_json::from_str::<Value>(&text).expect("JSON"),
            expected
        );
        // The members come in §6.2's order.
        let order = [
            "\"id\"",
            "\"title\"",
            "\"description\"",
            "\"color\"",
            "\"date\"",
            "\"indexImage\"",
            "\"images\"",
            "\"content\"",
            "\"author\"",
            "\"labels\"",
        ]
        .map(|key| text.find(key).expect(key));
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    }

    #[test]
    fn empty_fields_are_null_or_empty_and_never_left_out() {
        let post = PostDetail {
            description: None,
            index_image: None,
            images: Vec::new(),
            content: String::new(),
            author: None,
            labels: Vec::new(),
            ..example()
        };
        let value = serde_json::to_value(post).expect("serializes");
        assert_eq!(value["description"], Value::Null);
        assert_eq!(value["indexImage"], Value::Null);
        assert_eq!(value["images"], json!([]));
        assert_eq!(value["content"], "");
        assert_eq!(value["author"], Value::Null);
        assert_eq!(value["labels"], json!([]));
        assert_eq!(value.as_object().expect("an object").len(), 10);
    }

    #[test]
    fn the_schema_requires_every_field_of_section_6_2_and_nothing_more() {
        let schema = serde_json::to_value(PostDetail::schema()).expect("serializes");
        let required = json!([
            "id",
            "title",
            "description",
            "color",
            "date",
            "indexImage",
            "images",
            "content",
            "author",
            "labels"
        ]);
        assert_eq!(
            schema["required"], required,
            "every field is present (§2.1)"
        );
        let mut names: Vec<&String> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .collect();
        names.sort();
        let mut expected: Vec<&str> = required
            .as_array()
            .expect("names")
            .iter()
            .map(|name| name.as_str().expect("a name"))
            .collect();
        expected.sort_unstable();
        assert_eq!(names, expected);
        let properties = &schema["properties"];
        for nullable in ["description", "indexImage"] {
            assert_eq!(
                properties[nullable]["type"],
                json!(["string", "null"]),
                "{nullable}"
            );
        }
        assert_eq!(
            properties["date"]["$ref"],
            "#/components/schemas/CalendarDate"
        );
        assert_eq!(properties["images"]["items"]["type"], "string");
        assert_eq!(
            properties["labels"]["items"]["$ref"],
            "#/components/schemas/Label"
        );
        // A nullable reference: the author or `null`.
        let author = serde_json::to_string(&properties["author"]).expect("text");
        assert!(author.contains("#/components/schemas/Author"), "{author}");
        assert!(author.contains("null"), "{author}");
        assert_eq!(properties["color"]["pattern"], r"^#[0-9A-Fa-f]{6}$");
        assert_eq!(properties["id"]["minimum"], 1);
    }

    /// A day of the years the form writes, as the stored dates are.
    fn day() -> impl Strategy<Value = CalendarDate> {
        (1990_i32..2100, 1_u32..=12, 1_u32..=28).prop_map(|(year, month, day)| {
            CalendarDate::new(NaiveDate::from_ymd_opt(year, month, day).expect("a day"))
                .expect("in range")
        })
    }

    proptest! {
        #[test]
        fn every_post_serializes_with_its_ten_fields(
            id in 1..=9_007_199_254_740_991_i64,
            title in "[a-zA-Z0-9áéőű \"<>&-]{1,20}",
            description in proptest::option::of("[a-zA-Z0-9áéőű \n-]{1,20}"),
            date in day(),
            images in proptest::collection::vec("https://h/storage/posts_images/[a-z%0-9]{1,8}", 0..4),
            content in "[a-z<>/ \"=]{0,40}",
            label_ids in proptest::collection::vec(1_i64..1000, 0..4),
        ) {
            let labels: Vec<Label> = label_ids
                .iter()
                .map(|&id| Label { id, name: format!("c{id}"), color: "#000000".to_owned() })
                .collect();
            let value = serde_json::to_value(PostDetail {
                id,
                title: title.clone(),
                description: description.clone(),
                color: "#abcdef".to_owned(),
                date,
                index_image: Some("https://h/storage/posts_images/index/a.jpg".to_owned()),
                images: images.clone(),
                content: content.clone(),
                author: None,
                labels,
            })
            .expect("serializes");
            let wire_labels: Vec<Value> = label_ids
                .iter()
                .map(|&id| json!({ "id": id, "name": format!("c{id}"), "color": "#000000" }))
                .collect();
            prop_assert_eq!(value, json!({
                "id": id,
                "title": title,
                "description": description,
                "color": "#abcdef",
                "date": date,
                "indexImage": "https://h/storage/posts_images/index/a.jpg",
                "images": images,
                "content": content,
                "author": null,
                "labels": wire_labels,
            }));
        }
    }
}
