/**
 * The pure moves of the generic tree (ADR 0018 §3.2, §3.3, §3.4): a record
 * moved among its siblings or under another parent, with the places that
 * the server will give the records, and the rules that a move under another
 * parent must keep.
 *
 * Why it exists: the tree applies a move at once, before the server
 * answers, and then replaces what it shows with the server's tree ("Server
 * is authoritative"), and its buttons and its parent picker offer only the
 * moves that the server takes. So the moves and the rules here must be the
 * server's own, which `src/domain/tree.rs` holds (`plan_move`,
 * `plan_tree_move`, `depth`, `height`, `descendants`, `check_new_parent`).
 * One shared file of move cases, `tests/fixtures/menu_move_cases.json`,
 * runs against both (`./tree-moves.test.ts` and
 * `tests/domain/menu_move_cases.rs`), so the two cannot drift.
 *
 * - **Among siblings** the record is taken out of its siblings' list, put
 *   back at the index, clamped to the list (0 or less puts it first, the
 *   number of its siblings or more last), and the list gets the positions
 *   `0..n-1` in its new order, which also closes any gap.
 * - **Under another parent** ({@link planTreeMove}) the record leaves its
 *   list, which gets `0..m-1`, and goes into the new parent's at the index,
 *   clamped, which gets `0..n-1`; the records under it go with it. The new
 *   parent must be in the tree, must be neither the record nor one of the
 *   records under it (a cycle), and must keep the record's subtree within
 *   the cap: `depth(parent) + height(record) ≤ maxDepth`, a top-level record
 *   having depth 1 and a record without children height 1
 *   ({@link checkNewParent}). A move whose parent stays changes no level, so
 *   no cap refuses it.
 * - **„Beljebb” and „Kijjebb”** ({@link nodeMoves}): „Beljebb” puts the
 *   record last under the sibling above it, „Kijjebb” right after its
 *   parent, in the parent's own list; each is offered only where the rules
 *   above take it.
 * - **A drop** (`./tree-drop.ts`) names a parent and an index as the buttons
 *   do, and asks {@link planTreeMove} about them.
 *
 * Siblings are the records whose `parent_id` names the same parent, the top
 * level (`null`) being one list, in `compareSiblings` order (`position`,
 * then id), as the server orders them. A record is found by its key, the
 * text of its id (`treeKey` of `./tree-model.ts`).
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
 * Why a move in a tree is refused, as the server's `TreeMoveError` names
 * it: the record or the new parent is not in the tree, the parent is the
 * record or one of the records under it, the record's subtree would be
 * deeper than the cap, or the parent's ancestors do not lead to the top
 * level (a row whose parent is not among the rows, or a cycle of stored
 * rows), so its depth is unknown.
 */
export type TreeMoveRefusal =
  "not_found" | "unknown_parent" | "cycle" | "max_depth" | "broken_ancestry"

/** What a move in a tree does, as the server's `plan_tree_move` plans it. */
export interface TreePlan {
  /** The record's parent after the move, `null` for the top level. */
  readonly parentId: Identifier | null
  /** Whether the move changes the record's parent. */
  readonly reparented: boolean
  /** The new parent's list in its new order, the record included. */
  readonly order: readonly Identifier[]
  /** The old parent's list in its new order, without the record; empty
   * when the parent stays. */
  readonly left: readonly Identifier[]
  /**
   * The ids whose place changes: the old list's in its new order, then the
   * new list's, the record among them whenever its parent changes.
   */
  readonly changed: readonly Identifier[]
}

/** The plan of a move, or why it is refused. */
export type TreeMoveOutcome =
  | { readonly plan: TreePlan; readonly refusal?: undefined }
  | { readonly refusal: TreeMoveRefusal; readonly plan?: undefined }

/** Where a move takes a record: a button the selected one, a drop any. */
export interface TreeTarget {
  /** The parent that the move names, `null` for the top level. */
  readonly parentId: Identifier | null
  /** The index among the parent's other children, from 0. */
  readonly index: number
}

/**
 * The moves that the buttons of a selected record offer: each one's
 * target, or `undefined` where the record has nowhere to go that way.
 */
export interface NodeMoves {
  /** „Fel”: one place up among its siblings. */
  readonly up?: TreeTarget
  /** „Le”: one place down among its siblings. */
  readonly down?: TreeTarget
  /** „Beljebb”: last under the sibling above it. */
  readonly in?: TreeTarget
  /** „Kijjebb”: right after its parent, in the parent's own list. */
  readonly out?: TreeTarget
}

/**
 * The key of a parent: the text of its id, or `null` for the top level.
 *
 * @param parentId - a parent's id, or `null`.
 * @returns the key that the parent's children share.
 */
function parentKey(parentId: Identifier | null): string | null {
  return parentId === null ? null : treeKey(parentId)
}

/**
 * The records by key.
 *
 * @param records - the flat records, in any order, each id once.
 * @returns each record by the text of its id.
 */
function byKey<R extends TreeRecord>(
  records: readonly R[]
): ReadonlyMap<string, R> {
  return new Map(records.map((record) => [treeKey(record.id), record]))
}

/**
 * The level of a record, as ADR 0018 §3.2 counts it: 1 on the top level,
 * one more for each ancestor.
 *
 * @param records - the flat records, in any order, each id once.
 * @param id - the record.
 * @returns its depth, or `undefined` when no record has the id or its
 *   ancestors do not lead to the top level (a parent that is not among the
 *   records, or a cycle; the walk stops after one step per record).
 */
export function depthOf(
  records: readonly TreeRecord[],
  id: Identifier
): number | undefined {
  const lookup = byKey(records)
  let record = lookup.get(treeKey(id))
  if (record === undefined) {
    return undefined
  }
  let levels = 1
  while (record.parent_id !== null) {
    if (levels > lookup.size) {
      return undefined
    }
    record = lookup.get(treeKey(record.parent_id))
    if (record === undefined) {
      return undefined
    }
    levels += 1
  }
  return levels
}

/**
 * The keys of the children of every record that has some.
 *
 * @param records - the flat records, in any order.
 * @returns the children's keys by their parent's key.
 */
function childKeys(
  records: readonly TreeRecord[]
): ReadonlyMap<string, readonly string[]> {
  const children = new Map<string, string[]>()
  for (const record of records) {
    const parent = parentKey(record.parent_id)
    if (parent !== null) {
      const list = children.get(parent) ?? []
      list.push(treeKey(record.id))
      children.set(parent, list)
    }
  }
  return children
}

/**
 * The keys of every record below a record: its children, theirs, and so on.
 *
 * @param records - the flat records, in any order.
 * @param id - the record; not in the answer, also when stored rows hang it
 *   on a cycle under itself.
 * @returns the keys; empty for a record without children and for an id that
 *   no record has.
 */
export function descendantKeys(
  records: readonly TreeRecord[],
  id: Identifier
): ReadonlySet<string> {
  const children = childKeys(records)
  const own = treeKey(id)
  const found = new Set<string>()
  const queue = [own]
  for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
    for (const child of children.get(next) ?? []) {
      // A child seen before is on a cycle of stored rows: once is enough.
      if (child !== own && !found.has(child)) {
        found.add(child)
        queue.push(child)
      }
    }
  }
  return found
}

/**
 * The levels of a record with every record below it, as ADR 0018 §3.2
 * counts them: 1 for a record without children.
 *
 * @param records - the flat records, in any order, each id once.
 * @param id - the record.
 * @returns the height, or `undefined` when no record has the id. Each
 *   record counts once, at the first level that reaches it.
 */
export function heightOf(
  records: readonly TreeRecord[],
  id: Identifier
): number | undefined {
  const own = treeKey(id)
  if (!records.some((record) => treeKey(record.id) === own)) {
    return undefined
  }
  const children = childKeys(records)
  const seen = new Set([own])
  let level = [own]
  let levels = 0
  while (level.length > 0) {
    levels += 1
    level = level
      .flatMap((parent) => children.get(parent) ?? [])
      .filter((child) => {
        if (seen.has(child)) {
          return false
        }
        seen.add(child)
        return true
      })
  }
  return levels
}

/**
 * Checks that a record may go under a parent, in the server's order: the
 * record and the parent are in the tree, the parent is not the record or
 * one of the records under it, and `depth(parent) + height(record)` is at
 * most the cap.
 *
 * @param records - the flat records, in any order, each id once.
 * @param id - the record to move; `undefined` for a new record, which has
 *   no records under it and is never a cycle.
 * @param parentId - the new parent, `null` for the top level, which is
 *   always in the tree and never a cycle.
 * @param maxDepth - the most levels the tree has; `undefined` for any depth.
 * @returns why the server would refuse, or `undefined` when it takes it.
 */
export function checkNewParent(
  records: readonly TreeRecord[],
  id: Identifier | undefined,
  parentId: Identifier | null,
  maxDepth: number | undefined
): TreeMoveRefusal | undefined {
  const height = id === undefined ? 1 : heightOf(records, id)
  if (height === undefined) {
    return "not_found"
  }
  if (parentId === null) {
    return maxDepth !== undefined && height > maxDepth ? "max_depth" : undefined
  }
  const parent = treeKey(parentId)
  if (!records.some((record) => treeKey(record.id) === parent)) {
    return "unknown_parent"
  }
  if (
    id !== undefined &&
    (parent === treeKey(id) || descendantKeys(records, id).has(parent))
  ) {
    return "cycle"
  }
  if (maxDepth === undefined) {
    return undefined
  }
  const depth = depthOf(records, parentId)
  if (depth === undefined) {
    return "broken_ancestry"
  }
  return depth + height > maxDepth ? "max_depth" : undefined
}

/**
 * The children of a parent in sibling order.
 *
 * @param records - the flat records, in any order.
 * @param parentId - the parent, `null` for the top level.
 * @returns its children.
 */
export function childrenOf<R extends TreeRecord>(
  records: readonly R[],
  parentId: Identifier | null
): R[] {
  const key = parentKey(parentId)
  return records
    .filter((record) => parentKey(record.parent_id) === key)
    .sort(compareSiblings)
}

/**
 * The plan of a move in a tree, as the server's `plan_tree_move` makes it:
 * among the record's siblings when the parent stays ({@link planMove}),
 * and otherwise out of the old list into the new one at the index, clamped,
 * once {@link checkNewParent} takes the parent.
 *
 * @param records - the flat records, in any order, each id once: the whole
 *   tree, so that the cycle and the depth are checked on all of it.
 * @param id - the record to move.
 * @param parentId - its new parent, `null` for the top level.
 * @param index - where it goes among its new siblings, as the request
 *   names it.
 * @param maxDepth - the most levels the tree has; `undefined` for any depth.
 * @returns the plan, or why the server would refuse the move.
 */
export function planTreeMove(
  records: readonly TreeRecord[],
  id: Identifier,
  parentId: Identifier | null,
  index: number,
  maxDepth: number | undefined
): TreeMoveOutcome {
  const key = treeKey(id)
  const record = records.find((each) => treeKey(each.id) === key)
  if (record === undefined) {
    return { refusal: "not_found" }
  }
  if (parentKey(record.parent_id) === parentKey(parentId)) {
    const plan = planMove(siblingsOf(records, record), id, index)
    return plan === undefined
      ? { refusal: "not_found" }
      : {
          plan: {
            parentId,
            reparented: false,
            order: plan.order,
            left: [],
            changed: plan.changed,
          },
        }
  }
  const refusal = checkNewParent(records, id, parentId, maxDepth)
  if (refusal !== undefined) {
    return { refusal }
  }
  const stored = new Map(
    records.map((each) => [treeKey(each.id), each.position])
  )
  const left = siblingsOf(records, record)
    .filter((each) => treeKey(each.id) !== key)
    .map((each) => each.id)
  const order: Identifier[] = childrenOf(records, parentId).map(
    (each) => each.id
  )
  order.splice(insertionIndex(index, order.length), 0, record.id)
  const changed = [
    ...left.filter((each, position) => stored.get(treeKey(each)) !== position),
    ...order.filter(
      (each, position) =>
        treeKey(each) === key || stored.get(treeKey(each)) !== position
    ),
  ]
  return { plan: { parentId, reparented: true, order, left, changed } }
}

/**
 * The records after a move in a tree: the record takes its new parent, the
 * lists that the move touches get the positions of the plan, and every
 * other record stays as it is.
 *
 * @param records - the flat records, in any order, each id once.
 * @param id - the record to move.
 * @param parentId - its new parent, `null` for the top level.
 * @param index - the index that the move names, as the request sends it.
 * @param maxDepth - the most levels the tree has; `undefined` for any depth.
 * @returns the records in their order, with new objects for the ones whose
 *   place changes, or `undefined` when the server would refuse the move.
 */
export function moveInTree<R extends TreeRecord>(
  records: readonly R[],
  id: Identifier,
  parentId: Identifier | null,
  index: number,
  maxDepth: number | undefined
): R[] | undefined {
  const { plan } = planTreeMove(records, id, parentId, index, maxDepth)
  if (plan === undefined) {
    return undefined
  }
  const key = treeKey(id)
  const positions = new Map(
    [...plan.left.entries(), ...plan.order.entries()].map(
      ([position, each]) => [treeKey(each), position] as const
    )
  )
  return records.map((each) => {
    const position = positions.get(treeKey(each.id))
    if (treeKey(each.id) === key) {
      return plan.reparented || position !== each.position
        ? { ...each, parent_id: parentId, position: position ?? each.position }
        : each
    }
    return position === undefined || position === each.position
      ? each
      : { ...each, position }
  })
}

/**
 * Where the move buttons of a selected record take it (ADR 0018 §3.4,
 * "Keyboard and buttons"): „Fel” and „Le” one place among its siblings,
 * „Beljebb” last under the sibling above it, and „Kijjebb” right after its
 * parent, each only where the record can go and the server takes it.
 *
 * @param records - the flat records, in any order, each id once.
 * @param record - the selected record.
 * @param maxDepth - the most levels the tree has; `undefined` for any depth.
 * @returns the targets; none for a record that is not among `records`.
 */
export function nodeMoves(
  records: readonly TreeRecord[],
  record: TreeRecord,
  maxDepth: number | undefined
): NodeMoves {
  const key = treeKey(record.id)
  const siblings = siblingsOf(records, record)
  const at = siblings.findIndex((each) => treeKey(each.id) === key)
  if (at === -1) {
    return {}
  }
  const moves: {
    up?: TreeTarget
    down?: TreeTarget
    in?: TreeTarget
    out?: TreeTarget
  } = {}
  if (at > 0) {
    moves.up = { parentId: record.parent_id, index: at - 1 }
    const above = siblings[at - 1]
    if (checkNewParent(records, record.id, above.id, maxDepth) === undefined) {
      moves.in = {
        parentId: above.id,
        index: childrenOf(records, above.id).length,
      }
    }
  }
  if (at < siblings.length - 1) {
    moves.down = { parentId: record.parent_id, index: at + 1 }
  }
  const parentId = record.parent_id
  const parent =
    parentId === null
      ? undefined
      : records.find((each) => treeKey(each.id) === treeKey(parentId))
  if (
    parent !== undefined &&
    checkNewParent(records, record.id, parent.parent_id, maxDepth) === undefined
  ) {
    moves.out = {
      parentId: parent.parent_id,
      index:
        siblingsOf(records, parent).findIndex(
          (each) => treeKey(each.id) === treeKey(parent.id)
        ) + 1,
    }
  }
  return moves
}
