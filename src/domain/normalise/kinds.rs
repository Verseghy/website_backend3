//! What each node of a legacy body is to N5b's table and structure rules
//! (`tables.rs`, `structure.rs`, `text_blocks.rs`).
//!
//! The rules rebuild the shape that the admin's editor gives a body when it
//! loads one (data-migration.md §7.1, N5b (3) and (4)). For that they ask of
//! each node whether the editor reads it as a block or as part of a line of
//! text, and whether a reader sees anything of it. This module answers for
//! every node of a parsed body, content-v1 or not, because the rules run
//! before N7: a `div` is still a `div` here. Three answers need a word:
//!
//! - **Blocks outside content-v1** ([`Block::Foreign`]) are the ones that
//!   the search text sets apart ([`BLOCK_ELEMENTS`]): a browser shows their
//!   text on lines of its own. N7 unwraps them.
//! - **What N7 removes with its content** ([`Kind::Unseen`]): comments, SVG
//!   and `MathML`, and the elements of the sanitiser's two lists. The rules
//!   never look inside one, and it neither joins nor parts the text around
//!   it. An `img` and an `iframe` count as unseen too: by the time these
//!   rules run, N5b has put every one that N7 keeps into a paragraph of its
//!   own (`image_layout.rs`), so any other is one that N7 removes.
//! - **Every other element outside content-v1** is inline, as it is in a
//!   browser: `font`, `code`, `o:p`. N7 unwraps it.
//!
//! **A block that goes.** A browser starts a new line at a block, so
//! `a<center></center>b` shows two words. A rule of any step that takes such
//! an element away does it with [`remove_block`], which puts a space where
//! nothing else would part the words. (No rule needs it where the text on
//! either side is in a block of its own. A heading that rule 3 of
//! `structure.rs` splits with nothing left gives the text on either side such
//! a block, so it leaves no space.)
//!
//! Like everything under `src/domain/`, the module is pure (ADR 0008).

use ego_tree::{NodeId, NodeRef};
use html5ever::tendril::StrTendril;
use scraper::node::Text;
use scraper::{Html, Node};

use super::dom::{self, Direction};
use crate::domain::rich_text::policy::REMOVED_WITH_CONTENT;
use crate::domain::rich_text::report::AMMONIA_FOREIGN_TAGS;
use crate::domain::rich_text::search_text::BLOCK_ELEMENTS;

/// What a node is (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Text that holds only ASCII white space, or nothing.
    Blank,
    /// Other text, a mark, a `br` or another inline element.
    Inline,
    /// What nobody sees and N7 removes, and an image or an embed.
    Unseen,
    /// A block element.
    Block(Block),
}

/// The kinds of block that the rules tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Block {
    /// `p`, which holds a line of text or an image or embed.
    Paragraph,
    /// `h1` to `h4`.
    Heading,
    /// `ul` and `ol`.
    List,
    /// `li`.
    Item,
    /// `blockquote`.
    Quote,
    /// `td` and `th`.
    Cell,
    /// `table`.
    Table,
    /// What stands between a table and its cells, or beside them: `tbody`,
    /// `thead`, `tfoot`, `tr`, `caption`, `colgroup` and `col`.
    TablePart,
    /// `hr`.
    Line,
    /// A block that content-v1 does not have and N7 unwraps.
    Foreign,
    /// `plaintext`, whose content the rules leave to N7: its start tag turns
    /// everything after it into text, so nothing may be put behind it.
    Raw,
}

/// What `node` is.
///
/// - `node`: a node of a parsed body, outside every [`Kind::Unseen`] one.
pub(super) fn kind(node: NodeRef<'_, Node>) -> Kind {
    match node.value() {
        Node::Text(text) if dom::is_white_space(text) => Kind::Blank,
        Node::Text(_) => Kind::Inline,
        // A foreign element, an SVG for example, has no HTML name.
        Node::Element(_) => dom::html_name(node).map_or(Kind::Unseen, kind_of_name),
        _ => Kind::Unseen,
    }
}

/// What an HTML element with the tag name `name` is.
///
/// - `name`: a lower-case tag name.
fn kind_of_name(name: &str) -> Kind {
    let block = match name {
        "p" => Block::Paragraph,
        "h1" | "h2" | "h3" | "h4" => Block::Heading,
        "ul" | "ol" => Block::List,
        "li" => Block::Item,
        "blockquote" => Block::Quote,
        "td" | "th" => Block::Cell,
        "table" => Block::Table,
        "tbody" | "thead" | "tfoot" | "tr" | "caption" | "colgroup" | "col" => Block::TablePart,
        "hr" => Block::Line,
        "plaintext" => Block::Raw,
        "img" | "iframe" => return Kind::Unseen,
        _ if REMOVED_WITH_CONTENT.contains(&name) || AMMONIA_FOREIGN_TAGS.contains(&name) => {
            return Kind::Unseen;
        }
        _ if BLOCK_ELEMENTS.contains(&name) => Block::Foreign,
        _ => return Kind::Inline,
    };
    Kind::Block(block)
}

/// Whether a line of text or a block stands in the node `id`: text other than
/// ASCII white space, a `br` or a block, itself or below it.
///
/// - `html`: a parsed body.
/// - `id`: a node of it.
pub(super) fn shows(html: &Html, id: NodeId) -> bool {
    let mut stack = vec![id];
    while let Some(id) = stack.pop() {
        let node = dom::node(html, id);
        match kind(node) {
            Kind::Blank | Kind::Unseen => continue,
            Kind::Block(_) => return true,
            Kind::Inline => {}
        }
        if node.value().is_text() || dom::html_name(node) == Some("br") {
            return true;
        }
        stack.extend(dom::children(html, id));
    }
    false
}

/// A stretch of the children of a block: a block, or the inline nodes
/// between two blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Segment {
    /// The nodes of one line of text, and whether a reader sees anything of
    /// them ([`shows`]).
    Run(Vec<NodeId>, bool),
    /// A block, and which kind it is.
    Block(NodeId, Block),
}

/// The children of `parent` as segments, in order.
///
/// - `html`: a parsed body.
/// - `parent`: a node of it none of whose inline children holds a block
///   (`structure.rs` sees to that first).
pub(super) fn segments(html: &Html, parent: NodeId) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut run = Vec::new();
    let flush = |run: &mut Vec<NodeId>, segments: &mut Vec<Segment>| {
        if !run.is_empty() {
            let shown = run.iter().any(|&id| shows(html, id));
            segments.push(Segment::Run(std::mem::take(run), shown));
        }
    };
    for id in dom::children(html, parent) {
        if let Kind::Block(block) = kind(dom::node(html, id)) {
            flush(&mut run, &mut segments);
            segments.push(Segment::Block(id, block));
        } else {
            run.push(id);
        }
    }
    flush(&mut run, &mut segments);
    segments
}

/// Every block of `html` with its kind, in document order. The walk goes
/// into blocks and inline elements alike, and past everything unseen and what
/// a `plaintext` holds.
///
/// - `html`: a parsed body.
pub(super) fn blocks(html: &Html) -> Vec<(NodeId, Block)> {
    let mut blocks = Vec::new();
    let mut stack = dom::children(html, dom::content(html));
    stack.reverse();
    while let Some(id) = stack.pop() {
        match kind(dom::node(html, id)) {
            Kind::Blank | Kind::Unseen => continue,
            Kind::Inline => {}
            Kind::Block(block) => {
                blocks.push((id, block));
                if block == Block::Raw {
                    continue;
                }
            }
        }
        let mut children = dom::children(html, id);
        children.reverse();
        stack.append(&mut children);
    }
    blocks
}

/// Takes the block `id` away with `remove`, and puts a space on each side of
/// it where nothing else parts two words then (see "A block that goes" in the
/// module documentation).
///
/// - `html`: a parsed body.
/// - `id`: a block of it.
/// - `remove`: takes the element out of the tree; what was in it may stay in
///   its place.
pub(super) fn remove_block(html: &mut Html, id: NodeId, remove: impl FnOnce(&mut Html)) {
    let space = || {
        Node::Text(Text {
            text: StrTendril::from(" "),
        })
    };
    let before = dom::insert_before(html, id, space());
    let after = dom::insert_after(html, id, space());
    remove(html);
    for space in [before, after] {
        if !parts_words(html, space) {
            dom::detach(html, space);
        }
    }
}

/// Whether two words would run together without the node `id`.
///
/// The walks in both directions take turns, and the first one that finds no
/// word ends both. So the work is that of the shorter one, and a row of
/// blocks that go one after another does not walk the same nodes again and
/// again.
///
/// - `html`: a parsed body.
/// - `id`: a text node of it.
fn parts_words(html: &Html, id: NodeId) -> bool {
    let node = dom::node(html, id);
    let mut walks = [Direction::Back, Direction::Forward].map(|direction| Walk {
        at: node,
        enter: false,
        direction,
    });
    let mut found = [false; 2];
    while found != [true; 2] {
        for (walk, found) in walks.iter_mut().zip(&mut found) {
            if !*found {
                match walk.step() {
                    None => {}
                    Some(true) => *found = true,
                    Some(false) => return false,
                }
            }
        }
    }
    true
}

/// A walk along a line of text, to the nearest character.
#[derive(Debug)]
struct Walk<'a> {
    /// The node that the walk has come to.
    at: NodeRef<'a, Node>,
    /// Whether the walk still has to look at that node, or is past it.
    enter: bool,
    /// Where the walk goes.
    direction: Direction,
}

impl Walk<'_> {
    /// Goes one node on. `Some` ends the walk: whether a word stands there,
    /// or white space or the end of the line.
    fn step(&mut self) -> Option<bool> {
        if !self.enter {
            if let Some(next) = dom::neighbour(self.at, self.direction) {
                self.at = next;
                self.enter = true;
                return None;
            }
            // Out of an inline element, the line goes on.
            return match dom::parent(self.at) {
                Some(parent) if kind(parent) == Kind::Inline => {
                    self.at = parent;
                    None
                }
                _ => Some(false),
            };
        }
        if let Node::Text(text) = self.at.value() {
            let nearest = match self.direction {
                Direction::Back => text.chars().next_back(),
                Direction::Forward => text.chars().next(),
            };
            self.enter = false;
            return nearest.map(|character| !character.is_whitespace());
        }
        match kind(self.at) {
            Kind::Block(_) => return Some(false),
            Kind::Inline if dom::html_name(self.at) == Some("br") => return Some(false),
            Kind::Inline => {
                if let Some(child) = dom::nearest_child(self.at, self.direction) {
                    self.at = child;
                    return None;
                }
            }
            Kind::Blank | Kind::Unseen => {}
        }
        self.enter = false;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::rich_text::policy::ELEMENTS;
    use crate::domain::rich_text::search_text::html_to_search_text;
    use proptest::prelude::*;

    /// What the first node of `body` is.
    fn first(body: &str) -> Kind {
        let html = dom::parse(body);
        let first = dom::children(&html, dom::content(&html))[0];
        kind(dom::node(&html, first))
    }

    /// `body` without its first element `name`, whose content stays when
    /// `keep` says so.
    fn without(body: &str, name: &str, keep: bool) -> String {
        let mut html = dom::parse(body);
        let id = dom::elements_named(&html, name)[0];
        remove_block(&mut html, id, |html| {
            if keep {
                dom::unwrap(html, id);
            } else {
                dom::detach(html, id);
            }
        });
        dom::serialise(&html)
    }

    #[test]
    fn a_block_that_goes_leaves_a_space_only_between_two_words() {
        for (body, kept, gone) in [
            // Nothing but the block parted the words.
            ("a<div></div>b", "a b", "a b"),
            ("a<div>b</div>c", "a b c", "a c"),
            ("a<div><i>b</i></div>c", "a <i>b</i> c", "a c"),
            // The walks go through inline elements, comments and images.
            (
                "<b>a<i></i></b><u><!-- x --><div></div></u><s><img>b</s>",
                "<b>a<i></i></b><u><!-- x --> </u><s><img>b</s>",
                "<b>a<i></i></b><u><!-- x --> </u><s><img>b</s>",
            ),
            // White space, a line break, another block or the end of the
            // line parts them already.
            ("a <div></div>b", "a b", "a b"),
            ("a<div></div>&nbsp;b", "a&nbsp;b", "a&nbsp;b"),
            ("a<br><div></div>b", "a<br>b", "a<br>b"),
            ("a<div></div><p>b</p>", "a<p>b</p>", "a<p>b</p>"),
            ("<div>a</div>", "a", ""),
            ("a<div></div>", "a", "a"),
            ("<h2>a</h2><div></div>b", "<h2>a</h2>b", "<h2>a</h2>b"),
        ] {
            assert_eq!(without(body, "div", true), kept, "{body}");
            assert_eq!(without(body, "div", false), gone, "{body}");
        }
    }

    #[test]
    fn text_is_blank_only_when_a_browser_collapses_all_of_it() {
        assert_eq!(first(" \n\t"), Kind::Blank);
        assert_eq!(first("&nbsp;"), Kind::Inline);
        assert_eq!(first("a"), Kind::Inline);
    }

    #[test]
    fn what_n7_removes_with_its_content_is_unseen() {
        for body in [
            "<!-- x -->",
            "<script>x</script>",
            "<svg><text>x</text></svg>",
            "<math><mi>x</mi></math>",
            "<button>x</button>",
            "<list>x</list>",
            r#"<img src="https://example.org/a.jpg">"#,
            r#"<iframe src="https://example.org/"></iframe>"#,
        ] {
            assert_eq!(first(body), Kind::Unseen, "{body}");
        }
    }

    #[test]
    fn every_content_v1_element_has_a_kind_of_its_own() {
        for element in ELEMENTS {
            let kind = kind_of_name(element.name);
            let expected = match element.name {
                "strong" | "em" | "u" | "s" | "sub" | "sup" | "br" | "span" | "a" => Kind::Inline,
                "img" | "iframe" => Kind::Unseen,
                _ => {
                    assert!(
                        matches!(kind, Kind::Block(block)
                            if !matches!(block, Block::Foreign | Block::Raw)),
                        "{}",
                        element.name
                    );
                    continue;
                }
            };
            assert_eq!(kind, expected, "{}", element.name);
        }
    }

    #[test]
    fn a_block_that_content_v1_does_not_have_is_foreign_and_any_other_element_inline() {
        for name in [
            "div", "section", "dl", "dd", "pre", "xmp", "center", "h5", "menu",
        ] {
            assert_eq!(kind_of_name(name), Kind::Block(Block::Foreign), "{name}");
        }
        for name in ["font", "code", "o:p", "label", "input", "wbr"] {
            assert_eq!(kind_of_name(name), Kind::Inline, "{name}");
        }
        assert_eq!(kind_of_name("plaintext"), Kind::Block(Block::Raw));
    }

    #[test]
    fn children_fall_into_runs_and_blocks() {
        let html = dom::parse("a<b>b</b> <p>c</p> <!-- d --><hr><strong><br></strong>");
        let shape: Vec<_> = segments(&html, dom::content(&html))
            .into_iter()
            .map(|segment| match segment {
                Segment::Run(nodes, shown) => (nodes.len(), Some(shown), None),
                Segment::Block(_, block) => (1, None, Some(block)),
            })
            .collect();
        assert_eq!(
            shape,
            [
                (3, Some(true), None),
                (1, None, Some(Block::Paragraph)),
                (2, Some(false), None),
                (1, None, Some(Block::Line)),
                (1, Some(true), None),
            ]
        );
    }

    #[test]
    fn blocks_come_in_document_order_from_inside_inline_elements_but_not_from_unseen_ones() {
        let html = dom::parse(
            "<strong><h2>a</h2></strong><ul><li>b<hr></li></ul><button><p>c</p></button><div></div>",
        );
        let kinds: Vec<Block> = blocks(&html).into_iter().map(|(_, block)| block).collect();
        assert_eq!(
            kinds,
            [
                Block::Heading,
                Block::List,
                Block::Item,
                Block::Line,
                Block::Foreign
            ]
        );
    }

    proptest! {
        /// A block that goes joins no two words and parts none.
        #[test]
        fn a_block_that_goes_keeps_every_word(
            parts in prop::collection::vec(
                prop::sample::select(vec![
                    "a", "b ", " c", "&nbsp;", "<br>", "<p>x</p>", "<b>", "</b>", "<i></i>",
                    "<!-- x -->", "<div>", "</div>", "<div></div>", "<img src=\"/a.jpg\">",
                ]),
                0..14,
            ),
        ) {
            let body = format!("{}<div>", parts.concat());
            let once = dom::serialise(&dom::parse(&body));
            prop_assert_eq!(
                html_to_search_text(&without(&once, "div", true)),
                html_to_search_text(&once),
                "{:?}",
                once
            );
        }

        /// Every child is in one segment, in its order, and no two runs stand
        /// side by side.
        #[test]
        fn segments_hold_every_child_once(
            parts in prop::collection::vec(
                prop::sample::select(vec![
                    "a", " ", "&nbsp;", "<br>", "<hr>", "<p>x</p>", "<b>x</b>", "<!-- x -->",
                    "<div></div>", "<em> </em>",
                ]),
                0..12,
            ),
        ) {
            let html = dom::parse(&parts.concat());
            let root = dom::content(&html);
            let segments = segments(&html, root);
            let ids: Vec<NodeId> = segments
                .iter()
                .flat_map(|segment| match segment {
                    Segment::Run(nodes, _) => nodes.clone(),
                    Segment::Block(id, _) => vec![*id],
                })
                .collect();
            prop_assert_eq!(ids, dom::children(&html, root));
            for pair in segments.windows(2) {
                prop_assert!(!matches!(pair, [Segment::Run(..), Segment::Run(..)]));
            }
        }
    }
}
