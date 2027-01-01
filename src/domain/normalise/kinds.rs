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
//!   and `MathML`, and the elements of the sanitiser's two lists. An `img` and
//!   an `iframe` count as unseen too: by the time these rules run, N5b has put
//!   every one that N7 keeps into a paragraph of its own (`image_layout.rs`),
//!   so any other is one that N7 removes. The rules never look inside an unseen
//!   node, and it neither joins nor parts the text around it: where a reader saw
//!   something there, [`part_words`] has put a space between the words before
//!   (below).
//! - **Every other element outside content-v1** is inline, as it is in a
//!   browser: `font`, `code`, `o:p`. N7 unwraps it.
//!
//! **A block that goes.** A browser starts a new line at a block, so
//! `a<center></center>b` shows two words. A rule of any step that takes such
//! an element away does it with [`remove_block`], which puts a space where
//! nothing else would part the words. (No rule needs it where the text on
//! either side is in a block of its own. A heading that rule 3 of
//! `structure.rs` splits with nothing left gives the text on either side such
//! a block, so it leaves no space.) The link that N2 puts into a line of text
//! asks the same question of the words beside it ([`word_beside`];
//! `embeds.rs`, "The words beside a link").
//!
//! **What goes from between two words** may be all that parted them:
//! `alma<button><br></button>körte`, `alma<img src="…">körte`. [`part_words`]
//! puts a space where nothing else on the line would part them (ADR 0148, point
//! 3). It does so for all that the import takes out of the line: what N7 removes, a
//! control that N7 unwraps, the image of at most 1×1 px that N4 removes, and the
//! image or embed that stays in the body, but that N5b moves in front of the block
//! (research: DECISIONS R98 (D461)). The search text of the legacy body and what a
//! browser shows decide. The first row that fits counts, and what an element holds
//! counts at any depth:
//!
//! | The element | The space |
//! |---|---|
//! | one that no browser shows ([`DROPPED_CONTENT`] but for the `iframe`: a `script`, a `template`), a comment, and an `input` of the type `hidden` | none, whatever it holds |
//! | one that holds white space, a `br` or a block | yes |
//! | one that holds a text, which goes with it | yes, but for a mark (below): the two words never stood side by side |
//! | one that is or holds a control or a picture ([`SHOWN_BOXES`]: a `button`, an `svg`, an `img`, an `input`) | yes, but for a mark: a browser shows a box there (research: DECISIONS R96 (D455)) |
//! | any other (an empty `math`, `xml` or `list`) | none: a browser shows nothing |
//!
//! What stands in an element of the first row, or in an `iframe`, counts for
//! nothing in the other rows.
//!
//! The first two rows and the last give the words that the search text has of
//! the legacy body, and V5 (c) asks for them. At an empty control or a picture
//! the search text has one word, because it reads them as a part of the line, and
//! V5 (c) asks for a space there only at a picture between two letters or digits.
//! So nothing asks for one in front of a mark that closes a word, or behind one
//! that opens a word, where it would only spoil the text:
//! `alma<button></button>.` becomes `alma.` ([`takes_a_space`]).
//!
//! An `input` holds nothing, so N7's unwrapping leaves nothing of it. A
//! `progress` or a `meter` may hold a text for browsers that do not know it,
//! which N7 leaves in the line. The box parted that text from the words on both
//! sides of the element, so the place behind it counts too.
//!
//! It runs once N4 and N5b's image and embed rules have given every medium its
//! place, because a paragraph that they split there needs no space, and before
//! N5b's structure rules, which give the space its marks. The space stands in
//! front of the elements that hold nothing else before the next word, so that
//! no mark or link is left around it alone. N4's image is gone from its place by
//! then, and so is every medium that N5b gave a paragraph, with the marks and
//! blocks that they left empty. So both steps only note, before they change
//! anything, which text stood behind such an element and what a reader saw there
//! ([`texts_behind`]), and [`part_words`] decides when it comes to that text. Where
//! N5b split the paragraph, the text starts a line by then and gets no space.
//!
//! **A line that ends there anyway.** The structure rules put the loose text
//! `alma<xml><p></p></xml>körte` into one paragraph. When N7 parses that, the
//! start tag of the inner `p` ends the paragraph around it, and the two words
//! stand in two. The space would be left at the end of the first, where the next
//! pass would count it as white space of the legacy body. So
//! [`drop_line_ends`] takes it back once the structure rules have run. It asks
//! the parser itself whether an element ends the block that it stands in. Only
//! the first such element of a block does: what follows it is outside that
//! block by then, and a space there still parts two words.
//!
//! **Cost.** One walk writes the spaces, and one more in N4 and one in N5b, each
//! only where there is such an element, notes the texts behind what the step takes
//! from its place. Where a space was written, another walk reads each
//! line up to the first element that ends it, and each element with a block in
//! it is written and parsed once.
//!
//! Like everything under `src/domain/`, the module is pure (ADR 0008).

use std::collections::{HashMap, HashSet};

use ego_tree::iter::Edge;
use ego_tree::{NodeId, NodeRef};
use html5ever::tendril::StrTendril;
use scraper::node::Text;
use scraper::{Html, Node};

use super::dom::{self, Direction};
use crate::domain::rich_text::policy::REMOVED_WITH_CONTENT;
use crate::domain::rich_text::report::AMMONIA_FOREIGN_TAGS;
use crate::domain::rich_text::search_text::{BLOCK_ELEMENTS, DROPPED_CONTENT};

/// The elements that a browser shows as a box between two words, also with
/// nothing in them: the controls, the pictures, the players and the frames
/// (WHATWG HTML, "Rendering"; measured in Chromium). N7 removes each with its
/// content, but for `input`, `meter` and `progress`, which it unwraps, and an
/// `img` or an `iframe` that content-v1 keeps.
///
/// The name decides, not the attributes, so that no two words are joined: an
/// `audio` without `controls`, an `embed` or an `img` without a `src` and an
/// element that its `style` hides count too, although a browser shows nothing of
/// them. The one exception is the `input` of the type `hidden`
/// ([`is_shown_box`]).
#[rustfmt::skip]
const SHOWN_BOXES: &[&str] = &[
    "audio", "button", "canvas", "embed", "iframe", "img", "input", "marquee", "meter", "object",
    "progress", "select", "svg", "textarea", "video",
];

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
    let before = dom::insert_before(html, id, space());
    let after = dom::insert_after(html, id, space());
    remove(html);
    for space in [before, after] {
        if !parts_words(html, space) {
            dom::detach(html, space);
        }
    }
}

/// A new text node with one space.
fn space() -> Node {
    Node::Text(Text {
        text: StrTendril::from(" "),
    })
}

/// The texts that stand right behind one of `media` on its line of text, with
/// nothing between the two but what shows no character: once the medium has left
/// its place, [`part_words`] looks whether the text runs into the word in front of
/// it (see "What goes from between two words" in the module documentation). Each
/// text comes with the most that a reader saw there. An image inside an element
/// that N7 removes later, as in `<list><img></list>`, stands where that element
/// does, and with it goes what it leaves empty: `<list><p><img></p></list>` holds
/// a block now, and none when [`part_words`] comes to it.
///
/// - `html`: a parsed body in which the media still have their places.
/// - `media`: the `img` and `iframe` elements of it that are about to leave
///   them.
pub(super) fn texts_behind(html: &Html, media: &HashSet<NodeId>) -> HashMap<NodeId, Seen> {
    let mut texts = HashMap::new();
    if media.is_empty() {
        return texts;
    }
    // What a reader saw of the media on the line since its last text.
    let mut behind = Seen::Nothing;
    // The unseen node that the walk is in, and whether it is or holds one of the
    // media.
    let mut passed: Option<(NodeId, bool)> = None;
    for edge in dom::traverse(dom::node(html, dom::content(html))) {
        let (node, opens) = match edge {
            Edge::Open(node) => (node, true),
            Edge::Close(node) => (node, false),
        };
        if let Some((id, holds_medium)) = &mut passed {
            *holds_medium |= media.contains(&node.id());
            if !opens && node.id() == *id {
                if *holds_medium {
                    behind = behind.max(seen_of(node));
                }
                passed = None;
            }
            continue;
        }
        if let Node::Text(text) = node.value() {
            if opens && behind > Seen::Nothing && !text.is_empty() {
                texts.insert(node.id(), std::mem::take(&mut behind));
            }
            continue;
        }
        match kind(node) {
            Kind::Block(_) => behind = Seen::Nothing,
            Kind::Inline if dom::html_name(node) == Some("br") => behind = Seen::Nothing,
            Kind::Blank | Kind::Inline => {}
            Kind::Unseen => passed = Some((node.id(), false)),
        }
    }
    texts
}

/// Puts a space between two words that would run together once the import has
/// taken away what a reader saw between them (see "What goes from between two
/// words" in the module documentation).
///
/// One walk over the body: it notes a place when it comes to the second word,
/// so a row of such elements gets one space, and one at the start or the end of
/// a line, or beside white space, gets none.
///
/// Returns the spaces, of which [`drop_line_ends`] takes some back later in the
/// pass.
///
/// - `html`: a parsed body, after N4 and N5b's image and embed rules.
/// - `behind`: for each of these steps, the texts of the body that stood behind a
///   medium which it took from its place, with what a reader saw there
///   ([`texts_behind`]).
pub(super) fn part_words(html: &mut Html, behind: &[HashMap<NodeId, Seen>]) -> Vec<NodeId> {
    let root = dom::content(html);
    let mut places = Vec::new();
    let mut line = Line::default();
    // The element whose content is passed over.
    let mut passed: Option<NodeId> = None;
    for edge in dom::traverse(dom::node(html, root)) {
        let (node, opens) = match edge {
            Edge::Open(node) => (node, true),
            Edge::Close(node) => (node, false),
        };
        if let Some(id) = passed {
            if !opens && node.id() == id {
                passed = None;
            }
            continue;
        }
        if node.id() == root {
            continue;
        }
        if let Node::Text(text) = node.value() {
            if opens {
                for seen in behind.iter().filter_map(|texts| texts.get(&node.id())) {
                    line.part(Place::Before(node.id()), || *seen);
                }
                places.extend(line.read(text));
            }
            continue;
        }
        match kind(node) {
            Kind::Block(_) => line = Line::default(),
            Kind::Inline if dom::html_name(node) == Some("br") => line = Line::default(),
            // A control that N7 unwraps parts what it holds from the words on
            // either side of it.
            Kind::Inline if opens => {
                if is_shown_box(node) {
                    line.part(Place::Before(node.id()), || Seen::Shown);
                }
                line.opened.push(node.id());
            }
            Kind::Inline => {
                line.opened.pop_if(|opened| *opened == node.id());
                if is_shown_box(node) {
                    line.part(Place::Behind(node.id()), || Seen::Shown);
                }
            }
            Kind::Blank | Kind::Unseen => {
                passed = Some(node.id());
                line.part(Place::Before(node.id()), || seen_of(node));
            }
        }
    }
    places
        .into_iter()
        .map(|place| match place {
            Place::Before(id) => dom::insert_before(html, id, space()),
            Place::Behind(id) => dom::insert_after(html, id, space()),
        })
        .collect()
}

/// Where a space may stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Right in front of this node.
    Before(NodeId),
    /// Right behind this node.
    Behind(NodeId),
}

/// What the walk of [`part_words`] knows of the line of text that it is in.
#[derive(Debug, Default)]
struct Line {
    /// The last character of the word that ends right in front of the walk, but
    /// for what goes; `None` when none does.
    word_end: Option<char>,
    /// The inline elements around the walk that hold no character yet, the
    /// outermost first.
    opened: Vec<NodeId>,
    /// Where a space may part that word from the next one, and the most that a
    /// reader saw of what goes behind it.
    gap: Option<(Place, Seen)>,
}

impl Line {
    /// Notes that something goes from the line here.
    ///
    /// - `place`: where the space may stand when no inline element is open
    ///   that holds no character yet; it stands in front of such a one.
    /// - `seen`: what a reader saw of it, asked only where it matters.
    fn part(&mut self, place: Place, seen: impl FnOnce() -> Seen) {
        let (place, so_far) = self.gap.unwrap_or_else(|| {
            let place = self.opened.first().map_or(place, |id| Place::Before(*id));
            (place, Seen::Nothing)
        });
        if self.word_end.is_some() && so_far < Seen::Gap {
            let seen = seen().max(so_far);
            if seen > Seen::Nothing {
                self.gap = Some((place, seen));
            }
        }
    }

    /// Goes past the text `text`, and returns where a space must stand in front
    /// of it.
    fn read(&mut self, text: &str) -> Option<Place> {
        let (first, last) = (text.chars().next()?, text.chars().next_back()?);
        let line = std::mem::replace(
            self,
            Self {
                word_end: Some(last).filter(|last| !last.is_whitespace()),
                ..Self::default()
            },
        );
        let (word_end, (place, seen)) = line.word_end.zip(line.gap)?;
        let parted = seen == Seen::Gap || takes_a_space(word_end, first);
        (parted && !first.is_whitespace()).then_some(place)
    }
}

/// What a reader of the legacy body saw of something that the import takes out of
/// the line, the least first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Seen {
    /// Nothing.
    #[default]
    Nothing,
    /// A box or a text. The search text reads the element as a part of the line.
    Shown,
    /// White space, a `br` or a block: the search text has two words there.
    Gap,
}

/// What a reader of the legacy body saw in the place of `node`, which N7
/// removes with its content, or N4, or which N5b moves. An `iframe` shows a box and
/// nothing of what it holds.
///
/// - `node`: a [`Kind::Unseen`] node of a parsed body.
fn seen_of(node: NodeRef<'_, Node>) -> Seen {
    let mut most = Seen::Nothing;
    // The element whose content no browser shows.
    let mut passed: Option<NodeId> = None;
    for edge in dom::traverse(node) {
        let inner = match edge {
            Edge::Open(inner) if passed.is_none() => inner,
            Edge::Close(inner) if passed == Some(inner.id()) => {
                passed = None;
                continue;
            }
            Edge::Open(_) | Edge::Close(_) => continue,
        };
        let seen = match inner.value() {
            Node::Text(text) if text.contains(char::is_whitespace) => Seen::Gap,
            Node::Text(text) if !text.is_empty() => Seen::Shown,
            Node::Element(element) => {
                if DROPPED_CONTENT.contains(&element.name()) {
                    passed = Some(inner.id());
                }
                if parts_the_line(inner) {
                    Seen::Gap
                } else if is_shown_box(inner) {
                    Seen::Shown
                } else {
                    Seen::Nothing
                }
            }
            _ => Seen::Nothing,
        };
        if seen == Seen::Gap {
            return seen;
        }
        most = most.max(seen);
    }
    most
}

/// Whether `node` is one of [`SHOWN_BOXES`], but for an `input` of the type
/// `hidden`: that one is no control, and no browser shows it. Like a browser,
/// the test ignores the case of the type and takes a type with a space in it for
/// an unknown one, which is a text field.
///
/// - `node`: any node of a parsed body.
fn is_shown_box(node: NodeRef<'_, Node>) -> bool {
    node.value().as_element().is_some_and(|element| {
        let hidden = element.name() == "input"
            && element
                .attr("type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("hidden"));
        SHOWN_BOXES.contains(&element.name()) && !hidden
    })
}

/// Whether `node` is a `br` or a block, at which the search text ends a word.
///
/// - `node`: any node of a parsed body.
fn parts_the_line(node: NodeRef<'_, Node>) -> bool {
    dom::html_name(node).is_some_and(|name| name == "br" || BLOCK_ELEMENTS.contains(&name))
}

/// Whether a space may stand between two characters that nothing but a box
/// parted: not in front of a mark that closes a word or a sentence, and not
/// behind one that opens a word. At any other character, also at a mark that
/// does both (a dash, `"`), it may, so that no two words are joined.
///
/// - `before`: the character in front of the box.
/// - `after`: the one behind it.
pub(super) const fn takes_a_space(before: char, after: char) -> bool {
    let opens = matches!(before, '(' | '[' | '{' | '„');
    let closes = matches!(
        after,
        '.' | ',' | ';' | ':' | '!' | '?' | '…' | '%' | ')' | ']' | '}' | '”' | '’'
    );
    !opens && !closes
}

/// Takes back each of `spaces` behind which the line ends when N7 parses the
/// body (see "A line that ends there anyway" in the module documentation).
///
/// - `html`: a parsed body, after N5b's structure rules.
/// - `spaces`: what [`part_words`] returned for it in this pass.
pub(super) fn drop_line_ends(html: &mut Html, spaces: &[NodeId]) {
    if spaces.is_empty() {
        return;
    }
    let spaces: HashSet<NodeId> = spaces.iter().copied().collect();
    let last: Vec<NodeId> = blocks(html)
        .into_iter()
        .filter_map(|(block, _)| space_at_the_end(dom::node(html, block), &spaces))
        .collect();
    for space in last {
        dom::detach(html, space);
    }
}

/// The one of `spaces` that would be the last character of a line in `block`,
/// because an element right behind it ends the block when it is parsed again.
/// The search ends at a block with content in it: a line behind one has a
/// paragraph of its own by then.
///
/// - `block`: a block of a parsed body.
/// - `spaces`: text nodes of that body.
fn space_at_the_end(block: NodeRef<'_, Node>, spaces: &HashSet<NodeId>) -> Option<NodeId> {
    let name = dom::html_name(block)?;
    // The last text of the line so far, when it is one of the spaces.
    let mut space = None;
    // The element whose content is passed over.
    let mut passed: Option<NodeId> = None;
    for edge in dom::traverse(block).skip(1) {
        match edge {
            Edge::Close(node) if passed == Some(node.id()) => passed = None,
            Edge::Open(node) if passed.is_none() => match kind(node) {
                // The shell of a block that N7 unwraps (`structure.rs`, "Before
                // N7").
                Kind::Block(_) if dom::children_of(node).next().is_none() => space = None,
                Kind::Block(_) => return None,
                Kind::Unseen if ends_block(node, name) => return space,
                Kind::Unseen => passed = Some(node.id()),
                Kind::Blank | Kind::Inline if node.value().is_text() => {
                    space = Some(node.id()).filter(|id| spaces.contains(id));
                }
                Kind::Blank | Kind::Inline => {}
            },
            Edge::Open(_) | Edge::Close(_) => {}
        }
    }
    None
}

/// Whether the start tag of a block in `node` ends the element `block` around
/// it when both are parsed again: the parser then finds more than that one
/// element.
///
/// - `node`: an element that N7 removes with its content.
/// - `block`: the tag name of the block that it stands in.
fn ends_block(node: NodeRef<'_, Node>, block: &str) -> bool {
    dom::descendants(node).any(parts_the_line) && {
        let written = dom::serialise_node(node);
        let again = dom::parse(&format!("<{block}>{written}</{block}>"));
        dom::children(&again, dom::content(&again)).len() > 1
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

/// Whether a word stands right beside the node `id` on its line of text, so
/// that the two would run together: nothing but what shows nothing, or what N7
/// removes, stands between them.
///
/// - `html`: a parsed body, after N4 and N5b's image rules: an image or an
///   iframe that is left in a line of text goes, and so parts no words.
/// - `id`: a node of it, whose own content is not looked at.
/// - `direction`: on which side of the node.
pub(super) fn word_beside(html: &Html, id: NodeId, direction: Direction) -> bool {
    let mut walk = Walk {
        at: dom::node(html, id),
        enter: false,
        direction,
    };
    loop {
        if let Some(word) = walk.step() {
            return word;
        }
    }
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
    use super::super::{cost::rules, image_layout, report::NormaliseReport};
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

    /// Whether a word stands right before and right after the first `q` of
    /// `body`.
    fn words_beside(body: &str) -> (bool, bool) {
        let html = dom::parse(body);
        let id = dom::elements_named(&html, "q")[0];
        (
            word_beside(&html, id, Direction::Back),
            word_beside(&html, id, Direction::Forward),
        )
    }

    #[test]
    fn a_word_is_beside_a_node_when_only_unseen_nodes_stand_between_them() {
        for (body, expected) in [
            ("a<q>x</q>b", (true, true)),
            // What the node holds is not beside it.
            ("<q>x</q>", (false, false)),
            ("a <q>x</q>&nbsp;b", (false, false)),
            ("a<br><q>x</q><br>b", (false, false)),
            ("<p>a</p><q>x</q><p>b</p>", (false, false)),
            ("<p>a<q>x</q></p>b", (true, false)),
            // In and out of inline elements, past comments, empty marks and
            // the images and iframes that N7 removes.
            (
                "<b>a<i></i></b><u><q>x</q></u><!-- c --><s><img>b</s>",
                (true, true),
            ),
            ("a<img><q>x</q><iframe> y </iframe>b", (true, true)),
            // Nothing in an element that N7 removes with its content counts.
            (
                "a<button><br></button><q>x</q><script> s </script>b",
                (true, true),
            ),
            (
                "a <svg><text>s</text></svg><q>x</q><button>s</button>",
                (false, false),
            ),
        ] {
            assert_eq!(words_beside(body), expected, "{body}");
        }
    }

    /// `body` after [`part_words`].
    fn parted(body: &str) -> String {
        let mut html = dom::parse(body);
        part_words(&mut html, &[]);
        dom::serialise(&html)
    }

    #[test]
    fn two_words_are_parted_where_a_reader_saw_something_that_goes() {
        for removed in [
            // White space, a break or a block, at any depth.
            "<button><br></button>",
            "<button> </button>",
            "<svg><text>\n</text></svg>",
            "<math><mi>&nbsp;</mi></math>",
            "<list><b> </b></list>",
            "<applet><i><p></p></i></applet>",
            "<xml><script>s</script> </xml>",
            // A text.
            "<button>x</button>",
            "<svg><text>x</text></svg>",
            "<math><mi>x</mi></math>",
            // A box with nothing in it, also inside another such element.
            "<button></button>",
            "<svg></svg>",
            r#"<video src="/a.mp4"></video>"#,
            "<list><button></button></list>",
            r#"<applet><embed src="/a.swf"></applet>"#,
            "<applet><object></object></applet>",
            "<math><mi><button></button></mi></math>",
            "<xml><b><svg><circle></circle></svg></b></xml>",
            // An image and an iframe that N7 removes, whatever they hold and
            // wherever they stand.
            r#"<img src="https://example.org/a.jpg">"#,
            "<img>",
            r#"<iframe src="https://example.org/"></iframe>"#,
            "<iframe> x </iframe>",
            r#"<a href="/x"><img src="https://example.org/a.jpg"></a>"#,
            "<picture><source><img></picture>",
            "<list><b><img></b></list>",
            "<xml><iframe></iframe></xml>",
            // A control that N7 unwraps.
            "<input>",
            r#"<input type="checkbox">"#,
            r#"<input src="/storage/a.jpg" type="image">"#,
            // Only a type of exactly this name hides an `input`.
            r#"<input type=" hidden ">"#,
            "<label><input></label>",
            "<list><input></list>",
            "<progress></progress>",
            "<meter></meter>",
        ] {
            let body = format!("a{removed}b");
            assert_eq!(parted(&body), format!("a {removed}b"));
        }
        for unseen in [
            // What no browser shows, whatever it holds.
            "<script> s </script>",
            "<style> s </style>",
            "<template><p>x</p></template>",
            "<noscript> <br></noscript>",
            "<!-- c -->",
            // Nothing in an element that shows only its content.
            "<math></math>",
            "<list><b></b></list>",
            "<xml><script> s </script><!-- c --></xml>",
            "<list><template><button></button></template></list>",
            // No browser shows this control, and nobody opens the image.
            r#"<input type="hidden">"#,
            r#"<input type="HIDDEN" value="x">"#,
            r#"<list><input type="hidden"></list>"#,
            "<template><img><iframe></iframe><input></template>",
            // What stands around a picture or beside a word without a box.
            "<picture><source></picture>",
            "<label></label>",
            "<wbr>",
        ] {
            let body = format!("a{unseen}b");
            assert_eq!(parted(&body), body);
        }
    }

    /// N7 leaves the text of a `progress` in the line. The box stood on both
    /// sides of it.
    #[test]
    fn the_text_that_an_unwrapped_control_leaves_is_parted_on_both_sides() {
        for (body, expected) in [
            ("a<progress>5%</progress>b", "a <progress>5%</progress> b"),
            (
                "<b>a<meter><i>5%</i></meter></b><i>b</i>",
                "<b>a <meter><i>5%</i></meter> </b><i>b</i>",
            ),
            // At a closing mark, and at the start and the end of the line.
            ("a<progress>5%</progress>.", "a <progress>5%</progress>."),
            (
                "<p><progress>5%</progress></p>",
                "<p><progress>5%</progress></p>",
            ),
            // Another space or a line break parts them already.
            (
                "a <progress> 5% </progress>b",
                "a <progress> 5% </progress>b",
            ),
            (
                "a<br><progress>5%</progress><br>b",
                "a<br><progress>5%</progress><br>b",
            ),
        ] {
            assert_eq!(parted(body), expected);
        }
    }

    /// `body` after [`part_words`], when all its `img` elements have gone before,
    /// as N4 takes them.
    fn parted_without_images(body: &str) -> String {
        let mut html = dom::parse(body);
        let images: HashSet<NodeId> = dom::elements_named(&html, "img").into_iter().collect();
        let behind = texts_behind(&html, &images);
        for image in images {
            dom::detach(&mut html, image);
        }
        part_words(&mut html, &[behind]);
        dom::serialise(&html)
    }

    #[test]
    fn a_text_behind_an_image_that_n4_removed_is_parted_like_any_other() {
        for (body, expected) in [
            ("a<img>b", "a b"),
            ("a<img><img><!-- c --><i></i>b", "a<!-- c --><i></i> b"),
            // In front of the mark that holds nothing before the next word.
            ("a<u><img><b>b</b></u>", "a <u><b>b</b></u>"),
            ("<b>a<img></b>b", "<b>a</b> b"),
            // Past an element that goes later, which leaves no second space.
            ("a<img><button><br></button>b", "a <button><br></button>b"),
            ("a<img><script> s </script>b", "a<script> s </script> b"),
            // Two words on either side of each.
            ("a<img>b<img>c", "a b c"),
            // With the image inside an element that N7 removes later.
            ("a<list><img></list>b", "a<list></list> b"),
            (
                "a<xml><u><img>x</u></xml><b>b</b>",
                "a <xml><u>x</u></xml><b>b</b>",
            ),
        ] {
            assert_eq!(parted_without_images(body), expected, "{body}");
        }
        for (body, same) in [
            // At the start and the end of a line, and in another one.
            ("<p><img>a<img></p>", "<p>a</p>"),
            ("<p>a<img></p><p>b</p>", "<p>a</p><p>b</p>"),
            ("a<img><br>b", "a<br>b"),
            ("a<br><img>b", "a<br>b"),
            // White space parts the words already.
            ("a <img>b", "a b"),
            ("a<img> b", "a b"),
            // In front of a closing mark and behind an opening one.
            ("a<img>.", "a."),
            ("(<img>a", "(a"),
            ("a<list><img></list>.", "a<list></list>."),
            ("(<mi><b><img></b></mi>a", "(<mi><b></b></mi>a"),
            ("a<list><img></list><br>b", "a<list></list><br>b"),
            // No text of an element that goes stands behind it.
            ("a<img><button>x</button>", "a<button>x</button>"),
            ("ab", "ab"),
        ] {
            assert_eq!(parted_without_images(body), same, "{body}");
        }
    }

    /// `body` after N5b's image and embed rules and [`part_words`], without the
    /// paragraphs of the media, as the search text has its lines.
    fn lines_without_media(body: &str) -> String {
        let mut html = dom::parse(body);
        let behind = image_layout::place_media(&mut html, &mut NormaliseReport::default());
        part_words(&mut html, &[behind]);
        for name in ["img", "iframe"] {
            for medium in dom::elements_named(&html, name) {
                let paragraph = dom::node(&html, medium).parent().expect("its paragraph");
                let paragraph = paragraph.id();
                dom::detach(&mut html, paragraph);
            }
        }
        dom::serialise(&html)
    }

    /// D461: the image or the embed stays in the body, and a space takes the place
    /// that it left, by the same rules as for one that goes.
    #[test]
    fn a_space_takes_the_place_of_a_medium_that_moves_out_of_the_line() {
        for medium in [
            r#"<img src="/storage/uploads/a.jpg" alt="a">"#,
            r#"<iframe src="https://www.youtube-nocookie.com/embed/AbCdEfGhIjK"></iframe>"#,
            r#"<iframe src="https://padlet.com/embed/proba"></iframe>"#,
        ] {
            for (body, expected) in [
                // Every line of words that N5b does not split.
                ("<ul><li>a@b</li></ul>", "<ul><li>a b</li></ul>"),
                (
                    "<ul><li><p>a@b</p></li></ul>",
                    "<ul><li><p>a b</p></li></ul>",
                ),
                ("<h2>a@b</h2>", "<h2>a b</h2>"),
                (
                    "<blockquote>a@b</blockquote>",
                    "<blockquote>a b</blockquote>",
                ),
                ("<pre>a@b</pre>", "<pre>a b</pre>"),
                ("<div>a@b</div>", "<div>a b</div>"),
                (
                    "<table><tbody><tr><td>a@b</td><th>c@d</th></tr></tbody></table>",
                    "<table><tbody><tr><td>a b</td><th>c d</th></tr></tbody></table>",
                ),
                (
                    "<table><caption>a@b</caption></table>",
                    "<table><caption>a b</caption></table>",
                ),
                ("<p><strong>a@b</strong></p>", "<p><strong>a b</strong></p>"),
                (
                    r#"<p><a href="/x">a@b</a></p>"#,
                    r#"<p><a href="/x">a b</a></p>"#,
                ),
                (
                    r#"<p><a href="/x"><em>a@b</em></a></p>"#,
                    r#"<p><a href="/x"><em>a b</em></a></p>"#,
                ),
                ("<strong>a@b</strong>", "<strong>a b</strong>"),
                // With the mark or the link that it leaves empty, and at the edge
                // of one.
                ("<p>a<em>@</em>b</p>", "<p>a b</p>"),
                (r#"<p>a<a href="/x"><em>@</em></a>b</p>"#, "<p>a b</p>"),
                ("<p><em>a@</em>b</p>", "<p><em>a</em> b</p>"),
                ("<p>a<em>@b</em></p>", "<p>a <em>b</em></p>"),
                // Several side by side leave one, and two places two.
                ("<h2>a@@b</h2>", "<h2>a b</h2>"),
                ("<h2>a@<em>@</em>b</h2>", "<h2>a b</h2>"),
                ("<h2>a@b@c</h2>", "<h2>a b c</h2>"),
                // Beside what goes later, which leaves no second space.
                (
                    "<h2>a<button></button>@<button></button>b</h2>",
                    "<h2>a <button></button><button></button>b</h2>",
                ),
                // In the half of a split paragraph, where the mark does not split.
                ("<p>a@b<em>c@d</em></p>", "<p>a</p><p>b<em>c d</em></p>"),
                // In loose text the medium stands in front of the mark now.
                ("<em>a@</em>b", "<em>a</em> b"),
            ] {
                let body = body.replace('@', medium);
                assert_eq!(lines_without_media(&body), expected, "{body}");
            }
            for (body, same) in [
                // N5b splits the paragraph, and the loose text, there.
                ("<p>a@b</p>", "<p>a</p><p>b</p>"),
                (
                    "<p><em>a</em>@<em>b</em></p>",
                    "<p><em>a</em></p><p><em>b</em></p>",
                ),
                ("<p>a<em>@</em>@b</p>", "<p>a</p><p>b</p>"),
                ("a@b", "ab"),
                ("a<em>@</em>b", "ab"),
                // At the start and the end of a line, and in another one.
                ("<h2>@a@</h2>", "<h2>a</h2>"),
                (
                    "<ul><li>a@</li><li>@b</li></ul>",
                    "<ul><li>a</li><li>b</li></ul>",
                ),
                // Something else parts the words already.
                ("<h2>a @b</h2>", "<h2>a b</h2>"),
                ("<h2>a@ b</h2>", "<h2>a b</h2>"),
                ("<h2>a&nbsp;@b</h2>", "<h2>a&nbsp;b</h2>"),
                ("<h2>a<br>@b</h2>", "<h2>a<br>b</h2>"),
                ("<h2>a@<br>b</h2>", "<h2>a<br>b</h2>"),
                // In front of a closing mark and behind an opening one.
                ("<h2>a@. B</h2>", "<h2>a. B</h2>"),
                ("<h2>(@a)</h2>", "<h2>(a)</h2>"),
            ] {
                let body = body.replace('@', medium);
                assert_eq!(lines_without_media(&body), same, "{body}");
            }
        }
    }

    #[test]
    fn the_space_for_what_goes_stands_alone_between_two_words() {
        for (body, expected) in [
            // A row of them leaves one, whatever else stands among them.
            (
                "a<button></button><!-- c --><svg></svg><button> </button>b",
                "a <button></button><!-- c --><svg></svg><button> </button>b",
            ),
            // In front of the marks and links that hold nothing before the next
            // word, and behind a word in the mark of that word.
            (
                "a<i></i><u><b><button></button></b></u>b",
                "a<i></i> <u><b><button></button></b></u>b",
            ),
            (
                r#"a<a href="/x"><button></button>b</a>"#,
                r#"a <a href="/x"><button></button>b</a>"#,
            ),
            ("<b>a<button></button></b>b", "<b>a <button></button></b>b"),
            ("<b>a</b><button></button>b", "<b>a</b> <button></button>b"),
            // Two gaps, two spaces.
            (
                "<p>a<button></button>b<svg></svg>c</p>",
                "<p>a <button></button>b <svg></svg>c</p>",
            ),
            // The same for the others that go, in one row and in two gaps.
            (
                "a<img><input><i></i><iframe></iframe>b<b><input></b>c",
                "a <img><input><i></i><iframe></iframe>b <b><input></b>c",
            ),
        ] {
            assert_eq!(parted(body), expected);
        }
        for body in [
            // At the start and the end of a line, and between two blocks.
            "<p><button> </button>a<button> </button></p>",
            "<p>a</p><button> </button><p>b</p>",
            "a<button> </button><p>b</p>",
            "<ul><li>a<button> </button></li><li><button> </button>b</li></ul>",
            // Something else parts the words already.
            "a <button> </button>b",
            "a<button> </button> b",
            "a&nbsp;<button> </button>b",
            "a<button> </button>&nbsp;b",
            "a<br><button> </button>b",
            "a<button> </button><br>b",
            "a<button> </button><b> </b>b",
            "a<button> </button><div></div>b",
            // Inside another element that N7 removes.
            "<object>a<button> </button>b</object>",
        ] {
            assert_eq!(parted(body), body);
            for other in ["<img>", "<iframe> x </iframe>", "<input>"] {
                let body = dom::serialise(&dom::parse(&body.replace("<button> </button>", other)));
                assert_eq!(parted(&body), body);
            }
        }
    }

    #[test]
    fn a_box_leaves_no_space_in_front_of_a_closing_mark_or_behind_an_opening_one() {
        const SHOWN: &[&str] = &[
            "<button></button>",
            "<list><svg></svg></list>",
            "<button>x</button>",
            "<button></button><!-- c --><math></math><svg></svg>",
            r#"<img src="https://example.org/a.jpg">"#,
            "<iframe> x </iframe>",
            "<input>",
            "<img><input><meter></meter>",
        ];
        // The search text has two words there, so the space stays.
        const GAPS: &[&str] = &[
            "<button> </button>",
            "<button></button><svg><text> </text></svg>",
            "<img><button> </button>",
        ];
        for (before, after, space) in [
            ("a", ".", ""),
            ("a", ", b", ""),
            ("2026", ".12", ""),
            ("a", "?!", ""),
            ("a", "\u{2026}", ""),
            ("(", "b", ""),
            ("a", ")", ""),
            ("\u{201e}", "b", ""),
            ("a", "\u{201d}", ""),
            // The other way round, and at a mark that does both.
            ("a:", "b", " "),
            ("a.", "b", " "),
            ("a", "(b", " "),
            ("a)", "b", " "),
            ("a", "\u{201e}b", " "),
            ("a", "\u{2013}", " "),
            ("a", "\"b", " "),
            // Two characters that nobody sees, and the accent of a decomposed
            // letter.
            ("a\u{ad}", "b", " "),
            ("a", "\u{200b}b", " "),
            ("e\u{301}", "b", " "),
        ] {
            for shown in SHOWN {
                let body = format!("{before}{shown}{after}");
                assert_eq!(parted(&body), format!("{before}{space}{shown}{after}"));
            }
            for gap in GAPS {
                let body = format!("{before}{gap}{after}");
                assert_eq!(parted(&body), format!("{before} {gap}{after}"));
            }
        }
    }

    /// A space goes again only where the parser ends the line at a block in the
    /// element, which depends on the block that the line got.
    #[test]
    fn no_space_is_left_where_the_line_ends_when_it_is_parsed_again() {
        for removed in [
            "<xml><p></p></xml>",
            "<list><h2></h2></list>",
            "<xml><li></li></xml>",
            r#"<video src="/a.mp4"><p>x</p></video>"#,
            "<button></button><!-- c --><em><xml><p></p></xml></em>",
        ] {
            let (out, _) = rules(&format!("a{removed}b"));
            assert_eq!(out, format!("<p>a{removed}b</p>"));
        }
        for (body, expected) in [
            // The parser ends no paragraph at a block in these.
            (
                "a<object><p></p></object>b",
                "<p>a <object><p></p></object>b</p>",
            ),
            (
                "a<button><h2></h2></button>b",
                "<p>a <button><h2></h2></button>b</p>",
            ),
            // Nor these blocks at a `p`.
            (
                "<h2>a<xml><p></p></xml>b</h2>",
                "<h2>a <xml><p></p></xml>b</h2>",
            ),
            (
                "<ul><li>a<xml><p></p></xml>b</li></ul>",
                "<ul><li>a <xml><p></p></xml>b</li></ul>",
            ),
            (
                "<table><tr><td>a<xml><p></p></xml>b</td></tr></table>",
                "<table><tbody><tr><td>a <xml><p></p></xml>b</td></tr></tbody></table>",
            ),
            // Only the first one ends the paragraph: `b` and `c` stand behind it.
            (
                "a<xml><p></p></xml>b<xml><p></p></xml>c",
                "<p>a<xml><p></p></xml>b <xml><p></p></xml>c</p>",
            ),
            (
                "<xml><p></p></xml>b<video><h2></h2></video>c",
                "<p><xml><p></p></xml>b <video><h2></h2></video>c</p>",
            ),
            // An item ends at another one.
            (
                "<ul>a<xml><li></li></xml>b</ul>",
                "<ul><li>a<xml><li></li></xml>b</li></ul>",
            ),
            (
                "<ul><li><pre>a<list><li></li></list>b</pre></li></ul>",
                "<ul><li><pre></pre>a<list><li></li></list>b</li></ul>",
            ),
        ] {
            assert_eq!(rules(body).0, expected, "{body}");
        }
    }

    /// An element that the policy adds to its list needs a place in the table
    /// of the module documentation, and every box has one way in which it goes.
    #[test]
    fn it_is_known_what_a_browser_shows_of_every_element_that_goes() {
        // They show their content, as an element without a meaning does. The
        // parser drops the tags `frame` and `frameset`.
        const CONTENT_ONLY: &[&str] = &["applet", "frame", "frameset", "math", "xml"];
        for name in REMOVED_WITH_CONTENT {
            let lists = [SHOWN_BOXES, DROPPED_CONTENT, CONTENT_ONLY];
            let places = lists.iter().filter(|list| list.contains(name)).count();
            assert_eq!(places, 1, "{name}");
        }
        for name in SHOWN_BOXES {
            // N7 removes what is unseen with its content and unwraps what is
            // inline, and content-v1 has none of the three.
            let expected = match *name {
                "input" | "meter" | "progress" => Kind::Inline,
                _ => Kind::Unseen,
            };
            assert_eq!(kind_of_name(name), expected, "{name}");
            let kept = ELEMENTS.iter().any(|element| element.name == *name);
            assert_eq!(kept, ["iframe", "img"].contains(name), "{name}");
        }
        assert!(SHOWN_BOXES.is_sorted());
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

    /// A few words, inline elements, breaks and blocks, in any nesting.
    fn arb_beside() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec![
                "a",
                "b ",
                " c",
                "&nbsp;",
                "<br>",
                "<p>x</p>",
                "<b>",
                "</b>",
                "<i></i>",
                "<!-- x -->",
                "<div>",
                "</div>",
                "<img>",
                "<iframe></iframe>",
            ]),
            0..8,
        )
        .prop_map(|parts| parts.concat())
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

        /// A word is beside a node exactly when the search text makes one word
        /// of the two.
        #[test]
        fn a_word_beside_a_node_is_one_word_with_it(
            before in arb_beside(),
            after in arb_beside(),
        ) {
            let body = format!("{before}<q>0</q>{after}");
            let text = html_to_search_text(&body);
            let (left, right) = text.split_once('0').expect("the node's own text");
            let expected = (
                left.ends_with(|c: char| !c.is_whitespace()),
                right.starts_with(|c: char| !c.is_whitespace()),
            );
            prop_assert_eq!(words_beside(&body), expected, "{:?}", body);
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
