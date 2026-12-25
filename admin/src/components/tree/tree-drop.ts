/**
 * The pure part of the tree's drag and drop (ADR 0018 §3.4): which place a
 * pointer over the tree means, and what a drop there does to the dragged
 * record.
 *
 * Why it exists: a drop is only another way to say where a record goes. The
 * move itself is the buttons' (`useTreeMove` of `./MoveButtons.tsx`), which
 * takes a parent and an index, and the rules are `planTreeMove`'s
 * (`./tree-moves.ts`), the server's own. So this module turns the pointer
 * into that parent and index and asks `planTreeMove`; it holds no rule of its
 * own. It knows neither the page nor the library that reports the pointer
 * (`./use-tree-drag.ts`), so every case is tested without a browser.
 *
 * - **The place** ({@link dropPlaceAt}) is before a row, after a row, inside
 *   a row, or below the last row, which means last on the top level. Only the
 *   pointer's height counts, not how far left or right it is, so a drag
 *   straight down along the handles meets every row, whatever its level.
 *   - A row that may take a child under the depth cap (`canHaveChildren` of
 *     `./tree-model.ts`) is „before” in its upper quarter, „after” in its
 *     lower quarter and „inside” between them. A row at the cap has no inside,
 *     so its two halves are „before” and „after”.
 *   - Just below an open row with children is their list, not the row's next
 *     sibling, so „after” there is „before” its first child.
 * - **The place names a row by its key**, never by an index: the tree may be
 *   read again, or another move may be answered, while the pointer rests. The
 *   parent and the index are counted in the records of the moment.
 * - **The index** is counted without the dragged record, as the server counts
 *   it (ADR 0018 §3.3): moved down in its own list, the record leaves a gap
 *   above the place, which must not count.
 * - **„Inside”** puts the record last, as „Beljebb” does and as a new record
 *   goes.
 */
import type { Identifier } from "ra-core"

import {
  canHaveChildren,
  treeKey,
  type BuiltTree,
  type TreeNode,
  type TreeRecord,
} from "./tree-model"
import {
  childrenOf,
  planTreeMove,
  siblingsOf,
  type TreeMoveRefusal,
  type TreeTarget,
} from "./tree-moves"

/** Where a row is on the screen. */
export interface RowBox {
  /** The key of the row's node. */
  readonly key: string
  /** The row's upper edge, in the pointer's own coordinates. */
  readonly top: number
  /** The row's height, above 0. */
  readonly height: number
}

/**
 * A place of the tree that a drop can name: beside or inside the row of a
 * key, or `end`, below the last row: last on the top level.
 */
export type DropPlace =
  | { readonly zone: "before" | "after" | "inside"; readonly key: string }
  | { readonly zone: "end" }

/**
 * What a drop does: it moves the record, leaves it where it is, or is
 * refused by a rule of the tree.
 */
export type DropOutcome =
  | { readonly kind: "move"; readonly to: TreeTarget }
  | { readonly kind: "stay" }
  | { readonly kind: "refused"; readonly refusal: TreeMoveRefusal }

/**
 * How much of a row that may take a child is „before” at its upper edge, and
 * as much „after” at its lower one: a quarter, which leaves the larger half
 * for „inside”.
 */
const EDGE = 0.25

/**
 * The place that a pointer at a height means.
 *
 * @param rows - the rows on the screen, from the top down; none that a closed
 *   node hides.
 * @param y - the pointer's height, in the rows' coordinates. Above the first
 *   row it means the first row's upper edge, and between two rows the lower
 *   edge of the upper one.
 * @param tree - the tree that the rows show.
 * @param isOpen - whether a node with children shows them.
 * @param maxDepth - the tree's depth cap; `undefined` for any depth.
 * @returns the place, or `undefined` without rows, and on a row whose node
 *   the tree no longer has.
 */
export function dropPlaceAt<R extends TreeRecord>(
  rows: readonly RowBox[],
  y: number,
  tree: BuiltTree<R>,
  isOpen: (node: TreeNode<R>) => boolean,
  maxDepth: number | undefined
): DropPlace | undefined {
  const last = rows.at(-1)
  if (last === undefined) {
    return undefined
  }
  if (y >= last.top + last.height) {
    return { zone: "end" }
  }
  const row = rows.findLast(({ top }) => top <= y) ?? rows[0]
  const node = tree.nodes.get(row.key)
  if (node === undefined) {
    return undefined
  }
  const { key } = node
  // Below 0 above the first row, over 1 between two rows.
  const share = (y - row.top) / row.height
  const edge = canHaveChildren(node, maxDepth) ? EDGE : 0.5
  if (share < edge) {
    return { zone: "before", key }
  }
  if (share < 1 - edge) {
    return { zone: "inside", key }
  }
  return node.children.length > 0 && isOpen(node)
    ? { zone: "before", key: node.children[0].key }
    : { zone: "after", key }
}

/**
 * The parent and the index that a place means for a record.
 *
 * @param records - the flat records, in any order, each id once.
 * @param held - the key of the dragged record.
 * @param place - the place.
 * @returns the target, its index counted without the dragged record, or
 *   `undefined` when the record that the place names is not among `records`.
 */
function dropTarget(
  records: readonly TreeRecord[],
  held: string,
  place: DropPlace
): TreeTarget | undefined {
  const isOther = (record: TreeRecord) => treeKey(record.id) !== held
  const lastIn = (parentId: Identifier | null): TreeTarget => ({
    parentId,
    index: childrenOf(records, parentId).filter(isOther).length,
  })
  if (place.zone === "end") {
    return lastIn(null)
  }
  const at = records.find((record) => treeKey(record.id) === place.key)
  if (at === undefined) {
    return undefined
  }
  if (place.zone === "inside") {
    return lastIn(at.id)
  }
  const siblings = siblingsOf(records, at)
  const above = siblings.slice(0, siblings.indexOf(at)).filter(isOther).length
  return {
    parentId: at.parent_id,
    // Beside itself, on either side, the dragged record is where it is.
    index: place.zone === "after" && isOther(at) ? above + 1 : above,
  }
}

/**
 * What a drop of a record at a place does, by the rules of `planTreeMove`.
 *
 * @param records - the flat records, in any order, each id once: the whole
 *   tree, as the screen shows it at this moment.
 * @param held - the key of the dragged record.
 * @param place - where it would be dropped.
 * @param maxDepth - the tree's depth cap; `undefined` for any depth.
 * @returns the move with its parent and index; `stay` when the record would
 *   be between the same neighbours as now, so there is nothing to ask of the
 *   server; the refusal; or `undefined` when the record, or the one that the
 *   place names, is no longer in the tree.
 */
export function planDrop(
  records: readonly TreeRecord[],
  held: string,
  place: DropPlace,
  maxDepth: number | undefined
): DropOutcome | undefined {
  const record = records.find((each) => treeKey(each.id) === held)
  const to = dropTarget(records, held, place)
  if (record === undefined || to === undefined) {
    return undefined
  }
  const { plan, refusal } = planTreeMove(
    records,
    record.id,
    to.parentId,
    to.index,
    maxDepth
  )
  if (refusal !== undefined) {
    return { kind: "refused", refusal }
  }
  // The order, not `plan.changed`: a move to the record's own place in a list
  // whose stored positions have gaps would close them, which nobody asked for.
  const stays =
    !plan.reparented &&
    siblingsOf(records, record).every(
      (each, index) => treeKey(each.id) === treeKey(plan.order[index])
    )
  return stays ? { kind: "stay" } : { kind: "move", to }
}
