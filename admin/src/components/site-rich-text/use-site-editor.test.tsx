/**
 * The body editor's link with the form (editor.md §4.5, §6 P-fix, §12.4):
 * a stored body loads byte for byte and tells the form nothing, every E1
 * golden body included; an edit sends its stored HTML and an edit back to
 * the stored body sends `undefined`, also after the same body was read
 * again for a newer version; a body that the form holds (a revision's copy)
 * is canonicalised at once, and over a refused stored body it is a change
 * even when it is empty; a save keeps the document while the new version is
 * read; and the loss of each load is measured.
 */
import type { Editor } from "@tiptap/core"
import { EditorContent } from "@tiptap/react"
import { act, render, waitFor } from "@testing-library/react"
import { useEffect, useRef, useState } from "react"
import { afterAll, describe, expect, it } from "vitest"

import type { LostFact } from "@/rich-text/loss-guard"
import { editorGoldenFiles } from "@/test/golden-e1"
import { storedHtmlHarness } from "@/test/stored-html"

import { SEND_DELAY_MS, storedHtmlOf, useSiteEditor } from "./use-site-editor"

/** A headless `J`, for the expected canonical forms. */
const harness = storedHtmlHarness()

afterAll(() => {
  harness.destroy()
})

/** A canonical body with a heading and a table. */
const STORED =
  '<h2>Órarend</h2><table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr><td>hétfő</td><td style="text-align: center">matek</td></tr></tbody></table>'

/** What the page around the hook holds, and how a test changes it. */
interface Mounted {
  /** Every value that the hook gave the form, in order. */
  readonly changes: (string | undefined)[]
  /** The editor, once it is made. */
  readonly editor: () => Editor
  /** The form's value now. */
  readonly value: () => string | undefined
  /** The loss of the last load and the ref beside it. */
  readonly loss: () => {
    readonly state: readonly LostFact[]
    readonly ref: readonly LostFact[]
  }
  /** Sets the stored body and the form's value in one render. */
  readonly set: (next: {
    readonly stored?: string | null | undefined
    readonly value?: string | undefined
    readonly editable?: boolean
    readonly refused?: boolean
  }) => void
}

/**
 * Mounts the hook in a page that holds the stored body and the form's value,
 * as the post form does.
 *
 * @param stored - the stored body at first.
 * @param value - the form's value at first.
 * @param refused - whether the server refused the stored body, which it then
 *   serves as `""`.
 * @returns the page's controls.
 */
function mountEditor(
  stored: string | null | undefined,
  value?: string,
  refused = false
): Mounted {
  const changes: (string | undefined)[] = []
  let editor: Editor | null = null
  let held: string | undefined = value
  let lost: { state: readonly LostFact[]; ref: readonly LostFact[] } = {
    state: [],
    ref: [],
  }
  let update: (next: {
    stored: string | null | undefined
    value: string | undefined
    editable: boolean
    refused: boolean
  }) => void = () => {}
  let current = { stored, value, editable: true, refused }

  function Page() {
    const [state, setState] = useState(current)
    update = setState
    const lossRef = useRef<readonly LostFact[]>([])
    const result = useSiteEditor({
      stored: state.stored,
      value: state.value,
      editable: state.editable,
      refused: state.refused,
      lossRef,
      onChange: (next) => {
        changes.push(next)
        current = { ...current, value: next }
        held = next
        setState(current)
      },
    })
    useEffect(() => {
      editor = result.editor
      lost = { state: result.loss, ref: lossRef.current }
      held = state.value
    })
    return <EditorContent editor={result.editor} />
  }

  render(<Page />)
  return {
    changes,
    editor: () => {
      if (editor === null) {
        throw new Error("The editor was not made.")
      }
      return editor
    },
    value: () => held,
    loss: () => lost,
    set: (next) => {
      current = { ...current, ...next }
      act(() => update(current))
    },
  }
}

describe("useSiteEditor", () => {
  it("loads every E1 golden body byte for byte, and tells the form nothing", () => {
    // P-fix (editor.md §6): a load and a save without changes change nothing.
    const golden = editorGoldenFiles(harness)
    expect(golden.size).toBeGreaterThan(100)
    const page = mountEditor("")
    for (const [name, html] of golden) {
      page.set({ stored: html })
      expect({ name, html: storedHtmlOf(page.editor()) }).toEqual({
        name,
        html,
      })
      expect({ name, loss: page.loss().state }).toEqual({ name, loss: [] })
    }
    expect(page.changes).toEqual([])
    expect(page.value()).toBeUndefined()
  })

  it("shows nothing while the body is read, and loads it once it comes", () => {
    const page = mountEditor(undefined)
    expect(page.editor().isEmpty).toBe(true)
    page.set({ stored: STORED })
    expect(storedHtmlOf(page.editor())).toBe(STORED)
    expect(page.changes).toEqual([])
  })

  it("shows a record without a body, and a refused one, as the empty body", () => {
    for (const stored of [null, ""]) {
      const page = mountEditor(stored)
      expect(storedHtmlOf(page.editor())).toBe("<p></p>")
      expect(page.changes).toEqual([])
    }
  })

  it("sends the stored HTML of an edit, and undefined once the edit is undone", async () => {
    const page = mountEditor(STORED)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("Új ").run()
    })
    const edited = storedHtmlOf(page.editor())
    expect(edited).toBe(STORED.replace("<h2>Ó", "<h2>Új Ó"))
    // The first send of a fresh editor goes out at once.
    expect(page.changes).toEqual([edited])
    expect(page.value()).toBe(edited)
    act(() => {
      page.editor().commands.undo()
    })
    await waitFor(() => {
      expect(page.changes).toEqual([edited, undefined])
    })
    expect(page.value()).toBeUndefined()
    // The form's undefined loads nothing: the document stays as it is.
    expect(storedHtmlOf(page.editor())).toBe(STORED)
  })

  it("loads a body that the form holds, and sends the editor's form of it at once", () => {
    // editor.md §12.4: a revision's display copy is canonicalised as it loads.
    const copy = "<p>Régi <strong>h</strong><strong>ír</strong></p>"
    const page = mountEditor(STORED)
    page.set({ value: copy })
    expect(page.changes).toEqual(["<p>Régi <strong>hír</strong></p>"])
    expect(page.value()).toBe(harness.J(copy))
    expect(page.loss().state).toEqual([])
  })

  it("takes a body that the form holds as no change when its form is the stored body's", () => {
    const stored = "<p>Régi <strong>hír</strong></p>"
    const page = mountEditor(stored)
    page.set({ value: "<p>Régi <strong>h</strong><strong>ír</strong></p>" })
    expect(page.changes).toEqual([undefined])
    expect(page.value()).toBeUndefined()
    expect(storedHtmlOf(page.editor())).toBe(stored)
  })

  it("takes a body that the form holds as no change when it is the stored body as served", () => {
    // A revision's copy that equals the stored body, which the editor shows
    // already, and the empty body of a version without one (the input's
    // `null` becomes `""`) over a record without a body or an empty one.
    for (const [stored, copy] of [
      [STORED, STORED],
      [
        "<p>Régi <strong>h</strong><strong>ír</strong></p>",
        "<p>Régi <strong>h</strong><strong>ír</strong></p>",
      ],
      [null, ""],
      ["", ""],
    ] as const) {
      const page = mountEditor(stored)
      page.set({ value: copy })
      expect({ stored, changes: page.changes }).toEqual({
        stored,
        changes: [undefined],
      })
      expect(page.value()).toBeUndefined()
    }
  })

  it("sends the empty body of a version without one over a stored body", () => {
    const page = mountEditor(STORED)
    page.set({ value: "" })
    expect(page.changes).toEqual(["<p></p>"])
    expect(page.value()).toBe("<p></p>")
  })

  it("loads the stored body again when the form's body goes back to undefined", () => {
    // „Betöltés visszavonása” of a loaded revision.
    const page = mountEditor(STORED)
    page.set({ value: "<p>Régi hír</p>" })
    expect(page.changes).toEqual([])
    page.set({ value: undefined })
    expect(storedHtmlOf(page.editor())).toBe(STORED)
    expect(page.changes).toEqual([])
  })

  it("keeps the document while a saved version is read, and takes the answer as the stored body", async () => {
    const page = mountEditor(STORED)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("Új ").run()
    })
    const saved = storedHtmlOf(page.editor())
    // The save resets the form and moves the version: nothing is read yet.
    page.set({ value: undefined, stored: undefined })
    expect(storedHtmlOf(page.editor())).toBe(saved)
    // The server stored what the editor wrote.
    page.set({ stored: saved })
    expect(storedHtmlOf(page.editor())).toBe(saved)
    expect(page.changes).toEqual([saved])
    // An edit and its removal come back to the saved body: no change. (Not
    // an undo, which would group the edit with the one before the save.)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("x").run()
    })
    act(() => {
      page.editor().commands.deleteRange({ from: 1, to: 2 })
    })
    // Once the throttle has sent what waits: the edit, if it went out
    // before its removal, and then the body as no change.
    await act(
      () => new Promise((resolve) => setTimeout(resolve, SEND_DELAY_MS * 3))
    )
    expect(page.value()).toBeUndefined()
    expect([saved, undefined]).toContain(page.changes.at(-1))
  })

  it("loads a stored body that differs from what it sent, as the server stored it", () => {
    const page = mountEditor(STORED)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("Új ").run()
    })
    page.set({ value: undefined, stored: undefined })
    page.set({ stored: "<p>Más</p>" })
    expect(storedHtmlOf(page.editor())).toBe("<p>Más</p>")
  })

  it("knows the same stored body read again after the version moved, so an edit back to it is no change", async () => {
    // Another editor's save of the other fields moves the version, and the
    // body of the newer version is read: unchanged, canonical or not.
    for (const stored of [
      STORED,
      "<p>Régi <strong>h</strong><strong>ír</strong></p>",
    ]) {
      const page = mountEditor(stored)
      page.set({ stored: undefined })
      page.set({ stored })
      const shown = storedHtmlOf(page.editor())
      expect(shown).toBe(harness.J(stored))
      act(() => {
        page.editor().chain().setTextSelection(1).insertContent("x").run()
      })
      act(() => {
        page.editor().commands.deleteRange({ from: 1, to: 2 })
      })
      await act(
        () => new Promise((resolve) => setTimeout(resolve, SEND_DELAY_MS * 3))
      )
      expect(storedHtmlOf(page.editor())).toBe(shown)
      expect({ stored, value: page.value() }).toEqual({
        stored,
        value: undefined,
      })
      expect({ stored, last: page.changes.at(-1) }).toEqual({
        stored,
        last: undefined,
      })
    }
  })

  it("sends a body that the form holds over a refused stored body, even an empty one", () => {
    // The empty body of a version without one, or an empty copy, over a
    // body that the server refused to serve: the refused body is not the
    // empty document that the editor shows in its place.
    for (const copy of ["", "<p></p>"]) {
      const page = mountEditor("", undefined, true)
      page.set({ value: copy })
      expect({ copy, value: page.value() }).toEqual({ copy, value: "<p></p>" })
    }
  })

  it("takes an edit back to the empty document over a refused stored body as no change", async () => {
    const page = mountEditor("", undefined, true)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("x").run()
    })
    expect(page.value()).toBe("<p>x</p>")
    act(() => {
      page.editor().commands.deleteRange({ from: 1, to: 2 })
    })
    await act(
      () => new Promise((resolve) => setTimeout(resolve, SEND_DELAY_MS * 3))
    )
    expect(page.value()).toBeUndefined()
  })

  it("measures what a load loses, in its state and in the ref", () => {
    const page = mountEditor('<p><span style="font-family: Arial">x</span></p>')
    const lost = [
      { kind: "element", tag: "span", name: null, count: 1 },
      { kind: "attribute", tag: "span", name: "style", count: 1 },
      { kind: "property", tag: "span", name: "font-family", count: 1 },
    ]
    expect(page.loss().state).toEqual(lost)
    expect(page.loss().ref).toEqual(lost)
    // Nothing is sent for it: the form saves no body until one is typed.
    expect(page.changes).toEqual([])
    page.set({ stored: STORED })
    expect(page.loss().state).toEqual([])
  })

  it("makes the document read only and editable again", () => {
    const page = mountEditor(STORED)
    page.set({ editable: false })
    expect(page.editor().isEditable).toBe(false)
    page.set({ editable: true })
    expect(page.editor().isEditable).toBe(true)
  })
})
