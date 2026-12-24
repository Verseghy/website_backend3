/**
 * The document of a closed form (`closed-document.ts`): it refuses each change,
 * lets the selection move, and takes the two changes that nobody made in the
 * closed form.
 */
import { Editor } from "@tiptap/core"
import { Plugin } from "@tiptap/pm/state"
import StarterKit from "@tiptap/starter-kit"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import {
  changeEvenIfClosed,
  ClosedDocument,
  setDocumentClosed,
} from "./closed-document"

const BODY = "<p>Az udvar</p>"

/**
 * Makes an editor with {@link BODY}.
 *
 * @param extensions - its extensions beside the starter kit's.
 */
const open = (extensions = [ClosedDocument]) =>
  new Editor({
    element: document.createElement("div"),
    extensions: [StarterKit, ...extensions],
    content: BODY,
  })

let editor: Editor

beforeEach(() => {
  editor = open()
})
afterEach(() => {
  editor.destroy()
})

/** Puts a text at the start of the document. */
const insert = (text: string) => editor.commands.insertContentAt(1, text)

describe("setDocumentClosed", () => {
  it("leaves the document of a new editor open", () => {
    insert("Ma ")
    expect(editor.getHTML()).toBe("<p>Ma Az udvar</p>")
  })

  it("refuses every change of the document while it is closed, and tells nobody of one", () => {
    insert("Ma ")
    const onUpdate = vi.fn()
    editor.on("update", onUpdate)
    setDocumentClosed(editor, true)
    insert("Most ")
    editor.commands.undo()
    editor.commands.setContent("<p>Más</p>")
    editor.commands.toggleHeading({ level: 2 })
    editor.view.dispatch(editor.state.tr.insertText("x", 1))
    expect(editor.getHTML()).toBe("<p>Ma Az udvar</p>")
    expect(onUpdate).not.toHaveBeenCalled()
  })

  it("lets the selection move, and leaves the editor editable", () => {
    setDocumentClosed(editor, true)
    editor.commands.setTextSelection({ from: 1, to: 3 })
    expect(editor.state.selection).toMatchObject({ from: 1, to: 3 })
    expect(editor.isEditable).toBe(true)
  })

  it("opens the document again, with its history", () => {
    insert("Ma ")
    setDocumentClosed(editor, true)
    insert("Most ")
    setDocumentClosed(editor, false)
    editor.commands.undo()
    expect(editor.getHTML()).toBe(BODY)
    insert("Most ")
    expect(editor.getHTML()).toBe("<p>Most Az udvar</p>")
  })

  it("closes one editor, not the others", () => {
    const other = open()
    setDocumentClosed(other, true)
    insert("Ma ")
    expect(editor.getHTML()).toBe("<p>Ma Az udvar</p>")
    other.destroy()
  })

  it("leaves an editor without the extension as it is", () => {
    const plain = open([])
    setDocumentClosed(plain, true)
    plain.commands.insertContentAt(1, "Ma ")
    expect(plain.getHTML()).toBe("<p>Ma Az udvar</p>")
    plain.destroy()
  })
})

describe("changeEvenIfClosed", () => {
  it("makes the change in a closed document, answers what it returns, and leaves it closed", () => {
    setDocumentClosed(editor, true)
    expect(changeEvenIfClosed(editor, () => insert("Ma "))).toBe(true)
    expect(editor.getHTML()).toBe("<p>Ma Az udvar</p>")
    insert("Most ")
    expect(editor.getHTML()).toBe("<p>Ma Az udvar</p>")
  })

  it("lets through what another extension adds to the change", () => {
    editor.registerPlugin(
      new Plugin({
        appendTransaction: (transactions, _before, { tr, doc }) =>
          transactions.some(({ docChanged }) => docChanged) &&
          !doc.textContent.endsWith("!")
            ? tr.insertText("!", doc.content.size - 1)
            : null,
      })
    )
    setDocumentClosed(editor, true)
    changeEvenIfClosed(editor, () => insert("Ma "))
    expect(editor.getHTML()).toBe("<p>Ma Az udvar!</p>")
  })

  it("leaves the document closed after a change that fails", () => {
    setDocumentClosed(editor, true)
    expect(() =>
      changeEvenIfClosed(editor, () => {
        throw new Error("no change")
      })
    ).toThrow("no change")
    insert("Most ")
    expect(editor.getHTML()).toBe(BODY)
  })

  it("only makes the change in an open document, and in an editor without the extension", () => {
    changeEvenIfClosed(editor, () => insert("Ma "))
    insert("Most ")
    expect(editor.getHTML()).toBe("<p>Most Ma Az udvar</p>")
    const plain = open([])
    changeEvenIfClosed(plain, () => plain.commands.insertContentAt(1, "Ma "))
    expect(plain.getHTML()).toBe("<p>Ma Az udvar</p>")
    plain.destroy()
  })
})
