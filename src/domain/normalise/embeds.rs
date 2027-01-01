//! N1 and N2: the legacy embeds become the editor's `YouTube` and padlet
//! nodes, or a link (data-migration.md §7.1 and §7.4, editor.md §3.7 and §9,
//! ADR 0017 §2 step 2, ADR 0043).
//!
//! content-v1 stores an embed in exactly one shape per provider, the one the
//! editor's node writes (editor.md §3.7):
//!
//! ```html
//! <p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/AbCdEfGhIjK" width="640" height="360" title="Videó" style="aspect-ratio: 16 / 9; height: auto; max-width: 640px; min-height: 200px; width: 100%" allow="…" allowfullscreen="" referrerpolicy="…"></iframe></p>
//! ```
//!
//! The legacy bodies hold two other shapes (research: gap-06 §2.1): the
//! wrapper of `CKEditor` 4's `embed` plugin, a `div[data-oembed-url]` around
//! the markup that its oEmbed service returned, and a bare `YouTube` iframe
//! pasted into the source view with a fixed size. The editor would read the
//! iframe of either on load, and rewrite it at the next save; content-v1
//! keeps no legacy variant (decision 15b), so the import writes the node's
//! own markup, byte for byte what the editor stores for the same embed
//! (`tests/fixtures/embed_cases.json`, which the editor's tests run too).
//!
//! **One reader.** [`read`] reads an iframe's `src` as the editor's node
//! does (`admin/src/rich-text/youtube-input.ts`, `padlet-input.ts`): an
//! embed address on a provider's host, `http` included for `YouTube` (D136),
//! `/embed?listType=playlist&list=…` read as `/embed/videoseries?list=…`
//! (D129), `start` and `list` kept, every other parameter dropped. Whether
//! the address it builds may be stored is the sanitiser's own answer
//! ([`url_rules::embed_src`]), so a video id that is not 11 characters is
//! refused by the one rule there is (D132). Such an iframe is left as it is:
//! N7 removes it, a removal that no step planned, so the import reports the
//! embed and stops on the row until an editor has looked (D326). So is one
//! that names a provider in a form the editor does not read: without the
//! scheme (`//www.youtube.com/…`) or on another host of the provider's domain
//! (`youtube.com`, `youtu.be`; [`PROVIDER_DOMAINS`]). It is the provider's
//! embed, not another service's, so no link may take its place unseen.
//!
//! **N1, the wrappers.** Each `div[data-oembed-url]` that N7 would not
//! remove with its surroundings becomes one of these:
//!
//! - **the embed** ([`Rule::OembedToYoutube`], [`Rule::OembedToPadlet`]),
//!   when it holds exactly one iframe, one that [`read`] reads, and nothing
//!   else a reader sees. The boxes, the comment and the script around the
//!   iframe go with the wrapper;
//! - **a paragraph with a link** to the address in `data-oembed-url`
//!   ([`Rule::OembedToLink`]), when no iframe in it is a provider's and it
//!   holds only the markup of a service's own embed code ([`FALLBACK`]): any
//!   other service, because iframes are allowed only from `YouTube` and
//!   padlet (decision 15). The link's text is the text the wrapper showed
//!   (the fallback that a social network's markup carries), white space
//!   collapsed, or the address when it showed none, so no text that readers
//!   and the search found is lost (data-migration.md §10, V5(c)). A space takes
//!   the place of an iframe between two of its words, by the rule for all that
//!   goes from a line (`kinds.rs`, "What goes from between two words");
//! - **left as it is** otherwise: a provider's iframe that cannot be stored,
//!   two iframes, an iframe with text in it, text beside the embed, an image,
//!   a table or another wrapper inside it, an address that is no web address
//!   content-v1 links to, or a place where no paragraph may stand (a heading,
//!   a link). N2 and N5b still convert and place the iframes they can read,
//!   and N7 unwraps the wrapper, also one that N5b emptied, which stops the
//!   import for an editor's review.
//!
//! **N2, the bare iframes.** Every other iframe that [`read`] reads gets the
//! canonical markup ([`Rule::YoutubeIframeShaped`],
//! [`Rule::PadletIframeShaped`]): its address, `width`, `height`, `style`,
//! `allow`, `allowfullscreen` and `referrerpolicy` are replaced and
//! `frameborder`, `tabindex` and `scrolling` go (editor.md §9). An attribute
//! outside that list (a `class`, an `id`) stays for N7's review, as D168
//! decided for the images.
//!
//! **N2, the iframes of other services** become a link to their address
//! ([`Rule::IframeToLink`]), because ADR 0017 §2 turns "any other embed" into
//! one: in the place of the iframe when its parent is a paragraph, kept
//! apart from the words beside it by a space ("The words beside a link",
//! below), and in a paragraph of its own elsewhere. As for N1, the address
//! must be a web address that content-v1 links to and the place one where a
//! paragraph may stand; any other iframe is left for N7's review.
//!
//! **The words beside a link.** A word that ran into the address of a link
//! would be one word with it, for a reader and for the search
//! (data-migration.md §10, V5(c); ADR 0148 §3). What stood between the two in
//! the legacy body does not tell, because a later step may take it away:
//!
//! | Between the word and the link | What becomes of it | Parts them |
//! |---|---|---|
//! | an image of at most 1×1 px in a `data:` address | N4 removes it | no |
//! | an image without a `src`, or with one that content-v1 refuses | N7 removes it | no |
//! | an iframe without a `src`, with one that content-v1 refuses, or with text in it that no link may replace | N7 removes it | no |
//! | any other image or embed, in a mark, or in a paragraph that is not at the top level | N5b moves it in front of the top-level block | no |
//! | the same as the child of a paragraph at the top level | N5b splits the paragraph there | yes |
//! | a `button`, a `script`, an `svg` or another element that N7 removes with its content, also with a `br` or white space in it | N7 removes it | no |
//! | a comment, an empty mark | N5b or N7 removes it | no |
//! | a `br` | it stays: N5 and N6 touch none, N5b trims a line only up to it, and N7 keeps it | yes |
//! | white space, U+00A0 included | N5b leaves one space of a run, and every U+00A0 | yes |
//!
//! So N2 writes no space. [`part_links`] does, once N4 has run and N5b's image
//! and embed rules have given every medium its place: what still stands beside
//! a link then is there to stay, or is one of the elements that N7 removes,
//! which its walk goes past ([`kinds::word_beside`]). A space that N2 wrote
//! would have to be taken back where a split parts the two, and N5b would count
//! it as white space of the legacy body where the split's trim does not reach
//! it.
//!
//! A link in a paragraph of its own, N1's always, needs no space: N5b gives
//! the text beside it a paragraph too, and takes a paragraph off only where
//! it stands alone or in front of an item's lists (`structure.rs`, rule 5).
//!
//! **Text in an iframe.** An iframe's content is raw text to the parser, and
//! no browser shows it. It may be the fallback of an old embed code, but also
//! the rest of the post, when a hand-written iframe was never closed. So
//! neither rule removes it: it stays in a provider's iframe for N7, whose
//! removal of it no step plans, and another service's iframe with text in it
//! is left whole.
//!
//! **Titles.** A `YouTube` title that is missing, blank or exactly "`YouTube`
//! video player" becomes „Videó”; any other is kept as written (D135). A
//! padlet without a title gets "Padlet", the canonical markup's (editor.md
//! §3.7). An iframe that already has the canonical markup keeps its title
//! whatever it is, or none, because the editor's load keeps it: otherwise
//! `content_normalize` would rewrite bodies that the editor stored.
//!
//! **Lost options.** `YouTube` parameters that changed the playback and that
//! content-v1 does not keep (`controls=0`, `autoplay=1`, `end`, `loop`,
//! `playlist`) are counted ([`Rule::EmbedOptionsDropped`]), the ones the
//! editor tells its user about (D134).
//!
//! **Where the embed stands** is N5b's work (`image_layout.rs`), which gives
//! every embed its marker paragraph at the top level. N1 and N2 run before
//! N3, which removes a `center` around an embed (`center.rs`).
//!
//! **Fixed point.** A canonical iframe reads back as itself, and no wrapper
//! is left that these rules would change. **Cost.** One walk finds the
//! wrappers, one reads each of them, none inside another, and one finds the
//! iframes, so the rules take time in proportion to the body, plus the
//! wrappers and iframes of other services times their depth (`cost.rs`). Each
//! link looks along its line up to the nearest text on either side, so what
//! stands between two links is passed at most twice.
//! Like everything under `src/domain/`, the module is pure (ADR 0008).

use std::borrow::Cow;

use ego_tree::iter::Edge;
use ego_tree::{NodeId, NodeRef};
use html5ever::local_name;
use html5ever::tendril::StrTendril;
use scraper::node::Text;
use scraper::{Html, Node};
use url::Url;

use super::dom::{self, Direction};
use super::kinds;
use super::report::{NormaliseReport, Rule};
use crate::domain::rich_text::css::sanitize_style;
use crate::domain::rich_text::policy::{
    REMOVED_WITH_CONTENT, SanitizePolicy, ValueRule, element_rule,
};
use crate::domain::rich_text::search_text::{BLOCK_ELEMENTS, DROPPED_CONTENT};
use crate::domain::rich_text::url_rules;

/// The attribute of the legacy wrapper, which holds the embedded address.
const OEMBED_URL: &str = "data-oembed-url";

/// The host the editor writes every `YouTube` address on, which also names
/// the policy's `YouTube` provider (editor.md §3.7).
const YOUTUBE_HOST: &str = "www.youtube-nocookie.com";

/// The host of padlet's embed addresses, which names its provider.
const PADLET_HOST: &str = "padlet.com";

/// The domains of the providers. An iframe on another host of one of them
/// (`youtube.com`, `m.youtube.com`, `youtu.be`) is still the provider's,
/// although the editor reads it as no embed.
const PROVIDER_DOMAINS: [&str; 4] = [
    "youtube.com",
    "youtube-nocookie.com",
    "youtu.be",
    PADLET_HOST,
];

/// The canonical `YouTube` `style`: the responsive player (editor.md §3.7,
/// ADR 0043 D133), in the sanitiser's spelling.
const YOUTUBE_STYLE: &str =
    "aspect-ratio: 16 / 9; height: auto; max-width: 640px; min-height: 200px; width: 100%";

/// The title a `YouTube` embed gets when it has none of its own (D135).
const YOUTUBE_TITLE: &str = "Videó";

/// The title of `YouTube`'s own embed code, which names no video (D135).
const YOUTUBE_GENERIC_TITLE: &str = "YouTube video player";

/// The title of a padlet embed without one (editor.md §3.7).
const PADLET_TITLE: &str = "Padlet";

/// The height in px of a board whose iframe gives none that content-v1
/// keeps (editor.md §3.7).
const PADLET_HEIGHT: u32 = 608;

/// The legacy attributes that the canonical markup does not have (editor.md
/// §9, N2).
const LEGACY_ATTRIBUTES: [&str; 3] = ["frameborder", "scrolling", "tabindex"];

/// The elements the oEmbed markup boxes its iframe with, which show nothing
/// of their own.
const BOXES: &[&str] = &["center", "div", "p", "span"];

/// The other elements of a service's embed code: what it shows without its
/// script, such as a quoted post with its links. A wrapper with anything
/// else in it, such as an image, a table or a heading, holds more than an
/// embed, and a link may not replace that.
#[rustfmt::skip]
const FALLBACK: &[&str] = &[
    "a", "b", "blockquote", "br", "em", "i", "section", "small", "strong", "time",
];

/// The elements that a paragraph may stand in, at any depth: a wrapper with
/// another element around it, such as a heading or a link, is not turned
/// into a paragraph.
#[rustfmt::skip]
const PARAGRAPH_PLACES: &[&str] = &[
    "blockquote", "center", "div", "html", "li", "ol", "table", "tbody", "td", "tfoot", "th",
    "thead", "tr", "ul",
];

/// A provider whose iframes content-v1 keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Provider {
    /// `YouTube`: a video, a playlist, or a video in a playlist.
    Youtube,
    /// padlet: a board.
    Padlet,
}

impl Provider {
    /// Every provider.
    pub(super) const ALL: [Self; 2] = [Self::Youtube, Self::Padlet];

    /// The attribute that marks the paragraph around the provider's iframe
    /// (editor.md §3.7).
    pub(super) const fn marker(self) -> &'static str {
        match self {
            Self::Youtube => "data-youtube-video",
            Self::Padlet => "data-padlet-embed",
        }
    }

    /// N1's rule for a wrapper that becomes this provider's embed.
    const fn oembed_rule(self) -> Rule {
        match self {
            Self::Youtube => Rule::OembedToYoutube,
            Self::Padlet => Rule::OembedToPadlet,
        }
    }

    /// N2's rule for a bare iframe of this provider.
    const fn iframe_rule(self) -> Rule {
        match self {
            Self::Youtube => Rule::YoutubeIframeShaped,
            Self::Padlet => Rule::PadletIframeShaped,
        }
    }
}

/// An embed address that content-v1 stores.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Embed {
    /// Whose it is.
    provider: Provider,
    /// The canonical address (editor.md §3.7).
    src: String,
    /// Whether the legacy address held an option that changed the playback
    /// and that the canonical one drops (D134).
    options_dropped: bool,
}

/// What an iframe's `src` names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reading {
    /// An embed that the editor's node reads too.
    Embed(Embed),
    /// An address of a provider that is no embed content-v1 stores: on its
    /// iframe host, without its scheme, or on another host of its domain.
    Refused,
    /// Anything else: another host, a relative address, none at all.
    Foreign,
}

/// Turns the legacy embeds of `html` into the editor's iframes or into links
/// (N1, then N2; see the module documentation), and counts them in `report`.
///
/// Returns the links that N2 made, which [`part_links`] keeps apart from the
/// words beside them later in the pass.
///
/// - `html`: a parsed body, before N3.
/// - `report`: the report of the current run.
pub(super) fn convert_embeds(html: &mut Html, report: &mut NormaliseReport) -> Vec<NodeId> {
    let policy = SanitizePolicy::content_v1();
    let mut links = Vec::new();
    let wrappers = outermost(html, is_wrapper);
    for wrapper in wrappers {
        convert_wrapper(html, wrapper, &policy, report);
    }
    for iframe in outermost(html, |node| dom::html_name(node) == Some("iframe")) {
        match read_iframe(dom::node(html, iframe), &policy) {
            Reading::Embed(embed) => {
                if shape(html, iframe, &embed, false) {
                    report.record(embed.provider.iframe_rule());
                    record_options(&embed, report);
                }
            }
            Reading::Refused => {}
            Reading::Foreign => {
                if let Some(link) = link_iframe(html, iframe, &policy) {
                    report.record(Rule::IframeToLink);
                    links.push(link);
                }
            }
        }
    }
    links
}

/// Puts a space between each of `links` and a word, or another link, that
/// would run into it (see "The words beside a link" in the module
/// documentation).
///
/// - `html`: a parsed body, after N4 and N5b's image and embed rules.
/// - `links`: what [`convert_embeds`] returned for it in this pass.
pub(super) fn part_links(html: &mut Html, links: &[NodeId]) {
    for &link in links {
        if kinds::word_beside(html, link, Direction::Back) {
            dom::insert_before(html, link, text_node(" "));
        }
        if kinds::word_beside(html, link, Direction::Forward) {
            dom::insert_after(html, link, text_node(" "));
        }
    }
}

/// The provider of the embed `node`, an iframe that N7 keeps, or `None`
/// for any other node. N5b places these (`image_layout.rs`).
///
/// - `node`: a node of a parsed body, after N2.
/// - `policy`: the sanitiser's policy, whose embed rule judges the address.
pub(super) fn provider(node: NodeRef<'_, Node>, policy: &SanitizePolicy) -> Option<Provider> {
    if dom::html_name(node) != Some("iframe") {
        return None;
    }
    match read_iframe(node, policy) {
        Reading::Embed(embed) => Some(embed.provider),
        Reading::Refused | Reading::Foreign => None,
    }
}

/// Whether `node` is a legacy oEmbed wrapper. N5b leaves one that its moves
/// emptied for N7's review, because the wrapper's address would go with it.
///
/// - `node`: a node of a parsed body.
pub(super) fn is_wrapper(node: NodeRef<'_, Node>) -> bool {
    dom::html_name(node) == Some("div") && attribute(node, OEMBED_URL).is_some()
}

/// The attribute `name` of `node`, or `None` when it has none.
///
/// - `node`: a node of a parsed body.
/// - `name`: the attribute's name, in no namespace.
fn attribute<'a>(node: NodeRef<'a, Node>, name: &str) -> Option<&'a str> {
    node.value().as_element()?.attr(name)
}

/// The elements of `html` that `wanted` names, in document order, without
/// those inside another of them, inside an element that the sanitiser
/// removes with its content, or in foreign content: N7 removes these
/// together with what is around them.
///
/// - `html`: a parsed body.
/// - `wanted`: whether an HTML element is looked for.
fn outermost(html: &Html, wanted: impl Fn(NodeRef<'_, Node>) -> bool) -> Vec<NodeId> {
    let mut found = Vec::new();
    // The element whose content is passed over.
    let mut passed: Option<NodeId> = None;
    for edge in dom::traverse(*html.root_element()) {
        match edge {
            Edge::Open(node) if passed.is_none() && node.value().is_element() => {
                let removed =
                    dom::html_name(node).is_none_or(|name| REMOVED_WITH_CONTENT.contains(&name));
                let hit = !removed && wanted(node);
                if hit {
                    found.push(node.id());
                }
                if removed || hit {
                    passed = Some(node.id());
                }
            }
            Edge::Close(node) if passed == Some(node.id()) => passed = None,
            Edge::Open(_) | Edge::Close(_) => {}
        }
    }
    found
}

/// Applies N1 to one wrapper (see "N1, the wrappers" in the module
/// documentation).
///
/// - `html`: a parsed body.
/// - `wrapper`: a `div[data-oembed-url]` of it, inside no other.
/// - `policy`: the sanitiser's policy.
/// - `report`: the report of the current run.
fn convert_wrapper(
    html: &mut Html,
    wrapper: NodeId,
    policy: &SanitizePolicy,
    report: &mut NormaliseReport,
) {
    let content = Content::of(dom::node(html, wrapper), policy);
    if let [(iframe, Reading::Embed(embed))] = &content.iframes[..]
        && content.boxes_only
        && content.text.is_empty()
    {
        shape(html, *iframe, embed, true);
        // The iframe does not part the words beside the wrapper: N5b moves it.
        kinds::remove_block(html, wrapper, |html| dom::replace(html, wrapper, *iframe));
        report.record(embed.provider.oembed_rule());
        record_options(embed, report);
        return;
    }
    let other_service = content
        .iframes
        .iter()
        .all(|(_, reading)| *reading == Reading::Foreign);
    if !other_service || !content.fallback_only {
        return;
    }
    let node = dom::node(html, wrapper);
    let Some(address) = attribute(node, OEMBED_URL)
        .and_then(|address| link_address(address, policy))
        .filter(|_| paragraph_may_replace(node))
    else {
        return;
    };
    let text = if content.text.is_empty() {
        &address
    } else {
        &content.text
    };
    replace_with_link(html, wrapper, &address, text, true);
    report.record(Rule::OembedToLink);
}

/// Turns the bare iframe `iframe` into a link to its address (see "N2, the
/// iframes of other services" in the module documentation), and returns the
/// link's id, or `None` when it left the iframe.
///
/// - `html`: a parsed body.
/// - `iframe`: an iframe of it that [`read`] calls [`Reading::Foreign`].
/// - `policy`: the sanitiser's policy.
fn link_iframe(html: &mut Html, iframe: NodeId, policy: &SanitizePolicy) -> Option<NodeId> {
    let node = dom::node(html, iframe);
    let paragraph = dom::parent(node).filter(|parent| dom::html_name(*parent) == Some("p"));
    let address = attribute(node, "src")
        .and_then(|src| link_address(src, policy))
        .filter(|_| holds_no_text(node) && paragraph_may_replace(paragraph.unwrap_or(node)))?;
    let own_paragraph = paragraph.is_none();
    let link = replace_with_link(html, iframe, &address, &address, own_paragraph);
    Some(link)
}

/// Puts a link in the place of the node `id`, which goes with everything in
/// it, and returns the link's id.
///
/// - `html`: a parsed body.
/// - `id`: a node of it.
/// - `address`: where the link leads.
/// - `text`: what the link shows.
/// - `own_paragraph`: whether the link gets a paragraph of its own.
fn replace_with_link(
    html: &mut Html,
    id: NodeId,
    address: &str,
    text: &str,
    own_paragraph: bool,
) -> NodeId {
    let link = Node::Element(dom::new_element(local_name!("a"), &[("href", address)]));
    let link = if own_paragraph {
        let paragraph = Node::Element(dom::new_element(local_name!("p"), &[]));
        let paragraph = dom::node_mut(html, id).insert_before(paragraph).id();
        dom::node_mut(html, paragraph).append(link).id()
    } else {
        dom::node_mut(html, id).insert_before(link).id()
    };
    dom::node_mut(html, link).append(text_node(text));
    dom::detach(html, id);
    link
}

/// A new text node.
///
/// - `text`: its text.
fn text_node(text: &str) -> Node {
    Node::Text(Text {
        text: StrTendril::from(text),
    })
}

/// Whether the iframe `node` holds nothing but white space (see "Text in an
/// iframe" in the module documentation).
///
/// - `node`: an iframe of a parsed body.
fn holds_no_text(node: NodeRef<'_, Node>) -> bool {
    dom::children_of(node).all(|child| match child.value() {
        Node::Text(text) => dom::is_white_space(text),
        // The parser gives an iframe no other child.
        _ => false,
    })
}

/// Counts an embed whose legacy address held a playback option that the
/// canonical one drops.
///
/// - `embed`: the embed that was written.
/// - `report`: the report of the current run.
fn record_options(embed: &Embed, report: &mut NormaliseReport) {
    if embed.options_dropped {
        report.record(Rule::EmbedOptionsDropped);
    }
}

/// What a legacy wrapper holds.
struct Content {
    /// Its iframes, with what each names.
    iframes: Vec<(NodeId, Reading)>,
    /// Whether its elements beside the iframes are only [`BOXES`] and
    /// elements that show nothing, such as a script, and no iframe holds
    /// text ([`holds_no_text`]).
    boxes_only: bool,
    /// The same with [`FALLBACK`] among the elements.
    fallback_only: bool,
    /// The text it shows, white space collapsed, as the search text reads it
    /// (`rich_text/search_text.rs`), and with a space where only an iframe
    /// parted two words.
    text: String,
}

impl Content {
    /// Reads the wrapper `wrapper` in one walk.
    ///
    /// - `wrapper`: a `div[data-oembed-url]` of a parsed body.
    /// - `policy`: the sanitiser's policy.
    fn of(wrapper: NodeRef<'_, Node>, policy: &SanitizePolicy) -> Self {
        let mut content = Self {
            iframes: Vec::new(),
            boxes_only: true,
            fallback_only: true,
            text: String::new(),
        };
        let mut text = String::new();
        // Whether an iframe stands behind the text so far.
        let mut framed = false;
        // The element whose content is passed over: no reader sees it.
        let mut passed: Option<NodeId> = None;
        for edge in dom::traverse(wrapper) {
            let (node, opens) = match edge {
                Edge::Open(node) => (node, true),
                Edge::Close(node) => (node, false),
            };
            if let Some(id) = passed {
                if !opens && id == node.id() {
                    passed = None;
                }
                continue;
            }
            if let Node::Text(words) = node.value() {
                if opens && let Some(first) = words.chars().next() {
                    let parted = |last| kinds::takes_a_space(last, first);
                    if framed && text.chars().next_back().is_some_and(parted) {
                        text.push(' ');
                    }
                    text.push_str(words);
                    framed = false;
                }
                continue;
            }
            if !node.value().is_element() {
                continue;
            }
            let name = dom::html_name(node);
            if name.is_some_and(|name| name == "br" || BLOCK_ELEMENTS.contains(&name)) {
                text.push(' ');
            }
            if !opens || node.id() == wrapper.id() {
                continue;
            }
            match name {
                Some("iframe") => {
                    let blank = holds_no_text(node);
                    content.boxes_only &= blank;
                    content.fallback_only &= blank;
                    content.iframes.push((node.id(), read_iframe(node, policy)));
                    framed = true;
                    passed = Some(node.id());
                }
                Some(name) if DROPPED_CONTENT.contains(&name) => passed = Some(node.id()),
                // Anything else: `None` is foreign content.
                name => {
                    let boxes = name.is_some_and(|name| BOXES.contains(&name))
                        && attribute(node, OEMBED_URL).is_none();
                    content.boxes_only &= boxes;
                    content.fallback_only &=
                        boxes || name.is_some_and(|name| FALLBACK.contains(&name));
                }
            }
        }
        content.text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        content
    }
}

/// The address that the link of an embed leads to: `address` as written, when
/// it is a web address that content-v1 links to.
///
/// - `address`: a wrapper's `data-oembed-url` or an iframe's `src`.
/// - `policy`: the sanitiser's policy, whose link rule judges it.
fn link_address(address: &str, policy: &SanitizePolicy) -> Option<String> {
    let address = trimmed(address);
    let url = Url::parse(address).ok()?;
    // The URL parser drops tabs and line feeds, so an address with white
    // space or a control character is not the one it reads.
    let plain = !address.contains(|c: char| c.is_whitespace() || c.is_control());
    (plain && matches!(url.scheme(), "http" | "https"))
        .then(|| url_rules::link_href(policy, address))
        .flatten()
        .map(Cow::into_owned)
}

/// Whether a paragraph may stand where `node` stands: every element around
/// it is one of [`PARAGRAPH_PLACES`].
///
/// - `node`: a node of a parsed body.
fn paragraph_may_replace(node: NodeRef<'_, Node>) -> bool {
    dom::ancestors(node)
        .filter(|ancestor| ancestor.value().is_element())
        .all(|ancestor| {
            dom::html_name(ancestor).is_some_and(|name| PARAGRAPH_PLACES.contains(&name))
        })
}

/// Writes the canonical attributes of `embed` on the iframe `iframe`, drops
/// the [`LEGACY_ATTRIBUTES`] and content that is only white space, and
/// returns whether anything changed. The other attributes and any text in the
/// iframe stay for N7's review (see "Text in an iframe" in the module
/// documentation).
///
/// - `html`: a parsed body.
/// - `iframe`: the iframe that `embed` was read from.
/// - `embed`: what it plays or shows.
/// - `retitle`: whether the title rule applies although the iframe already
///   has the canonical markup, as in a legacy wrapper (see "Titles" in the
///   module documentation).
fn shape(html: &mut Html, iframe: NodeId, embed: &Embed, retitle: bool) -> bool {
    let mut changed = false;
    if holds_no_text(dom::node(html, iframe)) {
        for child in dom::children(html, iframe) {
            dom::detach(html, child);
            changed = true;
        }
    }
    dom::edit_element(html, iframe, |frame| {
        let (width, height, style) = match embed.provider {
            Provider::Youtube => ("640", "360".to_owned(), YOUTUBE_STYLE.to_owned()),
            Provider::Padlet => {
                let height = padlet_height(frame.attr("style"), frame.attr("height"));
                (
                    "100%",
                    height.to_string(),
                    format!("height: {height}px; width: 100%"),
                )
            }
        };
        let sized = [
            ("src", embed.src.as_str()),
            ("width", width),
            ("height", &height),
            ("style", &style),
        ];
        for (name, value) in sized {
            changed |= dom::put_attribute(frame, name, Some(value));
        }
        for (name, value) in forced_attributes() {
            changed |= dom::put_attribute(frame, name, Some(value));
        }
        for name in LEGACY_ATTRIBUTES {
            changed |= dom::put_attribute(frame, name, None);
        }
        if changed || retitle {
            let title = title(embed.provider, frame.attr("title")).map(str::to_owned);
            if let Some(title) = title {
                changed |= dom::put_attribute(frame, "title", Some(&title));
            }
        }
        changed
    })
    .expect("an iframe is an element")
}

/// The iframe attributes that content-v1 stores with one value (`allow`,
/// `allowfullscreen`, `referrerpolicy`; editor.md §3.2), from the policy.
fn forced_attributes() -> impl Iterator<Item = (&'static str, &'static str)> {
    element_rule("iframe")
        .map_or(&[][..], |rule| rule.attributes)
        .iter()
        .filter_map(|attribute| match attribute.rule {
            ValueRule::Forced(value) => Some((attribute.name, value)),
            _ => None,
        })
}

/// The title that replaces `title`, or `None` when it is kept as written
/// (see "Titles" in the module documentation).
///
/// - `provider`: whose embed it is.
/// - `title`: the iframe's own title, if it has one.
fn title(provider: Provider, title: Option<&str>) -> Option<&'static str> {
    let own = trimmed(title.unwrap_or_default());
    match provider {
        Provider::Youtube => {
            (own.is_empty() || own == YOUTUBE_GENERIC_TITLE).then_some(YOUTUBE_TITLE)
        }
        Provider::Padlet => own.is_empty().then_some(PADLET_TITLE),
    }
}

/// A board's height in px, read as the editor's node reads it: a whole
/// number of px in the `style`, else the `height` attribute's one to four
/// digits, whichever content-v1 keeps first, else [`PADLET_HEIGHT`].
///
/// - `style`: the iframe's `style`, if it has one.
/// - `height`: its `height` attribute, if it has one.
fn padlet_height(style: Option<&str>, height: Option<&str>) -> u32 {
    let declared = style
        .and_then(|style| sanitize_style("iframe", style).css)
        .and_then(|css| {
            css.split("; ")
                .find_map(|declaration| declaration.strip_prefix("height: ")?.strip_suffix("px"))
                .and_then(|px| px.parse().ok())
        });
    let attribute = height
        .filter(|digits| digits.len() <= 4 && digits.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|digits| digits.parse().ok())
        .filter(|px: &u32| {
            let declaration = format!("height: {px}px");
            sanitize_style("iframe", &declaration).css.as_deref() == Some(declaration.as_str())
        });
    declared.or(attribute).unwrap_or(PADLET_HEIGHT)
}

/// What the iframe `node` names ([`read`]); one without a `src` names
/// nothing.
///
/// - `node`: an iframe of a parsed body.
/// - `policy`: the sanitiser's policy.
fn read_iframe(node: NodeRef<'_, Node>, policy: &SanitizePolicy) -> Reading {
    attribute(node, "src").map_or(Reading::Foreign, |src| read(src, policy))
}

/// Reads an iframe's address as the editor's nodes do (see "One reader" in
/// the module documentation).
///
/// - `src`: the address, with character references decoded.
/// - `policy`: the sanitiser's policy: the providers and their address rule.
fn read(src: &str, policy: &SanitizePolicy) -> Reading {
    let address = trimmed(src);
    let Ok(url) = Url::parse(address) else {
        // `//host/…` and `host/…` name their host once they have a scheme.
        let named = Url::parse(&format!("https:{address}"));
        return if named.is_ok_and(|url| is_of_a_provider(&url)) {
            Reading::Refused
        } else {
            Reading::Foreign
        };
    };
    let on = |host: &str| url.host_str() == Some(host);
    let Some(hosts) = policy
        .embed_providers
        .iter()
        .map(|provider| &provider.hosts)
        .find(|hosts| hosts.iter().any(|host| on(host)))
    else {
        return if is_of_a_provider(&url) {
            Reading::Refused
        } else {
            Reading::Foreign
        };
    };
    let of = |host: &str| hosts.iter().any(|own| own == host);
    let embed = if of(YOUTUBE_HOST) {
        read_youtube(&url, policy)
    } else if of(PADLET_HOST) {
        url_rules::embed_src(policy, url.as_str()).map(|src| Embed {
            provider: Provider::Padlet,
            src,
            options_dropped: false,
        })
    } else {
        None
    };
    embed.map_or(Reading::Refused, Reading::Embed)
}

/// Whether the host of `url` is one of [`PROVIDER_DOMAINS`] or below one.
///
/// - `url`: an address.
fn is_of_a_provider(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        PROVIDER_DOMAINS.iter().any(|domain| {
            host.strip_suffix(domain)
                .is_some_and(|below| below.is_empty() || below.ends_with('.'))
        })
    })
}

/// Reads an address on one of `YouTube`'s iframe hosts, or `None` when the
/// editor would refuse it.
///
/// - `url`: the address.
/// - `policy`: the sanitiser's policy.
fn read_youtube(url: &Url, policy: &SanitizePolicy) -> Option<Embed> {
    let plain = matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none();
    // The first value of a repeated parameter counts, as in the editor.
    let parameter = |name: &str| {
        url.query_pairs()
            .find_map(|(key, value)| (key == name).then_some(value))
    };
    let list_type = parameter("listType");
    if !plain || list_type.as_deref().is_some_and(|kind| kind != "playlist") {
        return None;
    }
    let id = match url.path() {
        // `/embed?listType=playlist&list=…`, the playlist form of YouTube's
        // documentation (D129).
        "/embed" | "/embed/" => list_type.map(|_| "videoseries")?,
        path => path.strip_prefix("/embed/")?,
    };
    let start = parameter("start")
        .filter(|start| !start.is_empty() && start.bytes().all(|b| b.is_ascii_digit()))
        .map(|start| format!("start={start}"));
    let list = parameter("list").map(|list| format!("list={list}"));
    // The editor drops a list that is no list id and keeps the video, so
    // the address without it is the second try. The sanitiser's rule judges
    // both, and an address that it would respell is not the one built here.
    let src = [list, None].into_iter().find_map(|list| {
        let query: Vec<&str> = [&start, &list]
            .into_iter()
            .filter_map(Option::as_deref)
            .collect();
        let mark = if query.is_empty() { "" } else { "?" };
        let address = format!("https://{YOUTUBE_HOST}/embed/{id}{mark}{}", query.join("&"));
        url_rules::embed_src(policy, &address).filter(|kept| *kept == address)
    })?;
    Some(Embed {
        provider: Provider::Youtube,
        src,
        options_dropped: parameter("controls").as_deref() == Some("0")
            || parameter("autoplay").as_deref() == Some("1")
            || ["end", "loop", "playlist"]
                .iter()
                .any(|name| parameter(name).is_some()),
    })
}

/// `text` without the white space around it, as JavaScript's `trim` strips
/// it, which the editor's readers use: Unicode's white space without U+0085,
/// and U+FEFF.
///
/// - `text`: an attribute value.
fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::image_layout::is_placeable;
    use super::super::shapes::tests::{arb_legacy_soup, words_stay};
    use super::super::tests::SANITIZER;
    use super::super::{
        InlineImageFolder, InlineImages, NormaliseError, Normalised, Step, normalise,
        normalise_with_images,
    };
    use super::*;
    use crate::domain::rich_text::integrity::ContentEntity;
    use crate::domain::rich_text::search_text::html_to_search_text;
    use proptest::prelude::*;

    /// The forced attributes of every stored iframe (editor.md §3.2).
    const FORCED: &str = r#"allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin""#;

    /// The canonical iframe of the `YouTube` address `/embed/<rest>`.
    fn youtube(rest: &str, title: &str) -> String {
        format!(
            r#"<iframe src="https://www.youtube-nocookie.com/embed/{rest}" width="640" height="360" title="{title}" style="{YOUTUBE_STYLE}" {FORCED}></iframe>"#
        )
    }

    /// The canonical iframe of the board `key`, `height` px high.
    fn padlet(key: &str, height: u32, title: &str) -> String {
        format!(
            r#"<iframe src="https://padlet.com/embed/{key}" width="100%" height="{height}" title="{title}" style="height: {height}px; width: 100%" {FORCED}></iframe>"#
        )
    }

    /// N1 and N2 alone over `body`, with the spaces beside their links: the
    /// output and the hits.
    fn converted(body: &str) -> (String, Vec<(Rule, usize)>) {
        let mut html = dom::parse(body);
        let mut report = NormaliseReport::default();
        let links = convert_embeds(&mut html, &mut report);
        part_links(&mut html, &links);
        (dom::serialise(&html), report.hits().collect())
    }

    /// The normaliser as the import runs it over the body of a post, which may
    /// hold inline `data:` images.
    pub(in crate::domain::normalise) fn imported(body: &str) -> Result<Normalised, NormaliseError> {
        let folder = InlineImageFolder::new(ContentEntity::Posts, 91);
        normalise_with_images(body, &SANITIZER, InlineImages::PlannedIn(folder))
    }

    /// What [`read`] makes of `src` with the content-v1 policy.
    fn reading(src: &str) -> Reading {
        read(src, &SanitizePolicy::content_v1())
    }

    /// The canonical address of `src`, for one that is an embed.
    fn canonical(src: &str) -> Option<String> {
        match reading(src) {
            Reading::Embed(embed) => Some(embed.src),
            Reading::Refused | Reading::Foreign => None,
        }
    }

    #[test]
    fn the_written_markup_is_the_sanitisers_own_spelling() {
        assert_eq!(
            sanitize_style("iframe", YOUTUBE_STYLE).css.as_deref(),
            Some(YOUTUBE_STYLE)
        );
        assert_eq!(
            forced_attributes()
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            ["allow", "allowfullscreen", "referrerpolicy"]
        );
        for body in [
            format!(
                r#"<p data-youtube-video="">{}</p>"#,
                youtube("AbCdEfGhIjK", YOUTUBE_TITLE)
            ),
            format!(
                r#"<p data-padlet-embed="">{}</p>"#,
                padlet("proba", PADLET_HEIGHT, PADLET_TITLE)
            ),
        ] {
            assert_eq!(
                normalise(&body, &SANITIZER),
                Ok(Normalised {
                    html: body.clone(),
                    report: NormaliseReport::default(),
                    inline_images: Vec::new(),
                })
            );
        }
    }

    #[test]
    fn addresses_are_read_as_the_editor_reads_them() {
        // `tests/fixtures/embed_cases.json` holds the full table, which the
        // editor's tests run too; these are the forms N1 and N2 name.
        let kept = |rest: &str| Some(format!("https://www.youtube-nocookie.com/embed/{rest}"));
        for (src, expected) in [
            (
                "https://www.youtube.com/embed/AbCdEfGhIjK",
                kept("AbCdEfGhIjK"),
            ),
            (
                " http://WWW.YouTube.com/embed/AbCdEfGhIjK?rel=0#t=1\n",
                kept("AbCdEfGhIjK"),
            ),
            (
                "https://www.youtube.com/embed/AbCdEfGhIjK?list=PL_proba-1&si=x&start=007",
                kept("AbCdEfGhIjK?start=007&list=PL_proba-1"),
            ),
            (
                "https://www.youtube.com/embed?listType=playlist&list=PLproba",
                kept("videoseries?list=PLproba"),
            ),
            // A list or a start that cannot be stored goes, the video stays.
            (
                "https://www.youtube.com/embed/AbCdEfGhIjK?list=a%0Ab&start=1m",
                kept("AbCdEfGhIjK"),
            ),
            (
                "https://padlet.com/embed/proba",
                Some("https://padlet.com/embed/proba".to_owned()),
            ),
        ] {
            assert_eq!(canonical(src), expected, "{src}");
        }
        for src in [
            "https://www.youtube.com/embed/rovid",
            "https://www.youtube.com/embed/videoseries",
            "https://www.youtube.com/embed/AbCdEfGhIjK/",
            "https://www.youtube.com/embed",
            "https://www.youtube.com/watch?v=AbCdEfGhIjK",
            "https://www.youtube.com/embed/AbCdEfGhIjK?listType=search&list=PLproba",
            "https://www.youtube.com:8443/embed/AbCdEfGhIjK",
            "https://proba@www.youtube.com/embed/AbCdEfGhIjK",
            "http://padlet.com/embed/proba",
            "https://padlet.com/embed/proba?x=1",
            "https://padlet.com/proba",
            // A provider's address without its scheme, or on another host of
            // its domain.
            "//www.youtube.com/embed/AbCdEfGhIjK",
            " //padlet.com/embed/proba",
            "www.youtube.com/embed/AbCdEfGhIjK",
            "https://youtube.com/embed/AbCdEfGhIjK",
            "https://M.YouTube.com/embed/AbCdEfGhIjK",
            "https://youtu.be/AbCdEfGhIjK",
            "https://youtube-nocookie.com/embed/AbCdEfGhIjK",
            "https://www.padlet.com/embed/proba",
        ] {
            assert_eq!(reading(src), Reading::Refused, "{src}");
        }
        for src in [
            "",
            "/embed/AbCdEfGhIjK",
            "//player.example.org/video/1",
            "https://player.example.org/video/1",
            "https://notyoutube.com/embed/AbCdEfGhIjK",
            "https://youtube.com.example.org/embed/AbCdEfGhIjK",
            "https://player.example.org/?v=https://youtu.be/AbCdEfGhIjK",
            "javascript:alert(1)",
        ] {
            assert_eq!(reading(src), Reading::Foreign, "{src}");
        }
    }

    #[test]
    fn options_that_changed_the_playback_are_told_apart_from_tracking() {
        let dropped = |query: &str| {
            let src = format!("https://www.youtube.com/embed/AbCdEfGhIjK?{query}");
            matches!(reading(&src), Reading::Embed(embed) if embed.options_dropped)
        };
        for query in ["controls=0", "autoplay=1", "end=90", "loop=1", "playlist=x"] {
            assert!(dropped(query), "{query}");
        }
        for query in [
            "controls=1",
            "autoplay=0",
            "rel=0",
            "si=proba",
            "start=9&list=PL",
        ] {
            assert!(!dropped(query), "{query}");
        }
    }

    #[test]
    fn an_oembed_wrapper_becomes_the_embed_it_holds() {
        let wrapper = |iframe: &str| {
            format!(
                r#"<p>a</p><div data-oembed-url="https://youtu.be/AbCdEfGhIjK"><!-- c --><div style="max-width:320px;margin:auto;"><div style="height:0;position:relative">{iframe}</div></div><script>x()</script></div><p>b</p>"#
            )
        };
        assert_eq!(
            converted(&wrapper(
                r#"<iframe allow="autoplay" allowfullscreen="" scrolling="no" src="https://www.youtube.com/embed/AbCdEfGhIjK?rel=0" style="border: 0; top: 0; width: 100%" tabindex="-1"></iframe>"#
            )),
            (
                format!("<p>a</p>{}<p>b</p>", youtube("AbCdEfGhIjK", "Videó")),
                vec![(Rule::OembedToYoutube, 1)]
            )
        );
        assert_eq!(
            converted(&wrapper(
                r#"<iframe allowfullscreen="" src="https://padlet.com/embed/proba" style="border: 0; width: 100%; height: 700px;" tabindex="-1"></iframe>"#
            )),
            (
                format!("<p>a</p>{}<p>b</p>", padlet("proba", 700, "Padlet")),
                vec![(Rule::OembedToPadlet, 1)]
            )
        );
        // The title rule applies in a wrapper even when the rest of the
        // iframe is canonical already.
        let untitled = youtube("AbCdEfGhIjK", "").replace(r#" title="""#, "");
        assert_eq!(
            converted(&wrapper(&untitled)).0,
            format!("<p>a</p>{}<p>b</p>", youtube("AbCdEfGhIjK", "Videó"))
        );
        assert_eq!(
            converted(&wrapper(
                r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK?autoplay=1"></iframe>"#
            ))
            .1,
            [(Rule::OembedToYoutube, 1), (Rule::EmbedOptionsDropped, 1)]
        );
    }

    #[test]
    fn a_wrapper_of_another_service_becomes_a_link() {
        let link = vec![(Rule::OembedToLink, 1)];
        // With the text its fallback showed, and with the address when it
        // showed none.
        assert_eq!(
            converted(
                r#"<div data-oembed-url=" https://video.example.org/v/1?a=1&amp;b=2 "><div id="root"></div><script>x()</script><blockquote><a href="https://video.example.org/v/1">Pr&oacute;ba</a><p>vide&oacute;</p>K&ouml;z&ouml;ss&eacute;g</blockquote></div>"#
            ),
            (
                r#"<p><a href="https://video.example.org/v/1?a=1&amp;b=2">Próba videó Közösség</a></p>"#
                    .to_owned(),
                link.clone()
            )
        );
        assert_eq!(
            converted(
                r#"<ul><li><div data-oembed-url="https://video.example.org/v/1"><iframe src="https://video.example.org/player/1"></iframe></div></li></ul>"#
            ),
            (
                r#"<ul><li><p><a href="https://video.example.org/v/1">https://video.example.org/v/1</a></p></li></ul>"#
                    .to_owned(),
                link
            )
        );
    }

    #[test]
    fn a_wrapper_n1_cannot_replace_is_left_for_review() {
        for (around, address, content) in [
            // A provider's iframe that content-v1 cannot store.
            (
                "",
                "https://youtu.be/rovid",
                r#"<iframe src="https://www.youtube.com/embed/rovid"></iframe>"#,
            ),
            // A provider's iframe in a form that the editor does not read,
            // which is no other service's.
            (
                "",
                "https://youtu.be/AbCdEfGhIjK",
                r#"<iframe src="//www.youtube.com/embed/AbCdEfGhIjK"></iframe>"#,
            ),
            (
                "",
                "https://youtu.be/AbCdEfGhIjK",
                r#"<iframe src="https://youtube.com/embed/AbCdEfGhIjK"></iframe>"#,
            ),
            // An iframe with text in it, which may be the rest of the post.
            (
                "",
                "https://a.example/1",
                r#"<iframe src="https://player.example.org/1"><p>folytat&aacute;s</p></iframe>"#,
            ),
            // More than a link may replace, although N5b then empties the
            // first wrapper.
            (
                "",
                "https://a.example/1",
                r#"<img src="/storage/uploads/a.jpg">"#,
            ),
            ("", "https://a.example/1", "<h2>Cím</h2>"),
            ("", "https://a.example/1", "<svg><circle></circle></svg>"),
            (
                "",
                "https://a.example/1",
                r#"<div data-oembed-url="https://a.example/2"></div>"#,
            ),
            // No web address, or one that content-v1 links nowhere.
            ("", "", ""),
            ("", "/hirek/1", ""),
            ("", "javascript:alert(1)", ""),
            ("", "ftp://a.example/1", ""),
            ("", "https://a.example/1 2", ""),
            (
                "",
                "https://verseghy-gimnazium.net/storage/uploads/a.svg",
                "",
            ),
            ("", "https:/storage/uploads/a.svg", ""),
            // No place for a paragraph.
            ("h2", "https://a.example/1", ""),
            ("strong", "https://a.example/1", ""),
        ] {
            let wrapper = format!(r#"<div data-oembed-url="{address}">{content}</div>"#);
            let body = if around.is_empty() {
                wrapper
            } else {
                format!("<{around}>{wrapper}</{around}>")
            };
            assert_eq!(converted(&body), (body.clone(), vec![]), "{body}");
            let report = normalise(&body, &SANITIZER)
                .expect("a body that settles")
                .report;
            assert!(report.has_unplanned_removals(), "{body}: {report:?}");
        }
    }

    #[test]
    fn a_wrapper_with_more_than_its_embed_is_left_for_review() {
        // N2 still shapes the iframe, and what stands beside it stays in the
        // wrapper: nothing that a reader saw goes with it unseen.
        const IMAGE: &str = r#"<img src="/storage/uploads/a.jpg">"#;
        for beside in [
            "<p>felirat</p>",
            IMAGE,
            "<svg><circle></circle></svg>",
            "<hr>",
            "<h2>C&iacute;m</h2>",
            "<table><tbody><tr><td></td></tr></tbody></table>",
            r#"<div data-oembed-url="https://a.example/2"></div>"#,
        ] {
            let body = |iframe: &str| {
                format!(
                    r#"<div data-oembed-url="https://youtu.be/AbCdEfGhIjK"><div>{iframe}{beside}</div></div>"#
                )
            };
            let raw = body(r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK"></iframe>"#);
            let expected = body(&youtube("AbCdEfGhIjK", "Videó")).replace("&iacute;", "í");
            assert_eq!(
                converted(&raw),
                (expected, vec![(Rule::YoutubeIframeShaped, 1)])
            );
            let out = normalise(&raw, &SANITIZER).expect("a body that settles");
            assert!(
                out.report.has_unplanned_removals(),
                "{beside}: {:?}",
                out.report
            );
            assert_eq!(
                out.html.contains("/storage/uploads/a.jpg"),
                beside == IMAGE,
                "{}",
                out.html
            );
        }
    }

    #[test]
    fn text_in_an_iframe_is_never_removed_unseen() {
        // A missing end tag makes the rest of the post the iframe's text.
        const REST: &str = "</p><p>A cikk <strong>teljes</strong> folytat&aacute;sa</p>";
        for (src, rule) in [
            (
                "https://www.youtube.com/embed/AbCdEfGhIjK",
                Some(Rule::YoutubeIframeShaped),
            ),
            (
                "https://padlet.com/embed/proba",
                Some(Rule::PadletIframeShaped),
            ),
            ("https://player.example.org/1", None),
        ] {
            for open in [
                "<p>",
                r#"<div data-oembed-url="https://a.example/1"><div>"#,
                r#"<div data-oembed-url="https://youtu.be/AbCdEfGhIjK"><p>"#,
            ] {
                let raw = format!(r#"<p>eleje</p>{open}<iframe src="{src}">{REST}"#);
                let (out, hits) = converted(&raw);
                assert!(out.contains(REST), "{raw}: {out}");
                assert_eq!(
                    hits,
                    rule.map(|rule| (rule, 1)).into_iter().collect::<Vec<_>>(),
                    "{raw}"
                );
                let report = normalise(&raw, &SANITIZER)
                    .expect("a body that settles")
                    .report;
                assert!(
                    report
                        .unplanned_removals()
                        .any(|(removal, _)| removal.to_string() == "iframe_content_removed iframe"),
                    "{raw}: {report:?}"
                );
            }
        }
        // White space is no text: it goes, and nothing is left for review.
        for (src, expected) in [
            (
                "https://www.youtube.com/embed/AbCdEfGhIjK",
                youtube("AbCdEfGhIjK", "Videó"),
            ),
            (
                "https://player.example.org/1",
                r#"<p><a href="https://player.example.org/1">https://player.example.org/1</a></p>"#
                    .to_owned(),
            ),
        ] {
            let raw = format!("<iframe src=\"{src}\">\n </iframe>");
            assert_eq!(converted(&raw).0, expected);
            let out = normalise(&raw, &SANITIZER).expect("a body that settles");
            assert!(!out.report.has_unplanned_removals(), "{:?}", out.report);
        }
    }

    #[test]
    fn a_bare_iframe_gets_the_canonical_attributes() {
        assert_eq!(
            converted(
                r#"<p><iframe width="853" height="480" src="https://www.youtube.com/embed/AbCdEfGhIjK?start=30" title="YouTube video player" frameborder="0" allow="autoplay" allowfullscreen scrolling="no" tabindex="0"></iframe></p>"#
            ),
            (
                format!("<p>{}</p>", youtube("AbCdEfGhIjK?start=30", "Videó")),
                vec![(Rule::YoutubeIframeShaped, 1)]
            )
        );
        assert_eq!(
            converted(r#"<iframe src="https://padlet.com/embed/proba" height="400"></iframe>"#),
            (
                padlet("proba", 400, "Padlet"),
                vec![(Rule::PadletIframeShaped, 1)]
            )
        );
        // An attribute no rule plans for stays, for N7's review.
        let (out, _) = converted(
            r#"<iframe class="x" src="https://www.youtube.com/embed/AbCdEfGhIjK" loading="lazy"></iframe>"#,
        );
        assert!(out.contains(r#" class="x" loading="lazy""#), "{out}");
    }

    #[test]
    fn a_title_of_its_own_is_kept_as_written() {
        let titled = |provider: Provider, own: Option<&str>| title(provider, own);
        for (own, youtube, padlet) in [
            (None, Some("Videó"), Some("Padlet")),
            (Some(""), Some("Videó"), Some("Padlet")),
            (Some(" \u{a0}\u{feff}\n"), Some("Videó"), Some("Padlet")),
            (Some(" YouTube video player "), Some("Videó"), None),
            (Some("YouTube Video Player"), None, None),
            (Some(" Évzáró "), None, None),
        ] {
            assert_eq!(titled(Provider::Youtube, own), youtube, "{own:?}");
            assert_eq!(titled(Provider::Padlet, own), padlet, "{own:?}");
        }
    }

    #[test]
    fn a_canonical_iframe_keeps_the_title_it_was_stored_with() {
        // The editor keeps a stored title on load, so `content_normalize`
        // may not rewrite a body for it.
        for iframe in [
            youtube("AbCdEfGhIjK", YOUTUBE_GENERIC_TITLE),
            youtube("AbCdEfGhIjK", ""),
            youtube("AbCdEfGhIjK", "x").replace(r#" title="x""#, ""),
            padlet("proba", 608, " "),
        ] {
            assert_eq!(converted(&iframe), (iframe.clone(), vec![]));
        }
    }

    #[test]
    fn a_boards_height_is_read_from_the_style_then_from_the_attribute() {
        for (style, height, expected) in [
            (Some("border: 0; height: 700px"), Some("400"), 700),
            (Some("height: 300pt"), None, 400),
            (Some("height: 50%"), Some("400"), 400),
            (Some("height: 700.5px"), Some("400"), 400),
            (Some("height: 99px"), None, PADLET_HEIGHT),
            (None, Some("0400"), 400),
            (None, Some("2001"), PADLET_HEIGHT),
            (None, Some("99"), PADLET_HEIGHT),
            (None, Some("400px"), PADLET_HEIGHT),
            (None, Some(""), PADLET_HEIGHT),
            (None, None, PADLET_HEIGHT),
        ] {
            assert_eq!(
                padlet_height(style, height),
                expected,
                "{style:?} {height:?}"
            );
        }
    }

    #[test]
    fn what_n7_removes_with_its_surroundings_is_left_alone() {
        for (open, close) in [
            ("<template>", "</template>"),
            ("<object>", "</object>"),
            ("<svg><foreignObject>", "</foreignObject></svg>"),
        ] {
            for embed in [
                r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK"></iframe>"#,
                r#"<div data-oembed-url="https://a.example/1"></div>"#,
            ] {
                let body = format!("{open}{embed}{close}");
                assert_eq!(converted(&body), (body.clone(), vec![]), "{body}");
            }
        }
    }

    /// The wrapper's text is read out of its markup, so an iframe in it goes
    /// here and never comes to N7. A browser showed a box there.
    #[test]
    fn a_frame_between_two_words_of_a_wrapper_leaves_a_space_in_the_link() {
        for (shown, text) in [
            ("alma<iframe></iframe>fa", "alma fa"),
            (
                r#"alma<iframe src="https://a.example/1"></iframe><b>fa</b>"#,
                "alma fa",
            ),
            ("alma<iframe></iframe><iframe></iframe>fa", "alma fa"),
            // Not at a mark, at the start or the end, or beside another gap.
            ("alma<iframe></iframe>, (<iframe></iframe>fa)", "alma, (fa)"),
            ("<iframe></iframe>alma<iframe></iframe>", "alma"),
            ("alma <iframe></iframe>fa", "alma fa"),
            ("alma<iframe></iframe><br>fa", "alma fa"),
            // Nothing that a reader saw.
            ("alma<script>x()</script>fa", "almafa"),
        ] {
            let body = format!(r#"<div data-oembed-url="https://a.example/1">{shown}</div>"#);
            let link = format!(r#"<p><a href="https://a.example/1">{text}</a></p>"#);
            assert_eq!(
                converted(&body),
                (link, vec![(Rule::OembedToLink, 1)]),
                "{body}"
            );
        }
    }

    #[test]
    fn a_bare_iframe_of_another_host_becomes_a_link() {
        const IFRAME: &str = r#"<iframe class="x" src=" https://player.example.org/1?a=1&amp;b=2" width="560"></iframe>"#;
        const LINK: &str = r#"<a href="https://player.example.org/1?a=1&amp;b=2">https://player.example.org/1?a=1&amp;b=2</a>"#;
        for (before, after, expected) in [
            // In a paragraph, in the place of the iframe.
            ("<p>", "</p>", format!("<p>{LINK}</p>")),
            (
                r#"<p style="text-align: center">T&eacute;rk&eacute;p: "#,
                "<br>itt</p>",
                format!(r#"<p style="text-align: center">Térkép: {LINK}<br>itt</p>"#),
            ),
            // The words beside it do not run into the address.
            ("<p>a", "b</p>", format!("<p>a {LINK} b</p>")),
            (
                "<p><strong>a</strong><!-- c --><em></em>",
                "<em></em><!-- c --><strong>b</strong></p>",
                format!(
                    "<p><strong>a</strong><!-- c --><em></em> {LINK} <em></em><!-- c --><strong>b</strong></p>"
                ),
            ),
            (
                "<p>a&nbsp;",
                "<em> b</em></p>",
                format!("<p>a&nbsp;{LINK}<em> b</em></p>"),
            ),
            // No space where nothing stands beside it, which the editor
            // would strip.
            (
                "<p>a<br><!-- c -->",
                "<em></em></p>",
                format!("<p>a<br><!-- c -->{LINK}<em></em></p>"),
            ),
            // Elsewhere in a paragraph of its own.
            ("a", "", format!("a<p>{LINK}</p>")),
            (
                "<ul><li>a",
                "</li></ul>",
                format!("<ul><li>a<p>{LINK}</p></li></ul>"),
            ),
            (
                "<ul><li><p>",
                "</p></li></ul>",
                format!("<ul><li><p>{LINK}</p></li></ul>"),
            ),
        ] {
            let body = format!("{before}{IFRAME}{after}");
            assert_eq!(
                converted(&body),
                (expected, vec![(Rule::IframeToLink, 1)]),
                "{body}"
            );
            let out = normalise(&body, &SANITIZER).expect("a body that settles");
            assert!(!out.report.has_unplanned_removals(), "{:?}", out.report);
        }
        // Two in one paragraph are two words.
        assert_eq!(
            converted(&format!("<p>{IFRAME}{IFRAME}</p>")),
            (
                format!("<p>{LINK} {LINK}</p>"),
                vec![(Rule::IframeToLink, 2)]
            )
        );
    }

    /// The addresses that the generated bodies ([`PIECES`] and [`BESIDE`])
    /// lead to and that N1 or N2 may insert.
    const ADDRESSES: [&str; 3] = [
        "https://player.example.org/1",
        "https://a.example/1",
        "https://youtu.be/AbCdEfGhIjK",
    ];

    /// An iframe of another service for the first of [`ADDRESSES`], and one
    /// for the second.
    const IFRAMES: [&str; 2] = [
        r#"<iframe src="https://player.example.org/1"></iframe>"#,
        r#"<iframe src="https://a.example/1"></iframe>"#,
    ];

    /// A wrapper for the third, which shows no text.
    const WRAPPER: &str = r#"<div data-oembed-url="https://youtu.be/AbCdEfGhIjK"></div>"#;

    /// A picture of 1×1 px as a tracking pixel has it, which N4 removes.
    const PIXEL: &str = r#"<img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7">"#;

    /// An image that N7 keeps, in its stored form.
    const IMAGE: &str = r#"<img src="/storage/uploads/a.jpg" alt="a" style="display: block; height: auto; margin: 0 auto; max-width: 100%">"#;

    /// What a step after N2 takes away wherever it stands: every row of "The
    /// words beside a link" in the module documentation that parts nothing, but
    /// for an image or an embed that N5b moves. A reader saw something of the
    /// first [`SEEN`].
    const GOES: [&str; 10] = [
        PIXEL,
        "<img>",
        r#"<img src="https://a.example/b.jpg">"#,
        "<iframe></iframe>",
        r#"<iframe src="https://www.youtube.com/embed/rovid"></iframe>"#,
        r#"<iframe src="https://a.example/1"> x </iframe>"#,
        "<button><br></button>",
        "<svg><text> </text></svg>",
        "<script> s </script>",
        "<!-- c --><em></em>",
    ];

    /// How many of [`GOES`] leave a space between two words of the body itself
    /// (`kinds.rs`, "What goes from between two words").
    const SEEN: usize = 8;

    /// The stored link to `address`.
    fn stored_link(address: &str) -> String {
        format!(r#"<a href="{address}" target="_blank" rel="noopener noreferrer">{address}</a>"#)
    }

    #[test]
    fn a_word_is_kept_apart_from_a_link_when_what_stood_between_them_goes() {
        let [first, second] = [ADDRESSES[0], ADDRESSES[1]].map(stored_link);
        let [iframe, other] = IFRAMES;
        let image = format!("<p>{IMAGE}</p>");
        let video = format!(
            r#"<p data-youtube-video="">{}</p>"#,
            youtube("AbCdEfGhIjK", YOUTUBE_TITLE)
        );
        let player = r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK"></iframe>"#;
        // Each with what it puts in front of the block that it leaves.
        let mut cases: Vec<(String, &str)> = GOES
            .into_iter()
            .flat_map(|goes| [(goes.to_owned(), ""), (format!("<b>{goes}</b>"), "")])
            .collect();
        cases.push((format!("<b>{IMAGE}</b>"), &image));
        cases.push((format!("<b>{player}</b>"), &video));
        for (goes, moved) in &cases {
            let moved = moved.repeat(2);
            for (raw, expected) in [
                (
                    format!("<p>a{goes}{iframe}{goes}b</p>"),
                    format!("{moved}<p>a {first} b</p>"),
                ),
                (
                    format!("<p>{iframe}{goes}{goes}{other}</p>"),
                    format!("{moved}<p>{first} {second}</p>"),
                ),
            ] {
                let out = imported(&raw).expect("a body that settles");
                assert_eq!(out.html, expected, "{raw}");
                assert_eq!(out.report.count(Rule::WhiteSpaceCollapsed), 0, "{raw}");
            }
        }
        // An image or an embed that is the child of a paragraph parts the
        // words only at the top level: it leaves a list in front of it.
        for (goes, moved) in [(IMAGE, &image), (player, &video)] {
            let raw = format!("<ul><li><p>a{goes}{iframe}{goes}b</p></li></ul>");
            let out = imported(&raw).expect("a body that settles");
            assert_eq!(
                out.html,
                format!("{}<ul><li>a {first} b</li></ul>", moved.repeat(2)),
                "{raw}"
            );
        }
    }

    #[test]
    fn no_space_is_written_where_something_else_parts_a_link_from_a_word() {
        let link = stored_link(ADDRESSES[0]);
        let [iframe, _] = IFRAMES;
        let video = youtube("AbCdEfGhIjK", YOUTUBE_TITLE);
        let split = |medium: &str| format!("<p>a</p>{medium}<p>{link}</p>{medium}<p>b</p>");
        for (between, expected) in [
            // A line break stays in every step, and so does white space.
            ("<br>", format!("<p>a<br>{link}<br>b</p>")),
            (" ", format!("<p>a {link} b</p>")),
            ("&nbsp;", format!("<p>a&nbsp;{link}&nbsp;b</p>")),
            // An image or an embed that stays beside the link.
            (IMAGE, split(&format!("<p>{IMAGE}</p>"))),
            (
                &video,
                split(&format!(r#"<p data-youtube-video="">{video}</p>"#)),
            ),
        ] {
            // Whatever goes beside it, on either side of it.
            for goes in GOES.into_iter().chain([""]) {
                let raw = format!("<p>a{goes}{between}{goes}{iframe}{goes}{between}{goes}b</p>");
                let out = imported(&raw).expect("a body that settles");
                assert_eq!(out.html, expected, "{raw}");
                assert_eq!(out.report.count(Rule::WhiteSpaceCollapsed), 0, "{raw}");
            }
        }
        // Nor at the start and the end of the paragraph.
        for goes in GOES {
            let raw = format!("<p>{goes}{iframe}{goes}</p>");
            let out = imported(&raw).expect("a body that settles");
            assert_eq!(out.html, format!("<p>{link}</p>"), "{raw}");
            assert_eq!(out.report.count(Rule::WhiteSpaceCollapsed), 0, "{raw}");
        }
    }

    #[test]
    fn a_link_in_a_paragraph_of_its_own_needs_no_space() {
        // N1 writes no other link, and N2 writes one outside a paragraph. The
        // text beside it gets a paragraph too.
        for (embed, address) in [(WRAPPER, ADDRESSES[2]), (IFRAMES[0], ADDRESSES[0])] {
            let link = stored_link(address);
            for goes in GOES.into_iter().chain([""]) {
                let body = format!("a{goes}{embed}{goes}{embed}{goes}b");
                let blocks = format!("<p>a</p><p>{link}</p><p>{link}</p><p>b</p>");
                for (raw, expected) in [
                    (body.clone(), blocks.clone()),
                    (
                        format!("<ul><li>{body}</li></ul>"),
                        format!("<ul><li>{blocks}</li></ul>"),
                    ),
                    // Alone in an item, it stands without the paragraph.
                    (
                        format!("<ul><li>{goes}{embed}{goes}</li></ul>"),
                        format!("<ul><li>{link}</li></ul>"),
                    ),
                ] {
                    let out = imported(&raw).expect("a body that settles");
                    assert_eq!(out.html, expected, "{raw}");
                }
            }
        }
    }

    #[test]
    fn a_bare_iframe_that_no_link_can_replace_is_left_for_review() {
        for body in [
            // No address, or none that content-v1 links to.
            "<p><iframe></iframe></p>",
            r#"<p><iframe src=""></iframe></p>"#,
            r#"<p><iframe src="/hirek/1"></iframe></p>"#,
            r#"<p><iframe src="//player.example.org/1"></iframe></p>"#,
            r#"<p><iframe src="javascript:alert(1)"></iframe></p>"#,
            r#"<p><iframe src="https://verseghy-gimnazium.net/storage/uploads/a.svg"></iframe></p>"#,
            r#"<p><iframe src="https:/storage/uploads/a.svg"></iframe></p>"#,
            // A provider's address that the editor does not read.
            r#"<p><iframe src="https://youtube.com/embed/AbCdEfGhIjK"></iframe></p>"#,
            r#"<p><iframe src="//www.youtube.com/embed/AbCdEfGhIjK"></iframe></p>"#,
            // No place for a paragraph, as for a wrapper.
            r#"<h2>a<iframe src="https://player.example.org/1"></iframe></h2>"#,
            r#"<p><a href="/x"><iframe src="https://player.example.org/1"></iframe></a></p>"#,
            r#"<p><strong><iframe src="https://player.example.org/1"></iframe></strong></p>"#,
        ] {
            assert_eq!(converted(body), (body.to_owned(), vec![]));
            let out = normalise(body, &SANITIZER).expect("a body that settles");
            assert!(out.report.has_unplanned_removals(), "{:?}", out.report);
        }
    }

    #[test]
    fn white_space_is_trimmed_as_javascript_trims_it() {
        assert_eq!(trimmed("\u{feff}\u{a0}\t\u{2028} x \u{3000}\n"), "x");
        assert_eq!(trimmed("\u{85}x\u{200b}"), "\u{85}x\u{200b}");
    }

    /// Embed markup, whole and broken, among the places it stands in.
    #[rustfmt::skip]
    const PIECES: &[&str] = &[
        "<iframe src=\"https://www.youtube.com/embed/AbCdEfGhIjK?start=5&amp;list=PLa\" width=\"560\" title=\"Saját\"></iframe>",
        "<iframe src=\"http://www.youtube-nocookie.com/embed/KjIhGfEdCbA?controls=0\" title=\"YouTube video player\">x</iframe>",
        "<iframe src=\"https://padlet.com/embed/proba\" height=\"400\" tabindex=\"-1\"></iframe>",
        "<iframe src=\"https://www.youtube.com/embed/rovid\"></iframe>",
        "<iframe src=\"https://player.example.org/1\"></iframe>", "<iframe></iframe>",
        "<div data-oembed-url=\"https://youtu.be/AbCdEfGhIjK\">", "<div data-oembed-url=\"https://a.example/1\">",
        "<div>", "</div>", "<p>", "</p>", "<p data-padlet-embed=\"\">", "<p data-youtube-video=\"\" style=\"text-align: center\">",
        "<h2>", "</h2>", "<a href=\"/x\">", "</a>", "<strong>", "</strong>", "<ul><li>", "</li>", "</ul>",
        "<blockquote>", "</blockquote>", "<center>", "</center>", "<table><tr><td>", "</td></tr></table>",
        "<img src=\"/storage/uploads/a.jpg\" alt=\"a\">", "<svg>", "</svg>", "<br>", "<!-- c -->", "<script>s</script>",
        "szöveg", " ", "\n", "&nbsp;",
    ];

    /// `PIECES` in any order, without those that hold `without`.
    fn arb_body(without: &'static [&'static str]) -> impl Strategy<Value = String> {
        arb_legacy_soup(PIECES, without, 25)
    }

    /// The two iframes that become links, and what may stand beside them in a
    /// paragraph: words, and everything that a later step takes away, moves
    /// or keeps. No white space here ([`WHITE_SPACE`]).
    #[rustfmt::skip]
    const BESIDE: &[&str] = &[
        IFRAMES[0], IFRAMES[1], IFRAMES[0], IFRAMES[1], "a", "bc", "é", "a", "bc", "é",
        GOES[0], GOES[1], GOES[2], GOES[3], GOES[4], GOES[5], GOES[6], GOES[7], GOES[8], GOES[9],
        IMAGE, "<iframe src=\"https://www.youtube.com/embed/AbCdEfGhIjK\"></iframe>",
        "<img src=\"data:image/gif;base64,R0lGODlhAgABAAAAAA==\" alt=\"a\">",
        WRAPPER, "<b>", "</b>", "<a href=\"/x\">", "</a>", "<q>", "</q>", "<br>",
    ];

    /// The white space that may stand among [`BESIDE`].
    const WHITE_SPACE: &[&str] = &[" ", "\n", "&nbsp;", "<b> </b>"];

    /// A few of `pieces` in each of one or two blocks, where a paragraph
    /// stands at the top level, below it, or nowhere.
    fn arb_line(pieces: &[&'static str]) -> impl Strategy<Value = String> + use<> {
        let place = prop::sample::select(vec![
            ("<p>", "</p>"),
            ("<p>", "</p>"),
            ("<p style=\"text-align: center\">", "</p>"),
            ("<center><p>", "</p></center>"),
            ("<div><p>", "</p></div>"),
            ("<ul><li><p>", "</p></li></ul>"),
            ("<blockquote><p>", "</p></blockquote>"),
            ("<table><tr><td><p>", "</p></td></tr></table>"),
            ("<ul><li>", "</li></ul>"),
            ("", ""),
        ]);
        let line = prop::collection::vec(prop::sample::select(pieces.to_vec()), 0..10);
        prop::collection::vec((place, line), 1..3).prop_map(|blocks| {
            blocks
                .iter()
                .flat_map(|((open, close), line)| {
                    [*open]
                        .into_iter()
                        .chain(line.iter().copied())
                        .chain([*close])
                })
                .collect()
        })
    }

    /// The embeds of both generators above, for the tests of the modules that
    /// judge what the normaliser writes (`super::super::testing`).
    pub(in crate::domain) fn arb_embeds() -> impl Strategy<Value = String> {
        prop_oneof![arb_body(&[]), arb_line(&[BESIDE, WHITE_SPACE].concat())]
    }

    /// How many of the words of `out` are an address that N1 or N2 inserted.
    /// Fails when one of them runs into a word or into another address.
    ///
    /// [`words_stay`] cannot see that, because the inserted addresses have to
    /// be taken out before it compares the words.
    fn inserted_addresses(raw: &str, out: &Normalised) -> Result<usize, TestCaseError> {
        let text = html_to_search_text(&out.html);
        let addresses: Vec<&str> = text
            .split_whitespace()
            .filter(|word| word.contains("://"))
            .collect();
        prop_assert!(
            addresses.iter().all(|address| ADDRESSES.contains(address)),
            "{:?} -> {:?}",
            raw,
            out.html
        );
        Ok(addresses.len())
    }

    #[test]
    fn the_generated_markup_reaches_every_rule() {
        use proptest::strategy::ValueTree;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        let strategy = arb_body(&[]);
        // The wrapper of a padlet needs a rare sequence of pieces, so the
        // sample is large, and it ends when every rule has fired.
        let mut missing: std::collections::BTreeSet<Rule> = Rule::ALL
            .into_iter()
            .filter(|rule| {
                matches!(rule.step(), Step::N1 | Step::N2) || rule.as_str().starts_with("embed_")
            })
            .collect();
        for _ in 0..2_000 {
            if missing.is_empty() {
                break;
            }
            let raw = strategy
                .new_tree(&mut runner)
                .expect("the generator always produces a value")
                .current();
            if let Ok(out) = normalise(&raw, &SANITIZER) {
                for (rule, _) in out.report.hits() {
                    missing.remove(&rule);
                }
            }
        }
        assert!(missing.is_empty(), "{missing:?} never fired");
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: ProptestConfig::default().cases.max(512),
            ..ProptestConfig::default()
        })]

        // Every iframe left stands alone in the marker paragraph of its
        // provider at the top level, with the canonical attributes, no other
        // paragraph has a marker, and the output settles (P4).
        #[test]
        fn every_embed_left_is_the_editors_own(raw in arb_body(&[])) {
            let policy = SanitizePolicy::content_v1();
            if let Ok(out) = normalise(&raw, &SANITIZER) {
                let html = dom::parse(&out.html);
                let root = dom::content(&html);
                for id in dom::elements_named(&html, "iframe") {
                    let iframe = dom::node(&html, id);
                    let provider = provider(iframe, &policy);
                    prop_assert!(provider.is_some(), "{:?}", out.html);
                    let marker = provider.map(Provider::marker).unwrap_or_default();
                    let paragraph = iframe.parent().expect("a parent");
                    prop_assert_eq!(dom::html_name(paragraph), Some("p"), "{:?}", out.html);
                    prop_assert_eq!(paragraph.parent().map(|p| p.id()), Some(root), "{:?}", out.html);
                    prop_assert_eq!(paragraph.children().count(), 1, "{:?}", out.html);
                    let attributes: Vec<_> = paragraph
                        .value()
                        .as_element()
                        .map(|p| p.attrs().collect())
                        .unwrap_or_default();
                    prop_assert_eq!(attributes, [(marker, "")], "{:?}", out.html);
                    let style = attribute(iframe, "style").unwrap_or_default();
                    prop_assert!(style == YOUTUBE_STYLE || style == "height: 400px; width: 100%", "{:?}", out.html);
                }
                for id in dom::elements_named(&html, "p") {
                    let paragraph = dom::node(&html, id);
                    prop_assert!(
                        Provider::ALL.iter().all(|provider| attribute(paragraph, provider.marker()).is_none())
                            || dom::children_of(paragraph).any(|child| dom::html_name(child) == Some("iframe")),
                        "{:?}", out.html
                    );
                }
                prop_assert!(!out.html.contains(OEMBED_URL), "{:?}", out.html);
                let twice = normalise(&out.html, &SANITIZER)
                    .map_err(|error| TestCaseError::fail(format!("{raw:?}: the output was refused: {error}")))?;
                prop_assert_eq!(&twice.html, &out.html, "{:?}", raw);
                prop_assert!(!twice.report.has_hits(), "{:?}: {:?}", raw, twice.report);
            }
        }

        // No text a reader reads and no image is lost: only the link of a
        // bare iframe, or of a wrapper that showed no text, adds its address.
        // Without tables and links, whose parse moves text, and SVG, which N7
        // removes with its text.
        #[test]
        fn the_words_and_images_are_kept_but_for_an_inserted_address(
            raw in arb_body(&["table", "href", "svg"]),
        ) {
            let policy = SanitizePolicy::content_v1();
            let images = |html: &str| {
                dom::descendants(*dom::parse(html).root_element())
                    .filter(|node| is_placeable(*node, &policy))
                    .count()
            };
            if let Ok(out) = normalise(&raw, &SANITIZER) {
                prop_assert_eq!(images(&out.html), images(&raw), "{:?}", out.html);
                inserted_addresses(&raw, &out)?;
                let without_addresses = ADDRESSES
                    .into_iter()
                    .fold(out.html, |html, address| html.replace(address, ""));
                words_stay(&raw, &without_addresses)?;
            }
        }

        // No word and no other address runs into an address that N1 or N2
        // inserted, whatever the later steps take away beside it, and the
        // output settles (P4).
        #[test]
        fn nothing_runs_into_an_inserted_address(
            raw in arb_line(&[BESIDE, WHITE_SPACE].concat()),
        ) {
            let out = imported(&raw)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: refused: {error}")))?;
            let links = out.report.count(Rule::IframeToLink) + out.report.count(Rule::OembedToLink);
            prop_assert_eq!(inserted_addresses(&raw, &out)?, links, "{:?} -> {:?}", raw, out.html);
            let twice = imported(&out.html)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: the output was refused: {error}")))?;
            prop_assert_eq!(&twice.html, &out.html, "{:?}", raw);
            prop_assert!(!twice.report.has_hits(), "{:?}: {:?}", raw, twice.report);
        }

        // In a body without white space, the only spaces are the ones that
        // part an inserted address from a word or from another address, and
        // no rule counts white space that the body never had. Without what a
        // reader saw of the things that go, and without a body in which N2 leaves
        // an iframe for N7: they leave a space between two words of the body too
        // (`kinds.rs`, `part_words`). So does an image or an embed that N5b moves,
        // one space at most for each.
        #[test]
        fn a_space_is_written_only_to_part_an_address(
            raw in arb_line(
                &BESIDE
                    .iter()
                    .copied()
                    .filter(|piece| !GOES[..SEEN].contains(piece))
                    .collect::<Vec<_>>(),
            ),
        ) {
            let out = imported(&raw)
                .map_err(|error| TestCaseError::fail(format!("{raw:?}: refused: {error}")))?;
            inserted_addresses(&raw, &out)?;
            for rule in [Rule::WhiteSpaceCollapsed, Rule::BlockWhiteSpaceRemoved] {
                prop_assert_eq!(out.report.count(rule), 0, "{:?} -> {:?}", raw, out.html);
            }
            let iframes: usize = IFRAMES.iter().map(|iframe| raw.matches(iframe).count()).sum();
            if out.report.count(Rule::IframeToLink) < iframes {
                return Ok(());
            }
            let moved = out.report.count(Rule::ImageMovedBeforeBlock)
                + out.report.count(Rule::EmbedMovedBeforeBlock);
            let mut between_words = 0;
            // The text with a line feed at each `br` and at the edges of each
            // block.
            let text: String = dom::traverse(*dom::parse(&out.html).root_element())
                .filter_map(|edge| match edge {
                    Edge::Open(node) if node.value().is_text() => {
                        node.value().as_text().map(|text| text.to_string())
                    }
                    Edge::Open(node) | Edge::Close(node) => dom::html_name(node)
                        .filter(|name| *name == "br" || BLOCK_ELEMENTS.contains(name))
                        .map(|_| "\n".to_owned()),
                })
                .collect();
            for line in text.split('\n') {
                let words: Vec<&str> = line.split(' ').collect();
                for pair in words.windows(2) {
                    if !pair.iter().any(|word| ADDRESSES.contains(word)) {
                        between_words += 1;
                    }
                    prop_assert!(
                        between_words <= moved && !pair.contains(&""),
                        "{:?} -> {:?}",
                        raw,
                        out.html
                    );
                }
            }
        }

        // An address that is read is one the sanitiser keeps, and reads back
        // as itself; no text makes the reader fail.
        #[test]
        fn a_canonical_address_reads_back_as_itself(
            host in prop::sample::select(&["www.youtube.com", "www.youtube-nocookie.com", "padlet.com", "a.example"][..]),
            path in "(/embed/)?[A-Za-z0-9_/%-]{0,13}",
            query in "(\\?((start|list|listType|end|x)=[A-Za-z0-9%&=-]{0,8}&?){0,3})?",
            text in any::<String>(),
        ) {
            let policy = SanitizePolicy::content_v1();
            for src in [format!("https://{host}{path}{query}"), text] {
                if let Reading::Embed(embed) = read(&src, &policy) {
                    prop_assert_eq!(url_rules::embed_src(&policy, &embed.src), Some(embed.src.clone()));
                    let again = Embed { options_dropped: false, ..embed.clone() };
                    prop_assert_eq!(read(&embed.src, &policy), Reading::Embed(again));
                }
            }
        }

        #[test]
        fn a_boards_height_is_one_content_v1_keeps(
            style in proptest::option::of("(height|width): ?[0-9]{1,4}(px|pt|%)?;?"),
            height in proptest::option::of("[0-9]{0,5}(px)?"),
        ) {
            let height = padlet_height(style.as_deref(), height.as_deref());
            prop_assert!((100..=2000).contains(&height), "{}", height);
        }

        #[test]
        fn a_title_is_kept_or_replaced_by_the_default(own in "[ a-zA-Zé]{0,8}") {
            for provider in Provider::ALL {
                prop_assert_eq!(title(provider, Some(&own)).is_none(), !own.trim().is_empty());
            }
        }
    }
}
