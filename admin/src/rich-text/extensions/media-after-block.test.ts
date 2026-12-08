/** Where pasted and dropped media go that cannot go in place (editor.md §5.3). */
import { Editor } from "@tiptap/core"
import { Fragment, Slice } from "@tiptap/pm/model"
import fc from "fast-check"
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

describe("a drag inside the editor", () => {
  /** Selects from just before `from` to just before `to`. */
  const select = (from: string, to: string) => {
    const find = (text: string) => {
      let found = -1
      editor.state.doc.descendants((node, pos) => {
        if (found < 0 && node.text?.includes(text)) {
          found = pos + node.text.indexOf(text)
        }
      })
      return found
    }
    editor.commands.setTextSelection({ from: find(from), to: find(to) })
    return editor.state.selection.content()
  }
  const IMAGE = '<p><img src="/storage/uploads/a.jpg" alt="kép"></p>'

  it("of media alone is ProseMirror's", () => {
    loadDocument(editor, "<ul><li>xz</li></ul>")
    const slice = new Slice(Fragment.from([A, B]), 0, 0)
    for (const origin of ["move", "copy"] as const) {
      expect(
        dropMediaAfterBlock(editor.state, afterX(), slice, origin)
      ).toBeNull()
    }
  })

  it("is ProseMirror's when the move joins the place to a paragraph", () => {
    loadDocument(editor, `<p>ab</p>${IMAGE}<h2>cdxz</h2>`)
    const slice = select("b", "d")
    expect(
      dropMediaAfterBlock(editor.state, afterX(), slice, "move")
    ).toBeNull()
    expect(
      save(dropMediaAfterBlock(editor.state, afterX(), slice, "copy")!.tr.doc)
    ).toBe("<p>ab</p>[a]<h2>cdxb</h2><h2>cz</h2>[a]")
  })

  // The place is in a top-level paragraph until the selection is taken out,
  // which joins the rest of that paragraph to the block it starts in.
  it.each([
    ["a heading", "<h2>ab</h2>", null],
    ["a list item", "<ul><li>ab</li></ul>", null],
    ["a quote", "<blockquote>ab</blockquote>", null],
    ["a cell", "<table><tr><td>q</td><td>ab</td></tr></table>", "td"],
    [
      "a list in a cell",
      "<table><tr><td><ul><li>ab</li></ul></td></tr></table>",
      "li",
    ],
  ])(
    "from %s to further along the paragraph it ends in follows the rule only in a table",
    (_name, block, from) => {
      loadDocument(editor, `${block}${IMAGE}<p>cdxz</p><p>e</p>`)
      const slice = select("b", "d")
      const drop = (origin: "move" | "copy") =>
        dropMediaAfterBlock(editor.state, afterX(), slice, origin)
      expect(drop("move")?.moved).toEqual(
        from === null ? undefined : [{ media: "image", from }]
      )
      // A copy joins nothing: the paragraph stays a place for media.
      expect(drop("copy")).toBeNull()
    }
  )

  it("changes nothing when it is dropped on itself, in a cell too", () => {
    loadDocument(
      editor,
      `<table><tr><td>xz</td><td>b</td></tr></table>${IMAGE}<p>cd</p>`
    )
    const slice = select("z", "d")
    const { from, to } = editor.state.selection
    for (let pos = from; pos <= to; pos += 1) {
      const placed = dropMediaAfterBlock(editor.state, pos, slice, "move")
      expect(placed?.tr.docChanged).toBe(false)
      expect(placed?.moved).toEqual([])
    }
  })

  it("never cuts a block in two, and keeps all text and media", () => {
    const block = fc.constantFrom(
      "<p>ab</p>",
      "<h2>cd</h2>",
      IMAGE,
      "<ul><li>ef</li><li>gh</li></ul>",
      "<ol><li>ij</li><li><p>kl</p><p>mn</p></li></ol>",
      "<blockquote><p>op</p><p>qr</p></blockquote>",
      "<table><tr><td>st</td><td>uv</td></tr></table>"
    )
    const blocks = fc.array(block, { maxLength: 4 })
    const count = (doc = editor.state.doc) => {
      const nodes: Record<string, number> = {}
      const letters: string[] = []
      doc.descendants(({ type, text }) => {
        letters.push(...(text ?? ""))
        if (
          ["siteImage", "table", "blockquote"].includes(type.name) ||
          type.name.endsWith("List")
        ) {
          nodes[type.name] = (nodes[type.name] ?? 0) + 1
        }
      })
      return { nodes, letters: letters.sort().join("") }
    }
    let placements = 0
    fc.assert(
      fc.property(
        blocks,
        blocks,
        blocks,
        fc.nat(),
        (before, inside, after, at) => {
          // The selection starts and ends in paragraphs, so it takes whole
          // lists, quotes and tables along, and their number must not change.
          loadDocument(
            editor,
            `${before.join("")}<p>12</p>${IMAGE}${inside.join("")}<p>34</p>${after.join("")}`
          )
          const slice = select("2", "4")
          const { doc, selection } = editor.state
          const places: number[] = []
          doc.descendants((node, pos) => {
            for (let i = 0; node.isTextblock && i <= node.content.size; i++) {
              places.push(pos + 1 + i)
            }
          })
          const pos = places[at % places.length]
          const placed = dropMediaAfterBlock(editor.state, pos, slice, "move")
          if (placed === null) {
            expect(doc.resolve(pos).depth).toBe(1)
            return
          }
          placed.tr.doc.check()
          expect(count(placed.tr.doc)).toEqual(count())
          if (pos < selection.from || pos > selection.to) {
            placements += 1
            expect(placed.moved.length).toBeGreaterThan(0)
          }
        }
      )
    )
    expect(placements).toBeGreaterThan(0)
  })
})

it("leaves media to ProseMirror in a top-level paragraph", () => {
  loadDocument(editor, "<p>xz</p>")
  editor.commands.setTextSelection(afterX())
  const slice = new Slice(Fragment.from(A), 0, 0)
  expect(pasteMediaAfterBlock(editor.state, pasteEvent({}), slice)).toBeNull()
  expect(dropMediaAfterBlock(editor.state, afterX(), slice)).toBeNull()
})
