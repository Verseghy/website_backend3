//! The properties of N5b's table and structure rules over whole bodies.
//! Test code only. The `#[cfg(test)]` stands in this file, where the lints of
//! `tests/architecture.rs` see it: the checker's own walks are not the work
//! that `cost.rs` counts.
//!
//! `tables.rs`, `structure.rs` and `text_blocks.rs` test each rule on its
//! own. What an import relies on holds for the rules together, with the
//! parser in front of them and the sanitiser behind them, over any tag soup
//! that nests what a legacy body holds (`arb_soup`):
//!
//! - **the shape**: every accepted body has the form that the admin's editor
//!   stores (`problem_of`), which is what the editor round trip of N9
//!   needs (data-migration.md §7.1). The checker is written from editor.md
//!   §3 with lists of its own and shares no code with the rules, so that a
//!   rule that is wrong cannot hide here. The editor itself reads the
//!   outputs of the fixtures
//!   (`admin/src/rich-text/normaliser-round-trip.test.ts`);
//! - **the text**: no word is lost, added, joined with another or split
//!   (V5(c)). The search text tells the words apart, with the list of block
//!   elements that the rules use too (`BLOCK_ELEMENTS`), which has tests of
//!   its own (`search_text.rs`);
//! - **the end**: normalising the output again changes nothing (P4);
//! - **the counts**: a body whose DOM changed has a rule hit or an unplanned
//!   removal (V5(b));
//! - **the review**: whatever a rule does with an element, N7 lists what an
//!   editor has to see of it, once (D146, D168).

#[cfg(test)]
pub(super) mod tests {
    use std::collections::BTreeSet;

    use ego_tree::NodeRef;
    use proptest::prelude::*;
    use scraper::{ElementRef, Html, Node};

    use super::super::structure::tests::EMPTIED;
    use super::super::tests::SANITIZER;
    use super::super::*;
    use crate::domain::rich_text::RemovalRule;
    use crate::domain::rich_text::search_text::html_to_search_text;

    /// The blocks of content-v1 (editor.md §3.2).
    const BLOCKS: [&str; 15] = [
        "p",
        "h1",
        "h2",
        "h3",
        "h4",
        "hr",
        "ul",
        "ol",
        "li",
        "blockquote",
        "table",
        "tbody",
        "tr",
        "td",
        "th",
    ];

    /// The locked style of a table (editor.md §3.4).
    const TABLE_STYLE: &str = "border-collapse: collapse; max-width: fit-content";

    /// The marks in the order in which the editor nests them, an outer one
    /// first (editor.md §3.8); `sub` and `sup` share the last place.
    const MARKS: [&[&str]; 7] = [
        &["a"],
        &["span"],
        &["strong"],
        &["em"],
        &["s"],
        &["u"],
        &["sub", "sup"],
    ];

    /// The first thing in the stored body `html` that the editor would change on
    /// a load, or `None` for a body in its form.
    fn problem_of(html: &str) -> Option<String> {
        let html = Html::parse_fragment(html);
        let children: Vec<_> = html.root_element().children().collect();
        children.iter().try_for_each(|&child| block(child)).err()
    }

    /// Checks a node that stands where a block must.
    fn block(node: NodeRef<'_, Node>) -> Result<(), String> {
        let Some(element) = ElementRef::wrap(node) else {
            return Err(format!("no block: {:?}", node.value()));
        };
        let children: Vec<_> = node.children().collect();
        let refuse = |what: &str| Err(format!("{what}: {}", element.html()));
        match element.value().name() {
            "p" if is_media(&children) => Ok(()),
            "p" | "h2" | "h3" | "h4" => line(&children),
            "hr" => Ok(()),
            "ul" | "ol" if children.is_empty() => refuse("a list without an item"),
            "ul" | "ol" => children.iter().try_for_each(|&child| {
                if name(child) != Some("li") {
                    return refuse("a list with something else than items");
                }
                let content: Vec<_> = child.children().collect();
                let start = content.iter().take_while(|&&node| !is_block(node)).count();
                let (first, rest) = content.split_at(start);
                let lists_only = |rest: &[NodeRef<'_, Node>]| {
                    rest.iter()
                        .all(|&node| matches!(name(node), Some("ul" | "ol")))
                };
                if first.is_empty() && !rest.is_empty() {
                    if name(rest[0]) != Some("p") {
                        return refuse("an item that starts with another block than a paragraph");
                    }
                    if is_plain(rest[0]) && rest[0].has_children() && lists_only(&rest[1..]) {
                        return refuse("an item whose first paragraph is not tight");
                    }
                } else if !lists_only(rest) {
                    return refuse("an item with a tight line in front of another block");
                }
                line(first)?;
                rest.iter().try_for_each(|&node| block(node))
            }),
            "blockquote" => container(&element, &children),
            "table" => {
                if !element.value().attrs().eq([("style", TABLE_STYLE)]) {
                    return refuse("a table with other than the locked style");
                }
                let [body] = children[..] else {
                    return refuse("a table with other than one part");
                };
                if name(body) != Some("tbody") {
                    return refuse("a table without a body");
                }
                table(&element, body)
            }
            _ => refuse("an unknown block"),
        }
    }

    /// Checks the content of a quote or a cell: one line of text, or blocks.
    fn container(element: &ElementRef<'_>, children: &[NodeRef<'_, Node>]) -> Result<(), String> {
        if !children.iter().any(|&child| is_block(child)) {
            return line(children);
        }
        if let [only] = children
            && name(*only) == Some("p")
            && is_plain(*only)
        {
            return Err(format!("a paragraph that is not tight: {}", element.html()));
        }
        children.iter().try_for_each(|&child| block(child))
    }

    /// Checks a table: rows of cells only, and one cell on each place of the
    /// grid.
    fn table(element: &ElementRef<'_>, body: NodeRef<'_, Node>) -> Result<(), String> {
        let rows: Vec<_> = body.children().collect();
        let mut grid: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); rows.len()];
        for (at, row) in rows.iter().enumerate() {
            if name(*row) != Some("tr") {
                return Err(format!("no row: {}", element.html()));
            }
            for cell in row.children() {
                let Some(cell) = ElementRef::wrap(cell)
                    .filter(|cell| matches!(cell.value().name(), "td" | "th"))
                else {
                    return Err(format!("no cell: {}", element.html()));
                };
                let span = |name| {
                    cell.attr(name)
                        .map_or(1, |span| span.parse().expect("a span"))
                };
                let start = (0..=grid[at].len())
                    .find(|column| !grid[at].contains(column))
                    .expect("a free column");
                let below = at + span("rowspan");
                if below > rows.len() {
                    return Err(format!("a rowspan past the last row: {}", element.html()));
                }
                for claimed in &mut grid[at..below] {
                    for column in start..start + span("colspan") {
                        if !claimed.insert(column) {
                            return Err(format!("two cells in one place: {}", element.html()));
                        }
                    }
                }
                container(&cell, &cell.children().collect::<Vec<_>>())?;
            }
        }
        if grid.is_empty() || grid[0].is_empty() || grid.iter().any(|row| *row != grid[0]) {
            return Err(format!("a ragged table: {}", element.html()));
        }
        Ok(())
    }

    /// Checks one line of text: its marks and its white space.
    fn line(nodes: &[NodeRef<'_, Node>]) -> Result<(), String> {
        let mut text = String::new();
        marks(nodes, 0, &mut text)?;
        // The text with a line feed for each `br`.
        let collapsed = !text.contains(['\t', '\r', '\u{c}'])
            && !text.starts_with(' ')
            && !text.ends_with(' ')
            && !text.contains("  ")
            && !text.contains("\n ");
        if collapsed {
            Ok(())
        } else {
            Err(format!("white space that the editor strips: {text:?}"))
        }
    }

    /// Checks `nodes`, all inside marks of the first `slot` places of [`MARKS`],
    /// and adds what they show to `text`.
    fn marks(nodes: &[NodeRef<'_, Node>], slot: usize, text: &mut String) -> Result<(), String> {
        let mut before: Option<ElementRef<'_>> = None;
        for &node in nodes {
            let Some(element) = ElementRef::wrap(node) else {
                let Some(own) = node.value().as_text() else {
                    return Err(format!("no text: {:?}", node.value()));
                };
                if own.contains('\n') {
                    return Err(format!("a line feed in {:?}", &**own));
                }
                text.push_str(own);
                before = None;
                continue;
            };
            if element.value().name() == "br" {
                text.push('\n');
                before = None;
                continue;
            }
            let refuse = |what: &str| Err(format!("{what}: {}", element.html()));
            let Some(own) = MARKS
                .iter()
                .position(|names| names.contains(&element.value().name()))
            else {
                return refuse("no mark");
            };
            if own < slot {
                return refuse("a mark in another order");
            }
            if !element.has_children() {
                return refuse("an empty mark");
            }
            if element.value().name() == "span" && element.value().attrs().count() == 0 {
                return refuse("a bare span");
            }
            if before.is_some_and(|before| before.value() == element.value()) {
                return refuse("two equal marks side by side");
            }
            before = Some(element);
            marks(&node.children().collect::<Vec<_>>(), own + 1, text)?;
        }
        Ok(())
    }

    /// The tag name of an element.
    fn name(node: NodeRef<'_, Node>) -> Option<&str> {
        node.value().as_element().map(scraper::node::Element::name)
    }

    /// Whether `node` is a block element.
    fn is_block(node: NodeRef<'_, Node>) -> bool {
        name(node).is_some_and(|name| BLOCKS.contains(&name))
    }

    /// Whether the element `node` has no attribute.
    fn is_plain(node: NodeRef<'_, Node>) -> bool {
        node.value()
            .as_element()
            .is_some_and(|element| element.attrs().count() == 0)
    }

    /// Whether a paragraph with these children is that of an image or an embed.
    fn is_media(children: &[NodeRef<'_, Node>]) -> bool {
        matches!(children, [only] if matches!(name(*only), Some("img" | "iframe")))
    }

    /// Fails unless `out`, the normaliser's output for `raw`, shows the text of
    /// `raw`: the same characters in the same order, and no two words as one.
    /// It shows no word as two either, but in two confirmed cases: an image or
    /// an embed splits the line that it stands in, and N3 gives a paragraph to
    /// the part of a line in front of an embed or of a mark that holds a block
    /// (data-migration.md §7.4). And in one that nobody confirmed: an image or
    /// an embed in a mark of loose text, outside every paragraph, moves in front
    /// of the mark, into the word that runs into it (`alma<strong>fa<img>`).
    /// This check leaves out every body with one of the three elements; V5 (c)
    /// tells the cases apart, and refuses the last
    /// (`import_mysql::body_checks`, data-migration.md §10).
    ///
    /// The search text is what tells: it reads the white space and the blocks of
    /// a body as a browser does.
    pub(in crate::domain::normalise) fn words_stay(
        raw: &str,
        out: &str,
    ) -> Result<(), TestCaseError> {
        /// The characters of the words, and how many of them stand in front of
        /// each gap between two words.
        fn read(html: &str) -> (String, BTreeSet<usize>) {
            let mut characters = String::new();
            let mut gaps = BTreeSet::new();
            for word in html_to_search_text(html).split_whitespace() {
                gaps.insert(characters.len());
                characters.push_str(word);
            }
            (characters, gaps)
        }
        let ((before, gaps), (after, new_gaps)) = (read(raw), read(out));
        prop_assert_eq!(after, before, "{:?} -> {:?}", raw, out);
        prop_assert!(gaps.is_subset(&new_gaps), "{:?} -> {:?}: joined", raw, out);
        let raw = raw.to_ascii_lowercase();
        if !["<img", "<iframe", "<center>"]
            .iter()
            .any(|tag| raw.contains(tag))
        {
            prop_assert_eq!(gaps, new_gaps, "{:?} -> {:?}: parted", raw, out);
        }
        Ok(())
    }

    /// Two texts with a block between them that shows none, from the table of
    /// `structure.rs` (`EMPTIED`): what is left of the block parts the texts, or
    /// their words join. A generator needs it as one piece. Built from single
    /// tags and words, `szöveg<h2><p></h2>szöveg` is five pieces in a row, which
    /// a run of a few hundred bodies seldom has.
    ///
    /// - `without`: what the block must not hold, for a property that leaves out
    ///   a tag.
    fn arb_emptied_line(without: &'static [&'static str]) -> impl Strategy<Value = String> + use<> {
        let blocks = EMPTIED
            .iter()
            .map(|(block, _)| *block)
            .filter(|block| !without.iter().any(|tag| block.contains(tag)))
            .collect::<Vec<_>>();
        let around = prop::sample::select(vec![
            ("a", "b"),
            ("<strong>a</strong>", "<strong>b</strong>"),
            ("<em>a</em>", "b"),
            ("a ", "b"),
            ("a", ""),
        ]);
        (prop::sample::select(blocks), around)
            .prop_map(|(block, (before, after))| format!("{before}{block}{after}"))
    }

    /// Fewer than `most` of `pieces` in any order, without those that hold one
    /// of `without`, and with two [`arb_emptied_line`]s for each round of
    /// `pieces`.
    pub(in crate::domain::normalise) fn arb_legacy_soup(
        pieces: &[&'static str],
        without: &'static [&'static str],
        most: usize,
    ) -> impl Strategy<Value = String> + use<> {
        let pieces = pieces
            .iter()
            .copied()
            .filter(|piece| !without.iter().any(|tag| piece.contains(tag)))
            .collect::<Vec<_>>();
        let round = u32::try_from(pieces.len()).expect("a list written by hand");
        let piece = prop_oneof![
            round => prop::sample::select(pieces).prop_map(str::to_owned),
            2 => arb_emptied_line(without),
        ];
        prop::collection::vec(piece, 0..most).prop_map(|pieces| pieces.concat())
    }

    /// Tag soup that nests legacy blocks, marks and table parts in one another,
    /// with a few elements outside content-v1. The words differ in length only
    /// by chance, so that a swap shows in the text. An [`arb_emptied_line`]
    /// comes as often as any other leaf.
    pub(in crate::domain) fn arb_soup() -> impl Strategy<Value = String> {
        /// The start and end tags of what may hold more soup.
    #[rustfmt::skip]
    const AROUND: &[(&str, &str)] = &[
        ("<strong>", "</strong>"), ("<em>", "</em>"), ("<u>", "</u>"), ("<b>", "</b>"),
        ("<sub>", "</sub>"), ("<sup>", "</sup>"), ("<span>", "</span>"),
        (r#"<span style="color: #ff0000">"#, "</span>"),
        (r#"<span style="color: #0000ff; font-size: 2em">"#, "</span>"),
        (r#"<a href="/a">"#, "</a>"), (r#"<a href="/b">"#, "</a>"),
        (r#"<a name="x">"#, "</a>"), (r#"<strong class="x">"#, "</strong>"),
        ("<p>", "</p>"), ("<p>", "</p>"), (r#"<p style="text-align: right">"#, "</p>"),
        ("<h2>", "</h2>"), (r#"<h2 style="text-align: center; font-style: italic">"#, "</h2>"),
        ("<ul>", "</ul>"), ("<ol>", "</ol>"), ("<li>", "</li>"), ("<ul><li>", "</li></ul>"),
        ("<blockquote>", "</blockquote>"), ("<center>", "</center>"), ("<div>", "</div>"),
        (r#"<div class="x">"#, "</div>"), ("<dl><dt>", "</dt></dl>"),
        ("<table>", "</table>"), ("<tr>", "</tr>"), ("<td>", "</td>"), ("<td>", "</td>"),
        (r#"<td colspan="2">"#, "</td>"), (r#"<th rowspan="2">"#, "</th>"),
        ("<table><tbody><tr><td>", "</td></tr></tbody></table>"),
        ("<table><thead><tr><td>", "</td></tr></table>"),
        ("<table><caption>", "</caption><tr><td>q</td></tr></table>"),
        (r#"<table width="50%" style="width: 1000px"><tr><td>"#, "</td></tr></table>"),
        (r#"<table><colgroup><col width="9"><col width="50%"></colgroup><tr><td>"#, "</td></tr></table>"),
        ("", ""), ("", ""),
    ];
        let leaf = prop::sample::select(vec![
            "a",
            "bc d",
            " e",
            "f ",
            "é",
            " ",
            "\n",
            "&nbsp;",
            "<br>",
            "<hr>",
            "",
            r#"<img src="/storage/uploads/a.jpg" alt="g">"#,
        ])
        .prop_map(str::to_owned);
        let leaf = prop_oneof![12 => leaf, 1 => arb_emptied_line(&[])];
        let one = leaf.prop_recursive(6, 60, 5, |inner| {
            (
                prop::sample::select(AROUND),
                prop::collection::vec(inner, 0..5),
            )
                .prop_map(|((open, close), inner)| format!("{open}{}{close}", inner.concat()))
        });
        prop::collection::vec(one, 1..4).prop_map(|pieces| pieces.concat())
    }

    #[test]
    fn the_checker_refuses_what_the_editor_changes() {
        for html in [
            "",
            "<p></p>",
            r#"<p><a href="/a"><strong>a</strong></a> <em>b</em><br>c&nbsp; d</p>"#,
            "<ul><li>a<ul><li></li></ul></li><li><p></p><ul><li>b</li></ul></li></ul>",
            "<ul><li><p>a</p><h2>b</h2></li></ul>",
            r#"<blockquote>a</blockquote><blockquote><p style="text-align: right">a</p></blockquote>"#,
            r#"<table style="{}"><tbody><tr><td rowspan="2">a</td><td></td></tr><tr><th>b</th></tr></tbody></table>"#,
        ] {
            assert_eq!(problem_of(&styled(html)), None, "{html}");
        }
        for html in [
            "a",
            " <p>a</p>",
            "<div>a</div>",
            "<p> a</p>",
            "<p>a <br> b</p>",
            "<p><strong>a </strong> b</p>",
            "<p><strong></strong></p>",
            "<p><span>a</span></p>",
            "<p><em><strong>a</strong></em></p>",
            "<p><em>a</em><em>b</em></p>",
            "<ul></ul>",
            "<ul><li><p>a</p></li></ul>",
            "<ul><li><h2>a</h2></li></ul>",
            "<ul><li>a<p>b</p></li></ul>",
            "<ul><li>a</li><ul><li>b</li></ul></ul>",
            "<blockquote><p>a</p></blockquote>",
            "<blockquote>a<p>b</p></blockquote>",
            "<h2>a<ul><li>b</li></ul></h2>",
            "<table><tbody><tr><td>a</td></tr></tbody></table>",
            r#"<table style="width: 5px; {}"><tbody><tr><td>a</td></tr></tbody></table>"#,
            r#"<table style="{}"><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></tbody></table>"#,
            r#"<table style="{}"><tbody><tr><td rowspan="2">a</td></tr></tbody></table>"#,
            r#"<table style="{}"><thead><tr><td>a</td></tr></thead></table>"#,
            r#"<table style="{}"><tbody></tbody></table>"#,
        ] {
            assert!(problem_of(&styled(html)).is_some(), "{html}");
        }
    }

    /// `html` with [`TABLE_STYLE`] for each `{}`.
    fn styled(html: &str) -> String {
        html.replace("{}", TABLE_STYLE)
    }

    /// `raw` without its images and with a `class` on every element. An
    /// image that leaves an element empty takes that element with it, and the
    /// maintainer confirmed that as built (D169, reading (d)).
    fn classed(raw: &str) -> String {
        let mut out = String::with_capacity(2 * raw.len());
        let mut pieces = raw.split('<');
        out.push_str(pieces.next().unwrap_or_default());
        for piece in pieces {
            let name = piece
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(piece.len());
            let (name, rest) = piece.split_at(name);
            if name == "img" {
                out.push_str(rest.split_once('>').map_or("", |(_, text)| text));
            } else if name.is_empty() {
                // An end tag.
                out.extend(["<", rest]);
            } else {
                // The parser keeps the first `class` of a tag.
                out.extend(["<", name, r#" class="x""#, rest]);
            }
        }
        out
    }

    /// At least 1024 cases, or more when `PROPTEST_CASES` asks for more: the
    /// soup has many shapes, and each case is small.
    fn config() -> ProptestConfig {
        let default = ProptestConfig::default();
        ProptestConfig {
            cases: default.cases.max(1024),
            ..default
        }
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn soup_gets_the_editors_form_and_keeps_its_text(raw in arb_soup()) {
            let out = normalise(&raw, &SANITIZER)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: refused: {error}")))?;
            prop_assert_eq!(problem_of(&out.html), None, "{:?} -> {:?}", raw, out.html);
            words_stay(&raw, &out.html)?;
            let again = normalise(&out.html, &SANITIZER).expect("the output settles");
            prop_assert_eq!(&again.html, &out.html, "{:?}", raw);
            prop_assert!(!again.report.has_hits(), "{:?}: {:?}", raw, again.report);
            if out.html != dom::serialise(&dom::parse(&raw)) {
                prop_assert!(
                    out.report.has_hits() || out.report.has_unplanned_removals(),
                    "{:?} -> {:?}: not counted",
                    raw,
                    out.html
                );
            }
        }

        /// N7 lists each `class` once, or the element that it unwraps. N3
        /// alone takes an element away with its attributes, the `center`.
        #[test]
        fn soup_is_reviewed_once_for_each_element(raw in arb_soup()) {
            let raw = classed(&raw);
            let carried = Html::parse_fragment(&raw)
                .root_element()
                .descendent_elements()
                .filter(|element| element.attr("class").is_some())
                .filter(|element| element.value().name() != "center")
                .count();
            let out = normalise(&raw, &SANITIZER)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: refused: {error}")))?;
            let listed: usize = out
                .report
                .unplanned_removals()
                .filter(|(removal, _)| {
                    removal.rule == RemovalRule::ElementUnwrapped
                        || removal.attribute.as_deref() == Some("class")
                })
                .map(|(_, count)| count)
                .sum();
            prop_assert_eq!(listed, carried, "{:?} -> {:?}: {:?}", raw, out.html, out.report);
            prop_assert_eq!(problem_of(&out.html), None, "{:?} -> {:?}", raw, out.html);
        }
    }
}
