/**
 * The picture rules of editor.md §5.3 on the editor's whole paste path: the
 * regression rows "No outside picture is pasted", "Excel picture of the
 * range", "Internal copy and paste (15f)", "Paste into a cell" and "Pictures
 * in structure" of §13.5. Runs under jsdom (`npm test`) and in Chromium,
 * Firefox and WebKit (`npm run test:browser`).
 */
import { Editor } from "@tiptap/core"
import { closeHistory } from "@tiptap/pm/history"
import { CellSelection } from "@tiptap/pm/tables"
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"

import type { EditorNotice } from "../extensions/editor-notice"
import { PASTE_NOTICES } from "../extensions/office-paste"
import { loadDocument } from "../load-document"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"
import { clipboardPasteEvent, pasteFixtures } from "@/test/paste-fixtures"

const policy = CONTENT_V1_POLICY
const notices: EditorNotice[] = []
const uploadFiles = vi.fn()
const editor = new Editor({
  element: document.createElement("div"),
  extensions: siteExtensions({
    policy,
    notify: (notice) => notices.push(notice),
    uploadFiles,
  }),
})
afterAll(() => editor.destroy())
beforeEach(() => {
  notices.length = 0
  uploadFiles.mockClear()
})

const save = () => toStoredHtml(editor.state.doc, { policy, document })
const J = (html: string) => {
  loadDocument(editor, html)
  return save()
}
const report = () => editor.storage.officePaste.report
const png = () => new File(["x"], "image.png", { type: "image/png" })

/** The position of the first text `text` in the document. */
function find(text: string): number {
  let found = -1
  editor.state.doc.descendants((node, pos) => {
    const index = node.isText ? (node.text ?? "").indexOf(text) : -1
    if (found < 0 && index >= 0) {
      found = pos + index
    }
  })
  expect(found, text).toBeGreaterThan(0)
  return found
}

/** Pastes into the editor where its selection is, and saves. */
function pasteHere(data: Record<string, string>, files: File[] = []): string {
  editor.view.dom.dispatchEvent(clipboardPasteEvent(data, files))
  return save()
}

/** Pastes into an empty body. */
function paste(data: Record<string, string>, files: File[] = []): string {
  loadDocument(editor, "<p></p>")
  editor.commands.setTextSelection(1)
  return pasteHere(data, files)
}

/** Copies or cuts the selection, and returns the clipboard's formats. */
function take(type: "copy" | "cut"): Record<string, string> {
  const data: Record<string, string> = {}
  editor.view.dom.dispatchEvent(
    Object.assign(new Event(type), {
      clipboardData: {
        clearData: () => {},
        setData: (format: string, value: string) => {
          data[format] = value
        },
      },
    })
  )
  expect(data["text/html"]).toContain("data-pm-slice")
  return data
}

const table = (...cells: string[]) =>
  `<table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr>${cells.map((cell) => `<td>${cell}</td>`).join("")}</tr></tbody></table>`
const IMAGE =
  '<p><img src="/storage/uploads/a%20(1).jpg" alt="Az aula" width="350" height="495" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 350px"></p>'
const VIDEO =
  '<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ"></iframe>'

describe("no outside picture is pasted", () => {
  const word = pasteFixtures().find(
    ({ name }) => name === "generic-word-pictures"
  )!.html

  it.each<[string, Record<string, string>, boolean]>([
    ["Word HTML with file: images and VML", { "text/html": word }, false],
    ["a data: image", { "text/html": 'a<img src="data:image/png,x">' }, false],
    ["a blob: image", { "text/html": 'a<img src="blob:x">' }, false],
    [
      "a web page's image and picture",
      {
        "text/html":
          'a<img src="https://example.org/a.jpg"><picture><img src="b.jpg"></picture>',
      },
      false,
    ],
    [
      "an image copied on a web page, which brings its file",
      { "text/html": '<img src="https://example.org/a.jpg">' },
      true,
    ],
    ["only a PNG file", {}, true],
    ["text and a PNG file", { "text/plain": "a" }, true],
    [
      "a forged editor clipboard with a foreign image",
      {
        "text/html":
          '<p data-pm-slice="0 0 []"><img src="https://evil.example/a.jpg"></p><p>a</p>',
      },
      false,
    ],
  ])("from %s, with one notice", (_name, data, file) => {
    const fetch = vi.spyOn(globalThis, "fetch")
    const stored = paste(data, file ? [png()] : [])
    expect(stored).not.toContain("<img")
    expect(stored).not.toContain("invented")
    expect(notices).toEqual([PASTE_NOTICES.pictures])
    expect(report()?.files.ignored).toBe(file ? 1 : 0)
    expect(uploadFiles).not.toHaveBeenCalled()
    expect(fetch).not.toHaveBeenCalled()
    expect(J(stored)).toBe(stored)
  })

  it.each<[string, Record<string, string>]>([
    ["a file", {}],
    ["a picture", { "text/html": '<p><img src="a.jpg"></p>' }],
    [
      "a list of pictures",
      {
        "text/html":
          '<ul><li><a href="/1"><img src="a.jpg"></a></li><li><img src="b.jpg"></li></ul>',
      },
    ],
    [
      "a table of pictures, with an empty paragraph after it",
      {
        "text/html":
          '<table><tr><td><img src="a.jpg"></td><td></td></tr></table><p>&nbsp;</p>',
      },
    ],
  ])(
    "a paste of only %s is consumed and keeps the selection",
    (_name, data) => {
      loadDocument(editor, "<p>abc</p>")
      editor.commands.setTextSelection({ from: 1, to: 3 })
      const event = clipboardPasteEvent(data, [png()])
      const prevented = vi.spyOn(event, "preventDefault")
      editor.view.dom.dispatchEvent(event)
      expect(save()).toBe("<p>abc</p>")
      expect(prevented).toHaveBeenCalled()
    }
  )

  it("does not count a picture that the source hid", () => {
    expect(
      paste({
        "text/html":
          '<p>a<img src="https://t.example/p.gif" style="display:none"></p>',
      })
    ).toBe("<p>a</p>")
    expect(report()?.pictures).toEqual({ removed: 0, kept: 0 })
    expect(notices).toEqual([])
  })

  it("keeps the paragraphs around a block that held only a picture", () => {
    const picture = '<img src="https://example.org/a.jpg">'
    for (const block of [
      `<p>${picture}</p>`,
      `<figure>${picture}</figure>`,
      // With an empty container of the source's own beside it.
      `<div>${picture}</div><div class="clear"></div>`,
    ]) {
      expect(
        paste({ "text/html": `<article>Egy.${block}Kettő.</article>` })
      ).toBe("<p>Egy.</p><p>Kettő.</p>")
      expect(paste({ "text/html": `<ul><li>Egy${block}Kettő</li></ul>` })).toBe(
        "<ul><li><p>Egy</p><p>Kettő</p></li></ul>"
      )
    }
  })

  it("takes an emptied item out of a bulleted list, not out of a numbered one", () => {
    const items = '<li>a</li><li><img src="a.jpg"></li><li>b</li>'
    expect(paste({ "text/html": `<ul>${items}</ul>` })).toBe(
      "<ul><li>a</li><li>b</li></ul>"
    )
    const numbered = paste({ "text/html": `<ol>${items}</ol>` })
    expect(numbered).toBe("<ol><li>a</li><li></li><li>b</li></ol>")
    expect(J(numbered)).toBe(numbered)
    for (const list of ["ul", "ol"]) {
      expect(
        paste({
          "text/html": `<p>a</p><${list}><li><img src="a.jpg"></li></${list}><p>b</p>`,
        })
      ).toBe("<p>a</p><p>b</p>")
    }
  })

  it("inserts an Excel range of empty cells, whose picture is a file", () => {
    const stored = paste(
      { "text/html": "<table><tr><td></td><td></td></tr></table>" },
      [png()]
    )
    expect(stored.match(/<td/g)).toHaveLength(2)
    expect(notices).toEqual([])
  })

  it("ignores Excel's picture of the range without a notice", () => {
    const stored = paste(
      {
        "text/html":
          '<html xmlns:x="urn:schemas-microsoft-com:office:excel"><body><table><!--StartFragment--><tr><td>1</td></tr><!--EndFragment--></table></body></html>',
        "text/plain": "1",
      },
      [png()]
    )
    expect(stored.match(/<table/g)).toHaveLength(1)
    expect(stored).not.toContain("<img")
    expect(notices).toEqual([])
    expect(report()?.files.ignored).toBe(1)
  })

  it("leaves structure whole: no split table or list, no empty paragraph", () => {
    const picture = '<img src="file:///invented/a.png">'
    const stored = paste({
      "text/html": `<p>a ${picture} b</p><table><tr><td>${picture}</td><td>c</td></tr></table><ul><li>d</li><li>${picture}e</li></ul><p>${picture}</p><p>f</p>`,
    })
    expect(stored.match(/<table/g)).toHaveLength(1)
    expect(stored.match(/<ul/g)).toHaveLength(1)
    expect(stored).not.toContain("<p></p>")
    expect(report()?.pictures).toEqual({ removed: 4, kept: 0 })
    expect(J(stored)).toBe(stored)
  })
})

describe("the editor's own images (15f)", () => {
  it("copies and pastes an image with its address, alt text and size", () => {
    loadDocument(editor, `${IMAGE}<p>a</p>`)
    editor.commands.setNodeSelection(0)
    const data = take("copy")
    editor.commands.setTextSelection(find("a") + 1)
    expect(pasteHere(data)).toBe(`${IMAGE}<p>a</p>${IMAGE}`)
    expect(report()?.pictures).toEqual({ removed: 0, kept: 1 })
    expect(notices).toEqual([])
  })

  it("moves an image with cut and paste", () => {
    loadDocument(editor, `${IMAGE}<p>a</p>`)
    editor.commands.setNodeSelection(0)
    const data = take("cut")
    expect(save()).toBe("<p>a</p>")
    editor.commands.setTextSelection(find("a") + 1)
    expect(pasteHere(data)).toBe(`<p>a</p>${IMAGE}`)
    expect(notices).toEqual([])
  })

  it("copies a whole body with a styled table and an image unchanged", () => {
    const body = `<p>a</p>${table("b").replace("<td>", '<td style="background-color: #ffff00; border-bottom: 1px solid #000000; border-left: 1px solid #000000; border-right: 1px solid #000000; border-top: 1px solid #000000; text-align: center">')}${IMAGE}<p>c</p>`
    loadDocument(editor, body)
    editor.commands.selectAll()
    expect(paste(take("copy"))).toBe(body)
  })
})

describe("media pasted where media cannot go", () => {
  const body = `${table("x", "**y**")}<p>utána</p>`

  it("puts an image after the table, and one undo takes the paste back", () => {
    loadDocument(editor, `${IMAGE}${body}`)
    editor.commands.setNodeSelection(0)
    const data = take("copy")
    editor.commands.setTextSelection(find("x") + 1)
    // An undo step of its own, apart from the earlier tests' pastes.
    editor.view.dispatch(closeHistory(editor.state.tr))
    expect(pasteHere(data)).toBe(
      `${IMAGE}${table("x", "**y**")}${IMAGE}<p>utána</p>`
    )
    expect(notices).toEqual([PASTE_NOTICES.mediaBelow])
    expect(report()?.moved.media).toEqual([{ media: "image", from: "td" }])
    editor.commands.undo()
    expect(save()).toBe(`${IMAGE}${body}`)
  })

  it("keeps the text in the cell, the embed after the table, and the other cells as they were", () => {
    loadDocument(editor, body)
    editor.commands.setTextSelection(find("x") + 1)
    const stored = pasteHere({ "text/html": `<p>1</p>${VIDEO}<p>2</p>` })
    expect(stored).toContain(
      "<td><p>x1</p><p>2</p></td><td>**y**</td></tr></tbody></table><p data-youtube-video"
    )
    expect(stored.match(/<table/g)).toHaveLength(1)
    expect(report()?.moved.media).toEqual([{ media: "youtube", from: "td" }])
    expect(notices).toEqual([PASTE_NOTICES.mediaBelow])
    expect(J(stored)).toBe(stored)
  })

  it("shows the picture notice before the one about the placed media", () => {
    loadDocument(editor, body)
    editor.commands.setTextSelection(find("x") + 1)
    pasteHere({ "text/html": `${VIDEO}${VIDEO}<img src="a.jpg">` })
    expect(notices).toEqual([PASTE_NOTICES.pictures, PASTE_NOTICES.mediaBelow])
  })

  it("says nothing about media that step 11a takes out of pasted content", () => {
    const stored = paste({
      "text/html": `<ul><li>a</li><li>${VIDEO}b</li></ul>`,
    })
    expect(stored).toMatch(/^<p data-youtube-video="">.*<\/p><ul>/)
    expect(report()?.moved.media).toEqual([{ media: "youtube", from: "li" }])
    expect(notices).toEqual([])
  })

  it("pastes outside content into the cell without its picture, with the notice", () => {
    loadDocument(editor, body)
    editor.commands.setTextSelection(find("x") + 1)
    expect(
      pasteHere({ "text/html": 'z<img src="https://a.example/a.jpg">' })
    ).toBe(`${table("xz", "**y**")}<p>utána</p>`)
    expect(notices).toEqual([PASTE_NOTICES.pictures])
  })

  it("fills selected cells with the text, and pasted cells with cells", () => {
    for (const [html, cells] of [
      [`${VIDEO}<p>1</p>`, ["1", "1"]],
      [`${VIDEO}<table><tr><td>1</td><td>2</td></tr></table>`, ["1", "2"]],
    ] as const) {
      loadDocument(editor, body)
      const { tr, doc } = editor.state
      editor.view.dispatch(
        tr.setSelection(
          CellSelection.create(doc, find("x") - 2, find("**y**") - 2)
        )
      )
      const stored = pasteHere({ "text/html": html })
      expect(stored.match(/<table/g)).toHaveLength(1)
      const read = new DOMParser().parseFromString(stored, "text/html")
      expect(
        [...read.querySelectorAll("td")].map((cell) => cell.textContent)
      ).toEqual(cells)
      expect(read.querySelector("table + p[data-youtube-video]")).not.toBeNull()
    }
  })
})
