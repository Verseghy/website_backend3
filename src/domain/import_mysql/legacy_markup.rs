//! V6 of docs/design/data-migration.md §10: the forms of legacy markup that no
//! stored body may hold any more, and how many of each a body holds.
//!
//! Every form is one that a step of the normaliser takes out (§7.1). The
//! normaliser counts what it changed; this module looks at what is there
//! afterwards, in the body that the target holds, so a rule that missed a case
//! is found although it reported nothing. It therefore shares nothing with the
//! rules: the forms are read here a second time from the words of the document,
//! over a tree that scraper parses by itself, with no helper of
//! [`crate::domain::normalise`].
//!
//! **In the tree, not in the text.** A post may write about markup, and its
//! body then holds `&lt;center&gt;`. A search for the word would find it; the
//! tree has a text node there and no element, so it counts nothing.
//!
//! **The dead host.** An address counts when it is one that N6 rewrites: a
//! `src` or an `href` that starts with the dead host's origin, whatever its
//! case, and then exactly `/storage/`. Every other mention of the host (in a
//! text, behind a port, in another path or in the query of another address) N6
//! leaves on purpose. The report and the sign-off sheet list those bodies for
//! the editors (§7.4, §8.2), and they are no failure here.
//!
//! The test of the normaliser's fixtures counts with this module too
//! (`tests/normalise/legacy_markup.rs`): every form occurs in some fixture's
//! input and none in an expected output.

use scraper::{ElementRef, Html, node::Element};

/// The two origins of the retired host, in lower case. Written out here and
/// not taken from N6, whose reading of an address V6 is there to check.
const DEAD_ORIGINS: [&str; 2] = [
    "https://backend.verseghy-gimnazium.net",
    "http://backend.verseghy-gimnazium.net",
];

/// The size of the editor's `YouTube` node (editor.md §3.7), as its iframe
/// has it: `width` and `height`.
const YOUTUBE_SIZE: (&str, &str) = ("640", "360");

/// One form of legacy markup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LegacyMarkup {
    /// An image whose source is a `data:` address (N4).
    InlineImage,
    /// A `src` or an `href` on the dead host's `/storage/` (N6).
    DeadHostAddress,
    /// An element with `data-oembed-url`, `CKEditor`'s wrapper (N1).
    OembedWrapper,
    /// A `center` (N3).
    Center,
    /// A `script` (N7).
    Script,
    /// An iframe outside the paragraph of a `YouTube` or padlet node (N2).
    LooseIframe,
    /// An image that a `float`, a class or an `align` floats (N5b).
    FloatedImage,
    /// A `YouTube` player of another size than the node's (N1, N2).
    LegacyYoutubeSize,
    /// A table with a width of its own, so also one that stretches to 1000 px
    /// (N5b, decision 15b).
    TableWidth,
    /// A `thead`, `tfoot`, `caption`, `colgroup` or `col` (N5b).
    TablePart,
    /// A table with a row that has fewer columns than another, counted per
    /// table (N5b).
    ShortRow,
    /// A link that holds nothing (N5b).
    EmptyLink,
}

impl LegacyMarkup {
    /// Every form, in the order of the V6 row of data-migration.md §10.
    pub const ALL: [Self; 12] = [
        Self::InlineImage,
        Self::DeadHostAddress,
        Self::OembedWrapper,
        Self::Center,
        Self::Script,
        Self::LooseIframe,
        Self::FloatedImage,
        Self::LegacyYoutubeSize,
        Self::TableWidth,
        Self::TablePart,
        Self::ShortRow,
        Self::EmptyLink,
    ];

    /// The form's name in the report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::InlineImage => "inline_image",
            Self::DeadHostAddress => "dead_host_address",
            Self::OembedWrapper => "oembed_wrapper",
            Self::Center => "center",
            Self::Script => "script",
            Self::LooseIframe => "iframe_outside_a_node",
            Self::FloatedImage => "floated_image",
            Self::LegacyYoutubeSize => "legacy_youtube_size",
            Self::TableWidth => "table_with_a_width",
            Self::TablePart => "table_part",
            Self::ShortRow => "short_table_row",
            Self::EmptyLink => "link_around_nothing",
        }
    }

    /// Whether `element` is one of this form.
    fn is(self, element: ElementRef<'_>) -> bool {
        let value = element.value();
        match self {
            Self::InlineImage => {
                value.name() == "img"
                    && value
                        .attr("src")
                        .is_some_and(|source| has_prefix(source.trim_start(), "data:"))
            }
            Self::DeadHostAddress => ["src", "href"]
                .iter()
                .filter_map(|name| value.attr(name))
                .any(is_dead_storage),
            Self::OembedWrapper => value.attr("data-oembed-url").is_some(),
            Self::Center => value.name() == "center",
            Self::Script => value.name() == "script",
            Self::LooseIframe => value.name() == "iframe" && !stands_in_a_node(element),
            Self::FloatedImage => value.name() == "img" && is_floated(value),
            Self::LegacyYoutubeSize => {
                value.name() == "iframe"
                    && value
                        .attr("src")
                        .is_some_and(|source| source.to_ascii_lowercase().contains("youtube"))
                    && (value.attr("width"), value.attr("height"))
                        != (Some(YOUTUBE_SIZE.0), Some(YOUTUBE_SIZE.1))
            }
            Self::TableWidth => {
                value.name() == "table"
                    && (value.attr("width").is_some()
                        || declares(value, "width")
                        || declares(value, "min-width"))
            }
            Self::TablePart => matches!(
                value.name(),
                "thead" | "tfoot" | "caption" | "colgroup" | "col"
            ),
            Self::ShortRow => value.name() == "table" && has_short_row(element),
            Self::EmptyLink => value.name() == "a" && !element.has_children(),
        }
    }
}

/// How many of each form one body holds, in the order of [`LegacyMarkup::ALL`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LegacyCounts([usize; LegacyMarkup::ALL.len()]);

impl LegacyCounts {
    /// Counts the forms in a parsed body.
    ///
    /// - `html`: the body, as scraper parses a fragment.
    #[must_use]
    pub fn of(html: &Html) -> Self {
        let mut counts = Self::default();
        for element in html.root_element().descendent_elements() {
            for (form, count) in LegacyMarkup::ALL.into_iter().zip(&mut counts.0) {
                *count += usize::from(form.is(element));
            }
        }
        counts
    }

    /// Every form with its count.
    pub fn iter(&self) -> impl Iterator<Item = (LegacyMarkup, usize)> {
        LegacyMarkup::ALL.into_iter().zip(self.0)
    }
}

/// Whether `text` starts with `prefix`, ASCII letters in either case.
///
/// - `prefix`: in ASCII.
fn has_prefix(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Whether `address` is on the dead host's `/storage/` (the module
/// documentation).
fn is_dead_storage(address: &str) -> bool {
    DEAD_ORIGINS.iter().any(|origin| {
        // The matched bytes are ASCII, so the cut is between two characters.
        has_prefix(address, origin) && address[origin.len()..].starts_with("/storage/")
    })
}

/// Whether `iframe` stands directly in the paragraph of an embed node
/// (editor.md §3.7).
fn stands_in_a_node(iframe: ElementRef<'_>) -> bool {
    iframe
        .parent()
        .and_then(ElementRef::wrap)
        .is_some_and(|parent| {
            parent.value().name() == "p"
                && (parent.attr("data-youtube-video").is_some()
                    || parent.attr("data-padlet-embed").is_some())
        })
}

/// Whether a class, a declaration or `align` floats the image `element`.
fn is_floated(element: &Element) -> bool {
    element
        .classes()
        .any(|name| matches!(name, "left" | "right"))
        || declares(element, "float")
        || element.attr("align").is_some_and(|align| {
            ["left", "right"]
                .iter()
                .any(|side| align.trim().eq_ignore_ascii_case(side))
        })
}

/// Whether the `style` of `element` declares `property`, whatever its value.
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
    let mut widths = vec![0_usize; rows.len()];
    for (at, row) in rows.iter().enumerate() {
        for cell in row.child_elements() {
            let span = |name| {
                cell.attr(name)
                    .and_then(|span| span.parse::<usize>().ok())
                    .unwrap_or(1)
            };
            for width in widths[at..].iter_mut().take(span("rowspan")) {
                *width = width.saturating_add(span("colspan"));
            }
        }
    }
    widths.windows(2).any(|pair| pair[0] != pair[1])
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::domain::normalise::{
        normalise,
        testing::{SANITIZER, arb_legacy, arb_soup},
    };

    /// The V6 row of data-migration.md §10.
    const DOCUMENT: &str = include_str!("../../../docs/design/data-migration.md");

    /// The forms that `html` holds, with their counts.
    fn found(html: &str) -> Vec<(LegacyMarkup, usize)> {
        LegacyCounts::of(&Html::parse_fragment(html))
            .iter()
            .filter(|(_, count)| *count > 0)
            .collect()
    }

    #[test]
    fn every_form_of_the_document_is_counted() {
        let row = DOCUMENT
            .lines()
            .find(|line| line.starts_with("| V6 |"))
            .expect("the V6 row");
        // Each form of the row starts with "0 ".
        assert_eq!(row.matches(" 0 ").count(), LegacyMarkup::ALL.len(), "{row}");
        let names: BTreeSet<&str> = LegacyMarkup::ALL.map(LegacyMarkup::name).into();
        assert_eq!(names.len(), LegacyMarkup::ALL.len());
    }

    /// One body per form that holds this form once and no other: V6 names what
    /// is wrong and nothing else.
    #[test]
    fn each_form_is_found_alone() {
        let video = "https://www.youtube-nocookie.com/embed/AbCdEfGhIjK";
        let sized = format!(
            r#"<p data-youtube-video=""><iframe src="{video}" width="560" height="315"></iframe></p>"#
        );
        let bodies: [(LegacyMarkup, &str); 12] = [
            (
                LegacyMarkup::InlineImage,
                r#"<p><img src="data:image/gif;base64,R0lGODlh" alt="a"></p>"#,
            ),
            (
                LegacyMarkup::DeadHostAddress,
                r#"<p><a href="https://backend.verseghy-gimnazium.net/storage/a.pdf">a</a></p>"#,
            ),
            (
                LegacyMarkup::OembedWrapper,
                r#"<div data-oembed-url="https://youtu.be/AbCdEfGhIjK">a</div>"#,
            ),
            (LegacyMarkup::Center, "<center>a</center>"),
            (LegacyMarkup::Script, "<p>a</p><script>b</script>"),
            (
                LegacyMarkup::LooseIframe,
                r#"<p><iframe src="https://example.org/"></iframe></p>"#,
            ),
            (
                LegacyMarkup::FloatedImage,
                r#"<p><img src="/storage/uploads/a.jpg" style="float: left"></p>"#,
            ),
            (LegacyMarkup::LegacyYoutubeSize, &sized),
            (
                LegacyMarkup::TableWidth,
                r#"<table style="width: 1000px"><tbody><tr><td>a</td></tr></tbody></table>"#,
            ),
            (
                LegacyMarkup::TablePart,
                "<table><thead><tr><td>a</td></tr></thead></table>",
            ),
            (
                LegacyMarkup::ShortRow,
                "<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></tbody></table>",
            ),
            (LegacyMarkup::EmptyLink, r#"<p>a<a href="/b"></a></p>"#),
        ];
        assert_eq!(bodies.map(|(form, _)| form), LegacyMarkup::ALL);
        for (form, body) in bodies {
            assert_eq!(found(body), [(form, 1)], "{body}");
        }
    }

    #[test]
    fn the_other_spellings_of_a_form_count_too() {
        for (form, body) in [
            (
                LegacyMarkup::InlineImage,
                r#"<img src=" DATA:image/png;base64,AA">"#,
            ),
            (
                LegacyMarkup::DeadHostAddress,
                r#"<img src="HTTP://Backend.Verseghy-Gimnazium.net/storage/uploads/a.jpg">"#,
            ),
            (LegacyMarkup::FloatedImage, r#"<img class="b right">"#),
            (LegacyMarkup::FloatedImage, r#"<img align="LEFT">"#),
            (LegacyMarkup::TableWidth, "<table width=5><tr><td>a</table>"),
            (
                LegacyMarkup::TableWidth,
                r#"<table style="color: red; MIN-WIDTH: 5px"><tr><td>a</table>"#,
            ),
            (LegacyMarkup::TablePart, "<table><caption>a</table>"),
            (LegacyMarkup::TablePart, "<table><tfoot><tr><td>a</table>"),
            (LegacyMarkup::Center, "<ul><li><CENTER>a</CENTER></ul>"),
            // The marker of a node on another element than its paragraph.
            (
                LegacyMarkup::LooseIframe,
                r#"<div data-youtube-video=""><iframe src="https://example.org/"></iframe></div>"#,
            ),
        ] {
            assert_eq!(found(body), [(form, 1)], "{body}");
        }
        // Both columns: the group and the column in it.
        assert_eq!(
            found("<table><colgroup><col></colgroup><tr><td>a</table>"),
            [(LegacyMarkup::TablePart, 2)]
        );
    }

    #[test]
    fn a_text_about_markup_and_a_mention_of_the_dead_host_are_no_legacy_markup() {
        for body in [
            "<p>&lt;center&gt; &lt;script&gt; &lt;img src=\"data:image/png\"&gt;</p>",
            "<p>https://backend.verseghy-gimnazium.net/storage/uploads/a.pdf</p>",
            r#"<p><a href="//backend.verseghy-gimnazium.net/storage/a.pdf">a</a></p>"#,
            r#"<p><a href="https://backend.verseghy-gimnazium.net:443/storage/a.pdf">a</a></p>"#,
            r#"<p><a href="https://backend.verseghy-gimnazium.net/">a</a></p>"#,
            r#"<p><a href="https://backend.verseghy-gimnazium.net/STORAGE/a.pdf">a</a></p>"#,
            r#"<p><a href="/a?u=https://backend.verseghy-gimnazium.net/storage/a.pdf">a</a></p>"#,
            r#"<p title="data:">a</p>"#,
            // A cell that reaches down fills the row below it.
            "<table><tbody><tr><td rowspan=\"2\">a</td><td>b</td></tr><tr><td>c</td></tr></tbody></table>",
            "<table><tbody><tr><td colspan=\"2\">a</td></tr><tr><td>b</td><td>c</td></tr></tbody></table>",
            "",
        ] {
            assert_eq!(found(body), [], "{body}");
        }
    }

    #[test]
    fn a_table_with_spans_of_any_size_is_read() {
        let max = usize::MAX;
        let body = format!(
            "<table><tr><td colspan={max} rowspan={max}>a<td colspan={max}>b<tr><td>c</table>"
        );
        assert_eq!(found(&body), []);
    }

    proptest! {
        /// Nothing that the normaliser writes holds a form, whatever it read.
        #[test]
        fn no_output_of_the_normaliser_holds_legacy_markup(
            raw in prop_oneof![arb_legacy(), arb_soup()]
        ) {
            if let Ok(out) = normalise(&raw, &SANITIZER) {
                prop_assert_eq!(found(&out.html), [], "{:?} -> {:?}", raw, out.html);
            }
        }

        /// Any text is read without a panic, and the counts of two bodies side
        /// by side add up.
        #[test]
        fn counts_add_up(words in "[a-z<>&; ]{0,40}", times in 0_usize..4) {
            let _ = found(&words);
            let centres = "<center>a</center>".repeat(times);
            let expected = if times == 0 { vec![] } else { vec![(LegacyMarkup::Center, times)] };
            prop_assert_eq!(found(&centres), expected);
        }
    }
}
