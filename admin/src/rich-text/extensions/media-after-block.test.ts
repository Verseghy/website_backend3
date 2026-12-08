/** Where pasted and dropped media go that cannot go in place (editor.md §5.3). */
import { Editor } from "@tiptap/core"
import { Fragment, Slice } from "@tiptap/pm/model"
import { afterAll, describe, expect, it } from "vitest"

import { loadDocument } from "../load-document"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"
import {
  afterTopLevelBlock,
  dropMediaAfterBlock,
  pasteMediaAfterBlock,
  splitMedia,
} from "./media-after-block"
import { pasteEvent } from "@/test/site-schema"

const policy = CONTENT_V1_POLICY
const editor = new Editor({
  element: document.createElement("div"),
  extensions: siteExtensions({ policy }),
})
afterAll(() => editor.destroy())

const { schema } = editor
const image = (name: string) =>
  schema.nodes.siteImage.create({ src: `/storage/uploads/${name}.jpg` })
const paragraph = (text: string) =>
  schema.nodes.paragraph.create(null, text === "" ? null : schema.text(text))
const A = image("a")
const B = image("b")

/** The stored body, each image as `[name]`. */
const save = (doc = editor.state.doc) =>
  toStoredHtml(doc, { policy, document }).replace(
    /<p><img src="\/storage\/uploads\/([a-z]+)\.jpg"[^>]*><\/p>/g,
    "[$1]"
  )

/** The position just after the document's first `x`. */
function afterX(): number {
  let found = -1
  editor.state.doc.descendants((node, pos) => {
    if (found < 0 && node.text?.includes("x")) {
      found = pos + node.text.indexOf("x") + 1
    }
  })
  return found
}

describe("splitMedia", () => {
  it("leaves a slice without media as it is", () => {
    const slice = new Slice(
      Fragment.from([paragraph("1"), paragraph("2")]),
      1,
      1
    )
    expect(splitMedia(slice)).toEqual({ media: [], rest: slice })
  })

  it("has nothing left of a slice of media", () => {
    const { media, rest } = splitMedia(new Slice(Fragment.from([A, B]), 0, 0))
    expect(media).toEqual([A, B])
    expect(rest).toBe(Slice.empty)
  })

  it.each<[string, Slice, [number, number]]>([
    [
      "keeps the open ends around media in the middle",
      new Slice(Fragment.from([paragraph("1"), A, paragraph("2")]), 1, 0),
      [1, 0],
    ],
    [
      "opens the text after leading media",
      new Slice(Fragment.from([A, paragraph("1")]), 0, 0),
      [1, 0],
    ],
    [
      "opens the text before trailing media",
      new Slice(Fragment.from([paragraph("1"), A]), 0, 0),
      [0, 1],
    ],
    [
      "never opens a table",
      new Slice(
        Fragment.from([
          A,
          schema.nodes.table.create(
            null,
            schema.nodes.tableRow.create(
              null,
              schema.nodes.tableCell.create(null, paragraph("1"))
            )
          ),
          B,
        ]),
        0,
        0
      ),
      [0, 0],
    ],
  ])("%s", (_name, slice, open) => {
    const { rest } = splitMedia(slice)
    expect([rest.openStart, rest.openEnd]).toEqual(open)
  })
})

it("afterTopLevelBlock is the end of the block, or the place between blocks", () => {
  loadDocument(editor, "<ul><li>x</li></ul><p>b</p>")
  const { doc } = editor.state
  const end = doc.firstChild!.nodeSize
  expect(afterTopLevelBlock(doc.resolve(afterX()))).toBe(end)
  expect(afterTopLevelBlock(doc.resolve(end))).toBe(end)
})

describe.each([
  ["h2", "<h2>%</h2>"],
  ["li", "<ul><li>%</li><li>y</li></ul>"],
  ["blockquote", "<blockquote>%</blockquote>"],
  [
    "td",
    '<table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr><td>%</td><td>y</td></tr></tbody></table>',
  ],
])("in a %s", (from, block) => {
  const media = new Slice(Fragment.from([A, B]), 0, 0)
  const mixed = new Slice(Fragment.from([A, paragraph("1"), B]), 0, 0)

  it.each<[string, Slice, string]>([
    ["media alone", media, "xz"],
    ["text between media", mixed, "x1z"],
  ])(
    "pastes and drops %s: the media go after the block, in order",
    (_name, slice, text) => {
      loadDocument(editor, `${block.replace("%", "xz")}<p>utána</p>`)
      const at = afterX()
      editor.commands.setTextSelection(at)
      for (const placed of [
        pasteMediaAfterBlock(editor.state, pasteEvent({}), slice),
        dropMediaAfterBlock(editor.state, at, slice),
      ]) {
        expect(save(placed!.tr.doc)).toBe(
          `${block.replace("%", text)}[a][b]<p>utána</p>`
        )
        expect(placed!.moved).toEqual([
          { media: "image", from },
          { media: "image", from },
        ])
        // TipTap's paste rules must not run over the text in between.
        expect(placed!.tr.getMeta("uiEvent")).toBeUndefined()
        expect(placed!.tr.getMeta("preventAutolink")).toBe(true)
      }
    }
  )

  it("replaces the selected text with media alone, as any paste does", () => {
    loadDocument(editor, block.replace("%", "xz"))
    editor.commands.setTextSelection({ from: afterX(), to: afterX() + 1 })
    const placed = pasteMediaAfterBlock(editor.state, pasteEvent({}), media)
    expect(save(placed!.tr.doc)).toBe(`${block.replace("%", "x")}[a][b]`)
  })

  it("leaves a slice without media to ProseMirror", () => {
    loadDocument(editor, block.replace("%", "xz"))
    editor.commands.setTextSelection(afterX())
    const text = new Slice(Fragment.from(paragraph("1")), 1, 1)
    expect(pasteMediaAfterBlock(editor.state, pasteEvent({}), text)).toBeNull()
    expect(dropMediaAfterBlock(editor.state, afterX(), text)).toBeNull()
  })
})

it("drops a block beside the heading it is dropped in, as ProseMirror does", () => {
  loadDocument(editor, "<h2>xz</h2>")
  const rule = schema.nodes.horizontalRule.create()
  const slice = new Slice(Fragment.from([A, rule]), 0, 0)
  const placed = dropMediaAfterBlock(editor.state, afterX(), slice)
  expect(save(placed!.tr.doc)).toBe("<hr><h2>xz</h2>[a]")
})

it("leaves media to ProseMirror in a top-level paragraph", () => {
  loadDocument(editor, "<p>xz</p>")
  editor.commands.setTextSelection(afterX())
  const slice = new Slice(Fragment.from(A), 0, 0)
  expect(pasteMediaAfterBlock(editor.state, pasteEvent({}), slice)).toBeNull()
  expect(dropMediaAfterBlock(editor.state, afterX(), slice)).toBeNull()
})
