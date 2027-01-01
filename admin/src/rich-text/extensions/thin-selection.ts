/**
 * A smaller document to try a command on when only its answer is asked
 * (`whole-commands.ts`, editor.md §4.3 row 15).
 *
 * The toolbar asks at every key press and at every move of the cursor whether
 * its buttons would do anything. The trial run that answers does the whole
 * command, and one that takes the selected blocks apart needs a step or more
 * for each of them, each on a new copy of the document. For a cursor that is
 * nothing, but with everything selected in a body of 150 KB one answer took
 * seconds.
 *
 * What the lists, the headings, the paragraph and the setting or removal of an
 * alignment can do depends on the kinds and the looks of the selected blocks,
 * on the two ends of the selection and on what stands around it, but outside a
 * list item not on how many blocks of a kind there are, and never on their
 * text. So {@link thinSelection} leaves out what only repeats. A body whose
 * selected blocks are all of different kinds stays as long as it is.
 *
 * For selected cells the shape of the whole table counts too, because a change
 * of the table can move the selection's head to another cell, and
 * `toggleList` makes its list there. So such a table keeps its shape.
 *
 * A command that counts, such as one that deletes a table's selected rows,
 * must not be asked this way, nor one that adds up sizes, as TipTap does to
 * tell whether an alignment is on (`site-text-align.ts`).
 */
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import { Fragment, Slice } from "@tiptap/pm/model"
import type { Selection } from "@tiptap/pm/state"
import { CellSelection, TableMap } from "@tiptap/pm/tables"
import { StepMap } from "@tiptap/pm/transform"

/** A document with a selection in it. */
export interface Selected {
  readonly doc: ProseMirrorNode
  readonly selection: Selection
}

/** What a node is in a table: `table`, `row`, `cell` or `header_cell`. */
const tableRole = (node: ProseMirrorNode) =>
  node.type.spec.tableRole as string | undefined

/**
 * How many blocks of one shape stay. Not one: a list item's first paragraph
 * must stay in it while a second one can leave, so two of them are not the
 * same as one.
 */
const KEPT_OF_A_SHAPE = 2

/**
 * How many stay anywhere inside a list item, where the number does count.
 * TipTap's `clearNodes` takes an item apart from its end, and of the rules and
 * tables in it one at a time, in at most as many turns as the selected blocks
 * are deep and one more. So an item with a few more of them stays an item, and
 * no list can be made. No body is nested as deep as this number.
 */
const KEPT_IN_AN_ITEM = 16

/** Tells of each block's shape whether enough blocks of it were kept. */
type IsEnough = (shape: string) => boolean

/**
 * Counts shapes.
 *
 * @param enough - how many blocks of one shape stay.
 * @returns the counter, which takes the next block's shape.
 */
function shapeCounter(enough: number): IsEnough {
  const kept = new Map<string, number>()
  return (shape) => {
    const count = kept.get(shape) ?? 0
    kept.set(shape, count + 1)
    return count >= enough
  }
}

/** The {@link shapeOf} of each node, which never changes once it is made. */
const shapes = new WeakMap<ProseMirrorNode, string>()

/**
 * A block's type and attributes and those of the blocks in it: no text, and
 * not the attributes of a table, a row or a cell, its colours and its height
 * for example, which the commands neither read nor change.
 */
function shapeOf(node: ProseMirrorNode): string {
  let shape = shapes.get(node)
  if (shape === undefined) {
    const attributes = tableRole(node) ? "" : JSON.stringify(node.attrs)
    const inner = node.isTextblock ? "" : shapesIn(node)
    shape = `${node.type.name}${attributes}(${inner})`
    shapes.set(node, shape)
  }
  return shape
}

/**
 * The shapes of the blocks in a node, without those of which even a list item
 * keeps enough, so that all long lists of equal items have one shape.
 */
function shapesIn(node: ProseMirrorNode): string {
  const isEnough = shapeCounter(KEPT_IN_AN_ITEM)
  return node.children
    .map(shapeOf)
    .filter((shape, at, { length }) => !isEnough(shape) || at === length - 1)
    .join()
}

/**
 * Leaves out every selected block that has the shape of
 * {@link KEPT_OF_A_SHAPE} earlier selected ones beside it, or of
 * {@link KEPT_IN_AN_ITEM} inside a list item. The last selected block of each
 * parent stays, and so does what is selected only in part or not at all. A
 * cell is left out when it holds the blocks of {@link KEPT_OF_A_SHAPE} earlier
 * ones in any row of its table, because no command moves a block out of its
 * cell.
 */
function thinBlocks(doc: ProseMirrorNode, selection: Selection): Selected {
  const { from, to } = selection
  // As a `StepMap` takes them: the position, the size and the new size.
  const left: number[] = []
  // `inItem`: whether the parent is somewhere inside a list item, but not in a
  // cell there; `cellsOfTable`: the counter of the table that it is in.
  const thin = (
    parent: ProseMirrorNode,
    start: number,
    inItem: boolean,
    cellsOfTable: IsEnough
  ): ProseMirrorNode => {
    if (parent.isTextblock) {
      return parent
    }
    const role = tableRole(parent)
    const inThisItem =
      parent.type.name === "listItem" || (inItem && !role?.endsWith("cell"))
    const cells =
      role === "table" ? shapeCounter(KEPT_OF_A_SHAPE) : cellsOfTable
    const before = left.length
    const kept: ProseMirrorNode[] = []
    const isEnough = shapeCounter(
      inThisItem ? KEPT_IN_AN_ITEM : KEPT_OF_A_SHAPE
    )
    parent.forEach((child, offset, index) => {
      const position = start + offset
      const end = position + child.nodeSize
      if (from <= position && end <= to) {
        const next = parent.maybeChild(index + 1)
        const isLast = !next || end + next.nodeSize > to
        const repeats =
          role === "row"
            ? cells(shapesIn(child))
            : isEnough(shapeOf(child)) && !isLast
        if (repeats) {
          left.push(position, child.nodeSize, 0)
          return
        }
      }
      const touched = position < to && from < end
      kept.push(touched ? thin(child, position + 1, inThisItem, cells) : child)
    })
    return left.length === before ? parent : parent.copy(Fragment.from(kept))
  }
  const thinned = thin(doc, 0, false, shapeCounter(KEPT_OF_A_SHAPE))
  return left.length === 0
    ? { doc, selection }
    : { doc: thinned, selection: selection.map(thinned, new StepMap(left)) }
}

/**
 * The positions of the cells in which `toggleList` can make a list: the cell
 * of the selection's head, and those to which the head moves when the command
 * changes the table. `CellSelection.map` then makes a selection of whole rows
 * or whole columns anew, from their first cell to their last, and beside a
 * merged cell the head was in another one. It is asked twice, because whole
 * columns can become whole rows that way. Between two cells that are not merged
 * such a selection has its first and last cell already.
 */
function headCells(selection: CellSelection): ReadonlySet<number> {
  const { $anchorCell: $anchor, $headCell: $head } = selection
  const heads = new Set([$head.pos])
  const isMerged = [$anchor, $head].some(({ nodeAfter: cell }) => {
    const { colspan, rowspan } = cell!.attrs
    return colspan > 1 || rowspan > 1
  })
  if (!isMerged) {
    return heads
  }
  let moved = selection
  for (let time = 0; time < 2; time += 1) {
    const { $anchorCell, $headCell } = moved
    if (moved.isRowSelection()) {
      moved = CellSelection.rowSelection($anchorCell, $headCell)
    } else if (moved.isColSelection()) {
      moved = CellSelection.colSelection($anchorCell, $headCell)
    }
    heads.add(moved.$headCell.pos)
  }
  return heads
}

/**
 * Puts a rule in the place of what a selected cell holds, when that repeats
 * the blocks of {@link KEPT_OF_A_SHAPE} other cells. A rule is no text block
 * and stands in no list or quote, so the commands leave it alone. The cells
 * themselves stay where they are, because the shape of the table decides in
 * which one a list is made ({@link headCells}). Only a row between the two ends
 * is left out, when all that is selected in it repeats and no merged cell
 * crosses it: the table's columns and its first and last row are the same
 * without it.
 */
function thinCells(doc: ProseMirrorNode, selection: CellSelection): Selected {
  const { $anchorCell, $headCell } = selection
  const staying = new Set([...headCells(selection), $anchorCell.pos])
  const isEnough = shapeCounter(KEPT_OF_A_SHAPE)
  const repeating = new Set<number>()
  selection.forEachCell((cell, position) => {
    if (!staying.has(position)) {
      const to = isEnough(shapesIn(cell)) ? repeating : staying
      to.add(position)
    }
  })
  if (repeating.size === 0) {
    return { doc, selection }
  }
  const rule = doc.type.schema.nodes.horizontalRule.create()
  // As a `StepMap` takes them: the position, the size and the new size.
  const changes: number[] = []
  const rows: ProseMirrorNode[] = []
  const table = $headCell.node(-1)
  const start = $headCell.start(-1)
  const { width } = TableMap.get(table)
  table.forEach((row, rowOffset) => {
    const cells: ProseMirrorNode[] = []
    // As many cells as columns: none is merged with its neighbour, and none
    // from a row above reaches in here.
    let isLeftOut = row.childCount === width
    const before = changes.length
    row.forEach((cell, offset) => {
      const position = start + rowOffset + 1 + offset
      isLeftOut &&= !staying.has(position) && cell.attrs.rowspan === 1
      if (repeating.has(position)) {
        changes.push(position + 1, cell.content.size, rule.nodeSize)
        cells.push(cell.copy(Fragment.from(rule)))
      } else {
        cells.push(cell)
      }
    })
    if (isLeftOut && changes.length > before) {
      changes.length = before
      changes.push(start + rowOffset, row.nodeSize, 0)
    } else {
      rows.push(row.copy(Fragment.from(cells)))
    }
  })
  const thinned = doc.replace(
    start,
    $headCell.end(-1),
    new Slice(Fragment.from(rows), 0, 0)
  )
  const map = new StepMap(changes)
  return {
    doc: thinned,
    // Not `selection.map`, which would move the head already here.
    selection: CellSelection.create(
      thinned,
      map.map($anchorCell.pos),
      map.map($headCell.pos)
    ),
  }
}

/** What {@link thinSelection} answered: the toolbar asks it five times. */
const answers = new WeakMap<Selection, Selected>()

/**
 * Leaves out of a document what only repeats in its selection
 * ({@link thinBlocks}, {@link thinCells}).
 *
 * @param doc - the document.
 * @param selection - the selection in it.
 * @returns the smaller document with the selection in it; the same two when
 *   nothing repeats, as with a cursor.
 */
export function thinSelection(
  doc: ProseMirrorNode,
  selection: Selection
): Selected {
  if (selection.empty) {
    return { doc, selection }
  }
  let answer = answers.get(selection)
  if (answer === undefined) {
    answer =
      selection instanceof CellSelection
        ? thinCells(doc, selection)
        : thinBlocks(doc, selection)
    answers.set(selection, answer)
  }
  return answer
}
