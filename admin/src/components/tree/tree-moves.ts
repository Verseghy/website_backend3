/**
 * The pure moves of the generic tree (ADR 0018 §3.3, §3.4): a record moved
 * among its siblings, with the positions that the server will give them.
 *
 * Why it exists: the tree applies a move at once, before the server
 * answers, and then replaces what it shows with the server's tree ("Server
 * is authoritative"). So the move here must be the server's own, which
 * `src/domain/tree.rs` plans (`plan_move`): the record is taken out of its
 * siblings' list, put back at the index, clamped to the list (0 or less
 * puts it first, the number of its siblings or more last), and the list
 * gets the positions `0..n-1` in its new order, which also closes any gap.
 * One shared file of move cases, `tests/fixtures/menu_move_cases.json`,
 * runs against both (`./tree-moves.test.ts` and
 * `tests/domain/menu_move_cases.rs`), so the two cannot drift.
 *
 * Siblings are the records whose `parent_id` names the same parent, the top
 * level (`null`) being one list, in `compareSiblings` order (`position`,
 * then id), as the server orders them. A record is found by its key, the
 * text of its id (`treeKey` of `./tree-model.ts`). So far a move keeps the
 * record's parent; a move to another parent comes with its own slice.
 */
import type { Identifier } from "ra-core"

import { compareSiblings, treeKey, type TreeRecord } from "./tree-model"

/** A sibling as the move reads it: its id and its stored position. */
export interface PlacedRecord {
  /** The record's id. */
  readonly id: Identifier
  /** Its stored position among its siblings. */
  readonly position: number
}

/** What a move does to a list of siblings. */
export interface MovePlan {
  /** The ids in their new order, which are also their new positions. */
  readonly order: readonly Identifier[]
  /**
   * The ids whose stored position changes, in the new order: none for a
   * move to the record's own place in a list without gaps.
   */
  readonly changed: readonly Identifier[]
}

/** Where a record is among its siblings, for the buttons that move it. */
export interface SiblingPlace {
  /** Its index in its siblings' list, from 0. */
  readonly index: number
  /** How many records the list holds, the record included. */
  readonly count: number
}

/**
 * Where an index puts a record among the others of its list: clamped to
 * the list, as the server clamps it.
 *
 * @param index - the index that the move names; any number.
 * @param others - how many siblings the record has besides itself.
 * @returns 0 for an index of 0 or less (or not a number), `others` for one
 *   of `others` or more, and otherwise the index, without its fraction.
 */
export function insertionIndex(index: number, others: number): number {
  // `!(index > 0)` also takes NaN to the first place.
  if (!(index > 0)) {
    return 0
  }
  return index >= others ? others : Math.trunc(index)
}

/**
 * The order of a list after one of its ids moved to `index`.
 *
 * @param order - the ids in their current order, each once.
 * @param id - the id to move; found by its key, so `7` and `"7"` match.
 * @param index - where it goes once it is taken out, clamped by
 *   {@link insertionIndex}.
 * @returns the new order, the others in their order, or `undefined` when
 *   `id` is not in `order`.
 */
export function moveWithin(
  order: readonly Identifier[],
  id: Identifier,
  index: number
): Identifier[] | undefined {
  const key = treeKey(id)
  const from = order.findIndex((each) => treeKey(each) === key)
  if (from === -1) {
    return undefined
  }
  const others = order.filter((_, at) => at !== from)
  others.splice(insertionIndex(index, others.length), 0, order[from])
  return others
}

/**
 * The plan of a move among siblings, as the server's `plan_move` makes it.
 *
 * @param siblings - the records of one list with their stored positions, in
 *   any order.
 * @param id - the record to move.
 * @param index - the index that the move names.
 * @returns the new order and the ids whose position changes, or
 *   `undefined` when `id` is not among `siblings`, which the server
 *   refuses as a missing record.
 */
export function planMove(
  siblings: readonly PlacedRecord[],
  id: Identifier,
  index: number
): MovePlan | undefined {
  const sorted = [...siblings].sort((a, b) =>
    compareSiblings({ ...a, parent_id: null }, { ...b, parent_id: null })
  )
  const order = moveWithin(
    sorted.map((sibling) => sibling.id),
    id,
    index
  )
  if (order === undefined) {
    return undefined
  }
  const stored = new Map(
    sorted.map((sibling) => [treeKey(sibling.id), sibling.position])
  )
  const changed = order.filter(
    (each, position) => stored.get(treeKey(each)) !== position
  )
  return { order, changed }
}

/**
 * The key of a record's list: its parent's key, or `null` on the top level.
 *
 * @param record - a record.
 * @returns the key that its siblings share.
 */
function listKey(record: TreeRecord): string | null {
  return record.parent_id === null ? null : treeKey(record.parent_id)
}

/**
 * The siblings of a record: every record of its list, itself included, in
 * sibling order.
 *
 * @param records - the flat records, in any order.
 * @param record - the record whose list is asked for.
 * @returns the list.
 */
export function siblingsOf<R extends TreeRecord>(
  records: readonly R[],
  record: TreeRecord
): R[] {
  const list = listKey(record)
  return records.filter((each) => listKey(each) === list).sort(compareSiblings)
}

/**
 * Where each record is among its siblings, for the buttons that move it:
 * „Fel” has nowhere to go from index 0, and „Le” none from the last.
 *
 * @param records - the flat records, in any order, each id once.
 * @returns each record's place by its key.
 */
export function siblingPlaces(
  records: readonly TreeRecord[]
): ReadonlyMap<string, SiblingPlace> {
  const lists = new Map<string | null, TreeRecord[]>()
  for (const record of records) {
    const list = listKey(record)
    const siblings = lists.get(list) ?? []
    siblings.push(record)
    lists.set(list, siblings)
  }
  const places = new Map<string, SiblingPlace>()
  for (const siblings of lists.values()) {
    siblings.sort(compareSiblings)
    siblings.forEach((record, index) => {
      places.set(treeKey(record.id), { index, count: siblings.length })
    })
  }
  return places
}

/**
 * The records after a move among siblings: the record's list gets the
 * positions of the new order, and every other record stays as it is.
 *
 * @param records - the flat records, in any order.
 * @param id - the record to move.
 * @param index - the index that the move names, as the request sends it.
 * @returns the records in their order, with new objects for the ones whose
 *   position changes, or `undefined` when no record has the id.
 */
export function moveAmongSiblings<R extends TreeRecord>(
  records: readonly R[],
  id: Identifier,
  index: number
): R[] | undefined {
  const key = treeKey(id)
  const record = records.find((each) => treeKey(each.id) === key)
  if (record === undefined) {
    return undefined
  }
  const plan = planMove(siblingsOf(records, record), id, index)
  if (plan === undefined) {
    return undefined
  }
  const positions = new Map(
    plan.order.map((each, position) => [treeKey(each), position])
  )
  const list = listKey(record)
  return records.map((each) => {
    const position = positions.get(treeKey(each.id))
    return listKey(each) !== list ||
      position === undefined ||
      position === each.position
      ? each
      : { ...each, position }
  })
}
