//! The information page of the public read API: `Page`, the answer of
//! `GET /api/v1/pages/{slug}` (public-api.md §6.9, §7.12; ADR 0018 §2.6;
//! parity PUB-11, PAGE-02).
//!
//! The members are the allow-list of ADR 0005: the fields of §6.9, in the
//! order of its example, and nothing else of the stored row. The internal
//! note never leaves the admin API: `name`, which backend2 filled with the
//! admin's internal name, is the page's title here (§13, row 21), and the
//! row that the answer is made of does not even hold the note
//! (`crate::models::pages::VisiblePageRow`). The published flag, the body's
//! policy and integrity tag and every audit column stay off the wire too.
//!
//! `template` and `extras` have no column (ADR 0018 §2.1): there is one page
//! type, and its extra fields were empty on every legacy page. The site's
//! page model declares both, so the API keeps them as the constants `"page"`
//! and `{}`, each a type with one value ([`PageTemplate`], [`PageExtras`]),
//! so that no handler can answer another.
//!
//! The values are made by the controller (`crate::controllers::v1::pages`):
//! the visibility rule by `crate::domain::public_pages`, and the body by the
//! read path of stored rich text (`crate::models::content_serve`, editor.md
//! §8.2), so this module holds only the shapes.
//!
//! The one `Option` field carries `#[schema(required = true)]`: serde always
//! writes it, as `null` when empty (public-api.md §2.1,
//! docs/design/openapi-spike.md §3, rule 1). The doc comments are published
//! as the schema's descriptions, for API users (rule 5).

use serde::Serialize;
use utoipa::ToSchema;

/// The template of a page. Every page has the one template `page`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PageTemplate {
    /// The one page type.
    #[default]
    Page,
}

/// The extra fields of a page's template. The one template has none, so this
/// is always `{}`.
// A struct with braces: serde writes a unit struct as `null`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, ToSchema)]
pub struct PageExtras {}

/// An information page with everything the site shows of it.
// The members are in the order of public-api.md §6.9's example, the order
// serde writes them in; the schema lists properties by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// The page's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The page's template, always `page`.
    pub template: PageTemplate,
    /// The page's title, the same text as `title`.
    // backend2 answered the admin's internal name here; the internal note
    // that it became is never public (ADR 0018 §2.6).
    pub name: String,
    /// The title, never empty.
    pub title: String,
    /// The last part of the page's address, `/information/<slug>`: lower-case
    /// ASCII letters, digits and hyphens. The page is found by exactly this
    /// text.
    // The pattern of the table's CHECK `pages_slug_format`.
    #[schema(min_length = 1, max_length = 191, pattern = "^[a-z0-9-]+$")]
    pub slug: String,
    /// The body, HTML that the server has sanitised: show it as it is. `""`
    /// when the page has no body.
    pub content: String,
    /// The extra fields of the template, always `{}`.
    pub extras: PageExtras,
    /// A short description of the page for search engines, plain text, or
    /// `null` when there is none.
    #[schema(required = true)]
    pub seo_description: Option<String>,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;
    use crate::domain::slug::SLUG_MAX_CHARS;

    /// The example of public-api.md §6.9.
    fn example() -> Page {
        Page {
            id: 12,
            template: PageTemplate::Page,
            name: "Beiskolázás".to_owned(),
            title: "Beiskolázás".to_owned(),
            slug: "beiskolazas".to_owned(),
            content: "<p>Felvételi tájékoztató.</p>".to_owned(),
            extras: PageExtras {},
            seo_description: None,
        }
    }

    #[test]
    fn the_example_of_section_6_9_serializes_exactly() {
        // The text itself, so the members come in §6.9's order, the empty
        // `extras` is an object and the empty SEO description is `null`.
        assert_eq!(
            serde_json::to_string(&example()).expect("serializes"),
            concat!(
                r#"{"id":12,"template":"page","name":"Beiskolázás","title":"Beiskolázás","#,
                r#""slug":"beiskolazas","content":"<p>Felvételi tájékoztató.</p>","extras":{},"#,
                r#""seoDescription":null}"#
            )
        );
        let described = Page {
            seo_description: Some("Rövid leírás.".to_owned()),
            ..example()
        };
        assert_eq!(
            serde_json::to_value(described).expect("serializes")["seoDescription"],
            "Rövid leírás."
        );
    }

    #[test]
    fn the_schema_requires_every_field_of_section_6_9_and_nothing_more() {
        let schema = serde_json::to_value(Page::schema()).expect("serializes");
        let required = [
            "id",
            "template",
            "name",
            "title",
            "slug",
            "content",
            "extras",
            "seoDescription",
        ];
        assert_eq!(
            schema["required"],
            json!(required),
            "every field is present (§2.1)"
        );
        let properties = schema["properties"].as_object().expect("properties");
        let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
        names.sort_unstable();
        let mut expected = required;
        expected.sort_unstable();
        assert_eq!(names, expected);
        assert_eq!(
            properties["seoDescription"]["type"],
            json!(["string", "null"])
        );
        // The slug's form is the one that a save stores (ADR 0018 §2.1).
        assert_eq!(properties["slug"]["pattern"], "^[a-z0-9-]+$");
        assert_eq!(properties["slug"]["minLength"], json!(1));
        assert_eq!(properties["slug"]["maxLength"], json!(SLUG_MAX_CHARS));
    }

    #[test]
    fn the_template_and_the_extras_are_published_as_their_one_value() {
        assert_eq!(
            serde_json::to_value(PageTemplate::default()).expect("serializes"),
            json!("page")
        );
        let template = serde_json::to_value(PageTemplate::schema()).expect("serializes");
        assert_eq!(template["type"], "string");
        assert_eq!(template["enum"], json!(["page"]));
        assert_eq!(
            serde_json::to_value(PageExtras::default()).expect("serializes"),
            json!({})
        );
        let extras = serde_json::to_value(PageExtras::schema()).expect("serializes");
        assert_eq!(extras["type"], "object");
        assert_eq!(extras.get("properties"), None);
    }

    proptest! {
        #[test]
        fn any_page_keeps_its_texts_and_its_constants(
            id in 1_i64..=9_007_199_254_740_991,
            title in any::<String>(),
            slug in "[a-z0-9-]{1,20}",
            content in any::<String>(),
            seo_description in proptest::option::of(any::<String>()),
        ) {
            let page = Page {
                id,
                template: PageTemplate::default(),
                name: title.clone(),
                title: title.clone(),
                slug: slug.clone(),
                content: content.clone(),
                extras: PageExtras::default(),
                seo_description: seo_description.clone(),
            };
            let text = serde_json::to_string(&page).expect("serializes");
            prop_assert_eq!(
                serde_json::from_str::<Value>(&text).expect("JSON"),
                json!({
                    "id": id,
                    "template": "page",
                    "name": title,
                    "title": title,
                    "slug": slug,
                    "content": content,
                    "extras": {},
                    "seoDescription": seo_description,
                })
            );
        }
    }
}
