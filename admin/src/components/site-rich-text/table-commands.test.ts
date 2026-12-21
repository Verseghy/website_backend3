/**
 * The table commands of the body editor's toolbar that TipTap lacks
 * (editor.md §4.5): the border presets over a cell selection, the cell
 * attribute toggles, and their refusal outside a table. Each is checked on
 * the stored HTML, which is what a save keeps.
 */
import type { Editor } from "@tiptap/core"
import { CellSelection } from "@tiptap/pm/tables"
import { afterEach, beforeEach, describe, expect, it } from "vitest"

import { storedHtmlHarness, type StoredHtmlHarness } from "@/test/stored-html"

import {
  cellsHave,
  selectedCells,
  setCellBorders,
  setCellsAttribute,
  toggleCellAttribute,
} from "./table-commands"

let harness: StoredHtmlHarness

beforeEach(() => {
  harness = storedHtmlHarness()
})

afterEach(() => {
  harness.destroy()
})

/** The table's own style and its body's, as the serialiser writes them. */
const TABLE =
  '<table style="border-collapse: collapse; max-width: fit-content">'
const TBODY = '<tbody style="display: table-row-group">'

/** A table of 3 rows of 3 cells named a to i. */
const GRID = `${TABLE}${TBODY}<tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td><td>e</td><td>f</td></tr><tr><td>g</td><td>h</td><td>i</td></tr></tbody></table>`

/** The positions of the cells, in document order. */
function cells(editor: Editor): number[] {
  const found: number[] = []
  editor.state.doc.descendants((node, position) => {
    if (node.type.spec.tableRole === "cell") {
      found.push(position)
    }
    return true
  })
  return found
}

/** Selects the cells from index `anchor` to `head` in document order. */
function select(editor: Editor, anchor: number, head: number): void {
  const at = cells(editor)
  editor.view.dispatch(
    editor.state.tr.setSelection(
      CellSelection.create(editor.state.doc, at[anchor], at[head])
    )
  )
}

/** The style of each cell of the stored HTML, in document order. */
function cellStyles(html: string): (string | null)[] {
  const holder = document.createElement("div")
  holder.innerHTML = html
  return [...holder.querySelectorAll("td, th")].map((cell) =>
    cell.getAttribute("style")
  )
}

/** The four sides with one value, in the serialiser's order. */
const sides = (value: string) =>
  `border-bottom: ${value}; border-left: ${value}; border-right: ${value}; border-top: ${value}`

describe("setCellBorders", () => {
  it("gives every side of every selected cell the border", () => {
    harness.load(GRID)
    select(harness.editor, 0, 4)
    expect(setCellBorders(harness.editor, "all")).toBe(true)
    const solid = sides("1px solid #000000")
    expect(cellStyles(harness.save(harness.editor.state.doc))).toEqual([
      solid,
      solid,
      null,
      solid,
      solid,
      null,
      null,
      null,
      null,
    ])
  })

  it("draws only the outer sides of the selected rectangle", () => {
    harness.load(GRID)
    select(harness.editor, 0, 4)
    setCellBorders(harness.editor, "outer")
    const solid = "1px solid #000000"
    const style = (
      top: boolean,
      right: boolean,
      bottom: boolean,
      left: boolean
    ) =>
      `border-bottom: ${bottom ? solid : "none"}; border-left: ${left ? solid : "none"}; border-right: ${right ? solid : "none"}; border-top: ${top ? solid : "none"}`
    expect(cellStyles(harness.save(harness.editor.state.doc))).toEqual([
      style(true, false, false, true),
      style(true, true, false, false),
      null,
      style(false, false, true, true),
      style(false, true, true, false),
      null,
      null,
      null,
      null,
    ])
  })

  it("takes every side away, as the golden file of the preset stores it", () => {
    harness.load(GRID)
    select(harness.editor, 0, 1)
    setCellBorders(harness.editor, "all")
    setCellBorders(harness.editor, "none")
    expect(
      cellStyles(harness.save(harness.editor.state.doc)).slice(0, 3)
    ).toEqual([sides("none"), sides("none"), null])
  })

  it("applies to the cell of the cursor", () => {
    harness.load(GRID)
    harness.editor.commands.setTextSelection(cells(harness.editor)[8] + 2)
    setCellBorders(harness.editor, "outer")
    expect(cellStyles(harness.save(harness.editor.state.doc))[8]).toBe(
      sides("1px solid #000000")
    )
  })

  it("changes nothing outside a table", () => {
    harness.load("<p>szöveg</p>")
    expect(setCellBorders(harness.editor, "all")).toBe(false)
    expect(harness.save(harness.editor.state.doc)).toBe("<p>szöveg</p>")
  })
})

describe("the cell attribute commands", () => {
  it("fills the selected cells and takes the fill away", () => {
    harness.load(GRID)
    select(harness.editor, 1, 2)
    expect(
      setCellsAttribute(harness.editor, "backgroundColor", "#fff2cc")
    ).toBe(true)
    expect(
      cellStyles(harness.save(harness.editor.state.doc)).slice(0, 3)
    ).toEqual([null, "background-color: #fff2cc", "background-color: #fff2cc"])
    expect(cellsHave(harness.editor.state, "backgroundColor", "#fff2cc")).toBe(
      true
    )
    setCellsAttribute(harness.editor, "backgroundColor", null)
    expect(harness.save(harness.editor.state.doc)).toBe(GRID)
  })

  it("turns the wrap off in every selected cell, and on again when all have it off", () => {
    harness.load(GRID)
    select(harness.editor, 0, 1)
    toggleCellAttribute(harness.editor, "whiteSpace", "nowrap")
    expect(
      cellStyles(harness.save(harness.editor.state.doc)).slice(0, 2)
    ).toEqual(["white-space: nowrap", "white-space: nowrap"])
    // One cell more, without it: the toggle sets it in all of them first.
    select(harness.editor, 0, 2)
    expect(cellsHave(harness.editor.state, "whiteSpace", "nowrap")).toBe(false)
    toggleCellAttribute(harness.editor, "whiteSpace", "nowrap")
    expect(cellsHave(harness.editor.state, "whiteSpace", "nowrap")).toBe(true)
    toggleCellAttribute(harness.editor, "whiteSpace", "nowrap")
    expect(harness.save(harness.editor.state.doc)).toBe(GRID)
  })

  it("aligns the selected cells vertically", () => {
    harness.load(GRID)
    select(harness.editor, 3, 3)
    setCellsAttribute(harness.editor, "verticalAlign", "middle")
    expect(cellStyles(harness.save(harness.editor.state.doc))[3]).toBe(
      "vertical-align: middle"
    )
  })

  it("finds no cell and changes nothing outside a table", () => {
    harness.load("<p>szöveg</p>")
    expect(selectedCells(harness.editor.state)).toEqual([])
    expect(cellsHave(harness.editor.state, "whiteSpace", "nowrap")).toBe(false)
    expect(toggleCellAttribute(harness.editor, "whiteSpace", "nowrap")).toBe(
      false
    )
    expect(setCellsAttribute(harness.editor, "verticalAlign", "top")).toBe(
      false
    )
  })

  it("names each selected cell's place on the edge of the selection", () => {
    harness.load(GRID)
    select(harness.editor, 4, 8)
    expect(
      selectedCells(harness.editor.state).map(({ node, onEdge }) => [
        node.textContent,
        onEdge,
      ])
    ).toEqual([
      [
        "e",
        {
          borderTop: true,
          borderRight: false,
          borderBottom: false,
          borderLeft: true,
        },
      ],
      [
        "f",
        {
          borderTop: true,
          borderRight: true,
          borderBottom: false,
          borderLeft: false,
        },
      ],
      [
        "h",
        {
          borderTop: false,
          borderRight: false,
          borderBottom: true,
          borderLeft: true,
        },
      ],
      [
        "i",
        {
          borderTop: false,
          borderRight: true,
          borderBottom: true,
          borderLeft: false,
        },
      ],
    ])
  })
})
