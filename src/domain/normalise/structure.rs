//! N5b's rules for the blocks of a body: what may stand in what, and where a
//! line of text needs a paragraph around it (data-migration.md §7.1, N5b (4);
//! editor.md §3.7, "Tightening", and §9).
//!
//! The admin's editor has a schema: its document holds blocks only, a list
//! holds items, an item starts with a paragraph. What a legacy body has in
//! another shape changes when the editor loads it. The rules give the body a
//! shape that the editor returns byte for byte, in this order, each over the
//! whole body:
//!
//! 1. **A mark around blocks** goes into every line of text inside them
//!    ([`Rule::MarkAroundBlockMoved`]): `<strong><p>a</p></strong>` becomes
//!    `<p><strong>a</strong></p>`, and a link around a table links the text
//!    of each cell.
//! 2. **A block that content-v1 does not have** (`div`, `dt`, `pre`) gives
//!    each line of text in it a paragraph
//!    ([`Rule::LooseContentWrapped`]), so that N7's unwrap joins no two
//!    lines.
//! 3. **A heading that holds blocks** is split around them, as is a
//!    paragraph that a `caption` left ([`Rule::TextBlockSplit`]). Every line
//!    of text and every paragraph inside a heading becomes a heading of its
//!    own. The editor ends the heading at the first block and makes the rest
//!    paragraphs; the import keeps what a reader sees as a heading
//!    (data-migration.md §7.4, reading (b); research: DECISIONS R89 (D409)).
//!    A heading of which nothing is left still ends the line in front of it
//!    (below, "The line that a split heading ends").
//! 4. **A list holds items only.** A nested list goes into the item before
//!    it, as a browser shows it; anything else gets an item of its own
//!    ([`Rule::ListContentMoved`]). A list without an item goes
//!    ([`Rule::ListEmptyRemoved`]). Items outside a list get a `ul`
//!    ([`Rule::ListItemWrapped`]).
//! 5. **A line of text has its paragraph where it needs one**: at the top
//!    level, and beside a block in a cell, an item or a quote
//!    ([`Rule::LooseContentWrapped`]). Where it is the only thing, or stands
//!    in front of an item's nested lists, it has none
//!    ([`Rule::ParagraphTightened`]); a paragraph with an alignment keeps
//!    it, but for a cell's, whose alignment goes to the cell
//!    ([`Rule::CellAlignmentMoved`]). An item that starts with another block
//!    gets an empty paragraph in front ([`Rule::ListItemParagraphAdded`]).
//!    For a nested list that is the maintainer's answer to D148; for a
//!    heading, a table, a quote or a line the same reading applies, because
//!    the editor would take the block out of the list
//!    (data-migration.md §7.4, reading (c); research: DECISIONS R89 (D409)).
//! 6. **Every line of text** gets its marks and its white space
//!    (`text_blocks.rs`), and white space between blocks goes
//!    ([`Rule::BlockWhiteSpaceRemoved`]).
//!
//! **Before N7.** N7 has to see every element and attribute that content-v1
//! does not have, once (D146, D168). So a rule never drops an element with
//! its attributes:
//!
//! - a mark, or a block that content-v1 does not have, stays, empty, when a
//!   rule empties it, and N7 unwraps or lists it. The rules read an empty
//!   block of that kind as a border between two lines of text and as nothing
//!   else;
//! - a heading that was split, a list without an item and an empty paragraph
//!   in a heading cannot stay, because N7 would store them empty. They go
//!   beside the body ([`dom::set_aside`]), where N7 lists what they carried.
//!   The parts of a heading get only its name and the declarations that
//!   content-v1 keeps, so nothing is listed once for each part;
//! - a paragraph with an attribute for N7 is tightened in the next pass.
//!
//! **The line that a split heading ends.** A browser starts a new line at a
//! heading, also at one that shows nothing, so `a<h2><p></p></h2>b` shows two
//! lines. Rule 3 leaves nothing of that heading, and the two texts would then
//! be one line, `ab`. So the rule leaves an empty `div` in the place of every
//! block that it splits: a border of the kind above, which the rules after it
//! read as the end of a line. Each text gets the paragraph or the item that it
//! would get beside any other block, `<p>a</p><p>b</p>`, and no space is
//! written, because the words are on two lines
//! (data-migration.md §7.4, "Text and blocks"; research: DECISIONS R90
//! (D419)). The borders go before rule 6, so N7 never sees one. They stay out
//! of the rows of items outside a list, which a heading that shows nothing
//! does not part.
//! `kinds.rs`, "A block that goes", is for the blocks that leave a space.
//!
//! **Cost.** Each rule walks the body a constant number of times, and an
//! edit moves a node to its new parent once, because the outer element
//! gives up its children before an inner one does. The copies of a mark and
//! of a split heading come out of the pass's [`Growth`]. Like everything
//! under `src/domain/`, the module is pure (ADR 0008).

use std::collections::HashSet;

use ego_tree::NodeId;
use html5ever::{LocalName, local_name};
use scraper::node::Element;
use scraper::{Html, Node};

use super::NormaliseError;
use super::blocks;
use super::dom;
use super::growth::Growth;
use super::kinds::{self, Block, Kind, Segment, kind, segments};
use super::report::{NormaliseReport, Rule};
use super::text_blocks::{self, Marks, Palette, written_bytes};
use crate::domain::rich_text::css::sanitize_style;
use crate::domain::rich_text::policy::SanitizePolicy;

/// Applies the block rules, and then the rules for each line of text, to
/// `html` (see the module documentation), and counts what they changed in
/// `report`.
///
/// - `html`: a parsed body, after N5b's table rules.
/// - `policy`: the sanitiser's policy, whose link rule judges a link.
/// - `growth`: the budget of the pass.
/// - `report`: the report of the current run.
///
/// # Errors
///
/// When the budget is spent.
pub(super) fn shape_blocks(
    html: &mut Html,
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    move_marks_into_blocks(html, policy, growth, report)?;
    open_foreign_blocks(html, report);
    let borders = split_text_blocks(html, growth, report)?;
    fill_lists(html, report);
    wrap_items(html, &borders, report);
    place_paragraphs(html, report);
    // Every line that a border ended is in a block of its own by now.
    for border in borders {
        dom::detach(html, border);
    }
    shape_text(html, policy, growth, report)
}

/// A new element `name` without attributes.
fn plain(name: LocalName) -> Element {
    dom::new_element(name, &[])
}

/// The element of the node `id`.
///
/// - `id`: an element of `html`.
fn element(html: &Html, id: NodeId) -> &Element {
    dom::node(html, id)
        .value()
        .as_element()
        .expect("a block is an element")
}

/// Rule 1 of the module documentation.
///
/// # Errors
///
/// When the budget is spent.
fn move_marks_into_blocks(
    html: &mut Html,
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    let root = dom::content(html);
    // The inline elements around a block. The walk up from a block ends at
    // the first one that is noted, so each is noted once.
    let mut around: HashSet<NodeId> = HashSet::new();
    for (id, _) in kinds::blocks(html) {
        for ancestor in dom::ancestors(dom::node(html, id)) {
            if ancestor.id() == root
                || kind(ancestor) != Kind::Inline
                || !around.insert(ancestor.id())
            {
                break;
            }
        }
    }
    if around.is_empty() {
        return Ok(());
    }
    let mut palette = Palette::default();
    // Each with what N7 has to see of it, an outer one before an inner one.
    let mut opened: Vec<(NodeId, Option<Element>)> = Vec::new();
    let mut stack = vec![(root, Marks::default())];
    while let Some((parent, marks)) = stack.pop() {
        let mut runs: Vec<Vec<NodeId>> = vec![Vec::new()];
        for child in dom::children(html, parent) {
            let is_around = around.contains(&child);
            match kind(dom::node(html, child)) {
                Kind::Block(block) => {
                    if block != Block::Raw {
                        stack.push((child, marks));
                    }
                }
                _ if is_around => {
                    let element = element(html, child);
                    let (inner, rest) = match text_blocks::read_mark(element, policy) {
                        Some(reading) => (palette.enter(marks, &reading, child).0, reading.rest),
                        None => (marks, Some(element.clone())),
                    };
                    opened.push((child, rest));
                    stack.push((child, inner));
                }
                _ => {
                    runs.last_mut().expect("one run is open").push(child);
                    continue;
                }
            }
            runs.push(Vec::new());
        }
        if marks.is_empty() {
            continue;
        }
        for run in runs {
            if run.iter().any(|&id| kinds::shows(html, id)) {
                palette.wrap(html, &run, marks, growth)?;
            }
        }
    }
    for (id, rest) in opened {
        if let Some(rest) = rest {
            dom::insert_before(html, id, Node::Element(rest));
        }
        dom::unwrap(html, id);
        report.record(Rule::MarkAroundBlockMoved);
    }
    Ok(())
}

/// Rule 2 of the module documentation. The block itself stays in front of
/// its content, empty, for N7.
fn open_foreign_blocks(html: &mut Html, report: &mut NormaliseReport) {
    for (id, block) in kinds::blocks(html) {
        if block != Block::Foreign {
            continue;
        }
        let segments = segments(html, id);
        if segments.is_empty() {
            continue;
        }
        for segment in segments {
            if let Segment::Run(run, true) = segment {
                wrap_in_paragraph(html, &run, report);
            }
        }
        let shell = element(html, id).clone();
        dom::insert_before(html, id, Node::Element(shell));
        dom::unwrap(html, id);
    }
}

/// Puts the line of text `run` into a paragraph.
fn wrap_in_paragraph(html: &mut Html, run: &[NodeId], report: &mut NormaliseReport) {
    dom::wrap(html, run, plain(local_name!("p")));
    report.record(Rule::LooseContentWrapped);
}

/// Rule 3 of the module documentation. An outer element comes before the
/// ones inside it, whose names are read when their turn comes.
///
/// Returns the borders that it left, one in the place of each block that it
/// split (see "The line that a split heading ends" in the module
/// documentation). The caller takes them out of the body.
///
/// # Errors
///
/// When the budget is spent.
fn split_text_blocks(
    html: &mut Html,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<HashSet<NodeId>, NormaliseError> {
    let mut borders = HashSet::new();
    for (id, block) in kinds::blocks(html) {
        if !matches!(block, Block::Paragraph | Block::Heading) {
            continue;
        }
        let segments = segments(html, id);
        if !segments
            .iter()
            .any(|segment| matches!(segment, Segment::Block(..)))
        {
            continue;
        }
        let part = part_of(element(html, id));
        for segment in segments {
            match segment {
                Segment::Run(run, true) => {
                    growth.take(written_bytes(&part))?;
                    let part = dom::insert_before(html, id, Node::Element(part.clone()));
                    dom::append(html, part, &run);
                }
                Segment::Block(inner, Block::Paragraph)
                    if !dom::children(html, inner)
                        .iter()
                        .any(|&child| kinds::shows(html, child)) =>
                {
                    // An empty paragraph in a heading shows nothing.
                    for child in dom::children(html, inner) {
                        dom::move_before(html, id, child);
                    }
                    dom::set_aside(html, inner);
                }
                Segment::Block(inner, Block::Paragraph) => {
                    growth.take(written_bytes(&part))?;
                    dom::edit_element(html, inner, |inner| continue_as(inner, &part));
                    dom::move_before(html, id, inner);
                }
                Segment::Run(rest, false) => {
                    for node in rest {
                        dom::move_before(html, id, node);
                    }
                }
                Segment::Block(inner, _) => dom::move_before(html, id, inner),
            }
        }
        let border = Node::Element(plain(local_name!("div")));
        borders.insert(dom::insert_before(html, id, border));
        dom::set_aside(html, id);
        report.record(Rule::TextBlockSplit);
    }
    Ok(borders)
}

/// The element that each part of the split text block `whole` gets: its name
/// and the declarations that content-v1 keeps, in their canonical form. The
/// rest is N7's to list, from the block itself.
fn part_of(whole: &Element) -> Element {
    let name = &whole.name.local;
    let style = sanitize_style(name, whole.attr("style").unwrap_or_default()).css;
    let style = style.as_deref().map(|style| ("style", style));
    dom::new_element(name.clone(), style.as_slice())
}

/// Makes the paragraph `inner` a part of the text block that held it: it
/// gets the name and, in front of its own `style`, the style, so that it
/// keeps an alignment that it inherited.
///
/// - `part`: what [`part_of`] returned for the text block.
fn continue_as(inner: &mut Element, part: &Element) {
    dom::rename(inner, part.name.local.clone());
    if let Some(style) = part.attr("style") {
        dom::prepend_declaration(inner, style);
    }
}

/// Rule 4 of the module documentation, for what stands in a list. An inner
/// list comes before the one around it, so that a list whose nested lists
/// were all empty is empty too.
fn fill_lists(html: &mut Html, report: &mut NormaliseReport) {
    for (id, block) in kinds::blocks(html).into_iter().rev() {
        if block != Block::List {
            continue;
        }
        let mut last_item = None;
        for segment in segments(html, id) {
            let run = match segment {
                Segment::Block(item, Block::Item) => {
                    last_item = Some(item);
                    continue;
                }
                Segment::Run(_, false) | Segment::Block(_, Block::Foreign | Block::Raw) => continue,
                Segment::Block(list, Block::List) => {
                    if let Some(item) = last_item {
                        dom::append(html, item, &[list]);
                        report.record(Rule::ListContentMoved);
                        continue;
                    }
                    vec![list]
                }
                Segment::Run(run, true) => run,
                Segment::Block(inner, _) => vec![inner],
            };
            last_item = Some(dom::wrap(html, &run, plain(local_name!("li"))));
            report.record(Rule::ListContentMoved);
        }
        if last_item.is_none() {
            kinds::remove_block(html, id, |html| dom::unwrap(html, id));
            dom::set_aside(html, id);
            report.record(Rule::ListEmptyRemoved);
        }
    }
}

/// Rule 4 of the module documentation, for the items outside a list: each
/// row of them, with nothing that shows between them, gets one `ul`.
///
/// - `borders`: what [`split_text_blocks`] returned; none of them shows.
fn wrap_items(html: &mut Html, borders: &HashSet<NodeId>, report: &mut NormaliseReport) {
    let mut parents = Vec::new();
    let mut seen = HashSet::new();
    for (id, block) in kinds::blocks(html) {
        if block != Block::Item {
            continue;
        }
        let parent = dom::parent(dom::node(html, id)).expect("a block has a parent");
        if kind(parent) != Kind::Block(Block::List) && seen.insert(parent.id()) {
            parents.push(parent.id());
        }
    }
    for parent in parents {
        // The items of the open row, and what stands behind the last one.
        let mut row: Vec<NodeId> = Vec::new();
        let mut behind: Vec<NodeId> = Vec::new();
        let mut rows = Vec::new();
        for segment in segments(html, parent) {
            match segment {
                Segment::Block(item, Block::Item) => {
                    row.append(&mut behind);
                    row.push(item);
                }
                Segment::Run(rest, false) if !row.is_empty() => behind.extend(rest),
                Segment::Block(border, _) if !row.is_empty() && borders.contains(&border) => {
                    behind.push(border);
                }
                _ => {
                    behind.clear();
                    rows.push(std::mem::take(&mut row));
                }
            }
        }
        rows.push(row);
        for row in rows.iter().filter(|row| !row.is_empty()) {
            dom::wrap(html, row, plain(local_name!("ul")));
            report.record(Rule::ListItemWrapped);
        }
    }
}

/// What a reader sees of a container's content: a line of text or a block.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// The nodes of a line of text.
    Text(Vec<NodeId>),
    /// A block and its kind.
    Block(NodeId, Block),
}

/// Rule 5 of the module documentation.
fn place_paragraphs(html: &mut Html, report: &mut NormaliseReport) {
    let containers = std::iter::once((dom::content(html), None)).chain(
        kinds::blocks(html)
            .into_iter()
            .filter(|(_, block)| matches!(block, Block::Quote | Block::Item | Block::Cell))
            .map(|(id, block)| (id, Some(block))),
    );
    for (id, container) in containers {
        let parts: Vec<Part> = segments(html, id)
            .into_iter()
            .filter_map(|segment| match segment {
                Segment::Run(run, shown) => shown.then_some(Part::Text(run)),
                Segment::Block(_, Block::Foreign) => None,
                Segment::Block(id, block) => Some(Part::Block(id, block)),
            })
            .collect();
        // Whether the first part stands without a paragraph.
        let tight = match container {
            None => false,
            Some(Block::Item) => parts
                .iter()
                .skip(1)
                .all(|part| matches!(part, Part::Block(_, Block::List))),
            Some(_) => parts.len() == 1,
        };
        for (at, part) in parts.iter().enumerate() {
            if let Part::Text(run) = part
                && !(tight && at == 0)
            {
                wrap_in_paragraph(html, run, report);
            }
        }
        match parts.first() {
            Some(&Part::Block(paragraph, Block::Paragraph)) if tight => {
                let in_cell = container == Some(Block::Cell);
                tighten(
                    html,
                    paragraph,
                    in_cell.then_some(id),
                    parts.len() > 1,
                    report,
                );
            }
            Some(&Part::Block(first, block))
                if container == Some(Block::Item)
                    && !matches!(block, Block::Paragraph | Block::Raw) =>
            {
                dom::insert_before(html, first, Node::Element(plain(local_name!("p"))));
                report.record(Rule::ListItemParagraphAdded);
            }
            _ => {}
        }
    }
}

/// Takes the `<p>` off the paragraph `paragraph`, unless it carries
/// something: an alignment outside a cell, an attribute that N7 has to see,
/// or, in front of an item's lists, the emptiness that keeps them in the
/// item (D148).
///
/// - `paragraph`: the lone paragraph of its container, or the one in front
///   of an item's lists.
/// - `cell`: the cell that holds it, which takes over its alignment.
/// - `before_lists`: whether an item's lists follow it.
fn tighten(
    html: &mut Html,
    paragraph: NodeId,
    cell: Option<NodeId>,
    before_lists: bool,
    report: &mut NormaliseReport,
) {
    let shown = |html: &Html| {
        dom::children(html, paragraph)
            .iter()
            .any(|&child| kinds::shows(html, child))
    };
    if before_lists && !shown(html) {
        return;
    }
    let mut alignment = None;
    for (name, value) in &element(html, paragraph).attrs {
        let style = sanitize_style("p", value);
        // An embed's marker and every attribute that N7 removes stay.
        if &*name.local != "style" || style.rejected > 0 {
            return;
        }
        alignment = style.css;
    }
    if let Some(alignment) = alignment {
        let Some(cell) = cell else {
            return;
        };
        dom::edit_element(html, cell, |cell| {
            // The paragraph's own alignment was the one in force.
            blocks::cut_declarations(cell, &["text-align"]);
            dom::prepend_declaration(cell, &alignment);
        });
        report.record(Rule::CellAlignmentMoved);
    }
    dom::unwrap(html, paragraph);
    report.record(Rule::ParagraphTightened);
}

/// Rule 6 of the module documentation.
///
/// # Errors
///
/// When the budget is spent.
fn shape_text(
    html: &mut Html,
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    let blocks = kinds::blocks(html);
    let root = std::iter::once((dom::content(html), None));
    for (id, block) in root.chain(blocks.into_iter().map(|(id, block)| (id, Some(block)))) {
        if matches!(block, Some(Block::Paragraph | Block::Heading)) {
            let line = dom::children(html, id);
            text_blocks::normalise(
                html,
                &line,
                Rule::WhiteSpaceCollapsed,
                policy,
                growth,
                report,
            )?;
            continue;
        }
        if block == Some(Block::Raw) {
            continue;
        }
        for segment in segments(html, id) {
            if let Segment::Run(run, shown) = segment {
                let white_space = if shown {
                    Rule::WhiteSpaceCollapsed
                } else {
                    Rule::BlockWhiteSpaceRemoved
                };
                text_blocks::normalise(html, &run, white_space, policy, growth, report)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::normalise;
    use super::super::shapes::tests::words_stay;
    use super::super::tests::SANITIZER;
    use super::*;
    use crate::domain::rich_text::SanitizeError;

    /// The structure rules over `body`: the result and the report.
    fn shaped(body: &str) -> (String, NormaliseReport) {
        let mut html = dom::parse(body);
        let mut report = NormaliseReport::default();
        shape_blocks(
            &mut html,
            &SanitizePolicy::content_v1(),
            &mut Growth::new(1 << 20),
            &mut report,
        )
        .expect("within the budget");
        (dom::serialise(&html), report)
    }

    /// Asserts that `body` becomes `expected` with exactly the hits `hits`,
    /// and that the result stays as it is.
    fn assert_shaped(body: &str, expected: &str, hits: &[(Rule, usize)]) {
        let (output, report) = shaped(body);
        assert_eq!(output, expected, "{body}");
        assert_eq!(report.hits().collect::<Vec<_>>(), hits, "{body}");
        let (again, report) = shaped(&output);
        assert_eq!(again, output, "{body}");
        assert!(!report.has_hits(), "{body}: {report:?}");
    }

    /// Asserts that the rules leave `body` alone.
    fn assert_kept(body: &str) {
        assert_shaped(body, body, &[]);
    }

    /// A table with the one cell `cell`.
    fn cell(cell: &str) -> String {
        format!("<table><tbody><tr>{cell}</tr></tbody></table>")
    }

    #[test]
    fn a_mark_around_blocks_goes_into_each_line_of_text() {
        assert_shaped(
            "<strong><h2>a</h2>b<p>c <em>d</em></p></strong>",
            "<h2><strong>a</strong></h2><p><strong>b</strong></p><p><strong>c <em>d</em></strong></p>",
            &[
                (Rule::MarkAroundBlockMoved, 1),
                (Rule::LooseContentWrapped, 1),
            ],
        );
        assert_shaped(
            "<strong><em><ul><li>a</li><li>b</li></ul></em></strong>",
            concat!(
                "<ul><li><strong><em>a</em></strong></li>",
                "<li><strong><em>b</em></strong></li></ul>",
            ),
            &[(Rule::MarkAroundBlockMoved, 2)],
        );
    }

    #[test]
    fn a_link_around_blocks_links_each_line_and_an_inner_link_wins() {
        assert_shaped(
            r#"<a href="/a"><h2>a</h2><hr></a>"#,
            r#"<h2><a href="/a">a</a></h2><hr>"#,
            &[(Rule::MarkAroundBlockMoved, 1)],
        );
        // The parser ends a link where another starts, but not across a cell.
        let table = cell(r#"<td>a</td><td><a href="/b">b</a> c</td>"#);
        assert_shaped(
            &format!(r#"<a href="/a">{table}</a>"#),
            &cell(concat!(
                r#"<td><a href="/a">a</a></td>"#,
                r#"<td><a href="/b">b</a><a href="/a"> c</a></td>"#,
            )),
            &[
                (Rule::MarkAroundBlockMoved, 1),
                (Rule::NestedMarkUnwrapped, 1),
            ],
        );
    }

    #[test]
    fn what_n7_reviews_of_a_mark_around_blocks_stays_empty() {
        let (output, _) = shaped(r#"<strong class="x"><font><p>a</p></font></strong>"#);
        assert_eq!(
            output,
            r#"<strong class="x"></strong><font></font><p><strong>a</strong></p>"#
        );
    }

    #[test]
    fn a_foreign_block_gives_each_line_a_paragraph_and_stays_empty() {
        assert_shaped(
            r#"<div class="x">a<br>b<p>c</p>d</div>"#,
            r#"<div class="x"></div><p>a<br>b</p><p>c</p><p>d</p>"#,
            &[(Rule::LooseContentWrapped, 2)],
        );
        assert_shaped(
            "<dl><dt>a</dt><dd>b</dd></dl>",
            "<dl></dl><dt></dt><p>a</p><dd></dd><p>b</p>",
            &[(Rule::LooseContentWrapped, 2)],
        );
        // One in a cell is no second part of it.
        assert_shaped(
            &cell("<td><div>a</div></td>"),
            &cell("<td><div></div>a</td>"),
            &[
                (Rule::LooseContentWrapped, 1),
                (Rule::ParagraphTightened, 1),
            ],
        );
        assert_kept("<div></div>");
    }

    #[test]
    fn a_heading_is_split_around_its_blocks() {
        assert_shaped(
            r#"<h2 style="text-align: center;">a<ul><li>b</li></ul><p>c</p> <p> </p></h2>"#,
            concat!(
                r#"<h2 style="text-align: center">a</h2><ul><li>b</li></ul>"#,
                r#"<h2 style="text-align: center">c</h2>"#,
            ),
            &[(Rule::TextBlockSplit, 1), (Rule::BlockWhiteSpaceRemoved, 1)],
        );
        assert_shaped(
            r#"<h2 style="text-align: center"><p style="text-align: right">a</p></h2>"#,
            r#"<h2 style="text-align: center; text-align: right">a</h2>"#,
            &[(Rule::TextBlockSplit, 1)],
        );
        assert_shaped("<h2><p></p></h2>", "", &[(Rule::TextBlockSplit, 1)]);
        assert_shaped(
            "<h2><em>a<h3>b</h3></em></h2>",
            "<h2><em>a</em></h2><h3><em>b</em></h3>",
            &[(Rule::MarkAroundBlockMoved, 1), (Rule::TextBlockSplit, 1)],
        );
    }

    #[test]
    fn a_heading_of_which_nothing_is_left_ends_the_line_in_front_of_it() {
        // Shrunk by proptest from the pieces of `marks.rs`, whose seed is in
        // `proptest-regressions/`: it was `<p>szövegszöveg</p>`.
        let raw = "sz&ouml;veg<h2><p></h2>sz&ouml;veg";
        let out = normalise(raw, &SANITIZER).expect("a body that settles");
        assert_eq!(out.html, "<p>szöveg</p><p>szöveg</p>");
        assert_eq!(
            out.report.hits().collect::<Vec<_>>(),
            [(Rule::TextBlockSplit, 1), (Rule::LooseContentWrapped, 2)]
        );
        assert!(!out.report.has_unplanned_removals(), "{:?}", out.report);
        // The border is gone before the marks and the white space are shaped.
        assert_shaped(
            "a<h2><p></p></h2>b",
            "<p>a</p><p>b</p>",
            &[(Rule::TextBlockSplit, 1), (Rule::LooseContentWrapped, 2)],
        );
        assert_shaped(
            "<strong>a</strong> <h2><p></p></h2> <strong>b</strong>",
            "<p><strong>a</strong></p><p><strong>b</strong></p>",
            &[
                (Rule::TextBlockSplit, 1),
                (Rule::LooseContentWrapped, 2),
                (Rule::WhiteSpaceCollapsed, 2),
            ],
        );
        // One line of text beside such a heading needs no paragraph.
        assert_shaped(
            "<blockquote><h2><p></p></h2>a<h2><p></p></h2></blockquote>",
            "<blockquote>a</blockquote>",
            &[(Rule::TextBlockSplit, 2)],
        );
        // It shows nothing, so it does not part a list from its items.
        assert_shaped(
            "<li>a</li> <h2><p></p></h2> <h3><p></p></h3><li>b</li>",
            "<ul><li>a</li><li>b</li></ul>",
            &[
                (Rule::TextBlockSplit, 2),
                (Rule::ListItemWrapped, 1),
                (Rule::BlockWhiteSpaceRemoved, 1),
            ],
        );
    }

    /// What is left between two texts where a block stood that shows none.
    #[derive(Debug, Clone, Copy)]
    pub(in crate::domain::normalise) enum Left {
        /// The end of the line: each text gets a block of its own.
        Line,
        /// A space, by `kinds::remove_block`.
        Space,
        /// The block itself, as it is stored.
        Block(&'static str),
    }

    /// Every way in which a block that shows no text can go, or stay, between
    /// two texts, and what it leaves there (data-migration.md §7.4). The
    /// generators of the properties take their emptied blocks from here
    /// (`arb_emptied_line` in `shapes.rs`).
    #[rustfmt::skip]
    pub(in crate::domain::normalise) const EMPTIED: &[(&str, Left)] = &[
        // A heading, or the paragraph of a caption, of which rule 3 leaves
        // nothing.
        ("<h2><p></p></h2>", Left::Line),
        ("<h2><p></h2>", Left::Line),
        ("<h5><p></p><p></p></h5>", Left::Line),
        ("<h2> <p> </p> </h2>", Left::Line),
        ("<h2><!-- c --><p><!-- c --></p></h2>", Left::Line),
        ("<h2><p><b></b></p></h2>", Left::Line),
        ("<h2><strong><p></p></strong></h2>", Left::Line),
        (r#"<h2 style="font-style: italic"><p></p></h2>"#, Left::Line),
        ("<h2><ul></ul></h2>", Left::Line),
        ("<h2><p></p></h2><h3><p></p></h3>", Left::Line),
        ("<h2><p></p></h2><ul></ul>", Left::Line),
        ("<ul></ul><h2><p></p></h2>", Left::Line),
        ("<ul><h2><p></p></h2></ul>", Left::Line),
        ("<center><h2><p></p></h2></center>", Left::Line),
        ("<table><caption><p></p></caption></table>", Left::Line),
        ("<table><caption><h2><p></p></h2></caption></table>", Left::Line),
        // An element outside content-v1, which rule 2 opens.
        ("<div></div>", Left::Line),
        ("<div> </div>", Left::Line),
        ("<dl><dt></dt></dl>", Left::Line),
        ("<pre></pre>", Left::Line),
        // A list without an item, a table without a cell, a `center`.
        ("<ul></ul>", Left::Space),
        ("<ol> </ol>", Left::Space),
        ("<ul><!-- c --></ul>", Left::Space),
        ("<ul><ul></ul></ul>", Left::Space),
        ("<ul></ul><ol></ol>", Left::Space),
        ("<table></table>", Left::Space),
        ("<table><tr></tr></table>", Left::Space),
        ("<table><caption> </caption></table>", Left::Space),
        ("<center></center>", Left::Space),
        ("<center> <!-- c --></center>", Left::Space),
        ("<center></center><center></center>", Left::Space),
        ("<center><ul></ul></center>", Left::Space),
        // What the editor stores when it is empty.
        ("<p></p>", Left::Block("<p></p>")),
        ("<h2></h2>", Left::Block("<h2></h2>")),
        ("<h2> </h2>", Left::Block("<h2></h2>")),
        ("<blockquote></blockquote>", Left::Block("<blockquote></blockquote>")),
        ("<blockquote><h2><p></p></h2></blockquote>", Left::Block("<blockquote></blockquote>")),
        ("<ul><li></li></ul>", Left::Block("<ul><li></li></ul>")),
        ("<hr>", Left::Block("<hr>")),
    ];

    #[test]
    fn a_block_without_text_leaves_a_line_a_space_or_itself() {
        for &(block, left) in EMPTIED {
            let (top, item) = match left {
                Left::Line => (
                    "<p>egy</p><p>két</p>".to_owned(),
                    "<ul><li><p>egy</p><p>két</p></li></ul>".to_owned(),
                ),
                Left::Space => (
                    "<p>egy két</p>".to_owned(),
                    "<ul><li>egy két</li></ul>".to_owned(),
                ),
                Left::Block(stored) => (
                    format!("<p>egy</p>{stored}<p>két</p>"),
                    format!("<ul><li><p>egy</p>{stored}<p>két</p></li></ul>"),
                ),
            };
            for (body, expected) in [
                (format!("egy{block}két"), top),
                (format!("<ul><li>egy{block}két</li></ul>"), item),
            ] {
                let out = normalise(&body, &SANITIZER)
                    .unwrap_or_else(|error| panic!("{body}: refused: {error}"));
                assert_eq!(out.html, expected, "{body}");
                let again = normalise(&out.html, &SANITIZER).expect("the output settles");
                assert_eq!(again.html, out.html, "{body}");
                assert!(!again.report.has_hits(), "{body}: {:?}", again.report);
            }
        }
    }

    #[test]
    fn no_block_without_text_joins_the_words_beside_it() {
        // Every pair of neighbours at the top level and in an item, and two
        // of them in every other place.
        const PAIRS: &[(&str, &str)] = &[
            ("egy", "két"),
            ("<strong>egy</strong>", "<strong>két</strong>"),
            (r#"<a href="/x">egy</a>"#, "két"),
            ("egy ", " két"),
            ("<p>egy</p>", "két"),
            ("egy", "<p>két</p>"),
            ("", "két"),
            ("egy", ""),
        ];
        const ALL_PAIRS: &[(&str, &str)] = &[("", ""), ("<ul><li>", "</li></ul>")];
        const TWO_PAIRS: &[(&str, &str)] = &[
            ("<li>", "</li>"),
            ("<ul>", "</ul>"),
            ("<blockquote>", "</blockquote>"),
            ("<table><tr><td>", "</td></tr></table>"),
            ("<table><caption>", "</caption><tr><td>q</td></tr></table>"),
            ("<strong>", "</strong>"),
            (r#"<a href="/x">"#, "</a>"),
            ("<center>", "</center>"),
            ("<div>", "</div>"),
            ("<h2>", "</h2>"),
        ];
        let places = ALL_PAIRS
            .iter()
            .flat_map(|place| PAIRS.iter().map(move |pair| (place, pair)))
            .chain(
                TWO_PAIRS
                    .iter()
                    .flat_map(|place| PAIRS[..2].iter().map(move |pair| (place, pair))),
            )
            .collect::<Vec<_>>();
        let image = r#"<p><img src="/storage/uploads/a.jpg" alt="g"></p>"#;
        let blocks = EMPTIED.iter().map(|(block, _)| *block).chain([image]);
        for block in blocks {
            for ((open, close), (before, after)) in &places {
                let body = format!("{open}{before}{block}{after}{close}");
                let out = normalise(&body, &SANITIZER)
                    .unwrap_or_else(|error| panic!("{body}: refused: {error}"));
                if let Err(error) = words_stay(&body, &out.html) {
                    panic!("{error}");
                }
            }
        }
    }

    /// The unplanned removals that the whole normaliser lists for `body`, and
    /// its output.
    fn reviewed(body: &str) -> (String, Vec<(String, usize)>) {
        let out = normalise(body, &SANITIZER).expect("a body that settles");
        let unplanned = out
            .report
            .unplanned_removals()
            .map(|(removal, count)| (removal.to_string(), count))
            .collect();
        (out.html, unplanned)
    }

    #[test]
    fn n7_lists_what_a_split_heading_carried_once() {
        for (body, stored, listed) in [
            // It holds a paragraph only, a list only, and text on both sides.
            (
                r#"<h2 align="center"><p>a</p></h2>"#,
                "<h2>a</h2>",
                "attribute_not_allowed h2[align]",
            ),
            (
                r#"<h2 class="x"><ul><li>a</li></ul></h2>"#,
                "<ul><li>a</li></ul>",
                "attribute_not_allowed h2[class]",
            ),
            (
                r#"<h2 id="x">a<ul><li>b</li></ul>c</h2>"#,
                "<h2>a</h2><ul><li>b</li></ul><h2>c</h2>",
                "attribute_not_allowed h2[id]",
            ),
            // An empty paragraph goes, with what it carried.
            (
                r#"<h2>a<p class="x"></p>b</h2>"#,
                "<h2>a</h2><h2>b</h2>",
                "attribute_not_allowed p[class]",
            ),
            // A caption that is split is a paragraph by then.
            (
                r#"<table><caption class="x">a<hr>b</caption></table>"#,
                "<p>a</p><hr><p>b</p>",
                "attribute_not_allowed p[class]",
            ),
        ] {
            assert_eq!(
                reviewed(body),
                (stored.to_owned(), vec![(listed.to_owned(), 1)]),
                "{body}"
            );
        }
    }

    #[test]
    fn the_parts_of_a_heading_keep_what_content_v1_keeps_of_its_style() {
        let part = r#"<h2 style="text-align: center">"#;
        let (output, unplanned) = reviewed(
            r#"<h2 style="margin: 0; text-align:center">a<hr>b<p style="text-align: left">c</p></h2>"#,
        );
        assert_eq!(
            output,
            format!(r#"{part}a</h2><hr>{part}b</h2><h2 style="text-align: left">c</h2>"#)
        );
        assert_eq!(
            unplanned,
            [("style_declaration_rejected h2[style] margin".to_owned(), 1)]
        );
        // N3 centred a heading whose own alignment content-v1 does not keep:
        // N7 plans that once, however many parts there are.
        let body = r#"<center><h2 style="text-align: start">a<hr>b</h2></center>"#;
        let out = normalise(body, &SANITIZER).expect("a body that settles");
        assert_eq!(out.html, format!("{part}a</h2><hr>{part}b</h2>"));
        assert_eq!(out.report.count(Rule::CenterAlignmentUnclear), 1);
        assert!(!out.report.has_unplanned_removals(), "{:?}", out.report);
    }

    #[test]
    fn n7_lists_what_a_list_without_an_item_carried() {
        let (output, unplanned) =
            reviewed(r#"<p>a</p><ol class="x" start="3"><ul id="y"></ul></ol><p>b</p>"#);
        assert_eq!(output, "<p>a</p><p>b</p>");
        assert_eq!(
            unplanned,
            [
                ("attribute_not_allowed ol[class]".to_owned(), 1),
                ("attribute_not_allowed ul[id]".to_owned(), 1),
            ]
        );
    }

    /// Asserts that the rules write exactly `bytes` bytes more into `body`,
    /// and refuse it when they may write one less.
    fn assert_grows_by(body: &str, bytes: usize) {
        let within = |limit| {
            let mut html = dom::parse(body);
            shape_blocks(
                &mut html,
                &SanitizePolicy::content_v1(),
                &mut Growth::new(limit),
                &mut NormaliseReport::default(),
            )
        };
        assert_eq!(within(bytes), Ok(()), "{body}");
        assert_eq!(
            within(bytes - 1),
            Err(NormaliseError::SanitiseRefused(
                SanitizeError::OutputTooLarge {
                    limit: bytes - 1,
                    actual: bytes,
                }
            )),
            "{body}"
        );
    }

    #[test]
    fn what_a_split_or_a_moved_mark_writes_is_bounded() {
        // `growth.rs`: a long link around many paragraphs.
        assert_grows_by(
            &format!(r#"<a href="/x">{}</a>"#, "<p>a</p>".repeat(6)),
            6 * r#"<a href="/x"></a>"#.len(),
        );
        // A heading with several lines of text, and with several paragraphs.
        let part = r#"<h2 style="text-align: center"></h2>"#.len();
        let heading = |content: &str| {
            format!(
                r#"<h2 style="text-align: center">{}</h2>"#,
                content.repeat(6)
            )
        };
        assert_grows_by(&heading("a<hr>"), 6 * part);
        assert_grows_by(&heading("<p>a</p>"), 6 * part);
    }

    #[test]
    fn a_list_holds_items_only() {
        assert_shaped(
            "<ul><li>a</li><ul><li>b</li></ul></ul>",
            "<ul><li>a<ul><li>b</li></ul></li></ul>",
            &[(Rule::ListContentMoved, 1)],
        );
        assert_shaped(
            "<ol><ul><li>a</li></ul></ol>",
            "<ol><li><p></p><ul><li>a</li></ul></li></ol>",
            &[
                (Rule::ListContentMoved, 1),
                (Rule::ListItemParagraphAdded, 1),
            ],
        );
        assert_shaped(
            "<ul>a<li>b</li><p>c</p></ul>",
            "<ul><li>a</li><li>b</li><li>c</li></ul>",
            &[(Rule::ListContentMoved, 2), (Rule::ParagraphTightened, 1)],
        );
    }

    #[test]
    fn a_list_without_an_item_goes() {
        for body in ["<ul></ul>", "<ol start=\"3\"></ol>"] {
            assert_shaped(body, "", &[(Rule::ListEmptyRemoved, 1)]);
        }
        assert_shaped(
            "<ul><li>a</li><ul><ul> </ul></ul></ul>",
            "<ul><li>a</li></ul>",
            &[
                (Rule::ListEmptyRemoved, 2),
                (Rule::BlockWhiteSpaceRemoved, 1),
            ],
        );
    }

    #[test]
    fn items_outside_a_list_get_one() {
        assert_shaped(
            "<li>a</li> <li>b</li><p>c</p><li>d</li>",
            "<ul><li>a</li><li>b</li></ul><p>c</p><ul><li>d</li></ul>",
            &[
                (Rule::ListItemWrapped, 2),
                (Rule::BlockWhiteSpaceRemoved, 1),
            ],
        );
    }

    #[test]
    fn a_lone_paragraph_is_tightened_only_when_it_carries_nothing() {
        let tightened = [(Rule::ParagraphTightened, 1)];
        assert_shaped(
            "<blockquote><p>a</p></blockquote>",
            "<blockquote>a</blockquote>",
            &tightened,
        );
        assert_shaped(
            "<ul><li><p>a</p></li></ul>",
            "<ul><li>a</li></ul>",
            &tightened,
        );
        assert_shaped(
            "<ul><li><p>a</p><ul><li>b</li></ul><ol><li>c</li></ol></li></ul>",
            "<ul><li>a<ul><li>b</li></ul><ol><li>c</li></ol></li></ul>",
            &tightened,
        );
        assert_shaped(&cell("<td><p>a</p></td>"), &cell("<td>a</td>"), &tightened);
        assert_shaped(&cell("<th><p></p></th>"), &cell("<th></th>"), &tightened);
        for kept in [
            r#"<blockquote><p style="text-align: right">a</p></blockquote>"#,
            r#"<ul><li><p style="text-align: right">a</p></li></ul>"#,
            "<ul><li><p>a</p><p>b</p></li></ul>",
            "<ul><li><p>a</p><h2>b</h2><ul><li>c</li></ul></li></ul>",
            "<blockquote><p>a</p><ul><li>b</li></ul></blockquote>",
            "<ul><li></li></ul>",
        ] {
            assert_kept(kept);
        }
        // What N7 has to see keeps the paragraph for this pass.
        assert_kept(&cell(r#"<td><p class="x">a</p></td>"#));
    }

    #[test]
    fn the_empty_paragraph_in_front_of_nested_lists_stays() {
        assert_kept("<ul><li><p></p><ul><li>a</li></ul></li></ul>");
        for body in [
            "<ul><li><ul><li>a</li></ul></li></ul>",
            "<ul><li>\n <ul><li>a</li></ul></li></ul>",
        ] {
            let (output, report) = shaped(body);
            assert_eq!(output, "<ul><li><p></p><ul><li>a</li></ul></li></ul>");
            assert_eq!(report.count(Rule::ListItemParagraphAdded), 1);
        }
        assert_shaped(
            "<ul><li><p> </p><ul><li>a</li></ul></li></ul>",
            "<ul><li><p></p><ul><li>a</li></ul></li></ul>",
            &[(Rule::WhiteSpaceCollapsed, 1)],
        );
    }

    #[test]
    fn an_item_that_starts_with_another_block_gets_a_paragraph_in_front() {
        for block in [
            "<h2>a</h2>",
            "<hr>",
            "<blockquote>a</blockquote>",
            &cell("<td>a</td>"),
        ] {
            assert_shaped(
                &format!("<ul><li>{block}</li></ul>"),
                &format!("<ul><li><p></p>{block}</li></ul>"),
                &[(Rule::ListItemParagraphAdded, 1)],
            );
        }
    }

    #[test]
    fn a_cell_takes_over_the_alignment_of_its_lone_paragraph() {
        assert_shaped(
            &cell(concat!(
                r#"<td style="text-align: left; width: 5px">"#,
                r#"<p style="text-align: right">a</p></td>"#,
            )),
            &cell(r#"<td style="text-align: right; width: 5px">a</td>"#),
            &[(Rule::ParagraphTightened, 1), (Rule::CellAlignmentMoved, 1)],
        );
        assert_kept(&cell(
            r#"<td><p style="text-align: right">a</p><p>b</p></td>"#,
        ));
    }

    #[test]
    fn a_line_beside_a_block_gets_a_paragraph() {
        assert_shaped(
            "a<p>b</p>&nbsp;<h2>c</h2><br><strong>d</strong>",
            "<p>a</p><p>b</p><p>&nbsp;</p><h2>c</h2><p><br><strong>d</strong></p>",
            &[(Rule::LooseContentWrapped, 3)],
        );
        assert_shaped(
            "<ul><li>a<h2>b</h2>c</li></ul>",
            "<ul><li><p>a</p><h2>b</h2><p>c</p></li></ul>",
            &[(Rule::LooseContentWrapped, 2)],
        );
        assert_shaped(
            &cell("<td>a<p>b</p></td>"),
            &cell("<td><p>a</p><p>b</p></td>"),
            &[(Rule::LooseContentWrapped, 1)],
        );
    }

    #[test]
    fn white_space_between_blocks_goes() {
        assert_shaped(
            "\n<p>a</p>\n<ul>\n<li>b</li>\n</ul><table> <tbody> <tr> <td>c</td> </tr></tbody></table>",
            "<p>a</p><ul><li>b</li></ul><table><tbody><tr><td>c</td></tr></tbody></table>",
            &[(Rule::BlockWhiteSpaceRemoved, 8)],
        );
        assert_shaped(
            r#"<p>a</p><a href="/a"> </a><p>b</p>"#,
            "<p>a</p><p>b</p>",
            &[
                (Rule::BlockWhiteSpaceRemoved, 1),
                (Rule::EmptyLinkDropped, 1),
            ],
        );
    }

    #[test]
    fn what_a_plaintext_element_holds_is_left_alone() {
        let (output, _) = shaped("<ul><strong><plaintext> a");
        assert_eq!(output, "<plaintext> a</plaintext>");
    }
}
