//! The posts of the public read API: `PostDetail`, the answer of
//! `GET /api/v1/posts/{id}` (public-api.md §6.2, §7.3), and `PostList`, the
//! envelope of every paged post list, with its `PostSummary` items and its
//! `PageInfo` (§5.4, §6.1, §6.3), and the query parameters as the document
//! describes them: `PostPageQuery`, the paging that every one of those lists
//! has (§5), `FeaturedQuery`, the filter of `GET /api/v1/posts` alone (§7.1,
//! DEC-8), `SearchQuery`, the term of `GET /api/v1/posts/search` (§7.2), and
//! `PreviewQuery`, the token that opens a draft (§7.3).
//!
//! The members are the allow-list of ADR 0005: the fields of §6.1 and §6.2,
//! in the order of their examples, and nothing else of the stored row.
//! `featured`, `published`, the preview token, the body's search text, policy
//! and integrity tag, and every audit column stay off the wire (§6.2); a list
//! item has no body, gallery or author introduction either (§6.1).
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
use utoipa::{IntoParams, ToSchema};

use super::{
    authors::{Author, AuthorRef},
    labels::Label,
};
use crate::dtos::shared::CalendarDate;

/// A post as a list shows it: the fields of its card. The post's own page
/// (`GET /api/v1/posts/{id}`) adds the body, the gallery and the author's
/// introduction.
// public-api.md §6.1, in the order of its example, the order serde writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PostSummary {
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
    // §6.1: `null` only for a stored value that names no file, answered with
    // a warning (DEC-5d), since a list holds published posts only.
    #[schema(required = true)]
    pub index_image: Option<String>,
    /// The author the post is published under. A published post always has
    /// one.
    // §6.1, DEC-5e: `null` only with a warning in the log for a row that
    // breaks the rule.
    #[schema(required = true)]
    pub author: Option<AuthorRef>,
    /// The post's labels, the label with the highest id first; `[]` when it
    /// has none.
    pub labels: Vec<Label>,
}

/// Where a page of a post list ends, and whether older posts follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    /// The position of the page's last post, to send back as `before` for
    /// the next, older page; `null` when the page is empty. Treat it as an
    /// opaque text: send it back unchanged, percent-encoded in the query
    /// string, and never build one.
    // public-api.md §5.2: `YYYY-MM-DD#<id>` today (`domain::cursor`), which
    // the document does not promise, so that its form may change inside v1
    // while old cursors keep working.
    #[schema(required = true)]
    pub end_cursor: Option<String>,
    /// Whether at least one more post of the same list, older than the
    /// page's last post, exists: `true` until the last page. `false` when the
    /// page is empty.
    // The name keeps backend2's reversed-Relay meaning, "older posts exist",
    // which the Angular home page reads (public-api.md §5.4).
    pub has_previous_page: bool,
}

/// One page of a post list, the newest post first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PostList {
    /// The page's posts, by date, the newest first, and the post with the
    /// higher id first on one date; `[]` when none is left.
    pub items: Vec<PostSummary>,
    /// Where the page ends, and whether older posts follow.
    pub page_info: PageInfo,
}

/// The query parameters that page a post list (public-api.md §5, §7.1), the
/// same for every paged post list.
// For the document only: the handlers read the raw query and check each
// value with `domain::v1_params` (recipe 3 step 3 of the project skill), so
// that a value these types could not hold is the documented `400`, never
// axum's own rejection. `minimum` and `maximum` state §7.1's range (rule 4).
#[derive(Debug, Clone, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PostPageQuery {
    /// How many posts the page holds at most: 1 to 100; 20 when it is not
    /// given. Anything else is `400 invalid_limit`.
    #[param(minimum = 1, maximum = 100, default = 20)]
    pub limit: Option<u8>,
    /// The `pageInfo.endCursor` of the page before, to get the next, older
    /// page: only posts older than that page's last post are listed. Leave it
    /// out for the first page. A value that cannot be read as a cursor is
    /// `400 invalid_cursor`; a cursor stays usable after its post has
    /// changed or gone.
    pub before: Option<String>,
}

/// The filter of `GET /api/v1/posts` (public-api.md §7.1), beside its paging
/// ([`PostPageQuery`]). No other list has it (§7.2, DEC-8).
// For the document only, as `PostPageQuery` is.
#[derive(Debug, Clone, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FeaturedQuery {
    /// `true` lists only the featured posts, with the page info of that
    /// list; `false`, or no value, lists every post. Anything else is
    /// `400 invalid_query`.
    #[param(default = false)]
    pub featured: Option<bool>,
}

/// The term of `GET /api/v1/posts/search` (public-api.md §7.2), beside its
/// paging ([`PostPageQuery`]).
// For the document only, as `PostPageQuery` is. `min_length` and
// `max_length` state the range (rule 4), which the server counts after the
// trim, in Unicode scalar values, as JSON Schema counts a string's length.
#[derive(Debug, Clone, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// The text to find, 1 to 200 characters once the white space around it
    /// is removed. Upper and lower case are the same, and so are letters
    /// with and without accents; `%`, `_` and `\` are ordinary characters.
    /// A missing or empty text, a longer one and one with U+0000 are
    /// `400 invalid_query`.
    #[param(min_length = 1, max_length = 200, example = "őszi kirándulás")]
    pub q: String,
}

/// The preview token of `GET /api/v1/posts/{id}` (public-api.md §7.3).
// For the document only, as `PostPageQuery` is. No length: a token of any
// other form is a wrong token, `404` and never `400`, so the document
// promises no form.
#[derive(Debug, Clone, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PreviewQuery {
    /// The preview token of a draft, exactly as the preview link that the
    /// admin gives out has it, percent-encoded. With a token only the draft
    /// that it belongs to is answered, and anything else is `404`: a wrong,
    /// replaced or empty token, and every token of a published post, for
    /// which the parameter is left out. The token is a secret: whoever has it
    /// can read the draft until the link is replaced or the post is
    /// published.
    #[param(example = "Pr0baT0kenAzElonezethez")]
    pub token: Option<String>,
}

/// A post with everything its page shows: the card's fields, the body, the
/// gallery and the author's introduction. A published post, or a draft in
/// preview, which may lack what a published post always has.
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
    /// The post's date. In the preview of a draft without one, today's.
    // §7.3: today in Budapest, so the field is never `null`.
    pub date: CalendarDate,
    /// The absolute URL of the post's index image, the picture of its card.
    /// A published post always has one; it is `null` in the preview of a
    /// draft without one.
    // §6.1: also `null` for a stored value that names no file, answered with
    // a warning (DEC-5d).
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
    /// one; it is `null` in the preview of a draft without one.
    // §6.1, DEC-5e: also `null`, with a warning in the log, for a row that
    // breaks the rule.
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
    use utoipa::{IntoParams, PartialSchema, openapi::path::Parameter};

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

    /// The list item of public-api.md §6.1's example.
    fn summary_example() -> PostSummary {
        PostSummary {
            id: 612,
            title: "Tanévnyitó ünnepség".to_owned(),
            description: Some("Ünnepélyesen megnyitottuk a tanévet.".to_owned()),
            color: "#1e88e5".to_owned(),
            date: date("2026-09-01"),
            index_image: Some(
                "https://h/storage/posts_images/index/0123456789abcdef0123456789abcdef.jpg"
                    .to_owned(),
            ),
            author: Some(AuthorRef {
                id: 3,
                name: "Szerkesztőség".to_owned(),
                image: None,
            }),
            labels: vec![Label {
                id: 8,
                name: "Iskolai élet".to_owned(),
                color: "#43a047".to_owned(),
            }],
        }
    }

    #[test]
    fn a_list_serializes_its_items_and_page_info_in_the_order_of_section_6_1() {
        let list = PostList {
            items: vec![summary_example()],
            page_info: PageInfo {
                end_cursor: Some("2026-09-01#612".to_owned()),
                has_previous_page: true,
            },
        };
        assert_eq!(
            serde_json::to_string(&list).expect("serializes"),
            concat!(
                r##"{"items":[{"id":612,"title":"Tanévnyitó ünnepség","##,
                r##""description":"Ünnepélyesen megnyitottuk a tanévet.","color":"#1e88e5","##,
                r##""date":"2026-09-01","##,
                r##""indexImage":"https://h/storage/posts_images/index/0123456789abcdef0123456789abcdef.jpg","##,
                r##""author":{"id":3,"name":"Szerkesztőség","image":null},"##,
                r##""labels":[{"id":8,"name":"Iskolai élet","color":"#43a047"}]}],"##,
                r##""pageInfo":{"endCursor":"2026-09-01#612","hasPreviousPage":true}}"##
            )
        );
    }

    #[test]
    fn the_empty_page_is_the_envelope_of_section_5_4() {
        let empty = PostList {
            items: Vec::new(),
            page_info: PageInfo {
                end_cursor: None,
                has_previous_page: false,
            },
        };
        assert_eq!(
            serde_json::to_value(&empty).expect("serializes"),
            json!({ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } })
        );
    }

    #[test]
    fn an_item_s_empty_fields_are_null_or_empty_and_never_left_out() {
        let bare = PostSummary {
            description: None,
            index_image: None,
            author: None,
            labels: Vec::new(),
            ..summary_example()
        };
        let value = serde_json::to_value(&bare).expect("serializes");
        assert_eq!(value["description"], Value::Null);
        assert_eq!(value["indexImage"], Value::Null);
        assert_eq!(value["author"], Value::Null);
        assert_eq!(value["labels"], json!([]));
        assert_eq!(value.as_object().expect("an object").len(), 8);
    }

    /// The names of a schema's properties, sorted.
    fn property_names(schema: &Value) -> Vec<String> {
        let mut names: Vec<String> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_list_schemas_require_every_field_of_section_6_1_and_nothing_more() {
        let summary = serde_json::to_value(PostSummary::schema()).expect("serializes");
        assert_eq!(
            summary["required"],
            json!([
                "id",
                "title",
                "description",
                "color",
                "date",
                "indexImage",
                "author",
                "labels"
            ])
        );
        assert_eq!(
            property_names(&summary),
            [
                "author",
                "color",
                "date",
                "description",
                "id",
                "indexImage",
                "labels",
                "title"
            ]
        );
        let properties = &summary["properties"];
        let author = serde_json::to_string(&properties["author"]).expect("text");
        assert!(
            author.contains("#/components/schemas/AuthorRef"),
            "{author}"
        );
        assert!(author.contains("null"), "{author}");
        assert_eq!(properties["color"]["pattern"], r"^#[0-9A-Fa-f]{6}$");
        assert_eq!(properties["id"]["minimum"], 1);
        assert_eq!(properties["id"]["maximum"], 9_007_199_254_740_991_i64);

        let page_info = serde_json::to_value(PageInfo::schema()).expect("serializes");
        assert_eq!(
            page_info["required"],
            json!(["endCursor", "hasPreviousPage"])
        );
        assert_eq!(property_names(&page_info), ["endCursor", "hasPreviousPage"]);
        assert_eq!(
            page_info["properties"]["endCursor"]["type"],
            json!(["string", "null"])
        );

        let list = serde_json::to_value(PostList::schema()).expect("serializes");
        assert_eq!(list["required"], json!(["items", "pageInfo"]));
        assert_eq!(
            list["properties"]["items"]["items"]["$ref"],
            "#/components/schemas/PostSummary"
        );
        assert_eq!(
            list["properties"]["pageInfo"]["$ref"],
            "#/components/schemas/PageInfo"
        );
    }

    #[test]
    fn the_query_parameters_are_documented_with_their_ranges() {
        let documented = |parameters: Vec<Parameter>| -> Vec<Value> {
            parameters
                .iter()
                .map(|parameter| serde_json::to_value(parameter).expect("serializes"))
                .collect()
        };
        let names = |parameters: &[Value]| -> Vec<String> {
            parameters
                .iter()
                .map(|parameter| parameter["name"].as_str().expect("a name").to_owned())
                .collect()
        };
        let paging = documented(PostPageQuery::into_params(|| None));
        assert_eq!(names(&paging), ["limit", "before"]);
        let filter = documented(FeaturedQuery::into_params(|| None));
        assert_eq!(names(&filter), ["featured"]);
        let search = documented(SearchQuery::into_params(|| None));
        assert_eq!(names(&search), ["q"]);
        assert_eq!(search[0]["in"], "query");
        // The one parameter that a list cannot do without.
        assert_eq!(search[0]["required"], true);
        assert_eq!(search[0]["schema"]["type"], "string");
        assert_eq!(search[0]["schema"]["minLength"], 1);
        assert_eq!(
            search[0]["schema"]["maxLength"],
            crate::domain::search_term::MAX_CHARS
        );
        for parameter in paging.iter().chain(&filter) {
            assert_eq!(parameter["in"], "query", "{parameter}");
            assert_ne!(parameter["required"], true, "{parameter}");
            assert!(
                parameter["description"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{parameter}"
            );
        }
        let limit = &paging[0]["schema"];
        assert_eq!(limit["minimum"], 1);
        assert_eq!(limit["maximum"], 100);
        assert_eq!(limit["default"], 20);
        assert_eq!(filter[0]["schema"]["default"], false);
        // The preview token is optional and promises no form: one of another
        // form is a wrong token, not a refused parameter (§7.3, §8).
        let preview = documented(PreviewQuery::into_params(|| None));
        assert_eq!(names(&preview), ["token"]);
        assert_eq!(preview[0]["in"], "query");
        assert_ne!(preview[0]["required"], true);
        for limit in ["minLength", "maxLength", "pattern"] {
            assert_eq!(preview[0]["schema"][limit], Value::Null, "{limit}");
        }
        let description = preview[0]["description"].as_str().expect("a description");
        assert!(description.contains("secret"), "{description}");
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
        fn every_page_serializes_its_items_with_eight_fields_and_its_page_info(
            ids in proptest::collection::vec(1..=9_007_199_254_740_991_i64, 0..4),
            title in "[a-zA-Z0-9áéőű \"<>&-]{1,20}",
            description in proptest::option::of("[a-zA-Z0-9áéőű \n-]{1,20}"),
            date in day(),
            end_cursor in proptest::option::of("[0-9]{4}-[0-9]{2}-[0-9]{2}#[1-9][0-9]{0,5}"),
            has_previous_page in any::<bool>(),
        ) {
            let items: Vec<PostSummary> = ids
                .iter()
                .map(|&id| PostSummary {
                    id,
                    title: title.clone(),
                    description: description.clone(),
                    color: "#abcdef".to_owned(),
                    date,
                    index_image: None,
                    author: Some(AuthorRef { id: 1, name: "a".to_owned(), image: None }),
                    labels: Vec::new(),
                })
                .collect();
            let value = serde_json::to_value(PostList {
                items,
                page_info: PageInfo { end_cursor: end_cursor.clone(), has_previous_page },
            })
            .expect("serializes");
            let wire_items: Vec<Value> = ids
                .iter()
                .map(|&id| json!({
                    "id": id,
                    "title": title,
                    "description": description,
                    "color": "#abcdef",
                    "date": date,
                    "indexImage": null,
                    "author": { "id": 1, "name": "a", "image": null },
                    "labels": [],
                }))
                .collect();
            prop_assert_eq!(value, json!({
                "items": wire_items,
                "pageInfo": { "endCursor": end_cursor, "hasPreviousPage": has_previous_page },
            }));
        }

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
