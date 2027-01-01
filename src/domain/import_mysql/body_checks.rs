//! V5 and V6 of docs/design/data-migration.md §10: what the import checks of
//! every body that it stored, against the legacy body that it came from.
//!
//! The step of the posts and that of the pages read each stored body back
//! after its row is written and hand it here with its source
//! ([`check_body`]); [`BodyChecksPart`] collects the findings of a table for
//! the report. V5 has five parts:
//!
//! - **(a) the stored bytes** are those that the content write service made,
//!   by SHA-256;
//! - **(b) the DOM** of a body that no rule changed is the source's: only the
//!   encoding and the serialisation differ;
//! - **(c) the text** is the source's, word for word, but for the differences
//!   that §7.4 names (below);
//! - **(d) the references** are the five that a stored body may hold;
//! - **(e) the no-break spaces** are as many as in the source, but on a row
//!   with a hit of N1, N3 or N4, which the report lists.
//!
//! V6 counts the legacy markup that is left ([`super::legacy_markup`]).
//!
//! **Independent of the normaliser.** The check is there for the case that a
//! rule is wrong, so it does not ask the rules. It parses the source and the
//! target by itself, with scraper's own fragment parser and not with the
//! project's `parse_like_ammonia`, writes a DOM with html5ever's own
//! serialiser and not with the project's `HtmlWriter`, and reads the text with
//! a walk of its own ([`Reading`]). The lists of the block elements and of the
//! elements without a text for a reader are written out here a second time.
//! They are the definition of ADR 0020 §2, and a test holds them to
//! `search_text.rs`, whose block list the normaliser's rules use: an element
//! that one of the two lost would join two words in the target and hide it
//! from a check with the same list. What the two sides do share is html5ever's
//! tokenizer and tree builder. The admin's round trip reads the same bodies
//! with the parsers of the browsers (§12).
//!
//! From the normaliser's report the check takes only *which* exceptions a row
//! may use ([`BodyHits`]), never what the difference is: a hit opens an
//! exception, and the two bodies have to prove it.
//!
//! **The exceptions of (c).** `text(x)` is the characters that a reader sees
//! and the gaps between its words. The characters must be the same, in the same
//! order, and every gap must be there. What may differ has a rule each:
//!
//! 1. *The inserted link* (N1, and N2's link): the target holds the address of
//!    the embed, whole, as words of its own, in the place where the source has
//!    the wrapper without a text or the iframe, and nothing else. A wrapper
//!    with a text of its own adds none: its text is one link to the address.
//!    There are exactly as many of both as the report counts links.
//! 2. *A table in the order shown*: both bodies are read with the captions
//!    first, then the first `thead`, the other sections, and the first `tfoot`
//!    last, whatever the markup's order is. So a word that moved elsewhere is
//!    found.
//! 3. *A line parted by an image or an embed*: a word may be two in the target
//!    where the source has an `img` or an `iframe` inside it, and only when an
//!    image or an embed stands between the two halves in the target too.
//! 4. *A line parted by a `center`*: N3 gives the text in front of an `iframe`,
//!    or of an inline element that holds a block, a paragraph of its own, and
//!    another to the text behind it. A word may be two at such a place, directly
//!    in a `center` or in a block of it that is no paragraph, heading or cell,
//!    on a row where N3 made such a paragraph. Nothing else has to stand there
//!    in the target: N5b moves an embed out of a list or a quote, and the two
//!    paragraphs stay; and a paragraph that goes, because a later step emptied
//!    it, leaves a space.
//! 5. *A line parted by a control or a picture that the import removes*: a
//!    browser shows a `button`, an `svg` or a refused `img` as a box between
//!    two words, also with nothing in it, and §7.4 has a space take its place
//!    (research: DECISIONS R96 (D455)). The text of ADR 0020 §2 reads such an
//!    element as a part of the line, so a word of the source may be two where one
//!    of [`BOXES`] stands in it, alone or inside another removed element, and at
//!    the end of a `progress` or a `meter`, whose own text stays. The same holds
//!    for an `img` or an `iframe`, but only for one that is gone: the target has
//!    fewer with its name than the source ([`medium_name`]). At one that the
//!    target still holds, wherever it moved to, only rule 3 parts a word. The two
//!    halves stand on one line, with a space between them, or an image or an
//!    embed stands between them: N5b puts one that stood in a mark or a link of
//!    loose text in front of that mark, and so in the box's place. The exception
//!    covers no other end of a block and no `br`. The word may also stay one:
//!    this check does not see two words that an empty box parted.
//!
//! The spaces that §7.4 has the rules write, in the place of a block that goes,
//! of a removed element that held white space, a `br` or a block, and beside a
//! link, need no rule here: the source parts the words there too, or the link
//! is one of the first rule, which asks for the gap.
//!
//! **What a row whose N7 removals are open is judged on.** A removal that
//! nobody accepted is a problem of its own (ADR 0047), and it may take text
//! with it, so (b), (c) and (e) say nothing about such a row, and the part
//! lists it as not judged. An accepted removal excuses no lost word: the
//! entry was signed for a body, and (c) is what shows a word that went with it
//! (`super::n7_review`).
//!
//! **No text of a body leaves this module.** A finding holds ids, counts, the
//! place of a word as a number, and names of checks (§11.3).
//!
//! **What the digests give away** (§11.3). The report lists three SHA-256
//! digests per body, and a digest of a short text can be turned back by trying
//! texts. The live site shows the body of every published post and of every
//! page, so there is nothing to find. The body of a draft is not public, and
//! with fewer than [`GUESSABLE_CHARACTERS`] characters of text it may be a
//! phrase that somebody would think of (`<p>Hamarosan!</p>`). So such a draft
//! has no digests in the report. A longer one can only be confirmed by somebody
//! who has every character of its markup already.
//!
//! **Cost.** Each body costs two parses and a walk of each tree. The walks keep
//! a stack of their own, so a deeply nested body cannot overflow the call
//! stack. Everything of a body but its findings is dropped before the next.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Range,
};

use ego_tree::{NodeId, NodeRef, iter::Edge};
use html5ever::ns;
use percent_encoding::percent_decode_str;
use scraper::{Html, Node, node::Element};

use super::{
    legacy_markup::{LegacyCounts, LegacyMarkup},
    resolutions::FileDigest,
    tables::{CheckOutcome, first_ids},
};
use crate::domain::{
    normalise::{NormaliseReport, Rule, Step},
    rich_text::integrity::ContentEntity,
};

/// With fewer characters of text than this, white space left out, the digests
/// of a draft's body stay out of the report (the module documentation). A
/// hundred characters are a dozen Hungarian words, two lines of text.
pub const GUESSABLE_CHARACTERS: usize = 100;

/// How many ids of a form of legacy markup the report names.
const SHOWN_IDS: usize = 10;

/// The character references that a stored body may hold (V5 (d)).
const REFERENCES: [&str; 5] = ["&amp;", "&lt;", "&gt;", "&nbsp;", "&quot;"];

/// The no-break space, which `&nbsp;` writes.
const NO_BREAK_SPACE: char = '\u{a0}';

/// The HTML elements at whose start and end a word ends (ADR 0020 §2). The
/// module documentation says why this list stands here a second time.
#[rustfmt::skip]
const BLOCKS: &[&str] = &[
    "address", "article", "aside", "blockquote", "caption", "center", "col", "colgroup", "dd",
    "details", "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer",
    "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "legend", "li",
    "listing", "main", "menu", "nav", "ol", "p", "plaintext", "pre", "search", "section",
    "summary", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "ul", "xmp",
];

/// The elements whose content no reader sees, in any namespace (ADR 0020 §2);
/// here a second time for the same reason.
#[rustfmt::skip]
const UNREAD: &[&str] = &[
    "iframe", "noembed", "noframes", "noscript", "script", "style", "template", "title",
];

/// The elements that content-v1 has no place for and that a browser shows as a
/// box in the line, also with nothing in them (rule 5 of the module
/// documentation), but for an `input` of the type `hidden`; here a second time
/// for the same reason. An `img` and an `iframe` are boxes too, but content-v1
/// keeps some of them ([`Reading::mark_gone`]).
#[rustfmt::skip]
const BOXES: &[&str] = &[
    "audio", "button", "canvas", "embed", "input", "marquee", "meter", "object", "progress",
    "select", "svg", "textarea", "video",
];

/// The elements of [`BOXES`] whose content N7 leaves in the line, so that a
/// box parted it from the words on both sides.
const BOXES_WITH_A_REST: &[&str] = &["meter", "progress"];

/// Which of V5's exceptions a body may use, from what the normaliser counted
/// on it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BodyHits {
    /// Whether a rule of N1 to N7 changed the body, or N7 removed something
    /// that no step planned. Without either, (b) asks for the source's DOM.
    pub changed: bool,
    /// How many wrappers N1 turned into a link.
    pub wrapper_links: usize,
    /// How many iframes N2 turned into a link.
    pub iframe_links: usize,
    /// Whether N3 gave a run of text in a `center` a paragraph.
    pub centre_runs: bool,
    /// Whether N1, N3 or N4 changed the body, whose no-break spaces may then
    /// go with what they removed.
    pub may_lose_spaces: bool,
}

impl From<&NormaliseReport> for BodyHits {
    /// The exceptions that `report` opens.
    fn from(report: &NormaliseReport) -> Self {
        Self {
            changed: report.has_hits() || report.has_unplanned_removals(),
            wrapper_links: report.count(Rule::OembedToLink),
            iframe_links: report.count(Rule::IframeToLink),
            centre_runs: report.count(Rule::CenterRunWrapped) > 0,
            may_lose_spaces: report
                .hits()
                .any(|(rule, _)| matches!(rule.step(), Step::N1 | Step::N3 | Step::N4)),
        }
    }
}

/// What V5 expects of a stored body, beside its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expected {
    /// The SHA-256 of what the content write service made of the source.
    pub written: FileDigest,
    /// The exceptions that the body may use.
    pub hits: BodyHits,
    /// Whether (b), (c) and (e) are asked: not while the body has a removal of
    /// N7 that nobody accepted (the module documentation).
    pub judged: bool,
    /// Whether the live site shows the body, so that its digests say nothing
    /// new.
    pub public: bool,
}

/// How many no-break spaces a reader sees in a body, before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceCounts {
    /// In the source.
    pub source: usize,
    /// In the target.
    pub target: usize,
}

/// How the text of a target differs from the source's: numbers only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextDifference {
    /// A word was lost, added, changed, joined or parted.
    Words {
        /// The first word of the source, counted from 1, that the target does
        /// not have in its place; one more than the source has for words after
        /// its last.
        word: usize,
        /// How many words the source has.
        source: usize,
        /// How many words the target has.
        target: usize,
    },
    /// The words are the source's, but the target does not hold as many links
    /// in the places of embeds as the report counts.
    Links {
        /// How many links N1 and N2 made.
        expected: usize,
        /// How many the target has in the places of the source's embeds.
        found: usize,
    },
}

/// One way in which a stored body fails V5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyDifference {
    /// (a): the stored bytes are not what the content write service made.
    StoredBytes,
    /// (b): no rule changed the body, and its DOM is not the source's.
    Dom,
    /// (c): the text is not the source's.
    Text(TextDifference),
    /// (d): how many character references other than the five the body holds.
    References(usize),
    /// (e): the number of no-break spaces changed.
    NoBreakSpaces(SpaceCounts),
}

impl BodyDifference {
    /// The name in the report, with the letter of the V5 row of
    /// data-migration.md §10.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::StoredBytes => "a_stored_bytes",
            Self::Dom => "b_dom",
            Self::Text(_) => "c_text",
            Self::References(_) => "d_character_references",
            Self::NoBreakSpaces(_) => "e_no_break_spaces",
        }
    }
}

impl fmt::Display for BodyDifference {
    /// The letter and what is wrong, never a character of the body.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoredBytes => f.write_str(
                "(a) the stored bytes are not those that the content write service made",
            ),
            Self::Dom => {
                f.write_str("(b) no rule changed the body, but its DOM is not the source's")
            }
            Self::Text(TextDifference::Words {
                word,
                source,
                target,
            }) => write!(
                f,
                "(c) the text differs from the source's at word {word} (the source has {source} \
                 words, the target {target})"
            ),
            Self::Text(TextDifference::Links { expected, found }) => write!(
                f,
                "(c) N1 and N2 made {expected} links, but {found} stand in the places of the embeds"
            ),
            Self::References(count) => write!(
                f,
                "(d) {count} character references other than &amp;, &lt;, &gt;, &nbsp; and &quot;"
            ),
            Self::NoBreakSpaces(SpaceCounts { source, target }) => write!(
                f,
                "(e) {target} no-break spaces, where the source has {source}"
            ),
        }
    }
}

/// The three digests of a body that the report lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyDigests {
    /// The SHA-256 of the source, byte for byte.
    pub source: FileDigest,
    /// The SHA-256 of `dom(source)` (data-migration.md §10).
    pub dom: FileDigest,
    /// The SHA-256 of the stored body.
    pub target: FileDigest,
}

/// What V5 and V6 found of one body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyFindings {
    /// The parts of V5 that fail, in their order.
    pub differences: Vec<BodyDifference>,
    /// The no-break spaces of a row that an exception of (e) lets differ.
    pub no_break_spaces: Option<SpaceCounts>,
    /// The digests, `None` where they would give a short draft away.
    pub digests: Option<BodyDigests>,
    /// V6's counts.
    pub legacy: LegacyCounts,
}

/// Runs V5 and V6 on one stored body.
///
/// - `source`: the legacy body, the bytes as the source holds them.
/// - `stored`: the body as the target holds it, read back.
/// - `expected`: what V5 expects of it.
#[must_use]
pub fn check_body(source: &str, stored: &str, expected: &Expected) -> BodyFindings {
    let mut source_tree = Html::parse_fragment(source);
    let mut target_tree = Html::parse_fragment(stored);
    let (mut before, after) = (Reading::of(&source_tree), Reading::of(&target_tree));
    before.mark_gone(&after);
    let legacy = LegacyCounts::of(&target_tree);
    let source_dom = dom(&mut source_tree);
    drop(source_tree);

    let written = FileDigest::of(stored.as_bytes());
    let mut differences = Vec::new();
    let mut no_break_spaces = None;
    if written != expected.written {
        differences.push(BodyDifference::StoredBytes);
    }
    if expected.judged {
        if !expected.hits.changed && dom(&mut target_tree) != source_dom {
            differences.push(BodyDifference::Dom);
        }
        if let Some(difference) = text_difference(&before, &after, &expected.hits) {
            differences.push(BodyDifference::Text(difference));
        }
    }
    let references = other_references(stored);
    if references > 0 {
        differences.push(BodyDifference::References(references));
    }
    let spaces = SpaceCounts {
        source: before.no_break_spaces,
        target: after.no_break_spaces,
    };
    if expected.judged && spaces.source != spaces.target {
        // No rule writes a no-break space, so the exception lets some go with
        // what a rule removed, and never lets one come.
        if expected.hits.may_lose_spaces && spaces.target < spaces.source {
            no_break_spaces = Some(spaces);
        } else {
            differences.push(BodyDifference::NoBreakSpaces(spaces));
        }
    }
    let listed = expected.public || before.characters.len() >= GUESSABLE_CHARACTERS;
    BodyFindings {
        differences,
        no_break_spaces,
        digests: listed.then(|| BodyDigests {
            source: FileDigest::of(source.as_bytes()),
            dom: FileDigest::of(source_dom.as_bytes()),
            target: written,
        }),
        legacy,
    }
}

/// How many `&` in `stored` start none of [`REFERENCES`].
///
/// The document asks for no *named* reference but the five. The writer of a
/// stored body also writes no numeric one and no `&` that stands for itself, so
/// each of these counts too.
fn other_references(stored: &str) -> usize {
    stored
        .match_indices('&')
        .filter(|(at, _)| {
            !REFERENCES
                .iter()
                .any(|reference| stored[*at..].starts_with(reference))
        })
        .count()
}

/// `dom(x)` of data-migration.md §10: the parsed body without the white space
/// between its blocks, written again.
///
/// html5ever's serialiser writes the text and the attributes, those of an
/// element sorted by their names, where N8 writes them in the policy's order:
/// both sides of a comparison are written here, so the order says nothing.
///
/// - `html`: the parsed body, which loses those text nodes.
fn dom(html: &mut Html) -> String {
    let blanks: Vec<NodeId> = html
        .root_element()
        .descendants()
        .filter(|node| stands_blank_between_blocks(*node))
        .map(|node| node.id())
        .collect();
    for id in blanks {
        if let Some(mut blank) = html.tree.get_mut(id) {
            blank.detach();
        }
    }
    html.root_element().inner_html()
}

/// Whether `node` is a text of white space only with a block on one side and,
/// on the other, a block or the start or the end of its parent.
fn stands_blank_between_blocks(node: NodeRef<'_, Node>) -> bool {
    let Node::Text(text) = node.value() else {
        return false;
    };
    let sides = [node.prev_sibling(), node.next_sibling()];
    text.chars()
        .all(|character| character.is_ascii_whitespace())
        && sides.iter().any(Option::is_some)
        && sides
            .into_iter()
            .flatten()
            .all(|side| block_name(side).is_some())
}

/// The name of an HTML block element, or `None` for any other node.
fn block_name(node: NodeRef<'_, Node>) -> Option<&str> {
    let element = node.value().as_element()?;
    (is_html(element) && BLOCKS.contains(&element.name())).then(|| element.name())
}

/// Whether `element` is in the HTML namespace.
fn is_html(element: &Element) -> bool {
    element.name.ns == ns!(html)
}

/// What stands in front of a character of a [`Reading`], as flags.
type Place = u8;

/// A word ends: white space, the start or the end of a block, or a `br`.
const GAP: Place = 1;
/// An `img` or an `iframe`.
const MEDIA: Place = 2;
/// A place in a `center` where N3 ends the paragraph that it gives a text: an
/// `iframe`, or the edge of an inline element that holds a block (rule 4 of the
/// module documentation).
const CENTRE_SPLIT: Place = 4;
/// One of [`BOXES`], or an `img` or an `iframe` that the target does not hold.
const REMOVED_BOX: Place = 8;
/// The start or the end of a block, or a `br`: the line ends.
const LINE_END: Place = 16;

/// The blocks that carry the alignment of a `center` themselves, so that N3
/// gives no text in them a paragraph (data-migration.md §7.4).
const ALIGNED_WHOLE: &[&str] = &["p", "h1", "h2", "h3", "h4", "h5", "h6", "td", "th"];

/// Which step may have turned an embed into a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmbedKind {
    /// N1's `div[data-oembed-url]`.
    Wrapper,
    /// N2's `iframe`.
    Iframe,
}

/// An embed of the source that may be a link in the target.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Embed {
    /// How many characters stand in front of it.
    at: usize,
    /// The address that a link in its place leads to, and shows when the embed
    /// has no text of its own.
    address: Vec<char>,
    /// Which step reads it.
    kind: EmbedKind,
    /// How many characters it shows itself, which its link then keeps.
    shown: usize,
}

/// A link of the target.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    /// The characters that it shows, by their places.
    shown: Range<usize>,
    /// Where it leads.
    href: String,
}

impl Link {
    /// Whether it leads to `address`, or to the path on this site that N6
    /// writes for an address on the dead host.
    fn leads_to(&self, address: &[char]) -> bool {
        let address: String = address.iter().collect();
        self.href == address
            || (self.href.starts_with("/storage/") && address.ends_with(&self.href))
    }
}

/// `text(x)` of data-migration.md §10 with what V5 asks about the places
/// between the characters.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reading {
    /// The characters that a reader sees, without the white space.
    characters: Vec<char>,
    /// What stands in front of each character, and, last, behind them all: one
    /// more than there are characters.
    places: Vec<Place>,
    /// The embeds, in order.
    embeds: Vec<Embed>,
    /// The links, in order.
    links: Vec<Link>,
    /// The images and the iframes, in order: how many characters stand in front
    /// of each, and its name ([`medium_name`]).
    media: Vec<(usize, String)>,
    /// How many of the characters read were no-break spaces.
    no_break_spaces: usize,
}

/// One step of the walk of [`Reading::of`].
enum Visit<'a> {
    /// A node, and whether it stands directly in a `center`, or in a block of
    /// one in which N3 gives a text a paragraph.
    Enter(NodeRef<'a, Node>, bool),
    /// The end of an element whose edge has the flags.
    Edge(Place),
    /// The end of the wrapper with this place in [`Reading::embeds`].
    WrapperEnd(usize),
    /// The end of the link with this place in [`Reading::links`].
    LinkEnd(usize),
}

impl Reading {
    /// Reads a parsed body, its tables in the order that a browser shows (rule
    /// 2 of the module documentation).
    fn of(html: &Html) -> Self {
        let mut reading = Self {
            characters: Vec::new(),
            places: vec![0],
            embeds: Vec::new(),
            links: Vec::new(),
            media: Vec::new(),
            no_break_spaces: 0,
        };
        let around_blocks = inline_around_blocks(html);
        let mut stack = enter(html.root_element().children().collect(), false);
        while let Some(visit) = stack.pop() {
            let (node, centred) = match visit {
                Visit::Enter(node, centred) => (node, centred),
                Visit::Edge(place) => {
                    reading.mark(place);
                    continue;
                }
                Visit::WrapperEnd(embed) => {
                    let embed = &mut reading.embeds[embed];
                    embed.shown = reading.characters.len() - embed.at;
                    continue;
                }
                Visit::LinkEnd(link) => {
                    reading.links[link].shown.end = reading.characters.len();
                    continue;
                }
            };
            let element = match node.value() {
                Node::Text(text) => {
                    reading.read(text);
                    continue;
                }
                Node::Element(element) => element,
                // Comments, and the fragment that holds a `template`'s content.
                _ => continue,
            };
            let name = element.name();
            if UNREAD.contains(&name) {
                if name == "iframe" && is_html(element) {
                    reading.add_medium(element.attr("src"));
                    if centred {
                        reading.mark(CENTRE_SPLIT);
                    }
                    reading.add_embed(EmbedKind::Iframe, element.attr("src"));
                }
                continue;
            }
            if BOXES.contains(&name) && !is_hidden_input(element) {
                reading.mark(REMOVED_BOX);
                if BOXES_WITH_A_REST.contains(&name) {
                    stack.push(Visit::Edge(REMOVED_BOX));
                }
            }
            let mut centred_inside = false;
            if is_html(element) {
                match name {
                    "br" => {
                        reading.mark(GAP | LINE_END);
                        continue;
                    }
                    "img" => {
                        reading.add_medium(element.attr("src"));
                        continue;
                    }
                    _ => {}
                }
                if BLOCKS.contains(&name) {
                    reading.mark(GAP | LINE_END);
                    stack.push(Visit::Edge(GAP | LINE_END));
                    centred_inside =
                        name == "center" || (centred && !ALIGNED_WHOLE.contains(&name));
                } else if centred && around_blocks.contains(&node.id()) {
                    reading.mark(CENTRE_SPLIT);
                    stack.push(Visit::Edge(CENTRE_SPLIT));
                }
                if name == "div"
                    && let Some(address) = element.attr("data-oembed-url")
                    && let Some(embed) = reading.add_embed(EmbedKind::Wrapper, Some(address))
                {
                    stack.push(Visit::WrapperEnd(embed));
                }
                if name == "a"
                    && let Some(href) = element.attr("href")
                {
                    let at = reading.characters.len();
                    stack.push(Visit::LinkEnd(reading.links.len()));
                    reading.links.push(Link {
                        shown: at..at,
                        href: href.to_owned(),
                    });
                }
            }
            let children = if name == "table" && is_html(element) {
                in_shown_order(node)
            } else {
                node.children().collect()
            };
            stack.append(&mut enter(children, centred_inside));
        }
        reading
    }

    /// Adds the text of one text node.
    fn read(&mut self, text: &str) {
        for character in text.chars() {
            if character == NO_BREAK_SPACE {
                self.no_break_spaces += 1;
            }
            if character.is_whitespace() {
                self.mark(GAP);
            } else if character != '\0' {
                self.characters.push(character);
                self.places.push(0);
            }
        }
    }

    /// Adds `place` to what stands behind the last character read.
    fn mark(&mut self, place: Place) {
        if let Some(last) = self.places.last_mut() {
            *last |= place;
        }
    }

    /// Adds an image or an iframe here with the `src` `address`.
    fn add_medium(&mut self, address: Option<&str>) {
        self.mark(MEDIA);
        let name = medium_name(address.unwrap_or_default());
        self.media.push((self.characters.len(), name));
    }

    /// Marks as [`REMOVED_BOX`] every image and iframe that is gone from
    /// `target` (rule 5 of the module documentation).
    ///
    /// Where some of one name are gone and some are left, nothing tells which,
    /// so each of them counts as gone.
    ///
    /// - `target`: the stored body that this one became.
    fn mark_gone(&mut self, target: &Self) {
        let mut missing: BTreeMap<&str, isize> = BTreeMap::new();
        for (_, name) in &self.media {
            *missing.entry(name).or_default() += 1;
        }
        for (_, name) in &target.media {
            *missing.entry(name).or_default() -= 1;
        }
        for (at, name) in &self.media {
            if missing[name.as_str()] > 0
                && let Some(place) = self.places.get_mut(*at)
            {
                *place |= REMOVED_BOX;
            }
        }
    }

    /// Adds an embed here with `address`, trimmed as a browser trims one.
    /// Returns its place among the embeds, or `None` without an address, which
    /// no link can show.
    fn add_embed(&mut self, kind: EmbedKind, address: Option<&str>) -> Option<usize> {
        let address: Vec<char> = address?
            .trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
            .chars()
            .collect();
        (!address.is_empty()).then(|| {
            self.embeds.push(Embed {
                at: self.characters.len(),
                address,
                kind,
                shown: 0,
            });
            self.embeds.len() - 1
        })
    }

    /// Whether `place` stands in front of the character `at`, or behind the
    /// last.
    fn has(&self, at: usize, place: Place) -> bool {
        self.places.get(at).is_some_and(|found| found & place != 0)
    }

    /// Whether a word may start or end in front of the character `at`.
    fn parts(&self, at: usize) -> bool {
        at == 0 || at >= self.characters.len() || self.has(at, GAP)
    }

    /// How many words the text has.
    fn words(&self) -> usize {
        if self.characters.is_empty() {
            return 0;
        }
        1 + (1..self.characters.len())
            .filter(|&at| self.has(at, GAP))
            .count()
    }
}

/// Whether `element` is an `input` that no browser shows.
fn is_hidden_input(element: &Element) -> bool {
    element.name() == "input"
        && element
            .attr("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("hidden"))
}

/// What tells an image or an iframe from the others of its body, also once the
/// import has written its address anew: the last part of the address's path,
/// decoded. That is the name of a file, or the id of a video. The host, the
/// folders and the parameters may change (N1, N2, N6 and the sanitiser's own
/// writing of an address).
///
/// The pictures in `data:` addresses share one name with the files that N4
/// makes of them, `inline-1.jpg` and so on: which of them were of 1×1 px, only
/// their data tells. A playlist, whose id is a parameter, has the name that N2
/// writes for all of them.
///
/// A tab or a line break anywhere in an address is no part of it, as in a
/// browser (WHATWG URL, "URL parsing"), and an address that the import writes
/// anew has none.
///
/// - `address`: the `src`, empty for an element without one.
fn medium_name(address: &str) -> String {
    const INLINE: &str = "inline-";
    let address = address.replace(['\t', '\n', '\r'], "");
    let address = address.trim_matches(|character: char| character <= ' ');
    let scheme = address.get(..5).unwrap_or_default();
    if scheme.eq_ignore_ascii_case("data:") {
        return INLINE.to_owned();
    }
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    match name {
        "embed" => "videoseries".to_owned(),
        _ if name.starts_with(INLINE) => INLINE.to_owned(),
        _ => percent_decode_str(name).decode_utf8_lossy().into_owned(),
    }
}

/// The visits of `children`, the first on top of the stack.
fn enter(children: Vec<NodeRef<'_, Node>>, centred: bool) -> Vec<Visit<'_>> {
    children
        .into_iter()
        .rev()
        .map(|child| Visit::Enter(child, centred))
        .collect()
}

/// The children of `table` in the order in which a browser shows them: the
/// captions, the first `thead`, the other sections in their order, and the
/// first `tfoot` last.
fn in_shown_order(table: NodeRef<'_, Node>) -> Vec<NodeRef<'_, Node>> {
    let (mut captions, mut head, mut sections, mut foot) = (Vec::new(), None, Vec::new(), None);
    for child in table.children() {
        match block_name(child) {
            Some("caption") => captions.push(child),
            Some("thead") if head.is_none() => head = Some(child),
            Some("tfoot") if foot.is_none() => foot = Some(child),
            _ => sections.push(child),
        }
    }
    captions.extend(head);
    captions.append(&mut sections);
    captions.extend(foot);
    captions
}

/// The inline elements of a body with a `center` that hold a block other than
/// a `center` (rule 4 of the module documentation); none for a body without
/// one.
fn inline_around_blocks(html: &Html) -> BTreeSet<NodeId> {
    let mut found = BTreeSet::new();
    let has_centre = html
        .root_element()
        .descendent_elements()
        .any(|element| element.value().name() == "center");
    if !has_centre {
        return found;
    }
    // For each open element, whether a block was met in it.
    let mut open = Vec::new();
    for edge in html.root_element().traverse() {
        match edge {
            Edge::Open(node) if node.value().is_element() => open.push(false),
            Edge::Close(node) if node.value().is_element() => {
                let holds_block = open.pop().unwrap_or(false);
                let block = block_name(node);
                if holds_block && block.is_none() {
                    found.insert(node.id());
                }
                if let Some(parent) = open.last_mut() {
                    *parent |= holds_block || block.is_some_and(|name| name != "center");
                }
            }
            Edge::Open(_) | Edge::Close(_) => {}
        }
    }
    found
}

/// One way to read the target along the source, up to a place of the source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Track {
    /// How many characters of the target it has read.
    at: usize,
    /// How many wrappers it has read as a link.
    wrappers: usize,
    /// How many iframes it has read as a link.
    iframes: usize,
    /// Whether the last thing it read was such an address.
    linked: bool,
}

impl Track {
    /// The track that reads `embed` as a link here, or `None` when the target
    /// has none here.
    ///
    /// The link shows the address, as words of its own, which the track goes
    /// past; or, for a wrapper with a text, exactly this text, which the track
    /// has yet to read.
    fn follow(self, embed: &Embed, target: &Reading) -> Option<Self> {
        let keeps_its_text = embed.shown > 0;
        let shown = if keeps_its_text {
            embed.shown
        } else {
            embed.address.len()
        };
        let place = self.at..self.at + shown;
        let is_there = if keeps_its_text {
            target
                .links
                .iter()
                .any(|link| link.shown == place && link.leads_to(&embed.address))
        } else {
            target.characters.get(place.clone()) == Some(embed.address.as_slice())
                && target.parts(place.start)
                && target.parts(place.end)
                && !(place.start + 1..place.end).any(|at| target.has(at, GAP))
        };
        let (wrappers, iframes) = match embed.kind {
            EmbedKind::Wrapper => (self.wrappers + 1, self.iframes),
            EmbedKind::Iframe => (self.wrappers, self.iframes + 1),
        };
        is_there.then_some(Self {
            at: if keeps_its_text { self.at } else { place.end },
            wrappers,
            iframes,
            linked: self.linked || !keeps_its_text,
        })
    }

    /// Reads the character `at` of the source, with the place in front of it.
    /// Returns whether the target has both.
    fn advance(&mut self, at: usize, source: &Reading, target: &Reading, hits: &BodyHits) -> bool {
        // An address was read as words of its own, so the place is a gap.
        let place_holds = self.linked || at == 0 || {
            match (source.has(at, GAP), target.has(self.at, GAP)) {
                (true, parted) => parted,
                (false, false) => true,
                (false, true) => {
                    (source.has(at, MEDIA) && target.has(self.at, MEDIA))
                        || (source.has(at, CENTRE_SPLIT) && hits.centre_runs)
                        || (source.has(at, REMOVED_BOX)
                            && (!target.has(self.at, LINE_END) || target.has(self.at, MEDIA)))
                }
            }
        };
        let holds = place_holds && target.characters.get(self.at) == source.characters.get(at);
        self.at += 1;
        self.linked = false;
        holds
    }
}

/// The first difference between two texts that no exception of (c) explains
/// (the module documentation).
///
/// The source is read once, from its start to its end. At an embed the target
/// may or may not have its link, and a text that repeats an address makes both
/// possible for a while, so the walk keeps every way to read the target that
/// still holds. There are one or two, but for such texts.
///
/// - `source`, `target`: the two bodies as read.
/// - `hits`: the exceptions that the body may use.
fn text_difference(source: &Reading, target: &Reading, hits: &BodyHits) -> Option<TextDifference> {
    let differs_at = |word| {
        Some(TextDifference::Words {
            word,
            source: source.words(),
            target: target.words(),
        })
    };
    let mut tracks = vec![Track::default()];
    let mut embeds = source.embeds.iter().peekable();
    let mut word = 1;
    for at in 0..=source.characters.len() {
        while let Some(embed) = embeds.next_if(|embed| embed.at == at) {
            let followed: Vec<Track> = tracks
                .iter()
                .filter_map(|track| track.follow(embed, target))
                .collect();
            tracks.extend(followed);
            tracks.sort_unstable();
            tracks.dedup();
        }
        if at == source.characters.len() {
            break;
        }
        if at > 0 && source.has(at, GAP) {
            word += 1;
        }
        tracks.retain_mut(|track| track.advance(at, source, target, hits));
        if tracks.is_empty() {
            return differs_at(word);
        }
    }
    tracks.retain(|track| track.at == target.characters.len());
    let linked =
        |track: &Track| track.iframes == hits.iframe_links && track.wrappers == hits.wrapper_links;
    // The last one has read the most links.
    match (tracks.iter().any(linked), tracks.last()) {
        (true, _) => None,
        (false, Some(track)) => Some(TextDifference::Links {
            expected: hits.iframe_links + hits.wrapper_links,
            found: track.iframes + track.wrappers,
        }),
        (false, None) => differs_at(source.words() + 1),
    }
}

/// How many of one form of legacy markup the bodies of a table hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyFound {
    /// The form.
    pub markup: LegacyMarkup,
    /// How many there are, in all bodies together.
    pub found: usize,
    /// How many bodies hold one.
    pub rows: usize,
    /// The first ten of their ids, in id order.
    pub first: Vec<i64>,
}

/// A body that fails V5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyFailure {
    /// The row's id.
    pub id: i64,
    /// What is wrong with it.
    pub difference: BodyDifference,
}

/// One line about a failure of V5 or V6, for the error of a run and the
/// report: a table, an id, a name and numbers, never a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyProblem {
    /// V5: one body.
    Check(ContentEntity, BodyFailure),
    /// V6: one form of legacy markup in a table.
    Legacy(ContentEntity, LegacyFound),
}

impl fmt::Display for BodyProblem {
    /// `V5: posts 12: ...` or `V6: posts: center: 3 in 2 bodies: id 4, 9`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Check(table, BodyFailure { id, difference }) => {
                write!(f, "V5: {} {id}: {difference}", table.as_str())
            }
            Self::Legacy(table, legacy) => {
                write!(
                    f,
                    "V6: {}: {}: {} in {} {}: id {}",
                    table.as_str(),
                    legacy.markup.name(),
                    legacy.found,
                    legacy.rows,
                    if legacy.rows == 1 { "body" } else { "bodies" },
                    first_ids(&legacy.first),
                )?;
                match legacy.rows.saturating_sub(legacy.first.len()) {
                    0 => Ok(()),
                    more => write!(f, " and {more} more"),
                }
            }
        }
    }
}

/// What V5 and V6 found of the bodies of one table. There is a part only for
/// a table whose bodies were all looked at, so a check that did not get there
/// has none and is reported as not run ([`super::checks`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyChecksPart {
    /// The table.
    pub table: ContentEntity,
    /// How many bodies were read back and checked, the empty ones included.
    pub checked: usize,
    /// How many of them are empty. An empty body is a body: it stays empty,
    /// and every part of V5 holds for it.
    pub empty: usize,
    /// How many rows have a NULL in the target as in the source (D4), so that
    /// there is no body to check.
    pub without_body: usize,
    /// The rows that were judged on (a), (d) and V6 only, because a removal of
    /// N7 is open ([`Expected::judged`]).
    pub not_judged: Vec<i64>,
    /// The rows with a body that a dry run left out of the target, each with a
    /// problem of its own (ADR 0047).
    pub not_stored: Vec<i64>,
    /// Every failure of V5, by id and then in the order of its parts.
    pub failures: Vec<BodyFailure>,
    /// The rows whose no-break spaces became fewer with a hit of N1, N3 or
    /// N4 (V5 (e)).
    pub no_break_spaces: Vec<(i64, SpaceCounts)>,
    /// The digests of every body checked, `None` for a short draft.
    pub digests: BTreeMap<i64, Option<BodyDigests>>,
    /// V6: every form, in the order of [`LegacyMarkup::ALL`].
    pub legacy: Vec<LegacyFound>,
}

impl BodyChecksPart {
    /// The part of `table` before its first body.
    ///
    /// - `table`: the table whose bodies are checked.
    #[must_use]
    pub fn new(table: ContentEntity) -> Self {
        Self {
            table,
            checked: 0,
            empty: 0,
            without_body: 0,
            not_judged: Vec::new(),
            not_stored: Vec::new(),
            failures: Vec::new(),
            no_break_spaces: Vec::new(),
            digests: BTreeMap::new(),
            legacy: LegacyMarkup::ALL
                .into_iter()
                .map(|markup| LegacyFound {
                    markup,
                    found: 0,
                    rows: 0,
                    first: Vec::new(),
                })
                .collect(),
        }
    }

    /// Adds a row whose target has a body where the source has a NULL, or the
    /// other way round: its stored bytes are not the expected ones.
    ///
    /// - `id`: the row's id.
    pub fn add_mismatch(&mut self, id: i64) {
        self.failures.push(BodyFailure {
            id,
            difference: BodyDifference::StoredBytes,
        });
    }

    /// Adds the findings of a body. The rows come in the order of their ids.
    ///
    /// - `id`: the row's id.
    /// - `is_empty`: whether the stored body is empty.
    /// - `judged`: [`Expected::judged`].
    /// - `findings`: what [`check_body`] found.
    pub fn add(&mut self, id: i64, is_empty: bool, judged: bool, findings: BodyFindings) {
        self.checked += 1;
        self.empty += usize::from(is_empty);
        if !judged {
            self.not_judged.push(id);
        }
        self.failures.extend(
            findings
                .differences
                .into_iter()
                .map(|difference| BodyFailure { id, difference }),
        );
        self.no_break_spaces
            .extend(findings.no_break_spaces.map(|spaces| (id, spaces)));
        self.digests.insert(id, findings.digests);
        for (form, (_, count)) in self.legacy.iter_mut().zip(findings.legacy.iter()) {
            if count > 0 {
                form.found += count;
                form.rows += 1;
                if form.first.len() < SHOWN_IDS {
                    form.first.push(id);
                }
            }
        }
    }

    /// The outcome of V5 for the table.
    #[must_use]
    pub const fn v5(&self) -> CheckOutcome {
        if self.failures.is_empty() {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }

    /// The outcome of V6 for the table.
    #[must_use]
    pub fn v6(&self) -> CheckOutcome {
        if self.legacy.iter().all(|form| form.found == 0) {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }

    /// Every failure of V5, then every form of V6 that is left.
    pub fn problems(&self) -> impl Iterator<Item = BodyProblem> + '_ {
        let failures = self
            .failures
            .iter()
            .map(|&failure| BodyProblem::Check(self.table, failure));
        let legacy = self
            .legacy
            .iter()
            .filter(|form| form.found > 0)
            .map(|form| BodyProblem::Legacy(self.table, form.clone()));
        failures.chain(legacy)
    }
}

/// Why an `apply` stops after a table: the problems of its bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyChecksFailure(Vec<BodyProblem>);

impl BodyChecksFailure {
    /// The failure of `part`, or `None` when both checks pass.
    ///
    /// - `part`: the finished part of a table.
    #[must_use]
    pub fn of(part: &BodyChecksPart) -> Option<Self> {
        let problems: Vec<BodyProblem> = part.problems().collect();
        (!problems.is_empty()).then_some(Self(problems))
    }
}

impl fmt::Display for BodyChecksFailure {
    /// What failed, then the problems, one line each, the first of them only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&heading(&self.0))?;
        for problem in self.0.iter().take(super::defects::SHOWN_PROBLEMS) {
            write!(f, "\n- {problem}")?;
        }
        match self.0.len().saturating_sub(super::defects::SHOWN_PROBLEMS) {
            0 => Ok(()),
            more => write!(f, "\n- and {more} more"),
        }
    }
}

impl std::error::Error for BodyChecksFailure {}

/// The sentence in front of the problems of the bodies, in the error of an
/// `apply` and in that of a dry run.
///
/// - `problems`: all of them.
pub(super) fn heading(problems: &[BodyProblem]) -> String {
    let legacy = |problem: &BodyProblem| matches!(problem, BodyProblem::Legacy(..));
    let checks = if problems.iter().all(legacy) {
        "V6"
    } else if problems.iter().any(legacy) {
        "V5 and V6"
    } else {
        "V5"
    };
    format!(
        "{checks} failed: {} problem{} of the stored bodies (data-migration.md §10). Each is a \
         defect of backend3's import, or a body whose accepted N7 removals take text with them. \
         The diffs beside the report show the changed bodies:",
        problems.len(),
        if problems.len() == 1 { "" } else { "s" },
    )
}

#[cfg(test)]
mod tests {
    use proptest::{prelude::*, sample::Index};
    use scraper::ElementRef;

    use super::*;
    use crate::domain::{
        normalise::{
            InlineImageFolder, InlineImages, Normalised, normalise_with_images,
            testing::{SANITIZER, SHOWN, arb_embeds, arb_legacy, arb_removed, arb_soup},
        },
        rich_text::search_text::{BLOCK_ELEMENTS, DROPPED_CONTENT, html_to_search_text},
    };

    /// The V5 row of data-migration.md §10.
    const DOCUMENT: &str = include_str!("../../../docs/design/data-migration.md");

    /// The address of the embeds of the tests.
    const ADDRESS: &str = "https://example.org/a?b=1";

    /// A legacy embed that stays one, and the node that it becomes.
    const VIDEO: &str = r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK"></iframe>"#;
    const VIDEO_NODE: &str = concat!(
        r#"<p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/AbCdEfGhIjK" "#,
        r#"width="640" height="360"></iframe></p>"#
    );

    /// A row that some rule changed, with no exception open.
    const CHANGED: BodyHits = BodyHits {
        changed: true,
        wrapper_links: 0,
        iframe_links: 0,
        centre_runs: false,
        may_lose_spaces: false,
    };

    /// The expectation of a published body that is stored as it was written.
    fn expected(stored: &str, hits: BodyHits) -> Expected {
        Expected {
            written: FileDigest::of(stored.as_bytes()),
            hits,
            judged: true,
            public: true,
        }
    }

    /// The names of what V5 and V6 say of `stored`.
    fn problems(source: &str, stored: &str, hits: BodyHits) -> Vec<&'static str> {
        let findings = check_body(source, stored, &expected(stored, hits));
        let legacy = findings.legacy.iter().filter(|(_, count)| *count > 0);
        findings
            .differences
            .iter()
            .map(BodyDifference::name)
            .chain(legacy.map(|(form, _)| form.name()))
            .collect()
    }

    /// The words of `html` as [`Reading`] tells them apart.
    fn words(html: &str) -> Vec<String> {
        let reading = Reading::of(&Html::parse_fragment(html));
        let mut words = Vec::new();
        for (at, character) in reading.characters.iter().enumerate() {
            if at == 0 || reading.has(at, GAP) {
                words.push(String::new());
            }
            if let Some(word) = words.last_mut() {
                word.push(*character);
            }
        }
        assert_eq!(reading.words(), words.len(), "{html}");
        words
    }

    #[test]
    fn the_document_names_the_five_parts() {
        let row = DOCUMENT
            .lines()
            .find(|line| line.starts_with("| V5 |"))
            .expect("the V5 row");
        for part in ["(a)", "(b)", "(c)", "(d)", "(e)"] {
            assert!(row.contains(part), "{part} in {row}");
        }
    }

    /// The two lists of ADR 0020 §2, held to those of the search text.
    #[test]
    fn the_blocks_and_the_unread_elements_are_those_of_the_search_text() {
        let set = |names: &[&'static str]| names.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(set(BLOCKS), set(BLOCK_ELEMENTS));
        assert_eq!(set(UNREAD), set(DROPPED_CONTENT));
    }

    #[test]
    fn a_body_that_only_changed_its_encoding_passes() {
        let source =
            "<P>Az &eacute;v&nbsp;v&eacute;g&eacute;n<BR/>&amp; ut&aacute;na</P>\r\n<p>b</p>\r\n";
        let stored = "<p>Az év&nbsp;végén<br>&amp; utána</p><p>b</p>";
        assert_eq!(problems(source, stored, BodyHits::default()), [""; 0]);
        assert_eq!(problems("", "", BodyHits::default()), [""; 0]);
    }

    /// For each part one body in which exactly that is broken: only this part
    /// fails, by its name.
    #[test]
    fn each_part_fails_alone() {
        let source = "<p>egy ketto</p>";
        let other_bytes = Expected {
            written: FileDigest::of(b"<p>egy</p>"),
            ..expected(source, BodyHits::default())
        };
        let found = check_body(source, source, &other_bytes);
        assert_eq!(found.differences, [BodyDifference::StoredBytes]);

        for (source, stored, hits, part) in [
            (
                source,
                "<p><strong>egy ketto</strong></p>",
                BodyHits::default(),
                "b_dom",
            ),
            (source, "<p>egy</p>", CHANGED, "c_text"),
            (
                "<p>egy \u{2013} ketto</p>",
                "<p>egy &ndash; ketto</p>",
                BodyHits::default(),
                "d_character_references",
            ),
            (
                "<p>egy&nbsp; ketto</p>",
                "<p>egy ketto</p>",
                CHANGED,
                "e_no_break_spaces",
            ),
        ] {
            assert_eq!(problems(source, stored, hits), [part], "{stored}");
        }
    }

    /// (b) sees every change of the tree but the white space between blocks.
    #[test]
    fn the_dom_of_an_unchanged_body_is_compared_whole() {
        for (source, stored) in [
            ("<p>a</p>\n<p>b</p>", "<p>a</p><p>b</p>"),
            (" <ul>\n<li>a</li>\n</ul> ", "<ul><li>a</li></ul>"),
            (
                r#"<p style="x" class='y'>a</p>"#,
                r#"<p class="y" style="x">a</p>"#,
            ),
        ] {
            assert_eq!(problems(source, stored, BodyHits::default()), [""; 0]);
        }
        for (source, stored) in [
            ("<p>a</p>", "<h2>a</h2>"),
            (r#"<p style="x">a</p>"#, "<p>a</p>"),
            (r#"<a href="/a">a</a>"#, r#"<a href="/b">a</a>"#),
            // White space beside a text is a part of the text, and so is the
            // whole text of a block.
            ("<p>a</p> b", "<p>a</p>b"),
            ("<p> </p>", "<p></p>"),
            ("<b>a</b> <b>b</b>", "<b>a</b>  <b>b</b>"),
        ] {
            assert_eq!(
                problems(source, stored, BodyHits::default()),
                ["b_dom"],
                "{stored}"
            );
        }
    }

    /// One exception of (c): bodies that it excuses, and bodies that differ in
    /// one more thing, each with the same hits.
    struct Exception {
        source: String,
        hits: BodyHits,
        excused: Vec<String>,
        refused: Vec<String>,
    }

    fn assert_exception(exception: &Exception) {
        let Exception {
            source,
            hits,
            excused,
            refused,
        } = exception;
        for stored in excused {
            assert_eq!(problems(source, stored, *hits), [""; 0], "{stored}");
            // Without the hit there is no exception.
            assert_eq!(problems(source, stored, CHANGED), ["c_text"], "{stored}");
        }
        for stored in refused {
            assert_eq!(problems(source, stored, *hits), ["c_text"], "{stored}");
        }
    }

    #[test]
    fn an_inserted_link_shows_the_address_and_nothing_else() {
        let iframe = BodyHits {
            iframe_links: 1,
            ..CHANGED
        };
        let wrapper = BodyHits {
            wrapper_links: 1,
            ..CHANGED
        };
        for (embed, hits) in [
            (format!(r#"<iframe src=" {ADDRESS} "></iframe>"#), iframe),
            (
                format!(
                    r#"<div data-oembed-url="{ADDRESS}"><iframe src="/x"></iframe><script>x</script></div>"#
                ),
                wrapper,
            ),
        ] {
            let link = format!(r#"<a href="{ADDRESS}">{ADDRESS}</a>"#);
            assert_exception(&Exception {
                source: format!("<p>egy</p>{embed}<p>ketto</p>"),
                hits,
                excused: vec![
                    format!("<p>egy</p><p>{link}</p><p>ketto</p>"),
                    format!("<p>egy {link} ketto</p>"),
                ],
                refused: vec![
                    // One more word, one less, another address, the address in
                    // two words, twice, in another place, run into the word on
                    // either side.
                    format!("<p>egy</p><p>{link} uj</p><p>ketto</p>"),
                    format!("<p>egy</p><p>{link}</p>"),
                    format!("<p>egy</p><p>{link}1</p><p>ketto</p>"),
                    format!(
                        "<p>egy</p><p>{}</p><p>ketto</p>",
                        link.replace("/a?", "/ a?")
                    ),
                    format!("<p>egy</p><p>{link}</p><p>{link}</p><p>ketto</p>"),
                    format!("<p>egy</p><p>ketto</p><p>{link}</p>"),
                    format!("<p>egy</p><p>{link}ketto</p>"),
                    format!("<p>egy{link}</p><p>ketto</p>"),
                    // The link is missing.
                    "<p>egy</p><p>ketto</p>".to_owned(),
                ],
            });
        }
    }

    /// N2 writes a space beside a link that a word would run into
    /// (data-migration.md §7.4), which the source has none for.
    #[test]
    fn the_space_beside_an_inserted_link_goes_with_the_link() {
        let link = format!(r#"<a href="{ADDRESS}">{ADDRESS}</a>"#);
        assert_exception(&Exception {
            source: format!(r#"<p>egy<iframe src="{ADDRESS}"></iframe>ketto harom</p>"#),
            hits: BodyHits {
                iframe_links: 1,
                ..CHANGED
            },
            excused: vec![format!("<p>egy {link} ketto harom</p>")],
            refused: vec![
                // One more word, one less, and either word run into the address.
                format!("<p>egy {link} uj ketto harom</p>"),
                format!("<p>egy {link} ketto</p>"),
                format!("<p>egy{link} ketto harom</p>"),
                format!("<p>egy {link}ketto harom</p>"),
                // A space elsewhere, and one without the link.
                format!("<p>egy {link} ket to harom</p>"),
                "<p>egy ketto harom</p>".to_owned(),
            ],
        });
    }

    #[test]
    fn a_wrapper_with_a_text_of_its_own_keeps_it() {
        let hits = |wrapper_links| BodyHits {
            wrapper_links,
            ..CHANGED
        };
        let source = format!(r#"<div data-oembed-url="{ADDRESS}">egy <b>ketto</b></div>"#);
        let link = |text: &str| format!(r#"<p><a href="{ADDRESS}">{text}</a></p>"#);
        assert_eq!(problems(&source, &link("egy ketto"), hits(1)), [""; 0]);
        for stored in [
            // The address in the place of the text, no link, one over a part
            // of the text, one that leads elsewhere.
            link(ADDRESS),
            "<p>egy ketto</p>".to_owned(),
            format!("{} ketto", link("egy")),
            r#"<p><a href="https://example.org/">egy ketto</a></p>"#.to_owned(),
        ] {
            assert_eq!(problems(&source, &stored, hits(1)), ["c_text"], "{stored}");
        }
        // The address of another wrapper is missed beside it.
        let two = format!(r#"<div data-oembed-url="{ADDRESS}"></div>{source}"#);
        let both = [link(ADDRESS), link("egy ketto")].concat();
        assert_eq!(problems(&two, &both, hits(2)), [""; 0]);
        for left in [
            link("egy ketto"),
            format!("{}<p>egy ketto</p>", link(ADDRESS)),
        ] {
            assert_eq!(problems(&two, &left, hits(2)), ["c_text"], "{left}");
        }
        // N6 rewrites a link to the dead host.
        let dead = "https://backend.verseghy-gimnazium.net/storage/a.pdf";
        assert_eq!(
            problems(
                &format!(r#"<div data-oembed-url="{dead}">egy</div>"#),
                r#"<p><a href="/storage/a.pdf">egy</a></p>"#,
                hits(1)
            ),
            [""; 0]
        );
    }

    /// An address that the text repeats leaves more than one way to read the
    /// target for a while.
    #[test]
    fn an_address_beside_the_same_address_is_read_right() {
        let iframe = format!(r#"<iframe src="{ADDRESS}"></iframe>"#);
        let hits = |iframe_links| BodyHits {
            iframe_links,
            ..CHANGED
        };
        let source = format!("<p>{ADDRESS} {iframe} {iframe} {ADDRESS} egy</p>");
        let target = |times| format!("<p>{}egy</p>", format!("{ADDRESS} ").repeat(times));
        for links in 0..=2 {
            assert_eq!(problems(&source, &target(2 + links), hits(links)), [""; 0]);
            assert_eq!(
                problems(&source, &target(1 + links), hits(links)),
                ["c_text"]
            );
            assert_eq!(
                problems(&source, &target(3 + links), hits(links)),
                ["c_text"]
            );
        }
    }

    #[test]
    fn a_table_is_read_in_the_order_shown_and_a_word_elsewhere_is_found() {
        let source = "<table><tfoot><tr><td>negy</table>\
                      <table><tfoot><tr><td>harom</td></tr></tfoot><tbody><tr><td>ketto</td></tr></tbody>\
                      <caption>egy</caption></table>";
        let stored = |lines: [&str; 4]| {
            format!(
                "<table><tbody><tr><td>{}</td></tr></tbody></table><p>{}</p>\
                 <table><tbody><tr><td>{}</td></tr><tr><td>{}</td></tr></tbody></table>",
                lines[0], lines[1], lines[2], lines[3]
            )
        };
        let shown = stored(["negy", "egy", "ketto", "harom"]);
        assert_eq!(problems(source, &shown, CHANGED), [""; 0]);
        for lines in [
            // As the source has them, not as they are shown.
            ["negy", "harom", "ketto", "egy"],
            ["egy", "negy", "ketto", "harom"],
            ["negy", "egy", "ketto", ""],
            ["negy", "egy uj", "ketto", "harom"],
        ] {
            assert_eq!(
                problems(source, &stored(lines), CHANGED),
                ["c_text"],
                "{lines:?}"
            );
        }
    }

    #[test]
    fn an_image_may_part_a_word_where_it_stands() {
        let image = r#"<img src="/storage/uploads/a.jpg" alt="kep">"#;
        let source = format!("<p>egy{image}ketto harom</p>");
        let parted = format!("<p>egy</p><p>{image}</p><p>ketto harom</p>");
        assert_eq!(problems(&source, &parted, CHANGED), [""; 0]);
        assert_eq!(problems(&source, &source, CHANGED), [""; 0]);
        for stored in [
            // Parted without the image, and elsewhere.
            "<p>egy</p><p>ketto harom</p>".to_owned(),
            format!("<p>eg</p><p>{image}</p><p>yketto harom</p>"),
            format!("<p>egy</p><p>{image}</p><p>ket to harom</p>"),
            // One more word, one less, and two joined.
            format!("<p>egy</p><p>{image}uj</p><p>ketto harom</p>"),
            format!("<p>egy</p><p>{image}</p><p>ketto</p>"),
            format!("<p>egy</p><p>{image}</p><p>kettoharom</p>"),
        ] {
            assert_eq!(problems(&source, &stored, CHANGED), ["c_text"], "{stored}");
        }
    }

    /// A row where N3 gave a run of text a paragraph.
    const CENTRED: BodyHits = BodyHits {
        centre_runs: true,
        ..CHANGED
    };

    #[test]
    fn a_center_may_part_a_word_beside_an_inline_element_with_a_block() {
        for (open, close) in [
            ("<center>", "</center>"),
            // A block in the `center` passes the centring on.
            ("<center><div>", "</div></center>"),
            ("<center><ul><li>", "</li></ul></center>"),
        ] {
            assert_exception(&Exception {
                source: format!("{open}egy<b>ket<div>to</div></b>{close}"),
                hits: CENTRED,
                excused: vec![
                    "<p>egy</p><p>ket</p><p>to</p>".to_owned(),
                    // The space that a paragraph leaves which went.
                    "<p>egy ket</p><p>to</p>".to_owned(),
                ],
                refused: vec![
                    "<p>eg</p><p>yket</p><p>to</p>".to_owned(),
                    "<p>egy</p><p>ketto</p>".to_owned(),
                    "<p>egy</p><p>ket</p>".to_owned(),
                    "<p>egy</p><p>ket</p><p>to uj</p>".to_owned(),
                ],
            });
        }
    }

    /// N5b moves an embed out of a list or a quote, so nothing stands between
    /// the two paragraphs that N3 made around it.
    #[test]
    fn a_center_may_part_a_word_beside_an_embed_that_left_it() {
        for (open, close) in [
            ("<ul><li><center>", "</center></li></ul>"),
            ("<center><blockquote><div>", "</div></blockquote></center>"),
        ] {
            assert_exception(&Exception {
                source: format!("{open}egy{VIDEO}ketto harom{close}"),
                hits: CENTRED,
                excused: vec![
                    "<ul><li><p>egy</p><p>ketto harom</p></li></ul>".to_owned(),
                    format!("{VIDEO_NODE}<ul><li><p>egy</p><p>ketto harom</p></li></ul>"),
                ],
                refused: vec![
                    // One more word, one less, one that moved, one more gap, and
                    // the gap in another place.
                    "<p>egy</p><p>uj ketto harom</p>".to_owned(),
                    "<p>egy</p><p>ketto</p>".to_owned(),
                    "<p>egy</p><p>harom ketto</p>".to_owned(),
                    "<p>egy</p><p>ket to harom</p>".to_owned(),
                    "<p>egyket</p><p>to harom</p>".to_owned(),
                ],
            });
        }
    }

    /// Where N3 gives a text no paragraph of its own, a word stays whole, also
    /// on a row where it gave another text one.
    #[test]
    fn a_center_parts_no_word_elsewhere() {
        for (source, stored) in [
            // Outside a `center`.
            (
                "egy<b>ket<div>to</div></b>".to_owned(),
                "<p>egy</p><p>ket</p><p>to</p>",
            ),
            (
                format!("<ul><li>egy{VIDEO}ketto</li></ul>"),
                "<p>egy</p><p>ketto</p>",
            ),
            // Around no block but a `center`.
            (
                "<center>egy<b>ketto</b></center>".to_owned(),
                "<p>egy</p><p>ketto</p>",
            ),
            (
                "<center>egy<b>ketto<center></center></b></center>".to_owned(),
                "<p>egy</p><p>ketto</p>",
            ),
            // Deeper in an inline element.
            (
                "<center><i>egy<b>ket<div>to</div></b></i></center>".to_owned(),
                "<p>egy</p><p>ket</p><p>to</p>",
            ),
            (
                format!("<center><i>egy{VIDEO}ketto</i></center>"),
                "<p>egy</p><p>ketto</p>",
            ),
            // In a block that carries the alignment itself.
            (
                format!("<center><p>egy{VIDEO}ketto</p></center>"),
                "<p>egy</p><p>ketto</p>",
            ),
            (
                format!("<center><h2>egy{VIDEO}ketto</h2></center>"),
                "<p>egy</p><p>ketto</p>",
            ),
            (
                format!("<center><table><tr><td>egy{VIDEO}ketto</table></center>"),
                "<p>egy</p><p>ketto</p>",
            ),
            // At an image, which is a part of the line.
            (
                "<center>egy<img src=\"/a.jpg\">ketto</center>".to_owned(),
                "<p>egy</p><p>ketto</p>",
            ),
        ] {
            let source = format!("<center>x</center>{source}");
            let stored = format!("<p>x</p>{stored}");
            assert_eq!(problems(&source, &stored, CENTRED), ["c_text"], "{source}");
        }
    }

    /// Two words that only white space, a `br` or a block in a removed element
    /// parted are two in the source, so the body fails when they are one.
    #[test]
    fn two_words_that_a_removed_element_parted_must_stay_two() {
        for between in [
            "<button><br></button>",
            "<button> </button>",
            "<svg><text> </text></svg>",
            "<math><mi>\n</mi></math>",
            "<list> </list>",
            "<object><p></p></object>",
        ] {
            let source = format!("<p>alma{between}k\u{f6}rte</p>");
            assert_eq!(
                problems(&source, "<p>alma k\u{f6}rte</p>", CHANGED),
                [""; 0],
                "{source}"
            );
            assert_eq!(
                problems(&source, "<p>almak\u{f6}rte</p>", CHANGED),
                ["c_text"],
                "{source}"
            );
        }
    }

    /// A 1×1 px image, which N4 removes.
    const PIXEL: &str = r#"<img src="data:image/gif;base64,R0lGODlhAQABAAAAAA==">"#;

    /// A box with nothing in it may part a word, only where it stands.
    #[test]
    fn a_removed_box_may_part_a_word_where_it_stands() {
        let alone = BOXES.iter().map(|name| format!("<{name}></{name}>"));
        let inside = BOXES
            .iter()
            .map(|name| format!("<list><{name}></{name}></list>"));
        let media = [
            "<img>",
            r#"<img src="https://example.org/a.jpg">"#,
            r#"<a href="/x"><img src="https://example.org/a.jpg"></a>"#,
            "<list><img></list>",
            PIXEL,
            "<iframe></iframe>",
            r#"<iframe src="https://example.org/1"> x </iframe>"#,
            r#"<input type=" hidden ">"#,
        ]
        .map(str::to_owned);
        for removed in alone.chain(inside).chain(media) {
            let source = format!("<p>egy{removed}ketto harom</p>");
            // The text of ADR 0020 §2 has one word here, so both pass.
            for stored in ["<p>egy ketto harom</p>", "<p>egyketto harom</p>"] {
                assert_eq!(problems(&source, stored, CHANGED), [""; 0], "{source}");
            }
            for stored in [
                // Parted elsewhere, one more word, one less, and two joined.
                "<p>eg yketto harom</p>",
                "<p>egy ket to harom</p>",
                "<p>egy uj ketto harom</p>",
                "<p>egy ketto</p>",
                "<p>egy kettoharom</p>",
                // The space stands on the line, so no line ends there.
                "<p>egy</p><p>ketto harom</p>",
                "<p>egy<br>ketto harom</p>",
            ] {
                assert_eq!(
                    problems(&source, stored, CHANGED),
                    ["c_text"],
                    "{source} -> {stored}"
                );
            }
        }
        // What shows nothing parts no word.
        for nothing in [
            "<script> </script>",
            "<math></math>",
            "<list></list>",
            "<b></b>",
            r#"<input type="hidden">"#,
            r#"<list><input type="HIDDEN"></list>"#,
            "<template><img><input></template>",
        ] {
            let source = format!("<p>egy{nothing}ketto</p>");
            assert_eq!(
                problems(&source, "<p>egy ketto</p>", CHANGED),
                ["c_text"],
                "{source}"
            );
        }
    }

    /// N5b puts an image or an embed that stands in a mark of loose text in front
    /// of the mark. Where a box parted the word that runs into the mark, the two
    /// lines around the medium are right.
    #[test]
    fn a_medium_that_moved_to_a_removed_box_may_part_the_word() {
        let image = r#"<img src="/storage/uploads/a.jpg" alt="a">"#;
        for gone in [
            "<button></button>",
            "<svg></svg>",
            "<input>",
            "<progress></progress>",
            r#"<img src="https://example.org/b.jpg">"#,
            "<iframe></iframe>",
            PIXEL,
        ] {
            for (medium, kept) in [
                (image, format!("<p>{image}</p>")),
                (VIDEO, VIDEO_NODE.into()),
            ] {
                for (open, close) in [("<strong>", "</strong>"), (r#"<a href="/x">"#, "</a>")] {
                    let source = format!("egy{gone}{open}ketto harom{medium}{close}");
                    let out = normalised(&source).expect("a body that settles");
                    let text = html_to_search_text(&out.html);
                    assert_eq!(text, "egy ketto harom", "{source}");
                    assert_eq!(
                        problems(&source, &out.html, BodyHits::from(&out.report)),
                        [""; 0],
                        "{source}"
                    );
                }
                let source = format!("egy{gone}<b>ketto harom{medium}</b>");
                for stored in [
                    // The medium stands elsewhere, and the line ends all the same.
                    format!("{kept}<p>egy</p><p>ketto harom</p>"),
                    format!("<p>egy</p><p>ketto harom</p>{kept}"),
                    // The medium, and a second cut or two words joined.
                    format!("<p>egy</p>{kept}<p>ket to harom</p>"),
                    format!("<p>egy</p>{kept}<p>kettoharom</p>"),
                    // The medium cuts the word where no box stood.
                    format!("<p>egyket</p>{kept}<p>to harom</p>"),
                ] {
                    assert_eq!(problems(&source, &stored, CHANGED), ["c_text"], "{stored}");
                }
            }
        }
    }

    /// N7 leaves the text of a `progress` in the line, with a box around it.
    #[test]
    fn a_control_that_leaves_its_text_may_part_a_word_at_both_ends() {
        for name in BOXES_WITH_A_REST {
            let source = format!("<p>egy<{name}>ketto</{name}>harom negy</p>");
            for stored in ["<p>egy ketto harom negy</p>", "<p>egykettoharom negy</p>"] {
                assert_eq!(problems(&source, stored, CHANGED), [""; 0], "{source}");
            }
            for stored in [
                "<p>egy ket to harom negy</p>",
                "<p>egy ketto ha rom negy</p>",
                "<p>egy ketto haromnegy</p>",
            ] {
                assert_eq!(problems(&source, stored, CHANGED), ["c_text"], "{stored}");
            }
        }
        // Any other control has no text of its own left behind it.
        let source = "<p>egy<b><input>ketto</b>harom</p>";
        assert_eq!(
            problems(source, "<p>egy <b>ketto</b> harom</p>", CHANGED),
            ["c_text"]
        );
    }

    /// The exception is for a picture that is gone. One that the target still
    /// holds stands in front of the block that it left, and what parts the word
    /// then is no space for it.
    #[test]
    fn a_medium_that_moved_parts_no_word_where_it_stood() {
        let file = r#"<img src="/storage/uploads/a.jpg" alt="a">"#;
        let encoded = r#"<img src="/storage/uploads/%C3%A9v%20vege.jpg" alt="a">"#;
        let extracted = r#"<img src="/storage/uploads/posts/9/inline-1.gif" alt="a">"#;
        let playlist = VIDEO_NODE.replace("AbCdEfGhIjK", "videoseries?list=PL");
        for (medium, kept) in [
            (file, file),
            // With its address written anew by N2, N4, N6 and the sanitiser.
            (
                r#"<img src="https://verseghy-gimnazium.net/storage/uploads/a.jpg?1" alt="a">"#,
                file,
            ),
            (
                "<img src=\" /storage/uploads/\u{e9}v vege.jpg\" alt=\"a\">",
                encoded,
            ),
            // A browser drops the line break and the tab in an address.
            (
                "<img src=\"/storage/up&#9;loads/a.&#10;jpg\" alt=\"a\">",
                file,
            ),
            (
                r#"<img src="data:image/gif;base64,R0lGODlhAgABAAAAAA==" alt="a">"#,
                extracted,
            ),
            (VIDEO, VIDEO_NODE),
            (
                r#"<iframe src="https://www.youtube.com/embed?listType=playlist&amp;list=PL"></iframe>"#,
                playlist.as_str(),
            ),
        ] {
            let source = format!("<ul><li>egy{medium}ketto harom</li></ul>");
            let stored = |line: &str| format!("<p>{kept}</p><ul><li>{line}</li></ul>");
            assert_eq!(
                problems(&source, &stored("egyketto harom"), CHANGED),
                [""; 0],
                "{source}"
            );
            for line in ["egy ketto harom", "egyketto ha rom", "egykettoharom"] {
                assert_eq!(
                    problems(&source, &stored(line), CHANGED),
                    ["c_text"],
                    "{source} -> {line}"
                );
            }
            // Nor when another one is gone from the same body, which parts the
            // word around itself alone.
            for gone in ["<img>", "<iframe></iframe>", r#"<img src="/b.jpg">"#] {
                let source = format!("{source}<p>a{gone}b</p>");
                assert_eq!(
                    problems(
                        &source,
                        &format!("{}<p>a b</p>", stored("egyketto harom")),
                        CHANGED
                    ),
                    [""; 0],
                    "{source}"
                );
                assert_eq!(
                    problems(
                        &source,
                        &format!("{}<p>a b</p>", stored("egy ketto harom")),
                        CHANGED
                    ),
                    ["c_text"],
                    "{source}"
                );
            }
        }
        // The same medium twice, and one left: nothing tells which one went.
        let source = format!("<ul><li>egy{file}ketto</li></ul><p>a{file}b</p>");
        for (first, second) in [("egy ketto", "ab"), ("egyketto", "a b")] {
            let stored = format!("<p>{file}</p><ul><li>{first}</li></ul><p>{second}</p>");
            assert_eq!(problems(&source, &stored, CHANGED), [""; 0], "{stored}");
        }
    }

    #[test]
    fn a_medium_is_named_by_the_last_part_of_its_path() {
        for (address, name) in [
            ("", ""),
            ("/storage/uploads/a.jpg", "a.jpg"),
            (" https://a.example/b/a.jpg?w=1/2#c/d\n", "a.jpg"),
            ("https:\\\\a.example\\a.jpg", "a.jpg"),
            ("/storage/uploads/a\r\n b\t.jp\ng", "a b.jpg"),
            ("\tda\nta:image/png;base64,AA/BB", "inline-"),
            ("/storage/uploads/%C3%A9v%20vege.jpg", "\u{e9}v vege.jpg"),
            // Not UTF-8, and no code.
            ("/a%FF.jpg", "a\u{fffd}.jpg"),
            ("/100%.jpg", "100%.jpg"),
            ("DATA:image/png;base64,AA/BB", "inline-"),
            ("/storage/uploads/posts/9/inline-12.png", "inline-"),
            (
                "https://www.youtube.com/embed/AbCdEfGhIjK?start=5",
                "AbCdEfGhIjK",
            ),
            ("https://www.youtube.com/embed?list=PL", "videoseries"),
        ] {
            assert_eq!(medium_name(address), name, "{address}");
        }
    }

    #[test]
    fn a_difference_says_where_and_no_word() {
        let source = "<p>egy ketto harom</p>";
        for (stored, word, target) in [
            ("<p>egy</p>", 2, 1),
            ("<p>uj egy ketto harom</p>", 1, 4),
            ("<p>egy kettoharom</p>", 3, 2),
            ("<p>egy ketto harom uj</p>", 4, 4),
            ("", 1, 0),
        ] {
            let found = check_body(source, stored, &expected(stored, CHANGED));
            assert_eq!(
                found.differences,
                [BodyDifference::Text(TextDifference::Words {
                    word,
                    source: 3,
                    target,
                })],
                "{stored}"
            );
        }
        let link = format!(r#"<iframe src="{ADDRESS}"></iframe>"#);
        let hits = BodyHits {
            iframe_links: 1,
            ..CHANGED
        };
        assert_eq!(
            check_body(&link, "", &expected("", hits)).differences,
            [BodyDifference::Text(TextDifference::Links {
                expected: 1,
                found: 0
            })]
        );
    }

    #[test]
    fn only_the_five_references_are_known() {
        for (stored, count) in [
            ("&amp;&lt;&gt;&nbsp;&quot;", 0),
            ("&amp;ndash;", 0),
            ("&ndash; &#160; &", 3),
            ("&AMP;", 1),
        ] {
            assert_eq!(other_references(stored), count, "{stored}");
        }
    }

    #[test]
    fn no_break_spaces_may_only_become_fewer_and_only_with_a_hit() {
        let hits = BodyHits {
            may_lose_spaces: true,
            ..CHANGED
        };
        let source = "<p>egy&nbsp; ketto&nbsp;</p><p hidden>&nbsp;</p>";
        let fewer = "<p>egy&nbsp; ketto</p>";
        let found = check_body(source, fewer, &expected(fewer, hits));
        assert_eq!(found.differences, []);
        assert_eq!(
            found.no_break_spaces,
            Some(SpaceCounts {
                source: 3,
                target: 1
            })
        );
        let more = "<p>egy&nbsp; ketto&nbsp;&nbsp;&nbsp;</p>";
        assert_eq!(problems(source, more, hits), ["e_no_break_spaces"]);
        // One in an attribute or in a script is none that a reader sees.
        let unseen = "<p title=\"&nbsp;\">egy</p><script>\u{a0}</script>";
        assert_eq!(problems(unseen, "<p>egy</p>", CHANGED), [""; 0]);
    }

    /// Such a row has a problem of its own, and its text may have gone with
    /// what the sanitiser removed.
    #[test]
    fn a_body_with_an_open_removal_is_judged_on_its_bytes_references_and_markup() {
        let source = "<p>egy&nbsp;ketto</p>";
        let open = |stored: &str, written: &str| {
            let expected = Expected {
                written: FileDigest::of(written.as_bytes()),
                judged: false,
                ..expected(stored, BodyHits::default())
            };
            check_body(source, stored, &expected).differences
        };
        assert_eq!(open("<p>egy</p>", "<p>egy</p>"), []);
        assert_eq!(
            open("<p>egy &ndash;</p>", "<p>egy</p>"),
            [BodyDifference::StoredBytes, BodyDifference::References(1)]
        );
    }

    #[test]
    fn only_a_short_draft_has_no_digests() {
        let digests = |text: &str, public| {
            let body = format!("<p>{text}</p>\n<p></p>");
            let expected = Expected {
                public,
                ..expected(&body, BodyHits::default())
            };
            (check_body(&body, &body, &expected).digests, body)
        };
        let long = "a ".repeat(GUESSABLE_CHARACTERS);
        for (text, public) in [("a", true), (long.as_str(), true), (long.as_str(), false)] {
            let (found, body) = digests(text, public);
            assert_eq!(
                found,
                Some(BodyDigests {
                    source: FileDigest::of(body.as_bytes()),
                    dom: FileDigest::of(body.replace('\n', "").as_bytes()),
                    target: FileDigest::of(body.as_bytes()),
                })
            );
        }
        for short in ["", "a", &long[2..]] {
            assert_eq!(digests(short, false).0, None);
        }
    }

    #[test]
    fn the_part_adds_up_and_names_no_text() {
        let mut part = BodyChecksPart::new(ContentEntity::Pages);
        assert_eq!(
            (part.v5(), part.v6()),
            (CheckOutcome::Passed, CheckOutcome::Passed)
        );
        assert_eq!(BodyChecksFailure::of(&part), None);
        for id in 1..=12 {
            let stored = "<center>titok</center><center></center>";
            let findings = check_body("<p>titok ketto</p>", stored, &expected(stored, CHANGED));
            part.add(id, false, true, findings);
        }
        part.add(
            13,
            true,
            false,
            check_body("", "", &expected("", BodyHits::default())),
        );
        part.add_mismatch(14);
        assert_eq!((part.checked, part.empty), (13, 1));
        assert_eq!(part.not_judged, [13]);
        assert_eq!(part.failures.len(), 13);
        assert_eq!(part.digests.len(), 13);
        assert_eq!(
            part.legacy[3],
            LegacyFound {
                markup: LegacyMarkup::Center,
                found: 24,
                rows: 12,
                first: (1..=10).collect(),
            }
        );
        assert_eq!(
            (part.v5(), part.v6()),
            (CheckOutcome::Failed, CheckOutcome::Failed)
        );
        let message = BodyChecksFailure::of(&part).expect("failures").to_string();
        assert!(
            message.starts_with("V5 and V6 failed: 14 problems of the stored bodies"),
            "{message}"
        );
        for line in [
            "\n- V5: pages 1: (c) the text differs from the source's at word 2 (the source has 2 \
             words, the target 1)\n",
            "\n- V5: pages 14: (a) the stored bytes are not those that the content write service \
             made\n",
            "\n- V6: pages: center: 24 in 12 bodies: id 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 and 2 more",
        ] {
            assert!(message.contains(line), "{line} in {message}");
        }
        assert!(!message.contains("titok"), "{message}");
    }

    #[test]
    fn a_long_list_of_failures_is_cut() {
        let mut part = BodyChecksPart::new(ContentEntity::Posts);
        (1..=60).for_each(|id| part.add_mismatch(id));
        let message = BodyChecksFailure::of(&part).expect("failures").to_string();
        assert!(message.starts_with("V5 failed: 60 problems"), "{message}");
        assert_eq!(message.lines().count(), 52, "{message}");
        assert!(message.ends_with("\n- and 10 more"), "{message}");
    }

    /// A deeply nested source, on a small stack, so that a walk that called
    /// itself for each level would end the test. (html5ever's parse of such a
    /// body takes time by the square of its depth.)
    #[test]
    fn a_deep_body_does_not_overflow_the_stack() {
        let deep = |tag: &str| format!("{}egy", format!("<{tag}>").repeat(3_000));
        for body in [deep("b"), deep("center"), deep("div")] {
            let check = move || check_body(&body, &body, &expected(&body, BodyHits::default()));
            let found = std::thread::Builder::new()
                .stack_size(256 * 1024)
                .spawn(check)
                .expect("a thread")
                .join()
                .expect("a check that ends");
            assert_eq!(found.differences, []);
        }
    }

    /// What the import stores for `raw` with the hits that the normaliser
    /// reports, or `None` for a body that it refuses.
    fn normalised(raw: &str) -> Option<Normalised> {
        let folder = InlineImageFolder::new(ContentEntity::Posts, 91);
        normalise_with_images(raw, &SANITIZER, InlineImages::PlannedIn(folder)).ok()
    }

    /// At least 1024 cases, as the properties of the normaliser itself.
    fn config() -> ProptestConfig {
        let default = ProptestConfig::default();
        ProptestConfig {
            cases: default.cases.max(1024),
            ..default
        }
    }

    /// What stands in front of each character of `text` and behind the last,
    /// white space left out: whether there is white space, and whether there is
    /// [`SHOWN`].
    fn places_in(text: &str) -> Vec<(bool, bool)> {
        let mut places = vec![(false, false)];
        for character in text.chars() {
            let last = places.last_mut().expect("the first is always there");
            if character.is_whitespace() {
                last.0 = true;
            } else if SHOWN.contains(character) {
                last.1 = true;
            } else {
                places.push((false, false));
            }
        }
        places
    }

    /// Every place between two characters of one text node where a space can be
    /// written, and every single space between two of them: the node, the byte in
    /// its text, and how many characters of the body stand in front, white space
    /// left out.
    fn spaces_to_change(html: &Html) -> Vec<(NodeId, usize, usize)> {
        let mut found = Vec::new();
        let mut place = 0;
        for node in html.root_element().descendants() {
            let Node::Text(text) = node.value() else {
                continue;
            };
            let characters: Vec<(usize, char)> = text.char_indices().collect();
            for (index, &(at, character)) in characters.iter().enumerate() {
                let is_word = |index: Option<usize>| {
                    index
                        .and_then(|index| characters.get(index))
                        .is_some_and(|(_, beside)| !beside.is_whitespace())
                };
                let ends = is_word(index.checked_sub(1));
                if character == ' ' {
                    if ends && is_word(Some(index + 1)) {
                        found.push((node.id(), at, place));
                    }
                } else if !character.is_whitespace() {
                    if ends {
                        found.push((node.id(), at, place));
                    }
                    place += 1;
                }
            }
        }
        found
    }

    /// A text node with a word, and the word's place in it.
    fn texts_with_words(html: &Html) -> Vec<(NodeId, std::ops::Range<usize>)> {
        let mut found = Vec::new();
        for node in html.root_element().descendants() {
            let Node::Text(text) = node.value() else {
                continue;
            };
            for word in text.split_whitespace() {
                let start = word.as_ptr() as usize - text.as_ptr() as usize;
                found.push((node.id(), start..start + word.len()));
            }
        }
        found
    }

    /// Whether an image or an embed stands in an inline element of loose text,
    /// at the top level of `raw`
    /// ([`an_image_that_was_moved_into_a_word_is_a_difference`]).
    fn has_a_medium_in_a_loose_mark(raw: &str) -> bool {
        let is_medium =
            |element: ElementRef<'_>| matches!(element.value().name(), "img" | "iframe");
        Html::parse_fragment(raw)
            .root_element()
            .child_elements()
            .filter(|element| !BLOCKS.contains(&element.value().name()) && !is_medium(*element))
            .any(|mark| mark.descendent_elements().any(is_medium))
    }

    /// N5b puts an image that stands in a mark in front of the top-level
    /// element that holds it. In loose text, outside every paragraph, that is
    /// the mark itself, so the image parts the word that runs into the mark,
    /// where it did not stand. No exception of data-migration.md §10 names
    /// that, so the row fails, and an editor puts the text into a paragraph.
    #[test]
    fn an_image_that_was_moved_into_a_word_is_a_difference() {
        let loose = r#"alma<strong>fa<img src="/storage/uploads/a.jpg" alt="a"></strong>"#;
        assert!(has_a_medium_in_a_loose_mark(loose));
        assert_eq!(
            differences_of_the_output(loose),
            [BodyDifference::Text(TextDifference::Words {
                word: 1,
                source: 1,
                target: 2
            })]
        );
        let in_a_paragraph = format!("<p>{loose}</p>");
        assert!(!has_a_medium_in_a_loose_mark(&in_a_paragraph));
        assert_eq!(differences_of_the_output(&in_a_paragraph), []);
    }

    /// What V5 finds in the real output of the normaliser for `raw`.
    fn differences_of_the_output(raw: &str) -> Vec<BodyDifference> {
        let out = normalised(raw).expect("a body that settles");
        assert!(!out.report.has_unplanned_removals(), "{raw}");
        let expected = expected(&out.html, BodyHits::from(&out.report));
        check_body(raw, &out.html, &expected).differences
    }

    /// The real output for a word around an embed in a `center`: the embed
    /// stands in front of the block, and N3's two paragraphs in it.
    #[test]
    fn a_word_around_an_embed_that_the_normaliser_moved_passes() {
        let padlet = r#"<iframe src="https://padlet.com/embed/proba"></iframe>"#;
        for embed in [VIDEO, padlet] {
            for (open, close) in [
                ("<ul><li><center>", "</center></li></ul>"),
                ("<blockquote><center>", "</center></blockquote>"),
                ("<table><tr><td>x<center>", "</center></td></tr></table>"),
                ("<center><ul><li>", "</li></ul></center>"),
                ("<center>", "</center>"),
            ] {
                let raw = format!("{open}Alma{embed}fa{close}");
                assert_eq!(differences_of_the_output(&raw), [], "{raw}");
            }
        }
        let raw = format!("<ul><li><center>Alma{VIDEO}fa</center></li></ul>");
        let out = normalised(&raw).expect("a body that settles").html;
        let (embed, list) = out.split_once("</iframe></p>").expect("the embed first");
        assert!(!embed.contains("Alma"), "{out}");
        assert_eq!(
            list,
            "<ul><li><p style=\"text-align: center\">Alma</p>\
             <p style=\"text-align: center\">fa</p></li></ul>"
        );
    }

    /// N3 gives the pixel between the two words a paragraph, N4 takes both away,
    /// and a space is left where only that paragraph parted the words.
    #[test]
    fn a_word_beside_a_paragraph_that_left_a_center_passes() {
        let pixel = r#"<img src="data:image/gif;base64,R0lGODlhAQABAAAAAA==">"#;
        let raw = format!("<center><b>a<ul></ul>Alma</b>{pixel}<b>fa<p></p></b></center>");
        let out = normalised(&raw).expect("a body that settles").html;
        assert!(
            out.contains("<strong>Alma</strong> <strong>fa</strong>"),
            "{out}"
        );
        assert_eq!(differences_of_the_output(&raw), []);
    }

    /// Loose text in whose marks and links images and embeds stand, with what the
    /// import removes among the words. And whether one of the media moves into a
    /// word that nothing else parts
    /// ([`an_image_that_was_moved_into_a_word_is_a_difference`]).
    fn arb_loose_media() -> impl Strategy<Value = (String, bool)> {
        /// What stands for the front of a mark that holds a medium.
        const MOVED: &str = "\u{e001}";
        #[rustfmt::skip]
        const PIECES: &[(&str, &str)] = &[
            ("a", "a"), ("bc", "bc"), ("\u{e9}", "\u{e9}"), ("a", "a"), ("bc", "bc"), (" ", " "),
            ("<button></button>", SHOWN), ("<svg></svg>", SHOWN), ("<input>", SHOWN), ("<img>", SHOWN),
            ("<iframe></iframe>", SHOWN), (PIXEL, SHOWN), ("<!-- c -->", ""), ("<script>s</script>", ""),
        ];
        // The place that a medium left parts a word too, while it is read.
        const KEPT: &[(&str, &str)] = &[
            (r#"<img src="/storage/uploads/a.jpg" alt="a">"#, SHOWN),
            (VIDEO, SHOWN),
        ];
        let piece = || prop::sample::select(PIECES).boxed();
        let medium = prop::sample::select(KEPT);
        let mark = (
            prop::sample::select(vec![("<b>", "</b>"), (r#"<a href="/x">"#, "</a>")]),
            prop::collection::vec(prop_oneof![3 => piece(), 1 => medium], 0..5),
        );
        let mark = mark.prop_map(|((open, close), inside)| {
            let (raw, read): (String, String) = inside.iter().copied().unzip();
            let moved = inside.iter().any(|piece| KEPT.contains(piece));
            let front = if moved { MOVED } else { "" };
            (format!("{open}{raw}{close}"), format!("{front}{read}"))
        });
        let piece = piece().prop_map(|(raw, read)| (raw.to_owned(), read.to_owned()));
        prop::collection::vec(prop_oneof![piece, mark], 0..8).prop_map(|line| {
            let (raw, read): (String, String) = line.into_iter().unzip();
            // What stands between two characters of the words.
            let gaps = read.split(|character: char| character.is_alphabetic());
            let between = gaps.clone().count().saturating_sub(2);
            let cut = gaps.skip(1).take(between).any(|gap| {
                gap.contains(MOVED) && !gap.contains(SHOWN) && !gap.contains(char::is_whitespace)
            });
            (raw, cut)
        })
    }

    /// An image whose address holds what the URL parser changes or drops.
    fn arb_address() -> impl Strategy<Value = String> {
        #[rustfmt::skip]
        const PARTS: &[&str] = &[
            "a", "\u{e9}", "20", " ", "&#9;", "&#10;", "&#13;", "%", "%20", "%C3%A9", "%25", "&amp;",
            "&quot;", "(", "+", "|", "/", "\\", "./", "../",
        ];
        (
            prop::sample::select(vec!["", " HTTP://verseghy-gimnazium.net"]),
            prop::collection::vec(prop::sample::select(PARTS), 0..6),
        )
            .prop_map(|(host, parts)| {
                let name = parts.concat();
                format!(r#"<p><img src="{host}/storage/uploads/{name}.jpg" alt="a"></p>"#)
            })
    }

    /// The legacy markup of every generator that nests what a body holds.
    fn arb_raw() -> impl Strategy<Value = String> {
        prop_oneof![arb_legacy(), arb_soup(), arb_embeds()]
    }

    proptest! {
        #![proptest_config(config())]

        /// The checks pass on what the normaliser really writes, but for the
        /// parted words of the test above.
        #[test]
        fn every_output_of_the_normaliser_passes(raw in arb_raw()) {
            if let Some(out) = normalised(&raw) {
                let expected = Expected {
                    judged: !out.report.has_unplanned_removals(),
                    ..expected(&out.html, BodyHits::from(&out.report))
                };
                let found = check_body(&raw, &out.html, &expected);
                let known = has_a_medium_in_a_loose_mark(&raw);
                let failed: Vec<_> = found
                    .differences
                    .iter()
                    .filter(|found| !(known && found.name() == "c_text"))
                    .collect();
                prop_assert!(failed.is_empty(), "{:?}: {:?} -> {:?}", failed, raw, out.html);
                prop_assert!(found.legacy.iter().all(|(_, count)| count == 0));
            }
        }

        /// They pass too on a body whose accepted removals took no text with
        /// them: the words that a removed element parted are still two.
        #[test]
        fn a_body_with_accepted_removals_passes((raw, _) in arb_removed(false, true)) {
            let out = normalised(&raw).expect("a body that settles");
            let expected = expected(&out.html, BodyHits::from(&out.report));
            let found = check_body(&raw, &out.html, &expected);
            prop_assert_eq!(found.differences, [], "{:?} -> {:?}", raw, out.html);
        }

        /// In loose text a medium moves in front of the mark that holds it. That
        /// parts a word rightly where something that goes parted it before, and
        /// nowhere else.
        #[test]
        fn a_medium_that_moves_in_loose_text_parts_a_word_only_at_a_removal(
            (raw, cuts_a_word) in arb_loose_media(),
        ) {
            let out = normalised(&raw).expect("a body that settles");
            let expected = expected(&out.html, BodyHits::from(&out.report));
            let found: Vec<_> = check_body(&raw, &out.html, &expected)
                .differences
                .iter()
                .map(BodyDifference::name)
                .collect();
            let known: &[&str] = if cuts_a_word { &["c_text"] } else { &[] };
            prop_assert_eq!(found, known, "{:?} -> {:?}", raw, out.html);
        }

        /// After what the import takes away, a space is excused only where a
        /// reader saw something of it, and every other space that comes, and every
        /// one that goes, is found.
        #[test]
        fn a_word_cut_or_joined_beside_a_removal_is_found(
            (raw, read) in arb_removed(false, true),
            which in any::<Index>(),
        ) {
            let out = normalised(&raw).expect("a body that settles");
            let places = places_in(&html_to_search_text(&read));
            let mut target = Html::parse_fragment(&out.html);
            let changes = spaces_to_change(&target);
            if !changes.is_empty() {
                let (id, at, place) = *which.get(&changes);
                let mut joins = false;
                if let Some(mut node) = target.tree.get_mut(id)
                    && let Node::Text(text) = node.value()
                {
                    let mut words = text.to_string();
                    joins = words[at..].starts_with(' ');
                    if joins {
                        words.remove(at);
                    } else {
                        words.insert(at, ' ');
                    }
                    text.text = words.into();
                }
                let stored = target.root_element().inner_html();
                let hits = BodyHits { changed: true, ..BodyHits::from(&out.report) };
                let found = check_body(&raw, &stored, &expected(&stored, hits));
                // The source has two words there, or a box between them, or one
                // word.
                let (gap, shown) = places[place];
                prop_assert_eq!(
                    found.differences.iter().any(|found| found.name() == "c_text"),
                    if joins { gap } else { !shown },
                    "{:?} -> {:?}", raw, stored
                );
            }
        }

        /// The name of an image or an embed that content-v1 keeps is the one that
        /// it had in the legacy body, so that V5 sees which ones are gone.
        #[test]
        fn a_kept_medium_keeps_its_name(raw in prop_oneof![arb_raw(), arb_address()]) {
            if let Some(out) = normalised(&raw) {
                let names = |html: &str| {
                    let mut names = BTreeMap::new();
                    for (_, name) in Reading::of(&Html::parse_fragment(html)).media {
                        *names.entry(name).or_insert(0_usize) += 1;
                    }
                    names
                };
                let before = names(&raw);
                for (name, count) in names(&out.html) {
                    prop_assert!(
                        before.get(&name).is_some_and(|had| *had >= count),
                        "{}: {:?} -> {:?}", name, raw, out.html
                    );
                }
            }
        }

        /// A word that is taken out of the target is found, whatever exception
        /// is open.
        #[test]
        fn a_lost_word_is_always_found(raw in arb_raw(), which in any::<Index>()) {
            if let Some(out) = normalised(&raw) {
                let mut target = Html::parse_fragment(&out.html);
                let words = texts_with_words(&target);
                if !words.is_empty() {
                    let (node, word) = which.get(&words).clone();
                    if let Some(mut node) = target.tree.get_mut(node)
                        && let Node::Text(text) = node.value()
                    {
                        let mut left = text.to_string();
                        left.replace_range(word, "");
                        text.text = left.into();
                    }
                    let stored = target.root_element().inner_html();
                    let hits = BodyHits { changed: true, ..BodyHits::from(&out.report) };
                    let found = check_body(&raw, &stored, &expected(&stored, hits));
                    prop_assert!(
                        found.differences.iter().any(|found| found.name() == "c_text"),
                        "{:?} -> {:?}", raw, stored
                    );
                }
            }
        }

        /// The walk of this module tells the same words as the search text,
        /// but for the order of the parts of a table.
        #[test]
        fn the_text_is_that_of_the_search_text(raw in arb_raw()) {
            let mut read = words(&raw);
            let searched = html_to_search_text(&raw);
            let mut searched: Vec<&str> = searched.split(' ').filter(|word| !word.is_empty()).collect();
            if ["<caption", "<thead", "<tfoot"].iter().any(|part| raw.contains(part)) {
                read.sort_unstable();
                searched.sort_unstable();
            }
            prop_assert_eq!(read, searched, "{:?}", raw);
        }

        /// A body is compared equal with itself, and its digests are the same
        /// every time.
        #[test]
        fn a_body_equals_itself(raw in arb_soup()) {
            let expected = expected(&raw, BodyHits::default());
            let found = check_body(&raw, &raw, &expected);
            prop_assert!(
                found.differences.iter().all(|found| found.name() == "d_character_references"),
                "{:?}", found
            );
            prop_assert_eq!(&found, &check_body(&raw, &raw, &expected));
        }
    }
}
