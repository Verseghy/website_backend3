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
//!   its own (`search_text.rs`). What the import takes from a line of words, or
//!   moves out of it, has a property of its own, which knows of each such
//!   element whether it parted two words (`REMOVED`, `KEPT`);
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

    use super::super::embeds::tests::imported;
    use super::super::structure::tests::EMPTIED;
    use super::super::tests::SANITIZER;
    use super::super::*;
    use crate::domain::rich_text::RemovalRule;
    use crate::domain::rich_text::search_text::{BLOCK_ELEMENTS, html_to_search_text};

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
    /// an embed splits the line that it stands in or leaves a space there, and N3
    /// gives a paragraph to the part of a line in front of an embed or of a mark
    /// that holds a block (data-migration.md §7.4). And in one that nobody
    /// confirmed: an image or an embed in a mark of loose text, outside every
    /// paragraph, moves in front of the mark, into the word that runs into it
    /// (`alma<strong>fa<img>`).
    /// This check leaves out every body with one of the three elements; V5 (c)
    /// tells the cases apart, and refuses the last
    /// (`import_mysql::body_checks`, data-migration.md §10). It is not for a
    /// body with a control that goes, which leaves a space where the search text
    /// sees nothing, as an image or an iframe that goes does
    /// ([`arb_removed`] says what each leaves).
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

    /// What [`arb_removed`] writes for a control that leaves a space only where no
    /// mark stands in its way ([`words_read`]): a character that no body here
    /// holds.
    pub(in crate::domain) const SHOWN: &str = "\u{e000}";

    /// The same for an image or an iframe, which V5 (c) tells from a control.
    pub(in crate::domain) const PICTURE: &str = "\u{e002}";

    /// What the import takes from a line, one of each kind of `kinds.rs` ("What
    /// goes from between two words"), and what takes the place of each: a space,
    /// [`SHOWN`], [`PICTURE`], or nothing. None holds a character that a reader
    /// sees ([`REMOVED_WITH_A_TEXT`]).
    #[rustfmt::skip]
    const REMOVED: &[(&str, &str)] = &[
        // White space, a line break or a block, which the search text sees too.
        ("<button><br></button>", " "), ("<button> </button>", " "),
        ("<svg><text> </text></svg>", " "), ("<math><mi> </mi></math>", " "),
        ("<list>\n</list>", " "), ("<applet><p></p></applet>", " "),
        ("<object><div><b></b></div></object>", " "),
        // A block at which the parser ends the paragraph or the item around it.
        ("<xml><p></p></xml>", " "), ("<list><li></li></list>", " "),
        ("<video><h2></h2></video>", " "),
        // A box with nothing in it, also inside another element.
        ("<button></button>", SHOWN), ("<svg><circle></circle></svg>", SHOWN),
        ("<select><option></option></select>", SHOWN), ("<textarea></textarea>", SHOWN),
        (r#"<video src="/a.mp4"></video>"#, SHOWN), ("<canvas></canvas>", SHOWN),
        ("<list><button></button></list>", SHOWN), ("<applet><embed></applet>", SHOWN),
        ("<math><mi><button></button></mi></math>", SHOWN),
        // An image that content-v1 refuses, alone, in a link and inside another
        // element, and the one of 1×1 px that N4 removes.
        (r#"<img src="https://example.org/a.jpg">"#, PICTURE), ("<img>", PICTURE),
        (r#"<a href="/x"><img src="https://example.org/a.jpg"></a>"#, PICTURE),
        ("<list><img></list>", PICTURE),
        (r#"<img src="data:image/gif;base64,R0lGODlhAQABAAAAAA==">"#, PICTURE),
        (r#"<list><img src="data:image/gif;base64,R0lGODlhAQABAAAAAA=="></list>"#, PICTURE),
        (r#"<list><p><img src="data:image/gif;base64,R0lGODlhAQABAAAAAA=="></p></list>"#, " "),
        // An iframe without an address, with one that the editor does not read,
        // and with a text that no browser shows.
        ("<iframe></iframe>", PICTURE), ("<iframe> </iframe>", PICTURE),
        (r#"<iframe src="https://www.youtube.com/embed/rovid"></iframe>"#, PICTURE),
        // A control that N7 unwraps, and one that no browser shows.
        ("<input>", SHOWN), (r#"<input type="checkbox">"#, SHOWN),
        ("<progress></progress>", SHOWN), ("<meter></meter>", SHOWN),
        (r#"<input type="hidden" value="s">"#, ""),
        // Nothing that a browser shows.
        ("<math></math>", ""), ("<list><b></b></list>", ""), ("<xml><!-- c --></xml>", ""),
        ("<script> s </script>", ""), ("<style> s </style>", ""), ("<!-- c -->", ""),
        ("<template><p> s </p></template>", ""), ("<noscript> <br></noscript>", ""),
        ("<list><script> s </script></list>", ""),
    ];

    /// The same with a text that N7 removes too, so that V5 (c) refuses the
    /// body. The words on either side of it still are two. V5 (c) reads no text
    /// in an `iframe`, but the removal of one with a text is listed with it.
    const REMOVED_WITH_A_TEXT: &[(&str, &str)] = &[
        ("<button>x</button>", SHOWN),
        ("<svg><text>x</text></svg>", SHOWN),
        ("<math><mi>x</mi></math>", SHOWN),
        ("<list>x</list>", SHOWN),
    ];

    /// Images and embeds that stay in the body, and that N5b takes from their
    /// place in a line ([`with_places`]).
    #[rustfmt::skip]
    const KEPT: &[&str] = &[
        r#"<img src="/storage/uploads/a.jpg" alt="a">"#,
        r#"<img src="data:image/gif;base64,R0lGODlhAgABAAAAAA==" alt="a">"#,
        r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK"></iframe>"#,
        r#"<iframe src="https://padlet.com/embed/proba"></iframe>"#,
    ];

    /// Whether an image or an iframe stands in an inline element of loose text, at
    /// the top level of `raw`. N5b moves one that stays in front of that element,
    /// into the word that runs into it ([`words_stay`]).
    ///
    /// The parsed body tells, not its tags: the text behind `<p><xml><p></p></xml>`
    /// is loose, because the parser ends the first paragraph at the second.
    pub(in crate::domain) fn has_a_medium_in_a_loose_mark(raw: &str) -> bool {
        let is_medium =
            |element: ElementRef<'_>| matches!(element.value().name(), "img" | "iframe");
        Html::parse_fragment(raw)
            .root_element()
            .child_elements()
            .filter(|element| !BLOCK_ELEMENTS.contains(&element.value().name()))
            .filter(|element| !is_medium(*element))
            .any(|mark| mark.descendent_elements().any(is_medium))
    }

    /// `read` with what takes the place of each of [`KEPT`] in it: a space, for the
    /// end of a line, where one splits its paragraph, and [`PICTURE`] where one moves
    /// in front of the block. The parser tells them apart: one that splits stands
    /// right in a paragraph at the top level, in loose text there, which N5b gives a
    /// paragraph, or in a `center` there, whose text N3 gives one.
    ///
    /// - `raw`: the body as the import gets it, with none of [`KEPT`] in a mark of
    ///   loose text ([`has_a_medium_in_a_loose_mark`]). Only this one shows where
    ///   they stand: an element of [`REMOVED`] may end a paragraph or a link, which
    ///   stays open in `read`.
    /// - `read`: the same body with what takes the place of everything else.
    fn with_places(raw: &str, read: &str) -> String {
        let html = Html::parse_fragment(raw);
        let root = *html.root_element();
        let is_kept = |element: &ElementRef<'_>| {
            element.attr("src").is_some_and(|src| {
                let src = format!(r#"src="{src}""#);
                KEPT.iter().any(|kept| kept.contains(&src))
            })
        };
        let mut places = String::new();
        let mut rest = read;
        for medium in html.root_element().descendent_elements().filter(is_kept) {
            let (at, kept) = KEPT
                .iter()
                .filter_map(|kept| Some((rest.find(kept)?, kept)))
                .min()
                .expect("the body holds each element as it was written");
            let line = medium.parent().expect("a medium stands in a block");
            let splits = line == root
                || (matches!(name(line), Some("p" | "center")) && line.parent() == Some(root));
            places.push_str(&rest[..at]);
            places.push_str(if splits { " " } else { PICTURE });
            rest = &rest[at + kept.len()..];
        }
        assert!(
            !KEPT.iter().any(|kept| rest.contains(kept)),
            "{raw}: {rest}"
        );
        places + rest
    }

    /// The words that a reader saw in the second body of [`arb_removed`], whose
    /// only marks are `.`, `,` and `(`.
    ///
    /// - `read`: that body.
    fn words_read(read: &str) -> String {
        let text = html_to_search_text(read).replace(PICTURE, SHOWN);
        let mut words = String::new();
        for part in text.split(SHOWN).filter(|part| !part.is_empty()) {
            if !words.ends_with('(') && !part.starts_with(['.', ',']) {
                words.push(' ');
            }
            words.push_str(part);
        }
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// A block of [`arb_removed`]: its start and end tags, and the pieces of its
    /// line, each with what takes its place.
    type Filled = (
        (&'static str, &'static str),
        Vec<(&'static str, &'static str)>,
    );

    /// The two bodies of [`arb_removed`] for `blocks`. None of [`KEPT`] is in them
    /// where one of them would stand in a mark of loose text.
    fn bodies_of(blocks: &[Filled]) -> (String, String) {
        let written = |with_kept: bool| {
            let (mut raw, mut read) = (String::new(), String::new());
            for ((open, close), line) in blocks {
                let parts_a_centre = |piece: &str| {
                    let parts = ["<p>", "<div>", "<li>", "<h2>", "<iframe"];
                    *open == "<center>" && parts.iter().any(|part| piece.contains(part))
                };
                for body in [&mut raw, &mut read] {
                    body.push_str(open);
                }
                for &(piece, left) in line {
                    if !parts_a_centre(piece) && (with_kept || !KEPT.contains(&piece)) {
                        raw.push_str(piece);
                        read.push_str(left);
                    }
                }
                for body in [&mut raw, &mut read] {
                    body.push_str(close);
                }
            }
            (raw, read)
        };
        let (mut raw, mut read) = written(true);
        if has_a_medium_in_a_loose_mark(&raw) {
            (raw, read) = written(false);
        }
        let read = with_places(&raw, &read);
        (raw, read)
    }

    /// One or two blocks of words with the elements of [`REMOVED`] and [`KEPT`]
    /// among them, as a pair: the body, and the same body with what takes the place
    /// of each such element ([`words_read`]).
    ///
    /// A `center` gets no element that holds a block, and no `iframe`: N3 gives
    /// the text in front of a mark with a block in it, and of an `iframe`, a
    /// paragraph of its own, also where N7 removes the block or the `iframe`
    /// (data-migration.md §7.4), and so parts the words by itself. A body gets none
    /// of [`KEPT`] where one of them would stand in a mark of loose text, and so move
    /// into a word ([`has_a_medium_in_a_loose_mark`]). V5 (c) has a property of its
    /// own for such a body (`import_mysql::body_checks`).
    ///
    /// - `with_a_text`: whether [`REMOVED_WITH_A_TEXT`] is among them too.
    /// - `white_space`: whether white space stands beside them.
    pub(in crate::domain) fn arb_removed(
        with_a_text: bool,
        white_space: bool,
    ) -> impl Strategy<Value = (String, String)> + use<> {
        #[rustfmt::skip]
        const AROUND: &[&str] = &[
            "a", "bc", "é", "a", "bc", "é", "a", "bc", "é", "a", "bc", "é", ".", ",", "(",
            "<b>", "</b>", r#"<a href="/x">"#, "</a>", "<q>", "</q>", "<em></em>", "<br>",
        ];
        const WHITE_SPACE: &[&str] = &[" ", "\n", "&nbsp;", "<b> </b>"];
        const PLACES: &[(&str, &str)] = &[
            ("<p>", "</p>"),
            ("<p>", "</p>"),
            (r#"<p style="text-align: center">"#, "</p>"),
            ("<h2>", "</h2>"),
            ("<ul><li>", "</li></ul>"),
            ("<ul><li><p>", "</p></li></ul>"),
            ("<blockquote>", "</blockquote>"),
            ("<table><tr><td>", "</td></tr></table>"),
            ("<table><caption>", "</caption><tr><td>q</td></tr></table>"),
            ("<div>", "</div>"),
            ("<pre>", "</pre>"),
            ("<center>", "</center>"),
            ("", ""),
        ];
        let same = |pieces: &[&'static str]| pieces.iter().map(|&piece| (piece, piece)).collect();
        let mut around: Vec<_> = same(AROUND);
        if white_space {
            around.extend::<Vec<_>>(same(WHITE_SPACE));
        }
        let mut removed = REMOVED.to_vec();
        if with_a_text {
            removed.extend(REMOVED_WITH_A_TEXT);
        }
        let kept: Vec<_> = same(KEPT);
        let piece = prop_oneof![
            3 => prop::sample::select(around),
            2 => prop::sample::select(removed),
            1 => prop::sample::select(kept),
        ];
        let line = prop::collection::vec(piece, 0..10);
        prop::collection::vec((prop::sample::select(PLACES), line), 1..3)
            .prop_map(|blocks| bodies_of(&blocks))
    }

    /// The first bodies have a medium in a mark of loose text, most of them behind a
    /// paragraph that the parser ended at a block in it. The generator leaves the
    /// media out there, and nowhere else. It reads the place of each from the body
    /// that the import gets.
    #[test]
    fn the_generator_knows_where_each_kept_medium_goes() {
        const PARAGRAPH: (&str, &str) = ("<p>", "</p>");
        const ITEM: (&str, &str) = ("<ul><li>", "</li></ul>");
        let image = (KEPT[0], KEPT[0]);
        let same = |piece| (piece, piece);
        let (a, bold, link) = (same("a"), same("<b>"), same(r#"<a href="/x">"#));
        let refused = r#"<a href="/x"><img src="https://example.org/a.jpg"></a>"#;
        let ended = ("<xml><p></p></xml>", " ");
        let list = (
            r#"<list><p><img src="data:image/gif;base64,R0lGODlhAQABAAAAAA=="></p></list>"#,
            " ",
        );
        for (blocks, raw) in [
            (
                vec![(PARAGRAPH, vec![ended, a, bold, a, image])],
                "<p><xml><p></p></xml>a<b>a</p>",
            ),
            (
                vec![(PARAGRAPH, vec![ended, a, link, image, same(".")])],
                "<p><xml><p></p></xml>a<a href=\"/x\">.</p>",
            ),
            (
                vec![(PARAGRAPH, vec![list, a, bold, a, image])],
                "<p><list><p><img src=\"data:image/gif;base64,R0lGODlhAQABAAAAAA==\"></p></list>\
                 a<b>a</p>",
            ),
            // The mark stays open behind the end tag of its paragraph.
            (
                vec![
                    (PARAGRAPH, vec![ended, a, bold, a]),
                    (PARAGRAPH, vec![image]),
                ],
                "<p><xml><p></p></xml>a<b>a</p><p></p>",
            ),
            (vec![(("", ""), vec![a, bold, a, image])], "a<b>a"),
        ] {
            let (found, read) = bodies_of(&blocks);
            assert_eq!(found, raw);
            assert!(!read.contains(PICTURE), "{read}");
        }
        for (blocks, read) in [
            (
                vec![(PARAGRAPH, vec![ended, a, image, a])],
                "<p> a a</p>".to_owned(),
            ),
            (
                vec![(PARAGRAPH, vec![a, bold, a, image])],
                format!("<p>a<b>a{PICTURE}</p>"),
            ),
            (
                vec![(ITEM, vec![ended, a, bold, a, image])],
                format!("<ul><li> a<b>a{PICTURE}</li></ul>"),
            ),
            (vec![(("", ""), vec![a, image, a])], "a a".to_owned()),
            // The second link ends the first, so none reaches into the `center`.
            (
                vec![
                    (PARAGRAPH, vec![link, (refused, PICTURE)]),
                    (("<center>", "</center>"), vec![a, image, a]),
                ],
                format!("<p><a href=\"/x\">{PICTURE}</p><center>a a</center>"),
            ),
        ] {
            let (raw, found) = bodies_of(&blocks);
            assert!(raw.contains(KEPT[0]), "{raw}");
            assert_eq!(found, read, "{raw}");
        }
    }

    #[test]
    fn two_words_stay_two_where_n7_removes_what_parted_them() {
        for (raw, expected) in [
            (
                "<p>alma<button><br></button>k\u{f6}rte</p>",
                "<p>alma k\u{f6}rte</p>",
            ),
            (
                "<p>alma<svg><text> </text></svg>k\u{f6}rte</p>",
                "<p>alma k\u{f6}rte</p>",
            ),
            // The space takes the mark of the word in front of it, and none is
            // left around the space alone.
            (
                "<p>alma<strong><button> </button></strong>k\u{f6}rte</p>",
                "<p>alma k\u{f6}rte</p>",
            ),
            // A box with nothing in it.
            (
                "<h2>alma<button></button>k\u{f6}rte</h2>",
                "<h2>alma k\u{f6}rte</h2>",
            ),
            (
                "<center>alma<button> </button>k\u{f6}rte</center>",
                "<p style=\"text-align: center\">alma k\u{f6}rte</p>",
            ),
            // The same inside another element that goes.
            (
                "<p>alma<list><button></button></list>k\u{f6}rte</p>",
                "<p>alma k\u{f6}rte</p>",
            ),
            // A picture and a frame that content-v1 refuses, and a control that N7
            // unwraps, alone and in a mark or a link that goes with it.
            (
                "<p>alma<img src=\"https://example.org/a.jpg\">k\u{f6}rte</p>",
                "<p>alma k\u{f6}rte</p>",
            ),
            (
                "<p>alma<a href=\"/x\"><img src=\"https://example.org/a.jpg\"></a>k\u{f6}rte</p>",
                "<p>alma k\u{f6}rte</p>",
            ),
            (
                "<h2>alma<iframe src=\"https://example.org/1\"></iframe>k\u{f6}rte</h2>",
                "<h2>alma k\u{f6}rte</h2>",
            ),
            (
                "<ul><li>alma<strong><input type=\"checkbox\"></strong>k\u{f6}rte</li></ul>",
                "<ul><li>alma k\u{f6}rte</li></ul>",
            ),
            (
                "<p>alma<progress>50%</progress>k\u{f6}rte</p>",
                "<p>alma 50% k\u{f6}rte</p>",
            ),
            (
                "<p>alma<img>, (<input>b)<iframe></iframe>.</p>",
                "<p>alma, (b).</p>",
            ),
            (
                "<p>al<input type=\"hidden\" value=\"1\">ma</p>",
                "<p>alma</p>",
            ),
            // In front of a closing mark only white space, a `br` or a block in
            // the element leaves one.
            ("<p>alma<button></button>.</p>", "<p>alma.</p>"),
            ("<p>alma<button> </button>.</p>", "<p>alma .</p>"),
            // The parser ends the paragraph of the first word at the `p`.
            (
                "alma<xml><p></p></xml>k\u{f6}rte",
                "<p>alma</p><p></p><p>k\u{f6}rte</p><p></p>",
            ),
            (
                "alma<xml><p></p></xml>k\u{f6}rte<xml><p></p></xml>barack",
                "<p>alma</p><p></p><p>k\u{f6}rte barack</p><p></p>",
            ),
            // Nothing that a reader saw, and nothing between two words.
            ("<p>al<script> </script>ma</p>", "<p>alma</p>"),
            (
                "<p>alma</p><button><br></button><p>k\u{f6}rte</p>",
                "<p>alma</p><p>k\u{f6}rte</p>",
            ),
        ] {
            let out = normalise(raw, &SANITIZER).expect("a body that settles");
            assert_eq!(out.html, expected, "{raw}");
            assert_eq!(out.report.count(Rule::WhiteSpaceCollapsed), 0, "{raw}");
        }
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

        /// Two words stay two where a reader saw anything of an element that the
        /// import takes away, and one word stays one where no reader did. The
        /// space comes alone, and it settles.
        #[test]
        fn what_goes_leaves_the_words_that_a_reader_saw((raw, read) in arb_removed(true, true)) {
            let out = imported(&raw)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: refused: {error}")))?;
            prop_assert_eq!(
                html_to_search_text(&out.html),
                words_read(&read),
                "{:?} -> {:?}",
                raw,
                out.html
            );
            prop_assert_eq!(problem_of(&out.html), None, "{:?} -> {:?}", raw, out.html);
            let again = normalise(&out.html, &SANITIZER).expect("the output settles");
            prop_assert_eq!(&again.html, &out.html, "{:?}", raw);
            prop_assert!(!again.report.has_hits(), "{:?}: {:?}", raw, again.report);
        }

        /// No rule counts the space, as white space that the body never had. A
        /// `center` inside a mark leaves a space of N3's own, which N7's parse
        /// may put at the end of a line in the same way.
        #[test]
        fn the_space_for_what_goes_is_no_rule_hit((raw, _) in arb_removed(true, false)) {
            let out = imported(&raw)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: refused: {error}")))?;
            if out.report.count(Rule::CenterAlignmentDropped) > 0 {
                return Ok(());
            }
            for rule in [Rule::WhiteSpaceCollapsed, Rule::BlockWhiteSpaceRemoved] {
                prop_assert_eq!(out.report.count(rule), 0, "{:?} -> {:?}", raw, out.html);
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
