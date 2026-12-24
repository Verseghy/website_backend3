//! The menu of the information pages in the public read API: `MenuItem`, the
//! item of the array that `GET /api/v1/menu` answers (public-api.md §6.8,
//! §7.11; ADR 0018 §3.5; parity PUB-10).
//!
//! The members are the allow-list of ADR 0005: the six fields of §6.8, in the
//! order of its example, and nothing else of the stored row: not its parent
//! and its position, which the nesting and the order say, nor the id of its
//! page or an audit column. `id` is new, backend2 hid it (DEC-15).
//!
//! `crate::domain::public_menu` decides which items are shown, and where. Its
//! types keep the menu at two levels and give each item exactly one target,
//! and the conversions here only spell them: `children` is `[]` on every
//! child, never missing, and of `link` and `slug` the one that the type does
//! not use is `null`.
//!
//! **The schema is recursive**, one `MenuItem` for a root and a child, as
//! §6.8 names it: `children` refers to `#/components/schemas/MenuItem`, so a
//! generator that follows references ends at the name it already has. That
//! the children of a child are always `[]` is said in words only, in the
//! description of `children`: OpenAPI can say it as a rule only with a second
//! schema or with keywords beside the reference, which generated clients turn
//! into a second type.
//!
//! The two `Option` fields carry `#[schema(required = true)]`: serde always
//! writes them, as `null` when empty (public-api.md §2.1,
//! docs/design/openapi-spike.md §3, rule 1). The doc comments are published
//! as the schema's descriptions, for API users (rule 5).

use serde::Serialize;
use utoipa::ToSchema;

use crate::domain::public_menu::{Branch, PublicItem, PublicTarget};

/// What a menu item links: `page_link` an information page of the site, by
/// its `slug`; `internal_link` another path of the site, and `external_link`
/// another site, both by their `link`.
// The spellings of `crate::domain::menu::MenuItemKind`, which the tests hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MenuItemType {
    /// An information page of the site.
    PageLink,
    /// A path of the site.
    InternalLink,
    /// Another site.
    ExternalLink,
}

/// One item of the menu of the information pages, with the items under it.
// The members are in the order of public-api.md §6.8's example, the order
// serde writes them in; the schema lists properties by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MenuItem {
    /// The menu item's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The label to show, plain text.
    pub name: String,
    /// What the item links, which says whether `slug` or `link` is set.
    #[serde(rename = "type")]
    pub kind: MenuItemType,
    /// Where the item leads: for an `internal_link` a path of the site that
    /// starts with one `/`, for an `external_link` an absolute `http://` or
    /// `https://` address. `null` for a `page_link`.
    #[schema(required = true)]
    pub link: Option<String>,
    /// The slug of the linked page for a `page_link`, whose address on the
    /// site is `/information/<slug>`; `/api/v1/pages/{slug}` answers the page.
    /// `null` for the other types.
    // The form of `Page::slug`.
    #[schema(
        required = true,
        min_length = 1,
        max_length = 191,
        pattern = "^[a-z0-9-]+$"
    )]
    pub slug: Option<String>,
    /// The items under this one, in the order to show them. Only an item of
    /// the answered array can have some: the menu has two levels, so on an
    /// item inside `children` this is always `[]`.
    // `no_recursion` ends utoipa's walk over the schemas that a type uses,
    // which would follow `MenuItem` into itself for ever.
    #[schema(no_recursion)]
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    /// The wire form of one shown item.
    ///
    /// - `item`: the item, with its one target.
    /// - `children`: the items under it, already in the menu's order.
    fn new(item: PublicItem, children: Vec<Self>) -> Self {
        let (kind, link, slug) = match item.target {
            PublicTarget::Page(slug) => (MenuItemType::PageLink, None, Some(slug)),
            PublicTarget::Internal(link) => (MenuItemType::InternalLink, Some(link), None),
            PublicTarget::External(link) => (MenuItemType::ExternalLink, Some(link), None),
        };
        Self {
            id: item.id,
            name: item.name,
            kind,
            link,
            slug,
            children,
        }
    }
}

impl From<Branch> for MenuItem {
    /// The wire form of a top-level item with the items under it, which have
    /// no children of their own.
    ///
    /// - `branch`: the item and its children, in the menu's order.
    fn from(branch: Branch) -> Self {
        let children = branch
            .children
            .into_iter()
            .map(|child| Self::new(child, vec![]))
            .collect();
        Self::new(branch.root, children)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;
    use crate::domain::{menu::MenuItemKind, slug::SLUG_MAX_CHARS};

    fn item(id: i64, name: &str, target: PublicTarget) -> PublicItem {
        PublicItem {
            id,
            name: name.to_owned(),
            target,
        }
    }

    #[test]
    fn the_example_of_section_6_8_serializes_exactly() {
        // The text itself, so the members come in §6.8's order and the empty
        // ones are `null` and `[]`, never missing.
        let example = MenuItem::from(Branch {
            root: item(
                7,
                "Rólunk",
                PublicTarget::Page("iskola-tortenet".to_owned()),
            ),
            children: vec![item(
                9,
                "Munkatársak",
                PublicTarget::Internal("/misc/colleagues".to_owned()),
            )],
        });
        assert_eq!(
            serde_json::to_string(&example).expect("serializes"),
            concat!(
                r#"{"id":7,"name":"Rólunk","type":"page_link","link":null,"#,
                r#""slug":"iskola-tortenet","children":[{"id":9,"name":"Munkatársak","#,
                r#""type":"internal_link","link":"/misc/colleagues","slug":null,"children":[]}]}"#
            )
        );
    }

    #[test]
    fn an_external_link_answers_its_address() {
        let external = MenuItem::from(Branch {
            root: item(
                3,
                "Napló",
                PublicTarget::External("https://example.org/a?b=1".to_owned()),
            ),
            children: vec![],
        });
        assert_eq!(
            serde_json::to_value(external).expect("serializes"),
            json!({
                "id": 3,
                "name": "Napló",
                "type": "external_link",
                "link": "https://example.org/a?b=1",
                "slug": null,
                "children": [],
            })
        );
    }

    #[test]
    fn the_schema_requires_every_field_of_section_6_8_and_refers_to_itself() {
        let schema = serde_json::to_value(MenuItem::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(["id", "name", "type", "link", "slug", "children"]),
            "every field is present (§2.1)"
        );
        let properties = schema["properties"].as_object().expect("properties");
        assert_eq!(properties.len(), 6);
        for nullable in ["link", "slug"] {
            assert_eq!(
                properties[nullable]["type"],
                json!(["string", "null"]),
                "{nullable}"
            );
        }
        assert_eq!(properties["slug"]["maxLength"], json!(SLUG_MAX_CHARS));
        // A plain reference, never the schema written out again: a generator
        // that follows it finds the name that it is at.
        assert_eq!(
            properties["children"]["items"],
            json!({ "$ref": "#/components/schemas/MenuItem" })
        );
        // Collecting the schemas that the type uses ends too.
        let mut used = Vec::new();
        <MenuItem as ToSchema>::schemas(&mut used);
        assert!(
            used.iter().any(|(name, _)| name == "MenuItemType"),
            "the type of the item is a schema of the document"
        );
    }

    #[test]
    fn the_types_are_spelt_as_they_are_stored() {
        let schema = serde_json::to_value(MenuItemType::schema()).expect("serializes");
        assert_eq!(
            schema["enum"],
            json!(MenuItemKind::ALL.map(MenuItemKind::as_str))
        );
    }

    /// Any target, whatever its text.
    fn any_target() -> impl Strategy<Value = PublicTarget> {
        prop_oneof![
            any::<String>().prop_map(PublicTarget::Page),
            any::<String>().prop_map(PublicTarget::Internal),
            any::<String>().prop_map(PublicTarget::External),
        ]
    }

    proptest! {
        /// Whatever the menu holds: `slug` is set exactly for a `page_link`
        /// and `link` for the others, every item has its six members, and a
        /// child's children are `[]`.
        #[test]
        fn any_branch_keeps_the_shape_of_section_6_8(
            root in any_target(),
            targets in proptest::collection::vec(any_target(), 0..4),
        ) {
            let children = (1_i64..).zip(targets).map(|(id, target)| item(id, "a", target));
            let branch = Branch { root: item(99, "b", root), children: children.collect() };
            let count = branch.children.len();
            let answer = serde_json::to_value(MenuItem::from(branch)).expect("serializes");
            let under = answer["children"].as_array().expect("an array").clone();
            prop_assert_eq!(under.len(), count);
            for child in &under {
                prop_assert_eq!(&child["children"], &json!([]));
            }
            for item in under.iter().chain([&answer]) {
                prop_assert_eq!(item.as_object().map(serde_json::Map::len), Some(6));
                let page_link = item["type"] == "page_link";
                prop_assert_eq!(item["slug"] != Value::Null, page_link);
                prop_assert_eq!(item["link"] == Value::Null, page_link);
            }
        }
    }
}
