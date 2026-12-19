//! The move case table, `tests/fixtures/menu_move_cases.json`, against the
//! server's plans of a move (`domain::tree::plan_move` among siblings and
//! `domain::tree::plan_tree_move` in a tree, ADR 0018 §3.2, §3.3).
//!
//! Why the table is a file: the admin moves a node in the tree it shows
//! before the server answers (ADR 0018 §3.4, "Server is authoritative"),
//! with a TypeScript copy of the moves and of the tree's rules
//! (`admin/src/components/tree/tree-moves.ts`). The admin's Vitest test
//! (`admin/src/components/tree/tree-moves.test.ts`) runs the same file, so
//! a rule that changes on one side and not on the other fails one of the
//! two tests ("one shared JSON file of move cases runs in both test suites
//! so the two cannot drift").
//!
//! For every case of `cases` the plan's order must be the case's `order`
//! and the ids of its changes its `changed`, each change with the two
//! steps' values of the stored position (`-(position + 1)`, then the index
//! in the new order). A case with a `null` order is a record that is not
//! among the siblings, which the plan refuses. For every case of
//! `parent_cases` the plan must refuse for the case's `refusal`, or have
//! its `order`, its `left` and its `changed`, each change from the stored
//! position to the index in the list that the record ends up in. The file
//! itself is checked too: an unknown or a missing member (`order`,
//! `changed`, `left`, `refusal` and `max_depth` included, which may be
//! `null` but not left out), a repeated case name, a repeated id, a
//! repeated position in one list, a negative position, and an `order`, a
//! `left` and a `changed` that are not all `null` or all lists, or not
//! `null` exactly when the case is refused, all fail with the case's name.

use std::collections::{BTreeMap, BTreeSet};

use backend3::domain::tree::{MoveError, Node, Sibling, TreeMoveError, plan_move, plan_tree_move};
use serde::Deserialize;

use crate::support::repository_root;

/// The case table's path below the repository root.
const CASES: &str = "tests/fixtures/menu_move_cases.json";

/// The case table: what it is, and its cases.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    /// What the file holds, for its readers.
    description: String,
    /// The moves among siblings, in no particular order.
    cases: Vec<Case>,
    /// The moves in a tree, in no particular order.
    parent_cases: Vec<TreeCase>,
}

/// One record of a tree as a case stores it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredNode {
    /// The record's id.
    id: i64,
    /// Its parent's id, `null` on the top level; required.
    #[serde(deserialize_with = "Option::deserialize")]
    parent_id: Option<i64>,
    /// Its stored position among its parent's children.
    position: i32,
}

/// The move of a tree case, spelt as the request spells it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeMove {
    /// The id of the record to move.
    id: i64,
    /// The parent that the request names, `null` for the top level;
    /// required.
    #[serde(rename = "parentId", deserialize_with = "Option::deserialize")]
    parent_id: Option<i64>,
    /// The index that the request names.
    index: i64,
}

/// Why a tree case's move is refused, as the file spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Refusal {
    /// The record is not in the tree.
    NotFound,
    /// The parent is not in the tree.
    UnknownParent,
    /// The parent is the record or one of the records under it.
    Cycle,
    /// The record would be deeper than the cap.
    MaxDepth,
}

impl Refusal {
    /// The server's error for the refusal.
    const fn error(self) -> TreeMoveError {
        match self {
            Self::NotFound => TreeMoveError::NotFound,
            Self::UnknownParent => TreeMoveError::UnknownParent,
            Self::Cycle => TreeMoveError::Cycle,
            Self::MaxDepth => TreeMoveError::MaxDepth,
        }
    }
}

/// One move in a tree.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeCase {
    /// What the case shows, unique in the file.
    name: String,
    /// The live records of the tree, in any order.
    nodes: Vec<StoredNode>,
    /// The move.
    #[serde(rename = "move")]
    request: TreeMove,
    /// The most levels that the tree may have, `null` for any depth;
    /// required.
    #[serde(deserialize_with = "Option::deserialize")]
    max_depth: Option<u8>,
    /// Why the move is refused, `null` when it is taken; required.
    #[serde(deserialize_with = "Option::deserialize")]
    refusal: Option<Refusal>,
    /// The new parent's list in its new order, or `null` for a refused move.
    #[serde(deserialize_with = "Option::deserialize")]
    order: Option<Vec<i64>>,
    /// The old parent's list in its new order, or `null` with `order`.
    #[serde(deserialize_with = "Option::deserialize")]
    left: Option<Vec<i64>>,
    /// The ids whose place changes, or `null` with `order`.
    #[serde(deserialize_with = "Option::deserialize")]
    changed: Option<Vec<i64>>,
}

/// One sibling as the case stores it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSibling {
    /// The record's id.
    id: i64,
    /// Its stored position.
    position: i32,
}

/// The move of a case.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    /// The id of the record to move.
    id: i64,
    /// The index that the request names.
    index: i64,
}

/// One move among one list of siblings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    /// What the case shows, unique in the file.
    name: String,
    /// The parent's live children, in any order.
    siblings: Vec<StoredSibling>,
    /// The move.
    #[serde(rename = "move")]
    request: Move,
    /// The ids in their new order, or `null` for a refused move. The member
    /// is required: `deserialize_with` keeps serde from reading a missing
    /// one as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    order: Option<Vec<i64>>,
    /// The ids whose position changes, in the new order, or `null` with
    /// `order`.
    #[serde(deserialize_with = "Option::deserialize")]
    changed: Option<Vec<i64>>,
}

/// Reads and parses the case table; panics with what is wrong.
fn read_cases() -> CaseFile {
    let path = repository_root().join(CASES);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!("{CASES} is not the case table its module documentation describes: {error}")
    })
}

#[test]
fn the_case_table_is_well_formed() {
    let file = read_cases();
    assert!(
        !file.description.trim().is_empty(),
        "{CASES} says what it holds"
    );
    assert!(!file.cases.is_empty(), "{CASES} has cases");
    let mut names = BTreeSet::new();
    for case in &file.cases {
        let name = &case.name;
        assert!(names.insert(name.as_str()), "{name}: the name is repeated");
        let ids: BTreeSet<i64> = case.siblings.iter().map(|sibling| sibling.id).collect();
        assert_eq!(ids.len(), case.siblings.len(), "{name}: an id is repeated");
        let positions: BTreeSet<i32> = case
            .siblings
            .iter()
            .map(|sibling| sibling.position)
            .collect();
        assert_eq!(
            positions.len(),
            case.siblings.len(),
            "{name}: a position is repeated, which the sibling index refuses"
        );
        assert!(
            positions.iter().all(|position| *position >= 0),
            "{name}: a position is negative, which no write stores"
        );
        assert_eq!(
            case.order.is_some(),
            case.changed.is_some(),
            "{name}: `order` and `changed` are both null or both lists"
        );
    }
}

#[test]
fn every_case_is_the_servers_plan_of_the_move() {
    for case in read_cases().cases {
        let name = &case.name;
        let siblings: Vec<Sibling<i64>> = case
            .siblings
            .iter()
            .map(|sibling| Sibling {
                id: sibling.id,
                position: sibling.position,
            })
            .collect();
        let planned = plan_move(&siblings, case.request.id, case.request.index);
        let (Some(order), Some(changed)) = (case.order, case.changed) else {
            assert_eq!(planned, Err(MoveError::NotASibling), "{name}");
            continue;
        };
        let plan = planned.unwrap_or_else(|error| panic!("{name}: refused, {error}"));
        assert_eq!(plan.order, order, "{name}: the order");
        assert_eq!(
            plan.changes
                .iter()
                .map(|change| change.id)
                .collect::<Vec<_>>(),
            changed,
            "{name}: the changed ids"
        );
        for change in &plan.changes {
            let stored = case
                .siblings
                .iter()
                .find(|sibling| sibling.id == change.id)
                .map(|sibling| sibling.position);
            assert_eq!(
                Some(change.from),
                stored,
                "{name}: {}'s position",
                change.id
            );
            assert_eq!(
                change.temporary,
                -(change.from + 1),
                "{name}: {}",
                change.id
            );
            let index = order.iter().position(|id| *id == change.id);
            assert_eq!(
                usize::try_from(change.to).ok(),
                index,
                "{name}: {}'s new position",
                change.id
            );
        }
    }
}

#[test]
fn the_tree_cases_are_well_formed() {
    let file = read_cases();
    assert!(!file.parent_cases.is_empty(), "{CASES} has tree cases");
    let mut names: BTreeSet<&str> = file.cases.iter().map(|case| case.name.as_str()).collect();
    for case in &file.parent_cases {
        let name = &case.name;
        assert!(names.insert(name.as_str()), "{name}: the name is repeated");
        let ids: BTreeSet<i64> = case.nodes.iter().map(|node| node.id).collect();
        assert_eq!(ids.len(), case.nodes.len(), "{name}: an id is repeated");
        let places: BTreeSet<(Option<i64>, i32)> = case
            .nodes
            .iter()
            .map(|node| (node.parent_id, node.position))
            .collect();
        assert_eq!(
            places.len(),
            case.nodes.len(),
            "{name}: a position is repeated in a list, which the sibling index refuses"
        );
        assert!(
            case.nodes.iter().all(|node| node.position >= 0),
            "{name}: a position is negative, which no write stores"
        );
        assert!(
            case.nodes
                .iter()
                .filter_map(|node| node.parent_id)
                .all(|parent| ids.contains(&parent)),
            "{name}: a record's parent is not in the tree"
        );
        let refused = case.refusal.is_some();
        assert_eq!(
            case.order.is_none(),
            refused,
            "{name}: `order` and `refusal`"
        );
        assert_eq!(case.left.is_none(), refused, "{name}: `left` and `refusal`");
        assert_eq!(
            case.changed.is_none(),
            refused,
            "{name}: `changed` and `refusal`"
        );
    }
}

#[test]
fn every_tree_case_is_the_servers_plan_of_the_move() {
    for case in read_cases().parent_cases {
        let name = &case.name;
        let nodes: Vec<Node<i64>> = case
            .nodes
            .iter()
            .map(|node| Node {
                id: node.id,
                parent: node.parent_id,
                position: node.position,
            })
            .collect();
        let request = case.request;
        let planned = plan_tree_move(
            &nodes,
            request.id,
            request.parent_id,
            request.index,
            case.max_depth,
        );
        let (Some(order), Some(left), Some(changed)) = (case.order, case.left, case.changed) else {
            let refusal = case.refusal.expect("a refused case names its refusal");
            assert_eq!(planned, Err(refusal.error()), "{name}");
            continue;
        };
        let plan = planned.unwrap_or_else(|error| panic!("{name}: refused, {error}"));
        assert_eq!(plan.parent, request.parent_id, "{name}: the parent");
        assert_eq!(plan.order, order, "{name}: the order");
        assert_eq!(plan.left, left, "{name}: the old list");
        assert_eq!(
            plan.changes
                .iter()
                .map(|change| change.id)
                .collect::<Vec<_>>(),
            changed,
            "{name}: the changed ids"
        );
        // Each change goes from the stored position to the record's index in
        // the list that it ends up in.
        let stored: BTreeMap<i64, i32> = case
            .nodes
            .iter()
            .map(|node| (node.id, node.position))
            .collect();
        let new_index: BTreeMap<i64, usize> = left
            .iter()
            .enumerate()
            .chain(order.iter().enumerate())
            .map(|(index, id)| (*id, index))
            .collect();
        for change in &plan.changes {
            assert_eq!(
                Some(&change.from),
                stored.get(&change.id),
                "{name}: {}'s position",
                change.id
            );
            assert_eq!(
                change.temporary,
                -(change.from + 1),
                "{name}: {}",
                change.id
            );
            assert_eq!(
                usize::try_from(change.to).ok().as_ref(),
                new_index.get(&change.id),
                "{name}: {}'s new position",
                change.id
            );
        }
        let stored_parent = case
            .nodes
            .iter()
            .find(|node| node.id == request.id)
            .map(|node| node.parent_id);
        assert_eq!(
            plan.reparented,
            stored_parent != Some(request.parent_id),
            "{name}: whether the parent changes"
        );
    }
}
