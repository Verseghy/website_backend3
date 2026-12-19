//! The generic tree operations of ADR 0018 §3.2: what a move does to the
//! positions of a record's siblings, and whether and how a record may move
//! under another parent, for any hierarchy whose records have an id, a
//! parent and a `position` among the live children of their parent (ADR 0018
//! §3.1). Nothing here knows about menus; the menu items are the first
//! hierarchy that uses it (`models::menu_items`, parity MENU-03), with their
//! cap of two levels as the `max_depth`.
//!
//! The positions of one parent's live children are dense, `0..n-1`, and
//! unique: a unique index over the live rows keeps them so
//! (`menu_items_live_sibling_position` for the menu). A move takes the record
//! out of its sibling list, inserts it at the requested index, clamped to
//! the list (ADR 0018 §3.3), and gives the list the positions `0..n-1` again
//! in its new order ([`plan_move`]):
//!
//! - [`sibling_order`]: the list as stored, by position, then by id, the
//!   order in which the admin reads the tree;
//! - [`insertion_index`]: the requested index clamped to the list;
//! - [`move_within`]: the list with the record taken out and inserted there;
//! - [`renumber`]: the writes that give a list its dense positions, in the
//!   two steps of ADR 0018 §3.3.
//!
//! **Why two steps.** The index is not deferrable, so PostgreSQL checks it
//! for every row as the row is written, also in the middle of one `UPDATE`:
//! two siblings that swap their positions collide, whichever is written
//! first. So every position that changes first becomes `-(position + 1)`,
//! a negative value that no sibling holds, and only then its final value,
//! which no sibling holds at that moment either: the ones that keep their
//! position already hold their final values, which are all different, and the
//! others hold negative ones. That holds in every order of the rows, which the
//! properties below check row by row. It needs the stored positions to be
//! unique and not negative; [`renumber`] refuses a list whose positions are
//! not (a defect in the stored data, which the index and the writes keep out).
//!
//! **A move to another parent** ([`plan_tree_move`]) reads the whole tree,
//! as [`Node`]s, because its rules look beyond the two lists that it
//! renumbers (ADR 0018 §3.2):
//!
//! - [`depth`]: a record's level, 1 on the top level, counted up its
//!   ancestors; "no parent" counts as 0;
//! - [`height`]: the levels of a record with everything below it, 1 for a
//!   record without children;
//! - [`descendants`]: every record below a record;
//! - [`check_new_parent`]: the new parent exists, is neither the record
//!   itself nor one of its descendants (a cycle), and keeps the record's
//!   subtree within `max_depth: Option<u8>` levels, `depth(new parent) +
//!   height(record) ≤ max_depth`; `None` is a tree of any depth.
//!
//! The plan takes the record out of its old list, which gets the positions
//! `0..m-1` again, and inserts it into its new parent's list at the index,
//! clamped, which gets `0..n-1`. The same two steps write it: the record
//! keeps its old parent in the first, so its temporary `-(position + 1)`
//! stays apart from its old siblings', and changes its parent together with
//! its final position in the second, when every new sibling whose position
//! changes holds a negative value and every other one a final value that is
//! not the record's. The properties below check that in every row order too,
//! over pairs of a parent and a position, which is what the index compares.
//! A move whose parent stays is the move among siblings above, which the
//! depth cap never refuses: it changes no level.
//!
//! The admin has the same moves in TypeScript, for the tree that it shows
//! before the server answers (`admin/src/components/tree/tree-moves.ts`); the
//! case table `tests/fixtures/menu_move_cases.json` runs in both test suites,
//! so the two cannot drift (ADR 0018 §3.4).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// One record among its siblings, as the caller read it: its id and its
/// stored position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sibling<Id> {
    /// The record's id.
    pub id: Id,
    /// Its stored position among the live children of its parent.
    pub position: i32,
}

/// One sibling whose position a move changes, with the two values that the
/// two steps write (the module documentation says why).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositionChange<Id> {
    /// The record's id.
    pub id: Id,
    /// Its stored position.
    pub from: i32,
    /// The value of the first step, `-(from + 1)`: negative, and different
    /// for every stored position.
    pub temporary: i32,
    /// The value of the second step, its final position.
    pub to: i32,
}

/// What a move does to a sibling list ([`plan_move`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovePlan<Id> {
    /// The ids in their new order: the record's final position is its index
    /// here, and so is every sibling's.
    pub order: Vec<Id>,
    /// The siblings whose position changes, in the new order; empty when the
    /// move leaves every position as stored.
    pub changes: Vec<PositionChange<Id>>,
}

/// Why a move could not be planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    /// The record to move is not among the siblings.
    #[error("the record to move is not among the siblings")]
    NotASibling,
    /// Two siblings have the same id.
    #[error("two siblings have the same id")]
    RepeatedId,
    /// The new order does not hold each sibling exactly once.
    #[error("the new order does not hold each sibling exactly once")]
    OrderMismatch,
    /// A stored position is negative, so `-(position + 1)` could be a value
    /// that a sibling holds.
    #[error("a sibling's stored position, {position}, is negative")]
    NegativePosition {
        /// The first such position, in the siblings' order.
        position: i32,
    },
    /// Two siblings have the same stored position, so their first steps
    /// would write the same value.
    #[error("two siblings have the stored position {position}")]
    RepeatedPosition {
        /// The position.
        position: i32,
    },
}

/// The ids of `siblings` in their stored order: by position, then by id, as
/// the admin reads a tree (`models::menu_items::Model::live_tree`), so the
/// order is total even for positions that are not unique.
///
/// - `siblings`: the live children of one parent, in any order.
#[must_use]
pub fn sibling_order<Id: Copy + Ord>(siblings: &[Sibling<Id>]) -> Vec<Id> {
    let mut sorted = siblings.to_vec();
    sorted.sort_by_key(|sibling| (sibling.position, sibling.id));
    sorted.into_iter().map(|sibling| sibling.id).collect()
}

/// Where a record goes among the siblings that are left once it is taken
/// out: `index` clamped to the list (ADR 0018 §3.3), so `0` or less puts it
/// first and `others` or more puts it last.
///
/// - `index`: the index that the request asked for, any integer.
/// - `others`: how many siblings are left without the record.
#[must_use]
pub fn insertion_index(index: i64, others: usize) -> usize {
    if index <= 0 {
        return 0;
    }
    // An index beyond what `usize` holds (on a 32-bit target) is beyond the
    // list too.
    usize::try_from(index).map_or(others, |index| index.min(others))
}

/// The sibling order after a move: `item` taken out of `order` and inserted
/// at `index`, clamped ([`insertion_index`]).
///
/// - `order`: the siblings' ids in their order, `item` among them.
/// - `item`: the id of the record to move.
/// - `index`: the index that the request asked for.
///
/// `None` when `item` is not in `order`. Every other id keeps its place
/// relative to the others.
#[must_use]
pub fn move_within<Id: Copy + Eq>(order: &[Id], item: Id, index: i64) -> Option<Vec<Id>> {
    let from = order.iter().position(|id| *id == item)?;
    let mut moved = order.to_vec();
    moved.remove(from);
    let to = insertion_index(index, moved.len());
    moved.insert(to, item);
    Some(moved)
}

/// The writes that give `order` the dense positions `0..n-1`: one
/// [`PositionChange`] for each sibling whose stored position differs from
/// its index in `order`, with the values of the two steps.
///
/// - `siblings`: the live children of one parent with their stored
///   positions, in any order.
/// - `order`: the same ids in their new order.
///
/// A list with gaps in its positions is made dense as well, so no move
/// leaves a gap behind.
///
/// # Errors
///
/// [`MoveError::RepeatedId`] when two siblings have the same id,
/// [`MoveError::OrderMismatch`] when `order` does not hold each sibling
/// exactly once, then [`MoveError::NegativePosition`] and
/// [`MoveError::RepeatedPosition`] when the stored positions cannot be
/// written in two steps (the module documentation says why).
pub fn renumber<Id: Copy + Ord>(
    siblings: &[Sibling<Id>],
    order: &[Id],
) -> Result<Vec<PositionChange<Id>>, MoveError> {
    let stored: BTreeMap<Id, i32> = siblings
        .iter()
        .map(|sibling| (sibling.id, sibling.position))
        .collect();
    if stored.len() != siblings.len() {
        return Err(MoveError::RepeatedId);
    }
    let ordered: BTreeSet<Id> = order.iter().copied().collect();
    if ordered.len() != order.len() || !ordered.iter().eq(stored.keys()) {
        return Err(MoveError::OrderMismatch);
    }
    let mut positions = BTreeSet::new();
    for sibling in siblings {
        if sibling.position < 0 {
            return Err(MoveError::NegativePosition {
                position: sibling.position,
            });
        }
        if !positions.insert(sibling.position) {
            return Err(MoveError::RepeatedPosition {
                position: sibling.position,
            });
        }
    }
    let mut changes = Vec::new();
    for (index, id) in order.iter().enumerate() {
        // The positions are unique and not negative, so there are at most
        // 2^31 siblings and every index fits.
        let to = i32::try_from(index).unwrap_or(i32::MAX);
        let from = stored.get(id).copied().unwrap_or(to);
        if from != to {
            changes.push(PositionChange {
                id: *id,
                from,
                // `-(from + 1)` without the overflow of `from + 1` at
                // `i32::MAX`: `from` is not negative.
                temporary: -1 - from,
                to,
            });
        }
    }
    Ok(changes)
}

/// Plans the move of `item` among its siblings (ADR 0018 §3.3): taken out
/// of its list, inserted at `index`, clamped, and the list renumbered
/// `0..n-1`.
///
/// - `siblings`: the live children of the record's parent, the record among
///   them, with their stored positions, in any order.
/// - `item`: the id of the record to move.
/// - `index`: the index that the request asked for, any integer.
///
/// A move to the place that the record has already leaves `changes` empty
/// unless the stored positions had a gap.
///
/// # Errors
///
/// [`MoveError::NotASibling`] when `item` is not among `siblings`, then the
/// errors of [`renumber`].
pub fn plan_move<Id: Copy + Ord>(
    siblings: &[Sibling<Id>],
    item: Id,
    index: i64,
) -> Result<MovePlan<Id>, MoveError> {
    let order = move_within(&sibling_order(siblings), item, index).ok_or(MoveError::NotASibling)?;
    let changes = renumber(siblings, &order)?;
    Ok(MovePlan { order, changes })
}

/// One record of a tree, as the caller read it: its id, its parent and its
/// stored position among its parent's children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node<Id> {
    /// The record's id.
    pub id: Id,
    /// Its parent's id, `None` on the top level.
    pub parent: Option<Id>,
    /// Its stored position among the live children of its parent.
    pub position: i32,
}

/// Why a move in a tree was refused ([`check_new_parent`],
/// [`plan_tree_move`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TreeMoveError {
    /// The record to move is not among the nodes.
    #[error("the record to move is not in the tree")]
    NotFound,
    /// The new parent is not among the nodes: no record has the id, or the
    /// caller left it out, as a record in the trash.
    #[error("the new parent is not in the tree")]
    UnknownParent,
    /// The new parent is the record itself or one of its descendants: the
    /// record would hang under itself.
    #[error("the new parent is the record itself or one of its descendants")]
    Cycle,
    /// Under the new parent, the record or one of its descendants would be
    /// deeper than the cap: `depth(new parent) + height(record) > max_depth`.
    #[error("the record and its descendants would be deeper than the tree allows")]
    MaxDepth,
    /// The new parent's ancestors do not lead to the top level: one of them
    /// is not among the nodes, or they hang on a cycle. A defect in the
    /// stored rows, which the moves' checks keep out; its depth is unknown.
    #[error("the new parent's ancestors do not lead to the top level")]
    BrokenAncestry,
    /// A list's stored positions cannot be renumbered ([`renumber`]).
    #[error(transparent)]
    Positions(#[from] MoveError),
}

/// What a move in a tree does ([`plan_tree_move`]): the record's new parent,
/// the two lists in their new orders and every position that changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeMovePlan<Id> {
    /// The record's parent after the move, `None` for the top level.
    pub parent: Option<Id>,
    /// Whether the move changes the record's parent.
    pub reparented: bool,
    /// The new parent's list in its new order, the record included: each
    /// id's index is its new position.
    pub order: Vec<Id>,
    /// The old parent's list in its new order, without the record, when the
    /// parent changes; empty when it stays.
    pub left: Vec<Id>,
    /// Every record whose position changes, the old list's in its new order
    /// first, then the new list's in its new order, each with the values of
    /// the two steps. The record itself is among them whenever its parent
    /// changes, even to the position that it had: the second step writes its
    /// new parent. Empty for a move that changes nothing.
    pub changes: Vec<PositionChange<Id>>,
}

/// The parent of every record of `nodes`, by id.
///
/// - `nodes`: the tree, in any order.
fn parents_by_id<Id: Copy + Ord>(nodes: &[Node<Id>]) -> BTreeMap<Id, Option<Id>> {
    nodes.iter().map(|node| (node.id, node.parent)).collect()
}

/// The ids of the children of every record of `nodes` that has some, by the
/// parent's id, in no particular order.
///
/// - `nodes`: the tree, in any order.
fn children_by_parent<Id: Copy + Ord>(nodes: &[Node<Id>]) -> BTreeMap<Id, Vec<Id>> {
    let mut children: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for node in nodes {
        if let Some(parent) = node.parent {
            children.entry(parent).or_default().push(node.id);
        }
    }
    children
}

/// The level of record `id` in the tree (ADR 0018 §3.2): 1 on the top
/// level, one more for each ancestor.
///
/// - `nodes`: the tree, in any order.
/// - `id`: the record.
///
/// `None` when `id` is not among `nodes`, or when its ancestors do not lead
/// to the top level: one of them is not among `nodes`, or they hang on a
/// cycle. The walk up takes at most one step per node, so a cycle ends it.
#[must_use]
pub fn depth<Id: Copy + Ord>(nodes: &[Node<Id>], id: Id) -> Option<usize> {
    let parents = parents_by_id(nodes);
    let mut next = *parents.get(&id)?;
    let mut levels = 1;
    while let Some(parent) = next {
        if levels > parents.len() {
            return None;
        }
        levels += 1;
        next = *parents.get(&parent)?;
    }
    Some(levels)
}

/// Every record below record `id`: its children, their children, and so on.
///
/// - `nodes`: the tree, in any order.
/// - `id`: the record; not in the answer, also when stored rows hang it on
///   a cycle under itself.
///
/// Empty for a record without children and for an id that no node has.
#[must_use]
pub fn descendants<Id: Copy + Ord>(nodes: &[Node<Id>], id: Id) -> BTreeSet<Id> {
    let children = children_by_parent(nodes);
    let mut found = BTreeSet::new();
    let mut queue = VecDeque::from([id]);
    while let Some(next) = queue.pop_front() {
        for child in children.get(&next).into_iter().flatten() {
            // A child seen before is on a cycle of stored rows: once is
            // enough, and it ends the walk.
            if *child != id && found.insert(*child) {
                queue.push_back(*child);
            }
        }
    }
    found
}

/// The levels of record `id` with everything below it (ADR 0018 §3.2): 1
/// for a record without children, one more for each level of descendants.
///
/// - `nodes`: the tree, in any order.
/// - `id`: the record.
///
/// `None` when `id` is not among `nodes`. Each record counts once, at the
/// first level that reaches it, so rows on a cycle end the count.
#[must_use]
pub fn height<Id: Copy + Ord>(nodes: &[Node<Id>], id: Id) -> Option<usize> {
    if !nodes.iter().any(|node| node.id == id) {
        return None;
    }
    let children = children_by_parent(nodes);
    let mut seen = BTreeSet::from([id]);
    let mut level = vec![id];
    let mut levels = 0;
    while !level.is_empty() {
        levels += 1;
        level = level
            .iter()
            .flat_map(|parent| children.get(parent).into_iter().flatten())
            .copied()
            .filter(|child| seen.insert(*child))
            .collect();
    }
    Some(levels)
}

/// Checks that record `item` may hang under `parent` (ADR 0018 §3.2), in
/// this order: the record and the parent are in the tree, the parent is not
/// the record or one of its descendants, and `depth(parent) + height(item)`
/// is at most `max_depth`.
///
/// - `nodes`: the tree, in any order; only the records that may be parents,
///   the live ones of a hierarchy with a trash.
/// - `item`: the record to move.
/// - `parent`: its new parent, `None` for the top level, which is always in
///   the tree and never a cycle.
/// - `max_depth`: the most levels the tree has, `None` for any depth.
///
/// # Errors
///
/// The [`TreeMoveError`] of the first rule broken: `NotFound`,
/// `UnknownParent`, `Cycle`, then, under a cap, `BrokenAncestry` when the
/// parent's depth cannot be counted and `MaxDepth`.
pub fn check_new_parent<Id: Copy + Ord>(
    nodes: &[Node<Id>],
    item: Id,
    parent: Option<Id>,
    max_depth: Option<u8>,
) -> Result<(), TreeMoveError> {
    let height = height(nodes, item).ok_or(TreeMoveError::NotFound)?;
    let parent_depth = match parent {
        None => 0,
        Some(parent) => {
            if !nodes.iter().any(|node| node.id == parent) {
                return Err(TreeMoveError::UnknownParent);
            }
            if parent == item || descendants(nodes, item).contains(&parent) {
                return Err(TreeMoveError::Cycle);
            }
            if max_depth.is_none() {
                return Ok(());
            }
            depth(nodes, parent).ok_or(TreeMoveError::BrokenAncestry)?
        }
    };
    match max_depth {
        Some(cap) if parent_depth.saturating_add(height) > usize::from(cap) => {
            Err(TreeMoveError::MaxDepth)
        }
        Some(_) | None => Ok(()),
    }
}

/// The live children of `parent` in `nodes`, as siblings.
///
/// - `nodes`: the tree, in any order.
/// - `parent`: the parent, `None` for the top level.
fn list_of<Id: Copy + Ord>(nodes: &[Node<Id>], parent: Option<Id>) -> Vec<Sibling<Id>> {
    nodes
        .iter()
        .filter(|node| node.parent == parent)
        .map(|node| Sibling {
            id: node.id,
            position: node.position,
        })
        .collect()
}

/// Checks that `siblings` have stored positions that the two steps can
/// write: not negative, and each once ([`MoveError`] says why).
///
/// - `siblings`: one list, in any order.
fn check_positions<Id: Copy + Ord>(siblings: &[Sibling<Id>]) -> Result<(), MoveError> {
    let mut positions = BTreeSet::new();
    for sibling in siblings {
        if sibling.position < 0 {
            return Err(MoveError::NegativePosition {
                position: sibling.position,
            });
        }
        if !positions.insert(sibling.position) {
            return Err(MoveError::RepeatedPosition {
                position: sibling.position,
            });
        }
    }
    Ok(())
}

/// The change of a record from its stored position `from` to `to`, with
/// the first step's value.
///
/// - `id`: the record.
/// - `from`: its stored position, not negative ([`check_positions`]).
/// - `to`: its final position.
const fn change<Id>(id: Id, from: i32, to: i32) -> PositionChange<Id> {
    PositionChange {
        id,
        from,
        // `-(from + 1)` without the overflow of `from + 1` at `i32::MAX`.
        temporary: -1 - from,
        to,
    }
}

/// Plans the move of record `item` to index `index` among the children of
/// `parent` (ADR 0018 §3.3): within its own list when the parent stays
/// ([`plan_move`]), and otherwise out of its old list, which is renumbered
/// `0..m-1`, into the new one at the index, clamped, which is renumbered
/// `0..n-1` (the module documentation says how the two steps write it).
///
/// - `nodes`: the tree, in any order: every live record, so that the cycle
///   and the depth are checked on the whole of it.
/// - `item`: the record to move.
/// - `parent`: its new parent, `None` for the top level.
/// - `index`: where it goes among its new siblings, any integer, clamped.
/// - `max_depth`: the most levels the tree has, `None` for any depth.
///
/// A move whose parent stays changes no level, so the cap is not asked: a
/// stored tree deeper than the cap can still be reordered.
///
/// # Errors
///
/// The errors of [`check_new_parent`] for a new parent, and
/// [`TreeMoveError::Positions`] when a list's stored positions cannot be
/// written in two steps.
pub fn plan_tree_move<Id: Copy + Ord>(
    nodes: &[Node<Id>],
    item: Id,
    parent: Option<Id>,
    index: i64,
    max_depth: Option<u8>,
) -> Result<TreeMovePlan<Id>, TreeMoveError> {
    let record = nodes
        .iter()
        .find(|node| node.id == item)
        .copied()
        .ok_or(TreeMoveError::NotFound)?;
    if record.parent == parent {
        let plan = plan_move(&list_of(nodes, parent), item, index)?;
        return Ok(TreeMovePlan {
            parent,
            reparented: false,
            order: plan.order,
            left: Vec::new(),
            changes: plan.changes,
        });
    }
    check_new_parent(nodes, item, parent, max_depth)?;
    let old_list = list_of(nodes, record.parent);
    check_positions(&old_list)?;
    let new_list = list_of(nodes, parent);
    check_positions(&new_list)?;
    let left: Vec<Id> = sibling_order(&old_list)
        .into_iter()
        .filter(|id| *id != item)
        .collect();
    let mut order = sibling_order(&new_list);
    order.insert(insertion_index(index, order.len()), item);
    let stored: BTreeMap<Id, i32> = old_list
        .iter()
        .chain(&new_list)
        .filter(|sibling| sibling.id != item)
        .map(|sibling| (sibling.id, sibling.position))
        .collect();
    let mut changes = Vec::new();
    for list in [&left, &order] {
        for (to, id) in list.iter().enumerate() {
            // The positions are unique and not negative, so a list has at
            // most 2^31 members and every index fits.
            let to = i32::try_from(to).unwrap_or(i32::MAX);
            if *id == item {
                changes.push(change(item, record.position, to));
            } else if let Some(&from) = stored.get(id)
                && from != to
            {
                changes.push(change(*id, from, to));
            }
        }
    }
    Ok(TreeMovePlan {
        parent,
        reparented: true,
        order,
        left,
        changes,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;

    /// Siblings with the given ids and positions.
    fn siblings(rows: &[(i64, i32)]) -> Vec<Sibling<i64>> {
        rows.iter()
            .map(|&(id, position)| Sibling { id, position })
            .collect()
    }

    /// A change of `id` from `from` to `to`.
    fn change(id: i64, from: i32, to: i32) -> PositionChange<i64> {
        PositionChange {
            id,
            from,
            temporary: -(from + 1),
            to,
        }
    }

    /// Three siblings, A (10) at 0, B (20) at 1 and C (30) at 2, given out of
    /// order.
    fn abc() -> Vec<Sibling<i64>> {
        siblings(&[(30, 2), (10, 0), (20, 1)])
    }

    #[test]
    fn the_stored_order_is_by_position_then_by_id() {
        assert_eq!(sibling_order(&abc()), [10, 20, 30]);
        assert_eq!(
            sibling_order(&siblings(&[(5, 1), (3, 1), (9, 0)])),
            [9, 3, 5]
        );
        assert_eq!(sibling_order::<i64>(&[]), Vec::<i64>::new());
    }

    #[test]
    fn the_index_is_clamped_to_the_list() {
        assert_eq!(insertion_index(0, 2), 0);
        assert_eq!(insertion_index(1, 2), 1);
        assert_eq!(insertion_index(2, 2), 2);
        assert_eq!(insertion_index(3, 2), 2);
        assert_eq!(insertion_index(-1, 2), 0);
        assert_eq!(insertion_index(i64::MIN, 2), 0);
        assert_eq!(insertion_index(i64::MAX, 2), 2);
        assert_eq!(insertion_index(5, 0), 0);
    }

    #[test]
    fn a_move_takes_the_record_out_and_inserts_it_at_the_index() {
        let order = [10, 20, 30];
        assert_eq!(move_within(&order, 20, 0), Some(vec![20, 10, 30]));
        assert_eq!(move_within(&order, 20, 2), Some(vec![10, 30, 20]));
        assert_eq!(move_within(&order, 10, 1), Some(vec![20, 10, 30]));
        assert_eq!(move_within(&order, 30, 1), Some(vec![10, 30, 20]));
        assert_eq!(move_within(&order, 20, 1), Some(vec![10, 20, 30]));
        // Clamped at both ends.
        assert_eq!(move_within(&order, 20, -4), Some(vec![20, 10, 30]));
        assert_eq!(move_within(&order, 20, 99), Some(vec![10, 30, 20]));
        assert_eq!(move_within(&[7], 7, 3), Some(vec![7]));
        assert_eq!(move_within(&order, 40, 0), None);
    }

    #[test]
    fn up_and_down_by_one_change_two_positions() {
        // „Fel” on B: B to index 0.
        assert_eq!(
            plan_move(&abc(), 20, 0),
            Ok(MovePlan {
                order: vec![20, 10, 30],
                changes: vec![change(20, 1, 0), change(10, 0, 1)],
            })
        );
        // „Le” on B: B to index 2.
        assert_eq!(
            plan_move(&abc(), 20, 2),
            Ok(MovePlan {
                order: vec![10, 30, 20],
                changes: vec![change(30, 2, 1), change(20, 1, 2)],
            })
        );
    }

    #[test]
    fn a_move_over_several_places_shifts_the_ones_between() {
        assert_eq!(
            plan_move(&abc(), 30, 0),
            Ok(MovePlan {
                order: vec![30, 10, 20],
                changes: vec![change(30, 2, 0), change(10, 0, 1), change(20, 1, 2)],
            })
        );
    }

    #[test]
    fn a_move_to_its_own_place_changes_nothing() {
        for (id, index) in [(10, 0), (20, 1), (30, 2), (10, -1), (30, 7)] {
            assert_eq!(
                plan_move(&abc(), id, index).map(|plan| plan.changes),
                Ok(vec![]),
                "{id} to {index}"
            );
        }
    }

    #[test]
    fn a_gap_in_the_stored_positions_is_closed() {
        let gapped = siblings(&[(10, 0), (20, 4), (30, 9)]);
        assert_eq!(
            plan_move(&gapped, 10, 0),
            Ok(MovePlan {
                order: vec![10, 20, 30],
                changes: vec![change(20, 4, 1), change(30, 9, 2)],
            })
        );
    }

    #[test]
    fn a_record_outside_the_list_is_refused() {
        assert_eq!(plan_move(&abc(), 40, 0), Err(MoveError::NotASibling));
        assert_eq!(plan_move::<i64>(&[], 40, 0), Err(MoveError::NotASibling));
    }

    #[test]
    fn stored_positions_that_two_steps_cannot_write_are_refused() {
        assert_eq!(
            plan_move(&siblings(&[(10, 0), (20, -1)]), 10, 1),
            Err(MoveError::NegativePosition { position: -1 })
        );
        assert_eq!(
            plan_move(&siblings(&[(10, 2), (20, 2), (30, 0)]), 30, 2),
            Err(MoveError::RepeatedPosition { position: 2 })
        );
        assert_eq!(
            plan_move(&siblings(&[(10, 0), (10, 1)]), 10, 1),
            Err(MoveError::RepeatedId)
        );
    }

    #[test]
    fn renumbering_needs_each_sibling_exactly_once() {
        let stored = abc();
        assert_eq!(renumber(&stored, &[10, 20]), Err(MoveError::OrderMismatch));
        assert_eq!(
            renumber(&stored, &[10, 20, 30, 30]),
            Err(MoveError::OrderMismatch)
        );
        assert_eq!(
            renumber(&stored, &[10, 20, 40]),
            Err(MoveError::OrderMismatch)
        );
        assert_eq!(renumber(&stored, &[30, 20, 10]).map(|c| c.len()), Ok(2));
    }

    #[test]
    fn the_highest_position_has_a_temporary_without_overflow() {
        let stored = siblings(&[(10, i32::MAX)]);
        assert_eq!(
            renumber(&stored, &[10]),
            Ok(vec![PositionChange {
                id: 10,
                from: i32::MAX,
                temporary: i32::MIN,
                to: 0,
            }])
        );
    }

    #[test]
    fn the_errors_say_what_is_wrong() {
        assert_eq!(
            MoveError::NegativePosition { position: -3 }.to_string(),
            "a sibling's stored position, -3, is negative"
        );
        assert_eq!(
            MoveError::RepeatedPosition { position: 4 }.to_string(),
            "two siblings have the stored position 4"
        );
    }

    /// Nodes with the given ids, parents and positions.
    fn nodes(rows: &[(i64, Option<i64>, i32)]) -> Vec<Node<i64>> {
        rows.iter()
            .map(|&(id, parent, position)| Node {
                id,
                parent,
                position,
            })
            .collect()
    }

    /// A menu of three levels, given out of order: 1 (with 2, which has 3,
    /// and 4) and 5 on the top level, and 6 under 5.
    fn three_levels() -> Vec<Node<i64>> {
        nodes(&[
            (3, Some(2), 0),
            (1, None, 0),
            (6, Some(5), 0),
            (2, Some(1), 0),
            (5, None, 1),
            (4, Some(1), 1),
        ])
    }

    #[test]
    fn depth_counts_the_levels_up_to_the_top() {
        let tree = three_levels();
        assert_eq!(depth(&tree, 1), Some(1));
        assert_eq!(depth(&tree, 2), Some(2));
        assert_eq!(depth(&tree, 3), Some(3));
        assert_eq!(depth(&tree, 6), Some(2));
        assert_eq!(depth(&tree, 99), None);
        // An ancestor that is not in the tree, and a cycle of stored rows.
        let broken = nodes(&[
            (1, Some(77), 0),
            (2, Some(1), 0),
            (3, Some(4), 0),
            (4, Some(3), 0),
        ]);
        assert_eq!(depth(&broken, 2), None);
        assert_eq!(depth(&broken, 3), None);
        assert_eq!(depth(&nodes(&[(1, Some(1), 0)]), 1), None);
    }

    #[test]
    fn descendants_and_height_count_everything_below_a_record() {
        let tree = three_levels();
        assert_eq!(descendants(&tree, 1), BTreeSet::from([2, 3, 4]));
        assert_eq!(descendants(&tree, 2), BTreeSet::from([3]));
        assert_eq!(descendants(&tree, 3), BTreeSet::new());
        assert_eq!(descendants(&tree, 99), BTreeSet::new());
        assert_eq!(height(&tree, 1), Some(3));
        assert_eq!(height(&tree, 2), Some(2));
        assert_eq!(height(&tree, 3), Some(1));
        assert_eq!(height(&tree, 5), Some(2));
        assert_eq!(height(&tree, 99), None);
        // Stored rows on a cycle are counted once and end the walk.
        let cycle = nodes(&[(1, Some(2), 0), (2, Some(1), 0), (3, Some(2), 1)]);
        assert_eq!(descendants(&cycle, 1), BTreeSet::from([2, 3]));
        assert_eq!(height(&cycle, 1), Some(3));
    }

    #[test]
    fn a_new_parent_is_checked_in_the_order_of_the_rules() {
        let tree = three_levels();
        let check = |item, parent, cap| check_new_parent(&tree, item, parent, cap);
        assert_eq!(check(99, None, Some(2)), Err(TreeMoveError::NotFound));
        assert_eq!(
            check(4, Some(99), Some(2)),
            Err(TreeMoveError::UnknownParent)
        );
        assert_eq!(check(1, Some(1), Some(2)), Err(TreeMoveError::Cycle));
        // Below itself: a cycle before any depth.
        assert_eq!(check(1, Some(3), Some(2)), Err(TreeMoveError::Cycle));
        assert_eq!(check(1, Some(3), None), Err(TreeMoveError::Cycle));
        // 6 under 5 is depth 2; under 2 it would be 3.
        assert_eq!(check(6, Some(2), Some(2)), Err(TreeMoveError::MaxDepth));
        assert_eq!(check(6, Some(2), Some(3)), Ok(()));
        assert_eq!(check(6, Some(4), Some(2)), Err(TreeMoveError::MaxDepth));
        assert_eq!(check(6, Some(1), Some(2)), Ok(()));
        // 5 with 6 is two levels: on the top level, and not under 1.
        assert_eq!(check(5, None, Some(2)), Ok(()));
        assert_eq!(check(5, Some(1), Some(2)), Err(TreeMoveError::MaxDepth));
        assert_eq!(check(5, Some(1), None), Ok(()));
        // A subtree deeper than the cap fits nowhere, not even on top.
        assert_eq!(check(1, None, Some(2)), Err(TreeMoveError::MaxDepth));
        assert_eq!(check(1, None, Some(3)), Ok(()));
        // A parent whose ancestors do not lead to the top level.
        let broken = nodes(&[(1, Some(77), 0), (2, Some(1), 0), (3, None, 0)]);
        assert_eq!(
            check_new_parent(&broken, 3, Some(2), Some(9)),
            Err(TreeMoveError::BrokenAncestry)
        );
        assert_eq!(check_new_parent(&broken, 3, Some(2), None), Ok(()));
    }

    #[test]
    fn a_move_to_another_parent_renumbers_both_lists() {
        // 4 leaves 1 (whose 2 stays at 0) for the top level, between 1 and
        // 5: 5 moves down by one.
        assert_eq!(
            plan_tree_move(&three_levels(), 4, None, 1, Some(3)),
            Ok(TreeMovePlan {
                parent: None,
                reparented: true,
                order: vec![1, 4, 5],
                left: vec![2],
                changes: vec![change(4, 1, 1), change(5, 1, 2)],
            })
        );
        // 2 (with 3) goes first under 5: 4 closes its place, 6 makes room.
        assert_eq!(
            plan_tree_move(&three_levels(), 2, Some(5), 0, Some(3)),
            Ok(TreeMovePlan {
                parent: Some(5),
                reparented: true,
                order: vec![2, 6],
                left: vec![4],
                changes: vec![change(4, 1, 0), change(2, 0, 0), change(6, 0, 1)],
            })
        );
    }

    #[test]
    fn the_record_is_written_even_at_the_position_that_it_had() {
        // 6 goes from 0 under 5 to 0 under 1: its parent changes.
        let plan = plan_tree_move(&three_levels(), 6, Some(1), -5, Some(2)).expect("a move");
        assert_eq!(plan.order, [6, 2, 4]);
        assert_eq!(plan.left, Vec::<i64>::new());
        assert_eq!(
            plan.changes,
            [change(6, 0, 0), change(2, 0, 1), change(4, 1, 2)]
        );
    }

    #[test]
    fn a_move_that_keeps_the_parent_is_a_move_among_siblings() {
        let plan = plan_tree_move(&three_levels(), 4, Some(1), 0, Some(2)).expect("a move");
        assert_eq!(
            plan,
            TreeMovePlan {
                parent: Some(1),
                reparented: false,
                order: vec![4, 2],
                left: vec![],
                changes: vec![change(4, 1, 0), change(2, 0, 1)],
            }
        );
        // The cap is not asked: the stored tree is three levels deep.
        assert_eq!(
            plan_tree_move(&three_levels(), 3, Some(2), 9, Some(2)).map(|plan| plan.changes),
            Ok(vec![])
        );
        assert_eq!(
            plan_tree_move(&three_levels(), 99, None, 0, None),
            Err(TreeMoveError::NotFound)
        );
    }

    #[test]
    fn stored_positions_that_two_steps_cannot_write_are_refused_in_either_list() {
        let new_list = nodes(&[(1, None, 0), (2, None, 1), (3, Some(1), -1)]);
        assert_eq!(
            plan_tree_move(&new_list, 2, Some(1), 0, None),
            Err(TreeMoveError::Positions(MoveError::NegativePosition {
                position: -1
            }))
        );
        let old_list = nodes(&[(1, None, 0), (2, Some(1), 4), (3, Some(1), 4)]);
        assert_eq!(
            plan_tree_move(&old_list, 2, None, 0, None),
            Err(TreeMoveError::Positions(MoveError::RepeatedPosition {
                position: 4
            }))
        );
    }

    #[test]
    fn the_tree_move_errors_say_what_is_wrong() {
        assert_eq!(
            TreeMoveError::Cycle.to_string(),
            "the new parent is the record itself or one of its descendants"
        );
        assert_eq!(
            TreeMoveError::Positions(MoveError::RepeatedPosition { position: 2 }).to_string(),
            "two siblings have the stored position 2"
        );
    }

    /// Siblings with unique ids and unique positions that are not negative,
    /// with gaps, the shape of every stored list.
    fn stored_siblings() -> impl Strategy<Value = Vec<Sibling<i64>>> {
        (0_usize..12).prop_flat_map(|count| {
            (
                proptest::collection::btree_set(1_i64..1_000, count),
                proptest::collection::btree_set(0_i32..40, count),
            )
                .prop_map(|(ids, positions)| {
                    ids.into_iter()
                        .zip(positions)
                        .map(|(id, position)| Sibling { id, position })
                        .collect::<Vec<_>>()
                })
                .prop_shuffle()
        })
    }

    /// Stored siblings, one of them to move, and any index.
    fn a_move() -> impl Strategy<Value = (Vec<Sibling<i64>>, i64, i64)> {
        stored_siblings()
            .prop_filter("a list with a record to move", |list| !list.is_empty())
            .prop_flat_map(|list| {
                let ids: Vec<i64> = list.iter().map(|sibling| sibling.id).collect();
                (
                    Just(list),
                    proptest::sample::select(ids),
                    prop_oneof![-3_i64..15, any::<i64>()],
                )
            })
    }

    proptest! {
        #[test]
        fn the_stored_order_is_sorted_by_position_then_id(list in stored_siblings()) {
            let order = sibling_order(&list);
            let positions: BTreeMap<i64, i32> =
                list.iter().map(|sibling| (sibling.id, sibling.position)).collect();
            prop_assert_eq!(order.len(), list.len());
            for pair in order.windows(2) {
                prop_assert!((positions[&pair[0]], pair[0]) < (positions[&pair[1]], pair[1]));
            }
        }

        #[test]
        fn the_insertion_index_never_leaves_the_list(index in any::<i64>(), others in 0_usize..50) {
            let at = insertion_index(index, others);
            prop_assert!(at <= others);
            if let Ok(wanted) = usize::try_from(index) {
                prop_assert_eq!(at, wanted.min(others));
            } else {
                prop_assert_eq!(at, if index < 0 { 0 } else { others });
            }
        }

        #[test]
        fn a_move_within_keeps_every_other_record_in_its_order(
            (list, item, index) in a_move(),
        ) {
            let order = sibling_order(&list);
            let moved = move_within(&order, item, index).expect("item is a sibling");
            prop_assert_eq!(moved.len(), order.len());
            prop_assert_eq!(
                moved.iter().position(|id| *id == item),
                Some(insertion_index(index, order.len() - 1))
            );
            let others = |ids: &[i64]| ids.iter().copied().filter(|id| *id != item).collect::<Vec<_>>();
            prop_assert_eq!(others(&moved), others(&order));
            prop_assert_eq!(move_within(&order, 0, index), None);
        }

        #[test]
        fn no_move_leaves_a_gap_or_a_repeated_position((list, item, index) in a_move()) {
            let plan = plan_move(&list, item, index).expect("a stored list");
            let mut positions: BTreeMap<i64, i32> =
                list.iter().map(|sibling| (sibling.id, sibling.position)).collect();
            for change in &plan.changes {
                prop_assert_eq!(positions.insert(change.id, change.to), Some(change.from));
                prop_assert_eq!(change.temporary, -(change.from + 1));
            }
            // Dense, and in the plan's order.
            for (index, id) in plan.order.iter().enumerate() {
                prop_assert_eq!(positions[id], i32::try_from(index).expect("small"));
            }
            // Only what changes is written.
            for sibling in &list {
                let written = plan.changes.iter().any(|change| change.id == sibling.id);
                prop_assert_eq!(written, positions[&sibling.id] != sibling.position);
            }
        }

        #[test]
        fn the_two_steps_never_repeat_a_position_in_any_row_order(
            ((list, item, index), seed) in (a_move(), any::<u64>()),
        ) {
            let plan = plan_move(&list, item, index).expect("a stored list");
            let mut positions: BTreeMap<i64, i32> =
                list.iter().map(|sibling| (sibling.id, sibling.position)).collect();
            // Each step writes its rows in an order of its own, as one
            // `UPDATE` may; the unique index sees every row as it is written.
            for (step, salt) in [(0, seed), (1, seed.rotate_left(17))] {
                let mut rows = plan.changes.clone();
                rows.sort_by_key(|change| change.id.unsigned_abs().wrapping_mul(salt | 1).rotate_left(7));
                for change in rows {
                    let value = if step == 0 { change.temporary } else { change.to };
                    positions.insert(change.id, value);
                    let held: BTreeSet<i32> = positions.values().copied().collect();
                    prop_assert_eq!(held.len(), positions.len(), "after {:?}", change);
                }
            }
        }
    }

    /// A tree within `cap` levels, the cap with it: unique ids in no
    /// relation to the nesting, each record under nothing or under a record
    /// made before it that has room below it, and in each list positions
    /// that are unique and not negative, with gaps, all given in any order.
    fn forest() -> impl Strategy<Value = (Vec<Node<i64>>, u8)> {
        (1_u8..5, 0_usize..14)
            .prop_flat_map(|(cap, count)| {
                (
                    Just(cap),
                    proptest::collection::btree_set(1_i64..1_000, count)
                        .prop_map(|ids| ids.into_iter().collect::<Vec<_>>())
                        .prop_shuffle(),
                    proptest::collection::vec((any::<proptest::sample::Index>(), 0_i32..3), count),
                )
            })
            .prop_map(|(cap, ids, picks)| {
                let mut tree: Vec<(Node<i64>, usize)> = Vec::new();
                let mut next: BTreeMap<Option<i64>, i32> = BTreeMap::new();
                for (id, (pick, gap)) in ids.into_iter().zip(picks) {
                    let parents: Vec<(Option<i64>, usize)> = std::iter::once((None, 0))
                        .chain(
                            tree.iter()
                                .filter(|(_, depth)| *depth < usize::from(cap))
                                .map(|(node, depth)| (Some(node.id), *depth)),
                        )
                        .collect();
                    let (parent, parent_depth) = parents[pick.index(parents.len())];
                    let position = next.entry(parent).or_insert(0);
                    *position += gap;
                    tree.push((
                        Node {
                            id,
                            parent,
                            position: *position,
                        },
                        parent_depth + 1,
                    ));
                    *position += 1;
                }
                (
                    tree.into_iter().map(|(node, _)| node).collect::<Vec<_>>(),
                    cap,
                )
            })
            .prop_flat_map(|(tree, cap)| (Just(tree).prop_shuffle(), Just(cap)))
    }

    /// A forest, a record of it to move, a new parent (the top level, a
    /// record of the tree, or an id that no record has) and any index.
    fn a_tree_move() -> impl Strategy<Value = (Vec<Node<i64>>, u8, i64, Option<i64>, i64)> {
        forest()
            .prop_filter("a tree with a record to move", |(tree, _)| !tree.is_empty())
            .prop_flat_map(|(tree, cap)| {
                let ids: Vec<i64> = tree.iter().map(|node| node.id).collect();
                (
                    Just(tree),
                    Just(cap),
                    proptest::sample::select(ids.clone()),
                    prop_oneof![
                        Just(None),
                        proptest::sample::select(ids).prop_map(Some),
                        (1_000_i64..1_010).prop_map(Some),
                    ],
                    prop_oneof![-3_i64..15, any::<i64>()],
                )
            })
    }

    /// The ancestors of `id`, from its parent up, by a walk of its own: the
    /// oracle of the properties below, on a tree without cycles.
    fn ancestors_of(tree: &[Node<i64>], id: i64) -> Vec<i64> {
        let parents: BTreeMap<i64, Option<i64>> =
            tree.iter().map(|node| (node.id, node.parent)).collect();
        let mut way = Vec::new();
        let mut next = parents.get(&id).copied().flatten();
        while let Some(parent) = next {
            way.push(parent);
            next = parents.get(&parent).copied().flatten();
        }
        way
    }

    proptest! {
        #[test]
        fn depth_height_and_descendants_agree_with_the_ancestors((tree, cap) in forest()) {
            for node in &tree {
                let ancestors = ancestors_of(&tree, node.id);
                prop_assert_eq!(depth(&tree, node.id), Some(ancestors.len() + 1));
                prop_assert!(ancestors.len() < usize::from(cap));
                let below: BTreeSet<i64> = tree
                    .iter()
                    .filter(|other| ancestors_of(&tree, other.id).contains(&node.id))
                    .map(|other| other.id)
                    .collect();
                prop_assert_eq!(descendants(&tree, node.id), below.clone());
                let deepest = below
                    .iter()
                    .map(|id| ancestors_of(&tree, *id).len() - ancestors.len())
                    .max()
                    .unwrap_or(0);
                prop_assert_eq!(height(&tree, node.id), Some(deepest + 1));
            }
        }

        #[test]
        fn no_move_yields_a_cycle_or_a_depth_over_the_cap(
            (tree, cap, item, parent, index) in a_tree_move(),
        ) {
            let record = *tree.iter().find(|node| node.id == item).expect("a record");
            // The refusal that the rules of ADR 0018 §3.2 give, from the
            // ancestors alone.
            let expected = if record.parent == parent {
                None
            } else if let Some(parent) = parent {
                if !tree.iter().any(|node| node.id == parent) {
                    Some(TreeMoveError::UnknownParent)
                } else if parent == item || ancestors_of(&tree, parent).contains(&item) {
                    Some(TreeMoveError::Cycle)
                } else {
                    let levels = tree
                        .iter()
                        .filter(|node| node.id == item || ancestors_of(&tree, node.id).contains(&item))
                        .map(|node| ancestors_of(&tree, node.id).len() + 1)
                        .max()
                        .expect("the record")
                        - ancestors_of(&tree, item).len();
                    (ancestors_of(&tree, parent).len() + 1 + levels > usize::from(cap))
                        .then_some(TreeMoveError::MaxDepth)
                }
            } else {
                None
            };
            let plan = match plan_tree_move(&tree, item, parent, index, Some(cap)) {
                Ok(plan) => plan,
                Err(error) => {
                    prop_assert_eq!(Some(error), expected);
                    return Ok(());
                }
            };
            prop_assert_eq!(expected, None);
            prop_assert_eq!(plan.parent, parent);
            prop_assert_eq!(plan.reparented, record.parent != parent);
            let mut places: BTreeMap<i64, (Option<i64>, i32)> =
                tree.iter().map(|node| (node.id, (node.parent, node.position))).collect();
            for change in &plan.changes {
                let place = places.get_mut(&change.id).expect("a record of the tree");
                prop_assert_eq!(place.1, change.from);
                prop_assert_eq!(change.temporary, -(change.from + 1));
                place.1 = change.to;
            }
            places.get_mut(&item).expect("the record").0 = parent;
            let moved: Vec<Node<i64>> = places
                .iter()
                .map(|(&id, &(parent, position))| Node { id, parent, position })
                .collect();
            // No cycle, nothing deeper than the cap.
            for node in &moved {
                let levels = depth(&moved, node.id);
                prop_assert!(levels.is_some(), "{} hangs on a cycle", node.id);
                prop_assert!(levels <= Some(usize::from(cap)), "{} is too deep", node.id);
            }
            // Every list is dense, and the two lists are the plan's.
            let lists: BTreeSet<Option<i64>> = moved.iter().map(|node| node.parent).collect();
            for list in lists {
                let order = sibling_order(&list_of(&moved, list));
                let positions: Vec<i32> = order.iter().map(|id| places[id].1).collect();
                let dense: Vec<i32> = (0..).take(order.len()).collect();
                if list == parent {
                    prop_assert_eq!(&order, &plan.order);
                    prop_assert_eq!(positions, dense);
                } else if list == record.parent {
                    prop_assert_eq!(&order, &plan.left);
                    prop_assert_eq!(positions, dense);
                }
            }
            prop_assert_eq!(
                plan.order.iter().position(|id| *id == item),
                Some(insertion_index(index, plan.order.len() - 1))
            );
            // Only what changes is written, the record whenever it leaves
            // its list.
            for node in &tree {
                let written = plan.changes.iter().any(|change| change.id == node.id);
                let moves = places[&node.id].1 != node.position
                    || (node.id == item && plan.reparented);
                prop_assert_eq!(written, moves, "{}", node.id);
            }
        }

        #[test]
        fn the_two_steps_of_a_tree_move_never_repeat_a_place_in_any_row_order(
            ((tree, cap, item, parent, index), seed) in (a_tree_move(), any::<u64>()),
        ) {
            let Ok(plan) = plan_tree_move(&tree, item, parent, index, Some(cap)) else {
                return Ok(());
            };
            let mut places: BTreeMap<i64, (Option<i64>, i32)> =
                tree.iter().map(|node| (node.id, (node.parent, node.position))).collect();
            // The sibling index compares a parent and a position; each step
            // writes its rows in an order of its own, and the record takes its
            // new parent with its final position.
            for (step, salt) in [(0, seed), (1, seed.rotate_left(29))] {
                let mut rows = plan.changes.clone();
                rows.sort_by_key(|change| change.id.unsigned_abs().wrapping_mul(salt | 1).rotate_left(11));
                for change in rows {
                    let place = places.get_mut(&change.id).expect("a record of the tree");
                    if step == 0 {
                        place.1 = change.temporary;
                    } else {
                        place.1 = change.to;
                        if change.id == item {
                            place.0 = plan.parent;
                        }
                    }
                    let held: BTreeSet<(Option<i64>, i32)> = places.values().copied().collect();
                    prop_assert_eq!(held.len(), places.len(), "after {:?}", change);
                }
            }
        }
    }
}
