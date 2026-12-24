import { Editor } from "@tiptap/core"
import { GapCursor } from "@tiptap/pm/gapcursor"
import { closeHistory, redoDepth, undoDepth } from "@tiptap/pm/history"
import { AllSelection, NodeSelection, TextSelection } from "@tiptap/pm/state"
import { afterEach, describe, expect, it } from "vitest"

import { loadDocument } from "./load-document"
import { CONTENT_V1_POLICY } from "./policy"
import { siteExtensions } from "./site-extensions"
import { editorGoldenFiles } from "@/test/golden-e1"
import { renderHtml } from "@/test/site-schema"
import { storedHtmlHarness } from "@/test/stored-html"

describe("loadDocument", () => {
  let editor: Editor | undefined

  afterEach(() => {
    if (editor && !editor.isDestroyed) {
      editor.destroy()
    }
    editor = undefined
  })

  function createEditor(): Editor {
    editor = new Editor({
      element: document.createElement("div"),
      extensions: siteExtensions({ policy: CONTENT_V1_POLICY }),
    })
    return editor
  }

  const html = (target: Editor) =>
    renderHtml(target.schema, target.state.doc).innerHTML

  // setContent alone autolinks the last word of the first of several
  // blocks, so these bodies would gain a link on load.
  const urlBodies = [
    "<p>Lásd example.org</p><p>Vége</p>",
    "<p>Lásd https://example.org/</p><p>Vége</p>",
    "<ul><li><p>example.org</p></li><li><p>Vége</p></li></ul>",
  ]

  it.each(urlBodies)("creates no link when it loads %s", (body) => {
    const target = createEditor()
    loadDocument(target, body)
    expect(html(target)).toBe(body)
  })

  it("is needed: a plain setContent links the same bodies", () => {
    const target = createEditor()
    for (const body of urlBodies) {
      target.commands.setContent(body)
      expect(html(target)).toContain("<a ")
    }
  })

  // The server keeps an empty href and an `a` without href (adding target
  // and rel), so a stored body can hold either; loading it must keep the
  // link (editor.md §6, P-fix).
  it.each([
    '<p><a target="_blank" rel="noopener noreferrer" href="">Lásd</a></p>',
    '<p><a target="_blank" rel="noopener noreferrer">Lásd</a></p>',
  ])("keeps the link of %s", (body) => {
    const target = createEditor()
    loadDocument(target, body)
    expect(html(target)).toBe(body)
  })

  // A body without text loaded while the whole old document was selected,
  // as it is when the document is one rule: TipTap's clearDocument plugin
  // turned its first block into a plain paragraph.
  const emptyFirstBlocks = [
    '<h3 style="text-align: center"></h3>',
    "<h2></h2><ul><li><p></p></li></ul>",
    '<p style="text-align: right"></p>',
  ]

  it.each(emptyFirstBlocks)(
    "loads %s the same whatever the editor showed before",
    (body) => {
      const target = createEditor()
      for (const before of [
        "<hr>",
        "<hr><p>a</p>",
        "<ul><li>a</li></ul>",
        "",
      ]) {
        loadDocument(target, before)
        loadDocument(target, body)
        expect(html(target), before).toBe(body)
      }
    }
  )

  it("is needed: a plain setContent after a lone rule loses the first block's type", () => {
    const target = createEditor()
    for (const body of emptyFirstBlocks) {
      target.commands.setContent("<hr>")
      target.commands.setContent(body)
      expect(html(target)).not.toBe(body)
    }
  })

  it("keeps source indentation out of the document", () => {
    const target = createEditor()
    loadDocument(target, "<p>Első</p>\n    <p>Második</p>\n")
    expect(html(target)).toBe("<p>Első</p><p>Második</p>")
  })

  it("loads an empty body as one empty paragraph", () => {
    const target = createEditor()
    loadDocument(target, "")
    expect(html(target)).toBe("<p></p>")
  })

  it("is not undone by the first undo", () => {
    const target = createEditor()
    loadDocument(target, "<p>Betöltve</p>")
    expect(target.commands.undo()).toBe(false)
    expect(html(target)).toBe("<p>Betöltve</p>")
    target.commands.focus("end")
    target.commands.insertContent("!")
    expect(target.commands.undo()).toBe(true)
    expect(html(target)).toBe("<p>Betöltve</p>")
  })

  const IMAGE = '<p><img src="/storage/uploads/a.jpg" alt="Az udvar"></p>'

  // ProseMirror selects the node that a document ends with, as a whole.
  it.each([
    ["an image", `<p>Első</p><p>Vége</p>${IMAGE}`, "Vége"],
    ["two images", `<p>Vége</p>${IMAGE}${IMAGE}`, "Vége"],
    ["a rule", "<p>Vége</p><hr>", "Vége"],
    [
      "an image after a table",
      `<table><tbody><tr><td>Cella</td></tr></tbody></table>${IMAGE}`,
      "Cella",
    ],
    ["text", `${IMAGE}<p>Vége</p>`, "Vége"],
  ])(
    "puts the cursor after the last text of a body that ends with %s",
    (_end, body, before) => {
      const target = createEditor()
      loadDocument(target, body)
      const { selection } = target.state
      expect(selection).toBeInstanceOf(TextSelection)
      expect(selection.empty).toBe(true)
      expect(selection.$from.nodeBefore?.text).toBe(before)
      // The toolbar's text buttons are open, and a key deletes no image.
      expect(target.can().toggleBold()).toBe(true)
      target.commands.insertContent("!")
      expect(target.state.doc.textContent).toContain(`${before}!`)
      expect(html(target).split("<img").length).toBe(body.split("<img").length)
    }
  )

  it("is needed: a plain setContent selects the image at the end", () => {
    const target = createEditor()
    target.commands.setContent(`<p>Vége</p>${IMAGE}`)
    expect(target.state.selection).toBeInstanceOf(NodeSelection)
    expect(target.can().toggleBold()).toBe(false)
  })

  it.each([
    ["an image", IMAGE],
    ["images", IMAGE + IMAGE],
    ["a rule", "<hr>"],
  ])(
    "puts the gap cursor after a body of only %s, where typing replaces nothing",
    (_name, body) => {
      const target = createEditor()
      loadDocument(target, body)
      expect(target.state.selection).toBeInstanceOf(GapCursor)
      const loaded = html(target)
      target.view.dispatch(target.state.tr.insertText("Új"))
      expect(html(target)).toBe(`${loaded}<p>Új</p>`)
    }
  )

  // ProseMirror maps these two into the new document as what they were.
  it.each<[string, string, (target: Editor) => void]>([
    [
      "the whole document was selected",
      "<p>Régi</p>",
      (target) => {
        target.commands.selectAll()
        expect(target.state.selection).toBeInstanceOf(AllSelection)
      },
    ],
    [
      "the cursor stood in the gap after an image",
      IMAGE,
      (target) => {
        expect(target.state.selection).toBeInstanceOf(GapCursor)
      },
    ],
  ])(
    "puts the cursor after the last text when %s before the load",
    (_selection, before, select) => {
      const target = createEditor()
      loadDocument(target, before)
      select(target)
      loadDocument(target, `<p>Új</p><p>Vége</p>${IMAGE}`)
      const loaded = html(target)
      const { selection } = target.state
      expect(selection).toBeInstanceOf(TextSelection)
      expect(selection.empty).toBe(true)
      expect(selection.$from.nodeBefore?.text).toBe("Vége")
      expect(target.can().toggleBold()).toBe(true)
      // One key adds to the body and replaces nothing of it.
      target.view.dispatch(target.state.tr.insertText("!"))
      expect(html(target)).toBe(loaded.replace("Vége", "Vége!"))
    }
  )

  it("selects nothing in any body that the editor stores (E1), whatever was selected before", () => {
    const target = createEditor()
    const harness = storedHtmlHarness()
    const files = editorGoldenFiles(harness)
    harness.destroy()
    expect(files.size).toBeGreaterThan(0)
    for (const [name, body] of files) {
      loadDocument(target, body)
      const { selection } = target.state
      expect(selection.empty, name).toBe(true)
      expect(
        selection instanceof TextSelection || selection instanceof GapCursor,
        name
      ).toBe(true)
      target.commands.selectAll()
    }
  })

  it("starts a new undo history, so that no undo brings back a part of the body before", () => {
    const target = createEditor()
    loadDocument(target, `<p>Első</p>${IMAGE}`)
    // Undone after the load, this step would put the image at the end of the
    // new body.
    target.commands.setNodeSelection(target.state.doc.content.size - 1)
    target.commands.deleteSelection()
    // Two steps, not one group of quick edits.
    target.view.dispatch(closeHistory(target.state.tr))
    target.commands.insertContent("<p>Új</p>")
    target.commands.undo()
    expect(undoDepth(target.state)).toBeGreaterThan(0)
    expect(redoDepth(target.state)).toBeGreaterThan(0)
    loadDocument(target, "<p>Tárolt</p>")
    expect(undoDepth(target.state)).toBe(0)
    expect(redoDepth(target.state)).toBe(0)
    expect(target.commands.undo()).toBe(false)
    expect(target.commands.redo()).toBe(false)
    expect(html(target)).toBe("<p>Tárolt</p>")
    // The new history works, back to the loaded body.
    target.commands.insertContent("!")
    expect(target.commands.undo()).toBe(true)
    expect(html(target)).toBe("<p>Tárolt</p>")
  })

  it("keeps the other plugins and their order when it starts a new history", () => {
    const target = createEditor()
    loadDocument(target, "<p>Első</p>")
    const plugins = [...target.state.plugins]
    target.commands.insertContent("x")
    loadDocument(target, "<p>Második</p>")
    expect(target.state.plugins).toEqual(plugins)
  })

  it.each<[string, (target: Editor) => void, string]>([
    [
      "a body that is not a string",
      (target) => loadDocument(target, null as unknown as string),
      "loadDocument: html must be the stored body as a string, not object.",
    ],
    [
      "a destroyed editor",
      (target) => {
        target.destroy()
        loadDocument(target, "<p>x</p>")
      },
      "loadDocument: the editor is destroyed",
    ],
  ])("refuses %s", (_name, call, message) => {
    const target = createEditor()
    expect(() => call(target)).toThrow(TypeError)
    expect(() => call(target)).toThrow(message)
  })
})
