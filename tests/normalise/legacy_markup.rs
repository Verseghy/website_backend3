//! V6 of data-migration.md §10 over the expected fixture outputs: none holds
//! any of the legacy markup that the check counts.
//!
//! The import's own check V6 is to count the same items over the bodies that
//! a run stored. It is a later slice's, which can take [`legacy_markup`] over.
//! Here the counts say that no fixture pins a leftover, whatever rule it is
//! about; and since every item occurs in a fixture's input, an item that is
//! counted wrongly fails too.

use std::collections::{BTreeMap, BTreeSet};

use scraper::{ElementRef, Html, node::Element};

use super::fixtures::fixtures;

/// The items of V6 that `html` holds, by their names, with how many of each.
fn legacy_markup(html: &str) -> BTreeMap<&'static str, usize> {
    let html = Html::parse_fragment(html);
    let mut found = BTreeMap::new();
    for element in html.root_element().descendent_elements() {
        let value = element.value();
        let items = [
            ("inline image", is_inline_image(value)),
            ("dead-host address", has_dead_host(value)),
            ("oEmbed wrapper", value.attr("data-oembed-url").is_some()),
            ("center", value.name() == "center"),
            ("script", value.name() == "script"),
            ("iframe outside a node", is_loose_iframe(element)),
            ("floated image", is_floated_image(value)),
            ("legacy YouTube size", has_legacy_size(value)),
            ("table with a width", is_table_with_width(value)),
            (
                "table part",
                matches!(
                    value.name(),
                    "thead" | "tfoot" | "caption" | "colgroup" | "col"
                ),
            ),
            (
                "short row",
                value.name() == "table" && has_short_row(element),
            ),
            ("link around nothing", is_empty_link(element)),
        ];
        for (item, _) in items.into_iter().filter(|&(_, is_one)| is_one) {
            *found.entry(item).or_default() += 1;
        }
    }
    found
}

/// How many items [`legacy_markup`] tells apart.
const ITEMS: usize = 12;

/// Whether `element` is an image whose source is a `data:` URL (N4).
fn is_inline_image(element: &Element) -> bool {
    let source = element.attr("src").unwrap_or_default();
    element.name() == "img" && source.starts_with("data:")
}

/// Whether an address of `element` is on the dead host's `/storage/` (N6).
fn has_dead_host(element: &Element) -> bool {
    ["src", "href"].iter().any(|name| {
        let address = element.attr(name).unwrap_or_default().to_ascii_lowercase();
        address.contains("//backend.verseghy-gimnazium.net/storage/")
    })
}

/// Whether `element` is an iframe outside the paragraph of an embed node.
fn is_loose_iframe(element: ElementRef<'_>) -> bool {
    let in_node = element
        .parent()
        .and_then(ElementRef::wrap)
        .is_some_and(|parent| {
            parent.attr("data-youtube-video").is_some()
                || parent.attr("data-padlet-embed").is_some()
        });
    element.value().name() == "iframe" && !in_node
}

/// Whether `element` is an image that a class, a style or `align` floats.
fn is_floated_image(element: &Element) -> bool {
    element.name() == "img"
        && (element
            .classes()
            .any(|name| matches!(name, "left" | "right"))
            || declares(element, "float")
            || matches!(element.attr("align"), Some("left" | "right")))
}

/// Whether `element` is a `YouTube` player of another size than the node's.
fn has_legacy_size(element: &Element) -> bool {
    let source = element.attr("src").unwrap_or_default();
    element.name() == "iframe"
        && source.contains("youtube")
        && (element.attr("width"), element.attr("height")) != (Some("640"), Some("360"))
}

/// Whether `element` is a table with a width of its own.
fn is_table_with_width(element: &Element) -> bool {
    element.name() == "table"
        && (element.attr("width").is_some()
            || declares(element, "width")
            || declares(element, "min-width"))
}

/// Whether `element` is a link that holds nothing.
fn is_empty_link(element: ElementRef<'_>) -> bool {
    element.value().name() == "a" && !element.has_children()
}

/// Whether the `style` of `element` declares `property`.
fn declares(element: &Element, property: &str) -> bool {
    element
        .attr("style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .any(|(name, _)| name.trim().eq_ignore_ascii_case(property))
}

/// Whether a row of `table` has fewer columns than another, with the cells
/// that reach into it from the rows above.
fn has_short_row(table: ElementRef<'_>) -> bool {
    let rows: Vec<ElementRef<'_>> = table
        .child_elements()
        .flat_map(|section| section.child_elements())
        .filter(|row| row.value().name() == "tr")
        .collect();
    let mut widths = vec![0; rows.len()];
    for (at, row) in rows.iter().enumerate() {
        for cell in row.child_elements() {
            let span = |name| {
                cell.attr(name)
                    .and_then(|span| span.parse::<usize>().ok())
                    .unwrap_or(1)
            };
            for width in widths[at..].iter_mut().take(span("rowspan")) {
                *width += span("colspan");
            }
        }
    }
    widths.windows(2).any(|pair| pair[0] != pair[1])
}

#[test]
fn no_expected_output_holds_legacy_markup() {
    let mut met = BTreeSet::new();
    for (name, (input, expected)) in fixtures() {
        met.extend(legacy_markup(&input).into_keys());
        assert_eq!(legacy_markup(&expected), BTreeMap::new(), "{name}");
    }
    assert_eq!(met.len(), ITEMS, "some item is in no input: {met:?}");
}
