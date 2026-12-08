//! The walks over a parsed body that the sanitiser and the import
//! normaliser share, each of which counts the nodes it visits.
//!
//! Both must take time in proportion to the body. The cost tests
//! (`src/domain/normalise/cost.rs`) check that without a clock, which
//! `src/domain/` may not read (ADR 0008): they count visits. A *visit* is
//! one node that a walk or a single step comes to, that is fetched by its
//! id or that is moved to another parent, and one for every node that a
//! parse makes.
//!
//! So the sanitiser's code walks a tree only through the functions here, and
//! the normaliser's rules only through its `dom.rs`, which passes these on
//! and counts what it does itself. The lint
//! `tests/architecture/tree_walks.rs` checks both. Outside the unit tests,
//! [`visit`] does nothing.

use ego_tree::NodeRef;
use ego_tree::iter::Edge;
use scraper::{Html, Node};

#[cfg(test)]
thread_local! {
    /// The visits on this thread so far. Of the thread, so that tests that
    /// run at the same time do not count each other's.
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The visits on this thread so far.
#[cfg(test)]
pub(in crate::domain) fn visits() -> usize {
    VISITS.get()
}

/// Counts visits in the unit tests.
///
/// - `nodes`: how many nodes are visited.
#[cfg(test)]
pub(in crate::domain) fn visit(nodes: usize) {
    VISITS.set(VISITS.get() + nodes);
}

/// Does nothing: only the unit tests count visits.
#[cfg(not(test))]
pub(in crate::domain) const fn visit(_nodes: usize) {}

/// `html`, with a visit counted for every node that its parse made.
///
/// - `html`: a tree that was parsed just now.
pub(super) fn parsed(html: Html) -> Html {
    visit(html.tree.nodes().len());
    html
}

/// The nodes of a walk, each counted when the walk comes to it.
///
/// - `nodes`: one of ego-tree's iterators.
fn visited<I: Iterator>(nodes: I) -> impl Iterator<Item = I::Item> {
    nodes.inspect(|_| visit(1))
}

/// The parent of `node`; `None` for the tree's root.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn parent(node: NodeRef<'_, Node>) -> Option<NodeRef<'_, Node>> {
    visit(1);
    node.parent()
}

/// The children of `node`, in order.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn children_of(
    node: NodeRef<'_, Node>,
) -> impl DoubleEndedIterator<Item = NodeRef<'_, Node>> {
    node.children().inspect(|_| visit(1))
}

/// `node` and everything below it, in document order.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn descendants(
    node: NodeRef<'_, Node>,
) -> impl Iterator<Item = NodeRef<'_, Node>> {
    visited(node.descendants())
}

/// `node` and everything below it, each met when the walk enters it and
/// again when it leaves it.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn traverse(node: NodeRef<'_, Node>) -> impl Iterator<Item = Edge<'_, Node>> {
    visited(node.traverse())
}

/// The nodes around `node`, from its parent up to the tree's root.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn ancestors(
    node: NodeRef<'_, Node>,
) -> impl Iterator<Item = NodeRef<'_, Node>> {
    visited(node.ancestors())
}

/// The siblings before `node`, the nearest first.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn prev_siblings(
    node: NodeRef<'_, Node>,
) -> impl Iterator<Item = NodeRef<'_, Node>> {
    visited(node.prev_siblings())
}

/// The siblings after `node`, the nearest first.
///
/// - `node`: a node of a parsed body.
pub(in crate::domain) fn next_siblings(
    node: NodeRef<'_, Node>,
) -> impl Iterator<Item = NodeRef<'_, Node>> {
    visited(node.next_siblings())
}
