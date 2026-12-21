/**
 * The table commands of the body editor's toolbar that TipTap does not have
 * (editor.md §4.5, "table"): the border presets and the cell attribute
 * toggles over every selected cell.
 *
 * The cells keep their declarations as node attributes, one per stored
 * property (`site-table.ts`: `borderTop`, `backgroundColor`, `whiteSpace`,
 * ...), so a preset sets attributes and never writes a `style`: the cell's
 * render rule writes the canonical style string from them.
 */
import type { Editor } from "@tiptap/core"
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import type { EditorState, Transaction } from "@tiptap/pm/state"
import { isInTable, selectedRect } from "@tiptap/pm/tables"

import { CELL_BORDER, NO_BORDER } from "./toolbar-values"

/** The border presets: every side, the outer sides of the selection, none. */
export type BorderPreset = "all" | "outer" | "none"

/** The four border attributes of a cell, in the order of CSS's sides. */
const SIDES = [
  "borderTop",
  "borderRight",
  "borderBottom",
  "borderLeft",
] as const

/** One selected cell: its position and node, and its place in the table. */
interface SelectedCell {
  readonly pos: number
  readonly node: ProseMirrorNode
  /** Whether each side is on the edge of the selected rectangle. */
  readonly onEdge: Readonly<Record<(typeof SIDES)[number], boolean>>
}

/**
 * The cells of the selection: a cell selection's cells, or the cell of the
 * cursor.
 *
 * @param state - the editor's state.
 * @returns the cells, none outside a table.
 */
export function selectedCells(state: EditorState): SelectedCell[] {
  if (!isInTable(state)) {
    return []
  }
  const rect = selectedRect(state)
  return rect.map.cellsInRect(rect).map((relative) => {
    const cell = rect.map.findCell(relative)
    return {
      pos: rect.tableStart + relative,
      node: rect.table.nodeAt(relative)!,
      onEdge: {
        borderTop: cell.top === rect.top,
        borderRight: cell.right === rect.right,
        borderBottom: cell.bottom === rect.bottom,
        borderLeft: cell.left === rect.left,
      },
    }
  })
}

/**
 * Sets attributes of every selected cell in one transaction.
 *
 * @param editor - the editor.
 * @param attributes - the new attributes of each cell, from the cell.
 * @returns `false`, changing nothing, outside a table.
 */
function updateCells(
  editor: Editor,
  attributes: (cell: SelectedCell) => Record<string, unknown>
): boolean {
  return editor
    .chain()
    .focus()
    .command(({ state, tr, dispatch }) => {
      const cells = selectedCells(state)
      if (cells.length === 0) {
        return false
      }
      if (dispatch) {
        for (const cell of cells) {
          setCellAttributes(tr, cell, attributes(cell))
        }
      }
      return true
    })
    .run()
}

/** Changes one cell's attributes; its type and marks stay. */
function setCellAttributes(
  tr: Transaction,
  cell: SelectedCell,
  attributes: Record<string, unknown>
): void {
  tr.setNodeMarkup(cell.pos, undefined, { ...cell.node.attrs, ...attributes })
}

/**
 * Applies a border preset to the selected cells (editor.md §4.5): `all`
 * gives every side of every cell the border, `outer` only the sides on the
 * edge of the selected rectangle, and `none` no side. A side without the
 * border is `none`, not left out, as the E1 golden file
 * `command-table-borders-none` stores it: a declaration that is left out
 * would let the public site's own table style draw the side.
 *
 * @param editor - the editor.
 * @param preset - the preset.
 * @returns `false`, changing nothing, outside a table.
 */
export function setCellBorders(editor: Editor, preset: BorderPreset): boolean {
  return updateCells(editor, ({ onEdge }) =>
    Object.fromEntries(
      SIDES.map((side) => [
        side,
        preset === "all" || (preset === "outer" && onEdge[side])
          ? CELL_BORDER
          : NO_BORDER,
      ])
    )
  )
}

/**
 * Whether every selected cell has an attribute's value.
 *
 * @param state - the editor's state.
 * @param attribute - the cell attribute, such as `whiteSpace`.
 * @param value - the value.
 * @returns `false` outside a table.
 */
export function cellsHave(
  state: EditorState,
  attribute: string,
  value: unknown
): boolean {
  const cells = selectedCells(state)
  return (
    cells.length > 0 &&
    cells.every((cell) => cell.node.attrs[attribute] === value)
  )
}

/**
 * Turns an attribute's value on in every selected cell, or off in all of
 * them when every one has it already: the wrap toggle (`whiteSpace:
 * nowrap`).
 *
 * @param editor - the editor.
 * @param attribute - the cell attribute.
 * @param value - the value that "on" means.
 * @returns `false`, changing nothing, outside a table.
 */
export function toggleCellAttribute(
  editor: Editor,
  attribute: string,
  value: string
): boolean {
  const off = cellsHave(editor.state, attribute, value)
  return updateCells(editor, () => ({ [attribute]: off ? null : value }))
}

/**
 * Sets an attribute of every selected cell: the fill and the vertical
 * alignment.
 *
 * @param editor - the editor.
 * @param attribute - the cell attribute.
 * @param value - the value; `null` takes it away.
 * @returns `false`, changing nothing, outside a table.
 */
export function setCellsAttribute(
  editor: Editor,
  attribute: string,
  value: string | null
): boolean {
  return updateCells(editor, () => ({ [attribute]: value }))
}
