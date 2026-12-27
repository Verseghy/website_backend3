//! The tree one normaliser pass works on: the N0 parse, the helpers the
//! rules share to read and edit it, and the N8 serialisation
//! (data-migration.md §7.1).
//!
//! **N0.** A body is parsed exactly as the sanitiser parses it
//! ([`parse_like_ammonia`]: html5ever 0.40.1, an HTML fragment, scraper's
//! tree). That parse decodes every character reference, lower-cases tag and
//! attribute names (the legacy `<P STYLE=…>`), turns `\r\n` and a lone `\r`
//! into `\n`, and drops the slash of `<img … />`. data-migration.md names a
//! `body` context; the sanitiser's `div` context builds the same tree,
//! because for both the tokenizer starts in the data state and the tree
//! builder resets its insertion mode to "in body" (WHATWG HTML, "reset the
//! insertion mode appropriately", whose last step gives "in body" for an
//! element that is neither a table part nor `select` nor `template`).
//! Sharing the sanitiser's parse means that the tree N0 builds is the tree
//! N7 sees, including the one tree-dependent question of the parser, an
//! `annotation-xml` integration point.
//!
//! **N8.** The tree is written with the sanitiser's serializer
//! (`domain::rich_text`'s `serialize.rs`), which writes what html5ever's
//! serializer writes with its default options: in text only `&`,
//! `<`, `>` and U+00A0 are escaped, in attributes also `"`, so no other
//! character reference is left (editor.md §3.8). scraper's own `html()` and
//! `inner_html()` are not used: they serialise with scripting disabled,
//! which escapes the text of a `noscript` that the parser, with scripting
//! enabled, read as raw text, so the next parse would see the escapes as
//! text and the body would grow with every pass.
//!
//! **Attribute order.** scraper's tree does not keep the source order of
//! attributes: `Element::new` sorts them by name, and `Element::attr` finds
//! one by binary search (scraper@0.29.0:src/node.rs). N8 therefore writes
//! the attributes of a content-v1 element in the canonical order of
//! editor.md §3.2, which the policy tables hold ([`element_rule`]), and any
//! other attribute after them in the tree's order. A content-v1 body then
//! comes out as it went in, so the sanitiser finds it at its fixed point
//! (N9), and the output is the same in every process. [`set_attribute`]
//! keeps the sorted order that `Element::attr` relies on.
//!
//! The parsed fragment hangs below one `html` element, the fragment's root
//! ([`content`]); its children are the body. Every walk here uses the
//! tree's iterators or an explicit list, never recursion, so a deeply
//! nested legacy body cannot overflow the stack.
//!
//! **Every walk is counted.** The rules reach the nodes of the tree only
//! through this module: its own functions, such as [`node`] and [`append`],
//! and the walks that the sanitiser uses too, such as [`descendants`]
//! (`domain::rich_text`'s `walks.rs`). All of them count the nodes they visit
//! for the cost tests (`cost.rs`), so a walk that a rule repeats for every
//! element fails a test. `tests/architecture/tree_walks.rs` keeps the rules
//! from walking the tree past this module.

use std::io;

use ego_tree::iter::Edge;
use ego_tree::{NodeId, NodeMut, NodeRef};
use html5ever::serialize::Serializer;
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, LocalName, QualName, ns};
use scraper::node::Element;
use scraper::{Html, Node};

use crate::domain::rich_text::policy::element_rule;
use crate::domain::rich_text::report::parse_like_ammonia;
use crate::domain::rich_text::serialize::HtmlWriter;
use crate::domain::rich_text::walks::visit;
pub(super) use crate::domain::rich_text::walks::{
    ancestors, children_of, descendants, next_siblings, parent, prev_siblings, traverse,
};

/// Parses a body (N0, see the module documentation).
///
/// - `html`: the body, as stored or as the previous pass wrote it.
pub(super) fn parse(html: &str) -> Html {
    parse_like_ammonia(html)
}

/// Writes the body that `html` holds in html5ever's dialect (N8).
///
/// - `html`: a parsed body, edited or not.
pub(super) fn serialise(html: &Html) -> String {
    let root = html.root_element();
    let mut serializer = HtmlWriter::default();
    for edge in traverse(*root) {
        let (Edge::Open(node) | Edge::Close(node)) = &edge;
        if node.id() != root.id() {
            write_edge(&mut serializer, &edge);
        }
    }
    serializer.into_html()
}

/// Writes what [`set_aside`] took out of the body, as [`serialise`] writes
/// the body; an empty string when there is nothing.
///
/// - `html`: a parsed body.
pub(super) fn serialise_aside(html: &Html) -> String {
    let mut serializer = HtmlWriter::default();
    for node in next_siblings(*html.root_element()) {
        for edge in traverse(node) {
            write_edge(&mut serializer, &edge);
        }
    }
    serializer.into_html()
}

/// Writes the node `node` with everything below it, as [`serialise`] writes
/// the body.
///
/// - `node`: a node below the tree's root.
pub(super) fn serialise_node(node: NodeRef<'_, Node>) -> String {
    let mut serializer = HtmlWriter::default();
    for edge in traverse(node) {
        write_edge(&mut serializer, &edge);
    }
    serializer.into_html()
}

/// Writes what one step of a walk stands for: a start tag, an end tag, or a
/// node that has none.
///
/// - `serializer`: the writer.
/// - `edge`: the step, over a node below the tree's root.
fn write_edge(serializer: &mut HtmlWriter, edge: &Edge<'_, Node>) {
    match edge {
        Edge::Open(node) => written(match node.value() {
            Node::Text(text) => serializer.write_text(text),
            Node::Comment(comment) => serializer.write_comment(comment),
            Node::Element(element) => serializer.start_elem(
                element.name.clone(),
                written_attributes(element).into_iter(),
            ),
            Node::Doctype(doctype) => serializer.write_doctype(doctype.name()),
            Node::ProcessingInstruction(instruction) => {
                serializer.write_processing_instruction(&instruction.target, &instruction.data)
            }
            // The tree's root, which no walk here enters.
            Node::Document | Node::Fragment => Ok(()),
        }),
        Edge::Close(node) => {
            if let Node::Element(element) = node.value() {
                written(serializer.end_elem(element.name.clone()));
            }
        }
    }
}

/// The attributes of `element` in the order N8 writes them: for an HTML
/// element of content-v1, the attributes its policy rule lists, in the
/// rule's order (editor.md §3.2), then every other attribute in the tree's
/// order (see "Attribute order" in the module documentation).
///
/// - `element`: an element of a parsed body.
fn written_attributes(element: &Element) -> Vec<(&QualName, &str)> {
    let rule = if element.name.ns == ns!(html) {
        element_rule(&element.name.local)
    } else {
        None
    };
    let listed = |name: &QualName| {
        rule.is_some_and(|rule| name.ns == ns!() && rule.attribute(&name.local).is_some())
    };
    let mut ordered = Vec::with_capacity(element.attrs.len());
    for allowed in rule.map_or(&[][..], |rule| rule.attributes) {
        ordered.extend(
            element
                .attrs
                .iter()
                .filter(|(name, _)| name.ns == ns!() && &*name.local == allowed.name)
                .map(|(name, value)| (name, &**value)),
        );
    }
    ordered.extend(
        element
            .attrs
            .iter()
            .filter(|(name, _)| !listed(name))
            .map(|(name, value)| (name, &**value)),
    );
    ordered
}

/// The result of one serializer call, which never fails: [`HtmlWriter`]
/// writes into a string.
fn written(result: io::Result<()>) {
    result.expect("writing into a string cannot fail");
}

/// The id of the `html` element that holds the parsed body.
///
/// - `html`: a parsed body.
pub(super) fn content(html: &Html) -> NodeId {
    html.root_element().id()
}

/// The ids of every element below the body's root whose HTML tag name is
/// `name`, in document order.
///
/// - `html`: a parsed body.
/// - `name`: a lower-case tag name.
pub(super) fn elements_named(html: &Html, name: &str) -> Vec<NodeId> {
    descendants(*html.root_element())
        .filter(|node| html_name(*node) == Some(name))
        .map(|node| node.id())
        .collect()
}

/// The tag name of `node` if it is an element in the HTML namespace, the
/// only namespace whose elements the rules touch (a `p` inside `svg` is an
/// SVG element).
///
/// - `node`: any node of a parsed body.
pub(super) fn html_name(node: NodeRef<'_, Node>) -> Option<&str> {
    match node.value() {
        Node::Element(element) if element.name.ns == ns!(html) => Some(&element.name.local),
        _ => None,
    }
}

/// Whether `text` holds only ASCII white space (space, tab, LF, FF, CR),
/// the characters that HTML collapses and that a renderer does not show
/// between blocks. U+00A0 is not white space here: it renders.
///
/// - `text`: the content of a text node.
pub(super) fn is_white_space(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_whitespace())
}

/// The ids of the children of `id`, in order.
///
/// - `html`: a parsed body.
/// - `id`: a node of it.
pub(super) fn children(html: &Html, id: NodeId) -> Vec<NodeId> {
    children_of(node(html, id))
        .map(|child| child.id())
        .collect()
}

/// The node `id` of `html`.
///
/// - `html`: a parsed body.
/// - `id`: an id that a walk of this tree returned.
pub(super) fn node(html: &Html, id: NodeId) -> NodeRef<'_, Node> {
    visit(1);
    html.tree.get(id).expect("an id of this tree")
}

/// The node `id` of `html`, to edit it or what is around it.
///
/// - `html`: a parsed body.
/// - `id`: an id that a walk of this tree returned.
pub(super) fn node_mut(html: &mut Html, id: NodeId) -> NodeMut<'_, Node> {
    visit(1);
    html.tree.get_mut(id).expect("an id of this tree")
}

/// Runs `edit` on the element `id` of `html` and returns its result, or
/// `None` when the node is not an element. It takes a closure because
/// ego-tree lends a node's value only for as long as the node handle
/// lives.
///
/// - `html`: a parsed body.
/// - `id`: an id that a walk of this tree returned.
/// - `edit`: what to do with the element, for example set an attribute.
pub(super) fn edit_element<R>(
    html: &mut Html,
    id: NodeId,
    edit: impl FnOnce(&mut Element) -> R,
) -> Option<R> {
    match node_mut(html, id).value() {
        Node::Element(element) => Some(edit(element)),
        _ => None,
    }
}

/// Replaces the node `id` by its children, in their order.
///
/// - `html`: a parsed body.
/// - `id`: a node below the body's root.
pub(super) fn unwrap(html: &mut Html, id: NodeId) {
    let children = children(html, id);
    let mut node = node_mut(html, id);
    for child in children {
        // `insert_id_before` detaches the child from `id` first.
        node.insert_id_before(child);
    }
    node.detach();
}

/// Puts the node `other` in the place of the node `id`, which is removed
/// with everything else below it.
///
/// - `html`: a parsed body.
/// - `id`: a node below the body's root.
/// - `other`: another node of the tree, below `id` or elsewhere but not
///   above it.
pub(super) fn replace(html: &mut Html, id: NodeId, other: NodeId) {
    visit(1);
    let mut node = node_mut(html, id);
    // `insert_id_before` detaches `other` from its old parent first.
    node.insert_id_before(other);
    node.detach();
}

/// Moves the nodes `run`, siblings in document order, into a new element
/// that takes the place of the first of them, and returns the new
/// element's id.
///
/// - `html`: a parsed body.
/// - `run`: consecutive siblings, at least one.
/// - `element`: the new element, without children.
pub(super) fn wrap(html: &mut Html, run: &[NodeId], element: Element) -> NodeId {
    let first = *run.first().expect("a run holds at least one node");
    let wrapper = node_mut(html, first)
        .insert_before(Node::Element(element))
        .id();
    append(html, wrapper, run);
    wrapper
}

/// Moves the nodes `children`, in their order, to the end of `parent`.
///
/// - `html`: a parsed body.
/// - `parent`: the new parent.
/// - `children`: nodes of the tree, none of them `parent` or above it.
pub(super) fn append(html: &mut Html, parent: NodeId, children: &[NodeId]) {
    visit(children.len());
    let mut node = node_mut(html, parent);
    for &child in children {
        node.append_id(child);
    }
}

/// Puts the new node `new` in front of the node `at` and returns its id.
///
/// - `html`: a parsed body.
/// - `at`: a node below the body's root.
/// - `new`: the new node, without children.
pub(super) fn insert_before(html: &mut Html, at: NodeId, new: Node) -> NodeId {
    node_mut(html, at).insert_before(new).id()
}

/// Puts the new node `new` behind the node `at` and returns its id.
///
/// - `html`: a parsed body.
/// - `at`: a node below the body's root.
/// - `new`: the new node, without children.
pub(super) fn insert_after(html: &mut Html, at: NodeId, new: Node) -> NodeId {
    node_mut(html, at).insert_after(new).id()
}

/// A direction in which a walk goes from a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    /// Towards the start of the body.
    Back,
    /// Towards the end of the body.
    Forward,
}

/// The sibling next to `node`.
///
/// - `node`: a node of a parsed body.
/// - `direction`: on which side.
pub(super) fn neighbour(
    node: NodeRef<'_, Node>,
    direction: Direction,
) -> Option<NodeRef<'_, Node>> {
    visit(1);
    match direction {
        Direction::Back => node.prev_sibling(),
        Direction::Forward => node.next_sibling(),
    }
}

/// The child of `node` that a walk in `direction` meets first: the first one
/// forward, the last one back.
///
/// - `node`: a node of a parsed body.
/// - `direction`: where the walk goes.
pub(super) fn nearest_child(
    node: NodeRef<'_, Node>,
    direction: Direction,
) -> Option<NodeRef<'_, Node>> {
    visit(1);
    match direction {
        Direction::Back => node.last_child(),
        Direction::Forward => node.first_child(),
    }
}

/// Adds the element `new` as the last child of `parent` and returns its id.
///
/// - `html`: a parsed body.
/// - `parent`: a node of it.
/// - `new`: the new element, without children.
pub(super) fn append_new(html: &mut Html, parent: NodeId, new: Element) -> NodeId {
    node_mut(html, parent).append(Node::Element(new)).id()
}

/// Moves the node `id`, with everything below it, in front of the node `at`.
///
/// - `html`: a parsed body.
/// - `at`: a node below the body's root.
/// - `id`: another node of the tree that is not above `at`.
pub(super) fn move_before(html: &mut Html, at: NodeId, id: NodeId) {
    visit(1);
    node_mut(html, at).insert_id_before(id);
}

/// Replaces the content of the text node `id` with `text`.
///
/// - `html`: a parsed body.
/// - `id`: a text node of it.
/// - `text`: the new content.
pub(super) fn set_text(html: &mut Html, id: NodeId, text: StrTendril) {
    if let Node::Text(node) = node_mut(html, id).value() {
        node.text = text;
    }
}

/// A new HTML element with attributes in no namespace, in the given order.
///
/// - `name`: the tag name.
/// - `attributes`: the attributes, as name and value.
pub(super) fn new_element(name: LocalName, attributes: &[(&str, &str)]) -> Element {
    Element::new(
        QualName::new(None, ns!(html), name),
        attributes
            .iter()
            .map(|&(name, value)| Attribute {
                name: QualName::new(None, ns!(), LocalName::from(name)),
                value: StrTendril::from(value),
            })
            .collect(),
    )
}

/// Sets the attribute `name`, in no namespace, of `element` to `value`: in
/// place if the element has it, otherwise inserted where the sorted order
/// of scraper's tree puts it, so that `Element::attr` still finds every
/// attribute (see "Attribute order" in the module documentation).
///
/// - `element`: the element to change.
/// - `name`: the attribute's name.
/// - `value`: its new value.
pub(super) fn set_attribute(element: &mut Element, name: &str, value: &str) {
    let name = QualName::new(None, ns!(), LocalName::from(name));
    match element
        .attrs
        .binary_search_by(|(attribute, _)| attribute.cmp(&name))
    {
        Ok(at) => element.attrs[at].1 = StrTendril::from(value),
        Err(at) => element.attrs.insert(at, (name, StrTendril::from(value))),
    }
}

/// Removes the attribute `name`, in no namespace, from `element`, and
/// returns its value, or `None` when the element has no such attribute.
/// The other attributes keep their sorted order, so `Element::attr` still
/// finds them (see "Attribute order" in the module documentation).
///
/// scraper keeps the element's `id` and class list in caches that are
/// filled on first use; the rules never read them, so removing an `id` or
/// `class` here would only leave those caches stale, never the output,
/// which N8 writes from the attributes.
///
/// - `element`: the element to change.
/// - `name`: the attribute's name.
pub(super) fn remove_attribute(element: &mut Element, name: &str) -> Option<StrTendril> {
    let at = element
        .attrs
        .iter()
        .position(|(attribute, _)| attribute.ns == ns!() && &*attribute.local == name)?;
    Some(element.attrs.remove(at).1)
}

/// Gives `element` the attribute `name` with `value`, or removes it for
/// `None`, and returns whether that changed anything.
///
/// - `element`: the element to change.
/// - `name`: the attribute's name, in no namespace.
/// - `value`: its new value, or `None` to remove it.
pub(super) fn put_attribute(element: &mut Element, name: &str, value: Option<&str>) -> bool {
    if element.attr(name) == value {
        return false;
    }
    match value {
        Some(value) => set_attribute(element, name, value),
        None => {
            remove_attribute(element, name);
        }
    }
    true
}

/// Removes the node `id` from the tree, with everything below it.
///
/// - `html`: a parsed body.
/// - `id`: a node of it.
pub(super) fn detach(html: &mut Html, id: NodeId) {
    node_mut(html, id).detach();
}

/// Takes the node `id` out of the body, with everything below it, and keeps
/// it for N7's review ([`serialise_aside`]).
///
/// N7 lists what it removes from the markup that it is given, for an editor
/// to see (D146, D168). An element that a rule takes away whole can have an
/// attribute that belongs on that list. Where content-v1 has the element, a
/// heading or a list for example, it cannot stay in the body for N7, which
/// would store it empty. So it goes beside the body: behind the `html`
/// element that holds the body, where no walk of the rules comes.
///
/// - `html`: a parsed body.
/// - `id`: a node of it, or one that was just taken out of it.
pub(super) fn set_aside(html: &mut Html, id: NodeId) {
    visit(1);
    html.tree.root_mut().append_id(id);
}

/// Whether the `style` attribute value `style` holds no declaration text at
/// all: only ASCII white space and `;`. Such a value styles nothing, so a
/// rule may treat it as a missing `style`, and N7 removes it.
///
/// - `style`: a `style` attribute value.
pub(super) fn is_blank_style(style: &str) -> bool {
    style
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == ';')
        .is_empty()
}

/// Gives `element` the CSS declaration `declaration` in front of its
/// `style`, or as its whole `style` when it has none or a blank one
/// ([`is_blank_style`]).
///
/// In front, never after: a declaration that the legacy style leaves open,
/// such as an unclosed bracket or comment, would swallow anything appended,
/// so the new declaration always reads back as the first one. In front also
/// gives the new declaration the lowest precedence, because a later
/// declaration of the same property wins when its value is accepted: in a
/// browser, any valid CSS value; in N7's cascade (editor.md §3.1 rule 5),
/// only a value content-v1 keeps. N3 and N5's paragraph rule write one only
/// where nothing in the old value that N7 keeps can override it; N5's
/// marker rule relies on that precedence, so that a span's own background
/// still wins over the highlight, as it won over the class rule. N7 then
/// writes the style canonically (editor.md §3.1).
///
/// - `element`: the element to change.
/// - `declaration`: one declaration in its canonical spelling, such as
///   `text-align: center`, without a `;`.
pub(super) fn prepend_declaration(element: &mut Element, declaration: &str) {
    let value = match element.attr("style") {
        Some(style) if !is_blank_style(style) => format!(
            "{declaration}; {}",
            style.trim_start_matches(|c: char| c.is_ascii_whitespace())
        ),
        _ => declaration.to_owned(),
    };
    set_attribute(element, "style", &value);
}

/// Gives the HTML element `element` the tag name `name`, keeping its
/// attributes and children. html5ever writes the end tag from the same
/// name, so the element is written as a `name` element.
///
/// - `element`: an element in the HTML namespace.
/// - `name`: the new lower-case tag name.
pub(super) fn rename(element: &mut Element, name: LocalName) {
    element.name = QualName::new(None, ns!(html), name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use html5ever::local_name;
    use proptest::prelude::*;
    use std::fmt::Write as _;

    /// `words`, each in a `<tag>` element.
    fn tagged(tag: &str, words: &[String]) -> String {
        let mut out = String::new();
        for word in words {
            let _ = write!(out, "<{tag}>{word}</{tag}>");
        }
        out
    }

    /// `body` parsed and written back.
    fn round_trip(body: &str) -> String {
        serialise(&parse(body))
    }

    #[test]
    fn the_parse_decodes_references_and_the_writer_keeps_only_five() {
        assert_eq!(
            round_trip(
                "<p>&eacute;v &ndash; &bdquo;x&rdquo; &amp; &lt;b&gt; &nbsp;&hellip; &#39;&quot;</p>"
            ),
            "<p>év – „x” &amp; &lt;b&gt; &nbsp;… '\"</p>"
        );
        assert_eq!(
            round_trip(r#"<a href="/x?a=1&amp;b=&quot;2&quot;" title="&eacute;&#60;&gt;">l</a>"#),
            r#"<a href="/x?a=1&amp;b=&quot;2&quot;" title="é&lt;&gt;">l</a>"#
        );
    }

    #[test]
    fn the_parse_lower_cases_names_and_normalises_line_ends_and_void_tags() {
        assert_eq!(
            round_trip(
                "<P STYLE=\"text-align: justify\">a<BR />\r\nb\rc</P>\r\n<IMG SRC=\"/x.jpg\" />"
            ),
            "<p style=\"text-align: justify\">a<br>\nb\nc</p>\n<img src=\"/x.jpg\">"
        );
    }

    #[test]
    fn comments_stay_for_the_sanitiser() {
        assert_eq!(
            round_trip("<!-- Iframely --><p>a</p>"),
            "<!-- Iframely --><p>a</p>"
        );
    }

    #[test]
    fn noscript_text_is_written_raw_as_the_parser_read_it() {
        // scraper's own serialiser would write `&lt;b&gt;` here, and the next
        // parse would keep the escapes as text.
        let body = "<noscript><b>&amp;</b></noscript>";
        assert_eq!(round_trip(body), body);
        assert_eq!(round_trip(&round_trip(body)), body);
    }

    #[test]
    fn the_root_holds_the_body() {
        let html = parse("<p>a</p>b");
        let root = content(&html);
        assert_eq!(html_name(node(&html, root)), Some("html"));
        assert_eq!(children(&html, root).len(), 2);
    }

    #[test]
    fn elements_are_found_by_name_in_document_order_and_only_in_html() {
        let html = parse("<div><p id=1><span><p id=2></span></div><svg><p></svg><p id=3>");
        // The `p` start tag breaks out of `svg`, so the third `p` is HTML.
        let ids: Vec<_> = elements_named(&html, "p")
            .into_iter()
            .map(|id| {
                node(&html, id)
                    .value()
                    .as_element()
                    .and_then(|e| e.attr("id"))
            })
            .collect();
        assert_eq!(ids, [Some("1"), Some("2"), None, Some("3")]);
        let html = parse("<svg><title>x</title></svg>");
        assert!(elements_named(&html, "title").is_empty(), "an SVG title");
    }

    #[test]
    fn white_space_is_the_ascii_set_only() {
        assert!(is_white_space(""));
        assert!(is_white_space(" \t\n\r\u{c}"));
        assert!(!is_white_space("\u{a0}"));
        assert!(!is_white_space("\u{b}"), "U+000B is not HTML white space");
        assert!(!is_white_space(" x "));
    }

    #[test]
    fn unwrapping_keeps_the_children_in_place_and_order() {
        let mut html = parse("<p>a<center>b<em>c</em>d</center>e</p>");
        let centre = elements_named(&html, "center")[0];
        unwrap(&mut html, centre);
        assert_eq!(serialise(&html), "<p>a</p>b<em>c</em>de<p></p>");
        let mut html = parse("<div>x<span></span>y</div>");
        let span = elements_named(&html, "span")[0];
        unwrap(&mut html, span);
        assert_eq!(serialise(&html), "<div>xy</div>");
    }

    #[test]
    fn what_is_set_aside_leaves_the_body_and_is_written_apart() {
        let mut html = parse(r#"<p>a</p><ul class="x"><li>b</li></ul><h2 id="y">c</h2>"#);
        assert_eq!(serialise_aside(&html), "");
        let list = elements_named(&html, "ul")[0];
        set_aside(&mut html, list);
        // An element that is out of the tree already can go there too.
        let heading = elements_named(&html, "h2")[0];
        unwrap(&mut html, heading);
        set_aside(&mut html, heading);
        assert_eq!(serialise(&html), "<p>a</p>c");
        assert_eq!(
            serialise_aside(&html),
            r#"<ul class="x"><li>b</li></ul><h2 id="y"></h2>"#
        );
        assert!(elements_named(&html, "ul").is_empty(), "no walk finds it");
    }

    #[test]
    fn a_replaced_node_goes_with_the_rest_of_its_content() {
        let mut html = parse("<p>a</p><div>x<span><em>b</em></span>y</div><p>c</p>");
        let div = elements_named(&html, "div")[0];
        let em = elements_named(&html, "em")[0];
        replace(&mut html, div, em);
        assert_eq!(serialise(&html), "<p>a</p><em>b</em><p>c</p>");
        // A node from elsewhere in the tree leaves its old place.
        let first = elements_named(&html, "p")[0];
        replace(&mut html, em, first);
        assert_eq!(serialise(&html), "<p>a</p><p>c</p>");
    }

    #[test]
    fn wrapping_moves_a_run_into_a_new_element() {
        let mut html = parse("<div>a<b>b</b>c<hr></div>");
        let div = elements_named(&html, "div")[0];
        let run: Vec<_> = children(&html, div).into_iter().take(3).collect();
        let p = wrap(
            &mut html,
            &run,
            new_element(local_name!("p"), &[("style", "text-align: center")]),
        );
        assert_eq!(
            serialise(&html),
            r#"<div><p style="text-align: center">a<b>b</b>c</p><hr></div>"#
        );
        assert_eq!(html_name(node(&html, p)), Some("p"));
    }

    #[test]
    fn attributes_are_set_in_place_or_inserted_and_stay_findable() {
        let mut html = parse(r#"<p title="t" style="color: red">x</p>"#);
        let p = elements_named(&html, "p")[0];
        edit_element(&mut html, p, |element| {
            set_attribute(element, "style", "text-align: center");
            set_attribute(element, "class", "a");
            set_attribute(element, "zz", "z");
        })
        .expect("an element");
        let element = node(&html, p).value().as_element().expect("an element");
        for (name, value) in [
            ("style", "text-align: center"),
            ("class", "a"),
            ("title", "t"),
            ("zz", "z"),
        ] {
            assert_eq!(element.attr(name), Some(value), "{name}");
        }
        // `style` is content-v1's attribute of `p`; the others follow in
        // name order.
        assert_eq!(
            serialise(&html),
            r#"<p style="text-align: center" class="a" title="t" zz="z">x</p>"#
        );
        let text = node(&html, p).first_child().expect("a text node").id();
        assert!(edit_element(&mut html, text, |_| ()).is_none());
    }

    #[test]
    fn attributes_are_removed_and_the_rest_stay_findable() {
        let mut html =
            parse(r#"<p align="center" lang="en" style="color: red" xml:lang="en">x</p>"#);
        let p = elements_named(&html, "p")[0];
        let removed = edit_element(&mut html, p, |element| {
            (
                remove_attribute(element, "lang").map(|value| value.to_string()),
                remove_attribute(element, "lang"),
                remove_attribute(element, "missing"),
            )
        })
        .expect("an element");
        assert_eq!(removed, (Some("en".to_owned()), None, None));
        let element = node(&html, p).value().as_element().expect("an element");
        assert_eq!(element.attr("align"), Some("center"));
        assert_eq!(element.attr("style"), Some("color: red"));
        assert_eq!(element.attr("xml:lang"), Some("en"), "another attribute");
        assert_eq!(
            serialise(&html),
            r#"<p style="color: red" align="center" xml:lang="en">x</p>"#
        );
        // An attribute in another namespace is not the one in no namespace.
        let mut html = parse(r#"<svg><a xlink:href="/x"></a></svg>"#);
        let a = html
            .root_element()
            .descendants()
            .find(|node| {
                node.value()
                    .as_element()
                    .is_some_and(|e| &*e.name.local == "a")
            })
            .expect("an SVG link")
            .id();
        assert_eq!(
            edit_element(&mut html, a, |element| remove_attribute(element, "href")),
            Some(None)
        );
        assert_eq!(serialise(&html), r#"<svg><a xlink:href="/x"></a></svg>"#);
    }

    #[test]
    fn an_attribute_is_put_only_when_it_changes() {
        let mut p = new_element(local_name!("p"), &[("class", "a")]);
        assert!(!put_attribute(&mut p, "class", Some("a")));
        assert!(put_attribute(&mut p, "class", Some("b")));
        assert!(put_attribute(&mut p, "id", Some("")));
        assert_eq!((p.attr("class"), p.attr("id")), (Some("b"), Some("")));
        assert!(put_attribute(&mut p, "class", None));
        assert!(!put_attribute(&mut p, "class", None));
        assert_eq!(p.attr("class"), None);
    }

    #[test]
    fn a_detached_node_goes_with_its_content() {
        let mut html = parse("<p>a</p><div>x<em>b</em></div>");
        let div = elements_named(&html, "div")[0];
        detach(&mut html, div);
        assert_eq!(serialise(&html), "<p>a</p>");
    }

    #[test]
    fn a_blank_style_holds_only_white_space_and_semicolons() {
        for blank in ["", " ", " ; ;\t\n", ";"] {
            assert!(is_blank_style(blank), "{blank:?}");
        }
        for style in ["color: red", " ;x", "/* */", "\u{a0}"] {
            assert!(!is_blank_style(style), "{style:?}");
        }
    }

    #[test]
    fn a_declaration_goes_in_front_of_the_style() {
        let prepended = |style: Option<&str>| {
            let mut html = parse("<p>x</p>");
            let p = elements_named(&html, "p")[0];
            edit_element(&mut html, p, |element| {
                if let Some(style) = style {
                    set_attribute(element, "style", style);
                }
                prepend_declaration(element, "text-align: right");
                element.attr("style").expect("a style").to_owned()
            })
            .expect("an element")
        };
        assert_eq!(prepended(None), "text-align: right");
        assert_eq!(prepended(Some("")), "text-align: right");
        assert_eq!(prepended(Some(" ;; ")), "text-align: right");
        assert_eq!(
            prepended(Some("\n color: red")),
            "text-align: right; color: red"
        );
        // An unclosed comment or bracket would swallow an appended
        // declaration; whatever the old value leaves open stays at the end.
        assert_eq!(
            prepended(Some("color: red; /* x")),
            "text-align: right; color: red; /* x"
        );
        assert_eq!(
            prepended(Some("color: red; background: url(")),
            "text-align: right; color: red; background: url("
        );
    }

    #[test]
    fn a_renamed_element_keeps_its_attributes_and_children() {
        let mut html = parse(r#"<h5 style="text-align: center" id="a">Cím <em>dőlt</em></h5>"#);
        let h5 = elements_named(&html, "h5")[0];
        edit_element(&mut html, h5, |element| rename(element, local_name!("h4")));
        assert_eq!(html_name(node(&html, h5)), Some("h4"));
        assert_eq!(
            serialise(&html),
            r#"<h4 style="text-align: center" id="a">Cím <em>dőlt</em></h4>"#
        );
        assert_eq!(elements_named(&html, "h5").len(), 0, "no h5 is left");
    }

    #[test]
    fn content_v1_attributes_are_written_in_their_canonical_order() {
        let image = r#"<img src="/storage/uploads/a.jpg" alt="Kép" width="350" height="495" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 350px">"#;
        assert_eq!(round_trip(image), image);
        let link =
            r#"<a href="https://example.org/" target="_blank" rel="noopener noreferrer">l</a>"#;
        assert_eq!(round_trip(link), link);
        // Outside content-v1 the tree's order, which is by name.
        assert_eq!(
            round_trip(r#"<font size="2" color="red" face="x">a</font>"#),
            r#"<font color="red" face="x" size="2">a</font>"#
        );
        // An SVG `a` is not the content-v1 `a`.
        assert_eq!(
            round_trip(r#"<svg><a target="t" href="h"></a></svg>"#),
            r#"<svg><a href="h" target="t"></a></svg>"#
        );
    }

    /// Text with the references and characters that N0 and N8 change.
    fn arb_text() -> impl Strategy<Value = String> {
        let pieces = prop::sample::select(
            &[
                "a",
                "Á",
                "ő",
                " ",
                "\n",
                "\r\n",
                "&eacute;",
                "&Ouml;",
                "&#337;",
                "&#x171;",
                "&ndash;",
                "&bdquo;",
                "&rdquo;",
                "&hellip;",
                "&nbsp;",
                "\u{a0}",
                "&amp;",
                "&lt;",
                "&gt;",
                "&quot;",
                "&#39;",
                "\"",
                "'",
                "&",
                "&copy",
                "&unknown;",
            ][..],
        );
        prop::collection::vec(pieces, 0..12).prop_map(|pieces| pieces.concat())
    }

    /// Elements without raw text, so every text is escaped when written.
    fn arb_body() -> impl Strategy<Value = String> {
        let tags = prop::sample::select(
            &[
                "p", "P", "h2", "strong", "a", "span", "td", "center", "div", "li",
            ][..],
        );
        prop::collection::vec((tags, arb_text(), arb_text(), any::<bool>()), 0..8).prop_map(
            |parts| {
                parts
                    .into_iter()
                    .map(|(tag, attribute, text, close)| -> String {
                        let end = if close {
                            format!("</{tag}>")
                        } else {
                            String::new()
                        };
                        format!(
                            r#"<{tag} title="{}">{text}{end}"#,
                            attribute.replace('"', "&quot;")
                        )
                    })
                    .collect::<Vec<_>>()
                    .concat()
            },
        )
    }

    /// Whether every `&` in `html` starts one of the five references N8
    /// writes.
    fn only_five_references(html: &str) -> bool {
        html.match_indices('&').all(|(at, _)| {
            ["&amp;", "&lt;", "&gt;", "&nbsp;", "&quot;"]
                .iter()
                .any(|reference| html[at..].starts_with(reference))
        })
    }

    proptest! {
        // N8: no character reference other than the five survives, and N0
        // leaves no carriage return. (A round trip need not settle at once:
        // `<h2><a><h2>` nests a heading in a heading, which the next parse
        // closes. The normaliser's fixed-point loop handles that.)
        #[test]
        fn a_round_trip_leaves_only_five_references(body in arb_body()) {
            let once = round_trip(&body);
            prop_assert!(only_five_references(&once), "{:?}", once);
            prop_assert!(!once.contains('\r'), "{:?}", once);
            let twice = round_trip(&once);
            prop_assert!(only_five_references(&twice), "{:?}", twice);
        }

        #[test]
        fn white_space_is_ascii_white_space(text in any::<String>()) {
            prop_assert_eq!(
                is_white_space(&text),
                text.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}'))
            );
        }

        // Unwrapping keeps every node, in order: the text is unchanged.
        #[test]
        fn unwrapping_keeps_the_text(words in prop::collection::vec("[a-zé]{1,4}", 0..6)) {
            let inner = tagged("em", &words);
            let body = format!("<div>x<span>{inner}</span>y</div>");
            let mut html = parse(&body);
            let span = elements_named(&html, "span")[0];
            unwrap(&mut html, span);
            prop_assert_eq!(serialise(&html), format!("<div>x{inner}y</div>"));
        }

        // A run of any length moves into the wrapper in order.
        #[test]
        fn wrapping_keeps_the_run_in_order(words in prop::collection::vec("[a-zé]{1,4}", 1..6), take in 1usize..6) {
            let inner = tagged("b", &words);
            let mut html = parse(&format!("<div>{inner}</div>"));
            let div = elements_named(&html, "div")[0];
            let all = children(&html, div);
            let take = take.min(all.len());
            wrap(&mut html, &all[..take], new_element(local_name!("p"), &[]));
            let (wrapped, rest) = words.split_at(take);
            let wrapped = tagged("b", wrapped);
            let rest = tagged("b", rest);
            prop_assert_eq!(serialise(&html), format!("<div><p>{wrapped}</p>{rest}</div>"));
        }

        // Every attribute stays findable, whatever is set and in which order.
        #[test]
        fn set_attributes_read_back(
            existing in prop::collection::btree_set("[a-z]{1,3}", 0..5),
            set in prop::collection::vec(("[a-z]{1,3}", any::<String>()), 0..5),
        ) {
            let mut attributes = String::new();
            for name in &existing {
                let _ = write!(attributes, r#" {name}="old""#);
            }
            let mut html = parse(&format!("<span{attributes}>a</span>"));
            let span = elements_named(&html, "span")[0];
            let mut expected: std::collections::BTreeMap<String, String> =
                existing.iter().map(|name| (name.clone(), "old".to_owned())).collect();
            for (name, value) in &set {
                edit_element(&mut html, span, |element| set_attribute(element, name, value));
                expected.insert(name.clone(), value.clone());
            }
            let element = node(&html, span).value().as_element().expect("an element");
            prop_assert_eq!(element.attrs.len(), expected.len());
            for (name, value) in &expected {
                prop_assert_eq!(element.attr(name), Some(value.as_str()), "{}", name);
            }
        }

        // Removing attributes, in any order, leaves every other one
        // findable and returns the value of each removed one once.
        #[test]
        fn removed_attributes_are_gone_and_the_rest_read_back(
            existing in prop::collection::btree_set("[a-z]{1,3}", 0..6),
            removed in prop::collection::vec("[a-z]{1,3}", 0..6),
        ) {
            let mut attributes = String::new();
            for name in &existing {
                let _ = write!(attributes, r#" {name}="v-{name}""#);
            }
            let mut html = parse(&format!("<span{attributes}>a</span>"));
            let span = elements_named(&html, "span")[0];
            let mut left = existing.clone();
            for name in &removed {
                let value = edit_element(&mut html, span, |element| remove_attribute(element, name))
                    .expect("an element");
                prop_assert_eq!(value.map(|value| value.to_string()), left.take(name).map(|name| format!("v-{name}")));
            }
            let element = node(&html, span).value().as_element().expect("an element");
            prop_assert_eq!(element.attrs.len(), left.len());
            for name in &left {
                let expected = format!("v-{name}");
                prop_assert_eq!(element.attr(name), Some(expected.as_str()));
            }
        }

        // The declaration put in front reads back first, followed by the
        // declarations the old style held.
        #[test]
        fn a_prepended_declaration_reads_first(style in proptest::option::of("[a-z: ;/*()-]{0,40}")) {
            use crate::domain::rich_text::css::declarations::read;
            let mut html = parse("<p>x</p>");
            let p = elements_named(&html, "p")[0];
            let written = edit_element(&mut html, p, |element| {
                if let Some(style) = &style {
                    set_attribute(element, "style", style);
                }
                prepend_declaration(element, "text-align: left");
                element.attr("style").expect("a style").to_owned()
            })
            .expect("an element");
            let after = read(&written);
            let before = read(style.as_deref().unwrap_or(""));
            prop_assert_eq!(after.read.first().map(|d| d.name.as_str()), Some("text-align"), "{:?}", written);
            prop_assert_eq!(&after.read[1..], &before.read[..], "{:?}", written);
            prop_assert_eq!(after.unreadable, before.unreadable, "{:?}", written);
        }

        // The blank test is exactly "nothing but ASCII white space and `;`".
        #[test]
        fn blank_styles_are_white_space_and_semicolons(style in any::<String>()) {
            prop_assert_eq!(
                is_blank_style(&style),
                style.chars().all(|c| c.is_ascii_whitespace() || c == ';')
            );
        }

        // The declaration always comes first, and the old value follows it
        // unchanged but for its leading white space; a blank value is
        // replaced.
        #[test]
        fn a_prepended_declaration_leads_and_keeps_the_old_value(style in proptest::option::of(any::<String>())) {
            let mut html = parse("<span>x</span>");
            let span = elements_named(&html, "span")[0];
            let written = edit_element(&mut html, span, |element| {
                if let Some(style) = &style {
                    set_attribute(element, "style", style);
                }
                prepend_declaration(element, "color: #000000");
                element.attr("style").map(str::to_owned)
            })
            .expect("an element")
            .expect("a style");
            match style.as_deref().filter(|style| !is_blank_style(style)) {
                None => prop_assert_eq!(written, "color: #000000"),
                Some(old) => prop_assert_eq!(
                    written,
                    format!("color: #000000; {}", old.trim_start_matches(|c: char| c.is_ascii_whitespace()))
                ),
            }
        }
    }
}
