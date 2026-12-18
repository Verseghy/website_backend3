//! The move case table, `tests/fixtures/menu_move_cases.json`, against the
//! server's plan of a move among siblings (`domain::tree::plan_move`, ADR
//! 0018 §3.3).
//!
//! Why the table is a file: the admin moves a node in the tree it shows
//! before the server answers (ADR 0018 §3.4, "Server is authoritative"),
//! with a TypeScript copy of the move (`admin/src/components/tree/tree-moves.ts`).
//! The admin's Vitest test (`admin/src/components/tree/tree-moves.test.ts`)
//! runs the same file, so a rule that changes on one side and not on the
//! other fails one of the two tests ("one shared JSON file of move cases
//! runs in both test suites so the two cannot drift").
//!
//! For every case the plan's order must be the case's `order` and the ids of
//! its changes its `changed`, each change with the two steps' values of the
//! stored position (`-(position + 1)`, then the index in the new order). A
//! case with a `null` order is a record that is not among the siblings,
//! which the plan refuses. The file itself is checked too: an unknown or a
//! missing member (`order` and `changed` included, which may be `null` but
//! not left out), a repeated case name, a repeated id or position among a
//! case's siblings, a negative position, and an `order` and a `changed`
//! that are not both `null` or both lists all fail with the case's name.

use std::collections::BTreeSet;

use backend3::domain::tree::{MoveError, Sibling, plan_move};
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
    /// The cases, in no particular order.
    cases: Vec<Case>,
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
