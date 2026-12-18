//! The generic tree operations of ADR 0018 §3.2: what a move does to the
//! positions of a record's siblings, for any hierarchy whose records have an
//! id, a parent and a `position` among the live children of their parent
//! (ADR 0018 §3.1). Nothing here knows about menus; the menu items are the
//! first hierarchy that uses it (`models::menu_items`, parity MENU-03).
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
//! The admin has the same move in TypeScript, for the tree that it shows
//! before the server answers (`admin/src/components/tree/tree-moves.ts`); the
//! case table `tests/fixtures/menu_move_cases.json` runs in both test suites,
//! so the two cannot drift (ADR 0018 §3.4).
//!
//! A move to another parent (depth, height, descendants and the cycle check,
//! with `max_depth: Option<u8>`, ADR 0018 §3.2) comes with its own slice.

use std::collections::{BTreeMap, BTreeSet};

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
}
