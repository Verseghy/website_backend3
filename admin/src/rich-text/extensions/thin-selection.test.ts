/**
 * The smaller document on which the lists, the headings and the alignments are
 * tried when only their answer is asked (`thin-selection.ts`): what is left out
 * and what stays, and that the answer is that of the whole document, over
 * random bodies whose blocks repeat. Over the committed bodies,
 * `whole-commands.test.ts` compares every answer with the command.
 */
import { Editor } from "@tiptap/core"
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import type { Selection } from "@tiptap/pm/state"
import {
  AllSelection,
  EditorState,
  NodeSelection,
  TextSelection,
} from "@tiptap/pm/state"
import { CellSelection, TableMap } from "@tiptap/pm/tables"
import fc from "fast-check"
import { afterAll, describe, expect, it } from "vitest"

import { CONTENT_V1_POLICY } from "../policy"
import { siteExtensions } from "../site-extensions"
import { thinSelection } from "./thin-selection"
import { MEDIA_BODIES } from "@/test/editor-fixtures"
import { storedHtmlHarness } from "@/test/stored-html"

const harness = storedHtmlHarness()
const editor = new Editor({
  element: null,
  extensions: siteExtensions({ policy: CONTENT_V1_POLICY }),
})
afterAll(() => {
  harness.destroy()
  editor.destroy()
})

/** The document of a stored body, in the editor's schema. */
const load = (html: string) =>
  editor.schema.nodeFromJSON(harness.load(html).toJSON())

/** A table of the given rows. */
const table = (rows: string) => `<table><tbody>${rows}</tbody></table>`

/** The texts of a document's text blocks. */
function texts(doc: ProseMirrorNode): string[] {
  const found: string[] = []
  doc.descendants((node) => {
    if (node.isTextblock) {
      found.push(node.textContent)
    }
  })
  return found
}

/** The positions in and before the blocks of a document, by kind. */
function places(doc: ProseMirrorNode) {
  const inText: number[] = []
  const nodes: number[] = []
  const cells: number[] = []
  doc.descendants((node, position) => {
    if (node.isTextblock) {
      inText.push(position + 1, position + 1 + node.content.size)
    }
    if (NodeSelection.isSelectable(node)) {
      nodes.push(position)
    }
    if (["tableCell", "tableHeader"].includes(node.type.name)) {
      cells.push(position)
    }
  })
  return { inText, nodes, cells }
}

describe("thinSelection", () => {
  it("gives back a document in which nothing repeats, or nothing is selected", () => {
    const doc = load("<p>a</p><p>b</p><p>c</p><p>d</p><p>e</p>")
    const cursor = TextSelection.create(doc, 1)
    expect(thinSelection(doc, cursor)).toEqual({ doc, selection: cursor })
    expect(thinSelection(doc, cursor).doc).toBe(doc)
    const mixed = load("<p>a</p><h2>b</h2><hr><p>c</p>")
    expect(thinSelection(mixed, new AllSelection(mixed)).doc).toBe(mixed)
  })

  it("keeps two blocks of a kind and the last one", () => {
    const doc = load(
      `${"<p>a</p><h2>b</h2>".repeat(20)}<h3>c</h3><ul>${"<li>d</li>".repeat(9)}</ul><p>e</p><p>f</p>`
    )
    const thinned = thinSelection(doc, new AllSelection(doc))
    expect(texts(thinned.doc)).toEqual([
      ...["a", "b", "a", "b", "c", "d", "d", "d", "f"],
    ])
    expect(thinned.selection).toBeInstanceOf(AllSelection)
    thinned.doc.check()
  })

  it("keeps what is selected in part or not at all, and both ends", () => {
    const doc = load(
      Array.from({ length: 12 }, (_, index) => `<p>${index}abc</p>`).join("")
    )
    const { inText } = places(doc)
    const thinned = thinSelection(
      doc,
      TextSelection.create(doc, inText[2 * 9] + 2, inText[2 * 2] + 1)
    )
    expect(texts(thinned.doc).map((text) => parseInt(text))).toEqual([
      ...[0, 1, 2, 3, 4, 8, 9, 10, 11],
    ])
    const { $anchor, $head } = thinned.selection
    expect([$anchor.parent.textContent, $anchor.parentOffset]).toEqual([
      ...["9abc", 2],
    ])
    expect([$head.parent.textContent, $head.parentOffset]).toEqual(["2abc", 1])
  })

  it("keeps the number of the blocks in a list item", () => {
    const item = `<li><p>a</p>${"<hr>".repeat(5)}<p>b</p></li>`
    const doc = load(`<ul>${item.repeat(9)}</ul>`)
    const { doc: small } = thinSelection(doc, new AllSelection(doc))
    const items = small.firstChild!.children
    expect(items.map((one) => one.childCount)).toEqual([7, 7, 7])
  })

  it("leaves out rows that differ in a cell's look alone", () => {
    const row = (_: unknown, index: number) =>
      `<tr><td style="background-color: rgb(${index}, 0, 0); height: ${20 + index}px">a</td><td>b</td></tr>`
    const doc = load(table(Array.from({ length: 9 }, row).join("")))
    const { doc: small } = thinSelection(doc, new AllSelection(doc))
    expect(small.firstChild!.childCount).toBe(3)
    small.check()
  })

  it("leaves out cells whose blocks repeat, in whatever row they are", () => {
    const row = (_: unknown, index: number) =>
      `<tr>${"<td><h2>a</h2></td>".repeat(1 + index)}<td><h3>b</h3></td></tr>`
    const rows = Array.from({ length: 4 }, row).join("")
    const doc = load(table(rows))
    const thinned = thinSelection(doc, new AllSelection(doc))
    expect(texts(thinned.doc).sort()).toEqual(["", "", "a", "a", "b", "b"])
    thinned.doc.check()
  })

  it("leaves out the rows of selected cells that repeat between its ends", () => {
    const row = "<tr><td>a</td><td><h2>b</h2></td><td>c</td></tr>"
    const doc = load(table(row.repeat(9)))
    const { cells } = places(doc)
    const { doc: small, selection } = thinSelection(
      doc,
      CellSelection.create(doc, cells[3 * 8 + 1], cells[0])
    )
    expect(texts(small)).toEqual([
      ...["a", "b", "c", "a", "b", "c", "a", "c", "b", "c"],
    ])
    expect(selection).toBeInstanceOf(CellSelection)
    expect(selection.ranges).toHaveLength(4 * 2)
    const { $anchorCell, $headCell } = selection as CellSelection
    expect([$anchorCell.index(-1), $anchorCell.index()]).toEqual([3, 1])
    expect([$headCell.index(-1), $headCell.index()]).toEqual([0, 0])
    small.check()
  })

  it("keeps the rows that a merged cell crosses, with rules in their cells", () => {
    const doc = load(
      table(
        `<tr><td rowspan="6">a</td><td>b</td><td>c</td></tr>${"<tr><td>d</td><td>e</td></tr>".repeat(5)}`
      )
    )
    const { cells } = places(doc)
    const { doc: small, selection } = thinSelection(
      doc,
      CellSelection.create(doc, cells[1], cells.at(-1)!)
    )
    expect(texts(small)).toEqual(["a", "b", "c", "d", "e"])
    expect(selection.ranges).toHaveLength(6 * 2)
    expect(TableMap.get(small.firstChild!).map).toHaveLength(6 * 3)
    small.check()
  })

  // A selection of whole rows gets a new head when the table changes: the last
  // cell of the row. A list is made there, so what it holds must stay.
  it("keeps what the cell holds to which the head of whole rows moves", () => {
    const doc = load(
      table(
        `<tr><td colspan="4">a</td></tr>${"<tr><td>b</td><td>c</td><td>d</td><td>e</td></tr>".repeat(2)}`
      )
    )
    const { cells } = places(doc)
    const { doc: small } = thinSelection(
      doc,
      CellSelection.create(doc, cells[0], cells[5])
    )
    expect(texts(small)).toEqual(["a", "b", "c", "b", "e"])
  })
})

/** A centred paragraph, and a table whose cells are centred like their text. */
const CENTRED = '<p style="text-align: center">e</p>'
const CENTRED_TABLE = table(
  `<tr><td style="text-align: center">${CENTRED}</td></tr>`.repeat(6)
)

/**
 * Random blocks: `block` is one, a table among them, `blocks` a few and
 * `table` a table alone. The rows of a table repeat, its cells may be merged,
 * and they differ in their look. Loading a table fills the gaps in its grid.
 */
const { block, table: tables } = fc.letrec<
  Record<"block" | "blocks" | "table", string>
>((tie) => ({
  block: fc.oneof(
    { maxDepth: 2, depthIdentifier: "block" },
    {
      weight: 5,
      arbitrary: fc.constantFrom(
        ...["<p>a</p>", "<p>b</p>", "<p></p>", "<h2>c</h2>", "<h3>d</h3>"],
        ...[CENTRED, '<h2 style="text-align: center">f</h2>', CENTRED_TABLE],
        ...["<hr>", "<hr>".repeat(5), MEDIA_BODIES.image]
      ),
    },
    {
      weight: 2,
      arbitrary: tie("blocks").map(
        (blocks) => `<blockquote>${blocks}</blockquote>`
      ),
    },
    {
      weight: 3,
      arbitrary: fc
        .tuple(
          fc.constantFrom("ul", "ol"),
          fc.array(tie("blocks"), { minLength: 1, maxLength: 3 })
        )
        .map(
          ([list, items]) =>
            `<${list}>${items.map((item) => `<li>${item}</li>`).join("")}</${list}>`
        ),
    },
    { weight: 1, arbitrary: tie("table") }
  ),
  blocks: fc
    .array(tie("block"), { minLength: 1, maxLength: 3 })
    .map((blocks) => blocks.join("")),
  table: fc
    .tuple(
      fc.integer({ min: 1, max: 4 }),
      fc.array(tie("blocks"), { minLength: 1, maxLength: 3 }),
      fc.array(
        fc.constantFrom(
          ...["", "", ' style="background-color: rgb(255, 0, 0)"'],
          ...[' colspan="2"', ' colspan="3"', ' rowspan="2"'],
          ' style="text-align: center"'
        ),
        { minLength: 1, maxLength: 5 }
      )
    )
    .map(([rows, cells, attributes]) =>
      table(
        Array.from({ length: rows }, (_row, row) => {
          const tds = cells.map((cell, column) => {
            const at = row * cells.length + column
            return `<td${attributes[at % attributes.length]}>${cell}</td>`
          })
          return `<tr>${tds.join("")}</tr>`
        }).join("")
      )
    ),
}))

/** A random body, whose blocks repeat up to four times. */
const bodies = fc
  .array(fc.tuple(block, fc.integer({ min: 1, max: 4 })), {
    minLength: 1,
    maxLength: 4,
  })
  .map((parts) => parts.map(([one, times]) => one.repeat(times)).join(""))

/** A selection of cells of one table, from any cell to another. */
function cellsOf(
  doc: ProseMirrorNode,
  cells: readonly number[],
  from: number,
  to: number
): CellSelection {
  const anchor = cells[from % cells.length]
  const tableOf = (cell: number) => doc.resolve(cell).before(-1)
  const others = cells.filter((cell) => tableOf(cell) === tableOf(anchor))
  return CellSelection.create(doc, anchor, others[to % others.length])
}

/** A selection of every kind that the document has, at random places. */
function selectionsOf(doc: ProseMirrorNode, picks: number[]): Selection[] {
  const { inText, nodes, cells } = places(doc)
  const pick = (of: readonly number[], which: number) =>
    of[picks[which] % of.length]
  const selections: Selection[] = [new AllSelection(doc)]
  if (inText.length > 0) {
    selections.push(
      TextSelection.create(doc, pick(inText, 0)),
      TextSelection.create(doc, pick(inText, 1), pick(inText, 2))
    )
  }
  if (nodes.length > 0) {
    selections.push(NodeSelection.create(doc, pick(nodes, 3)))
  }
  if (cells.length > 0) {
    selections.push(cellsOf(doc, cells, picks[4], picks[5]))
  }
  return selections
}

/** Expects every answer for a selection to be what the command does. */
function expectAnswers(doc: ProseMirrorNode, selection: Selection): void {
  for (const run of [
    (commands: Editor["commands"]) => commands.toggleBulletList(),
    (commands: Editor["commands"]) => commands.toggleOrderedList(),
    (commands: Editor["commands"]) => commands.toggleHeading({ level: 2 }),
    (commands: Editor["commands"]) => commands.toggleTextAlign("center"),
  ]) {
    editor.view.updateState(EditorState.create({ doc, selection }))
    const can = run(editor.can())
    run(editor.commands)
    expect(can).toBe(!editor.state.doc.eq(doc))
  }
}

describe("the answers on the smaller document", () => {
  it("are what the commands do on the whole one", () => {
    fc.assert(
      fc.property(
        bodies,
        fc.array(fc.nat(), { minLength: 6, maxLength: 6 }),
        (html, picks) => {
          const doc = load(html)
          for (const selection of selectionsOf(doc, picks)) {
            expectAnswers(doc, selection)
          }
        }
      ),
      { numRuns: 30 }
    )
  })

  // TipTap does not take such an item apart to its end.
  it("are no for a list that an item with many rules is in the way of", () => {
    const body = `<ul><li><p>a</p>${"<hr>".repeat(5)}<p>b</p></li></ul><p>c</p>`
    const doc = load(body)
    const selection = new AllSelection(doc)
    expectAnswers(doc, selection)
    editor.view.updateState(EditorState.create({ doc, selection }))
    expect(editor.can().toggleBulletList()).toBe(false)
  })

  // Whether an alignment is on is a matter of sizes, which are others on the
  // smaller document.
  it.each([
    [
      "no where the alignment is set again",
      `<ul>${`<li>${CENTRED}</li>`.repeat(3)}</ul>`,
      false,
    ],
    [
      "yes where it is taken off a text with a table",
      CENTRED.repeat(9) + CENTRED_TABLE,
      true,
    ],
  ])("are %s", (_name, body, answer) => {
    const doc = load(body)
    const selection = new AllSelection(doc)
    expectAnswers(doc, selection)
    editor.view.updateState(EditorState.create({ doc, selection }))
    expect(editor.can().toggleTextAlign("center")).toBe(answer)
  })

  it("are what the commands do on the selected cells of a table", () => {
    fc.assert(
      fc.property(
        tables,
        fc.array(fc.tuple(fc.nat(), fc.nat()), { minLength: 5, maxLength: 5 }),
        (html, picks) => {
          const doc = load(html)
          const { cells } = places(doc)
          for (const [from, to] of picks) {
            expectAnswers(doc, cellsOf(doc, cells, from, to))
          }
        }
      ),
      { numRuns: 30 }
    )
  })
})
