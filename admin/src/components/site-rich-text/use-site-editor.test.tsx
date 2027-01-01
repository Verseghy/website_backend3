/**
 * The body editor's link with the form (editor.md §4.5, §6 P-fix, §12.4):
 * a stored body loads byte for byte and tells the form nothing, every E1
 * golden body included; an edit sends its stored HTML and an edit back to
 * the stored body sends `undefined`, also after the same body was read
 * again for a newer version; a body that the form holds (a revision's copy)
 * is canonicalised at once, and over a refused stored body it is a change
 * even when it is empty; a save keeps the document while the new version is
 * read; the loss of each load is measured; and only typing in the text waits
 * before the form gets it, never past anything else that happens on the page
 * and never lost to a new stored body, an undo during a save included. A
 * change that comes between a render and its effects keeps the document, the
 * cursor and the undo steps as they are. While the form is closed the document
 * takes no change and no file.
 */
import type { Editor } from "@tiptap/core"
import { undoDepth } from "@tiptap/pm/history"
import { EditorContent } from "@tiptap/react"
import { act, fireEvent, render } from "@testing-library/react"
import { useEffect, useLayoutEffect, useRef, useState } from "react"
import {
  afterAll,
  afterEach,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest"

import type { LostFact } from "@/rich-text/loss-guard"
import { editorGoldenFiles } from "@/test/golden-e1"
import { storedHtmlHarness } from "@/test/stored-html"

import {
  SEND_DELAY_MS,
  storedHtmlOf,
  useSiteEditor,
  type SiteEditorOptions,
} from "./use-site-editor"

/** A headless `J`, for the expected canonical forms. */
const harness = storedHtmlHarness()

afterAll(() => {
  harness.destroy()
})

/** A canonical body with a heading and a table. */
const STORED =
  '<h2>Órarend</h2><table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr><td>hétfő</td><td style="text-align: center">matek</td></tr></tbody></table>'

/** A stored body that the editor writes as {@link STORED}. */
const OTHER_SPELLING = STORED.replace("text-align: center", "text-align:center")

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
  /**
   * Sets the stored body and the form's value in one render; `rendered` runs
   * right after it, before the hook's effects.
   */
  readonly set: (
    next: {
      readonly stored?: string | null | undefined
      readonly value?: string | undefined
      readonly editable?: boolean
      readonly refused?: boolean
      readonly saving?: boolean
      readonly closed?: boolean
    },
    rendered?: () => void
  ) => void
  /**
   * Runs `rendered` once, right after the first render whose form value is
   * `value`, before that render's effects: where a key may come in a browser,
   * which runs them only when it has nothing more urgent to do.
   */
  readonly onceRendered: (
    value: string | undefined,
    rendered: () => void
  ) => void
}

/**
 * Mounts the hook in a page that holds the stored body and the form's value,
 * as the post form does.
 *
 * @param stored - the stored body at first.
 * @param value - the form's value at first.
 * @param refused - whether the server refused the stored body, which it then
 *   serves as `""`.
 * @param uploadImage - sends a file; without it the editor takes none.
 * @returns the page's controls.
 */
function mountEditor(
  stored: string | null | undefined,
  value?: string,
  refused = false,
  uploadImage?: SiteEditorOptions["uploadImage"]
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
    saving: boolean
    closed: boolean
  }) => void = () => {}
  let current = {
    stored,
    value,
    editable: true,
    refused,
    saving: false,
    closed: false,
  }
  let afterRender: (() => void) | undefined
  let awaited:
    { readonly value: string | undefined; readonly run: () => void } | undefined

  function Page() {
    const [state, setState] = useState(current)
    update = setState
    const lossRef = useRef<readonly LostFact[]>([])
    const result = useSiteEditor({
      stored: state.stored,
      value: state.value,
      editable: state.editable,
      refused: state.refused,
      saving: state.saving,
      closed: state.closed,
      uploadImage,
      mayUpload: true,
      lossRef,
      onChange: (next) => {
        changes.push(next)
        current = { ...current, value: next }
        held = next
        setState(current)
      },
    })
    useLayoutEffect(() => {
      const run = afterRender
      afterRender = undefined
      run?.()
      if (awaited !== undefined && awaited.value === state.value) {
        const { run: runOnce } = awaited
        awaited = undefined
        runOnce()
      }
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
    set: (next, rendered) => {
      current = { ...current, ...next }
      afterRender = rendered
      act(() => update(current))
    },
    onceRendered: (awaitedValue, run) => {
      awaited = { value: awaitedValue, run }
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

  it("sends the stored HTML of an edit, and undefined once the edit is undone", () => {
    const page = mountEditor(STORED)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("Új ").run()
    })
    const edited = storedHtmlOf(page.editor())
    expect(edited).toBe(STORED.replace("<h2>Ó", "<h2>Új Ó"))
    expect(page.changes).toEqual([edited])
    expect(page.value()).toBe(edited)
    act(() => {
      page.editor().commands.undo()
    })
    expect(page.changes).toEqual([edited, undefined])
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

  it("keeps the document while a saved version is read, and takes the answer as the stored body", () => {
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
    expect(page.value()).toBeUndefined()
    expect(page.changes).toEqual([saved, expect.any(String), undefined])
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

  it("knows the same stored body read again after the version moved, so an edit back to it is no change", () => {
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

  it("takes an edit back to the empty document over a refused stored body as no change", () => {
    const page = mountEditor("", undefined, true)
    act(() => {
      page.editor().chain().setTextSelection(1).insertContent("x").run()
    })
    expect(page.value()).toBe("<p>x</p>")
    act(() => {
      page.editor().commands.deleteRange({ from: 1, to: 2 })
    })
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

describe("what waits before the form gets it", () => {
  // Nothing here depends on the speed of the machine: the clock stands still
  // unless a test moves it.
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  /** The stored body with `text` typed at its start. */
  const typed = (text: string) => STORED.replace("<h2>", `<h2>${text}`)

  /**
   * Types one letter after another at the start of the text, which has the
   * focus.
   *
   * @param page - the page of {@link mountEditor}.
   * @param letters - what is typed.
   */
  function typeLetters(page: Mounted, letters: string): void {
    act(() => page.editor().view.focus())
    for (const letter of letters) {
      act(() => {
        page.editor().commands.insertContent(letter)
      })
    }
  }

  /**
   * Mounts the editor with a letter that the form holds and one that waits.
   *
   * @param stored - the stored body, which the editor writes as {@link STORED}.
   * @returns the page.
   */
  function mountWaiting(stored = STORED): Mounted {
    const page = mountEditor(stored)
    act(() => {
      page.editor().commands.setTextSelection(1)
    })
    typeLetters(page, "ab")
    expect(storedHtmlOf(page.editor())).toBe(typed("ab"))
    expect(page.changes).toEqual([typed("a")])
    return page
  }

  it("lets typing wait over the change that the form holds, until the delay is over", () => {
    const page = mountWaiting()
    typeLetters(page, "c")
    act(() => {
      vi.advanceTimersByTime(SEND_DELAY_MS - 1)
    })
    expect(page.changes).toEqual([typed("a")])
    act(() => {
      vi.advanceTimersByTime(1)
    })
    expect(page.changes).toEqual([typed("a"), typed("abc")])
  })

  it("sends what waits when the text loses the focus", () => {
    const page = mountWaiting()
    act(() => page.editor().view.dom.blur())
    expect(page.value()).toBe(typed("ab"))
  })

  it.each(["click", "submit"] as const)(
    "sends what waits before the handler of a %s that leaves the focus in the text",
    (type) => {
      const page = mountWaiting()
      const form = document.createElement("form")
      let read: string | undefined
      form.addEventListener(
        type,
        (event) => {
          event.preventDefault()
          read = page.changes.at(-1)
        },
        true
      )
      document.body.append(form)
      fireEvent[type](form)
      form.remove()
      expect(read).toBe(typed("ab"))
      expect(page.editor().view.hasFocus()).toBe(true)
    }
  )

  it("lets no change wait that is not typed into the text", () => {
    // A toolbar's or a dialog's change, or an upload that ends while the
    // focus is elsewhere: it may be on a button that goes with the change.
    const page = mountEditor(STORED)
    act(() => {
      page.editor().commands.insertContentAt(1, "a")
      page.editor().commands.insertContentAt(1, "b")
    })
    expect(page.changes).toEqual([typed("a"), typed("ba")])
  })

  it("takes back a change that the page has not rendered yet", () => {
    const page = mountEditor(STORED)
    act(() => {
      page.editor().commands.insertContentAt(1, "a")
      page.editor().commands.deleteRange({ from: 1, to: 2 })
    })
    expect(page.changes).toEqual([typed("a"), undefined])
    expect(page.value()).toBeUndefined()
  })

  it("lets no typing wait while a save is under way, or while the form holds no change", () => {
    const page = mountWaiting()
    page.set({ saving: true })
    typeLetters(page, "c")
    expect(page.value()).toBe(typed("abc"))
    // The save's answer: the form holds no change of the body any more.
    page.set({ saving: false, value: undefined, stored: typed("abc") })
    typeLetters(page, "d")
    expect(page.value()).toBe(typed("abcd"))
  })

  it("lets no typing wait from the moment that the page shows the save, before its effects", () => {
    const page = mountWaiting()
    act(() => page.editor().view.dom.blur())
    act(() => page.editor().view.focus())
    page.set({ saving: true }, () => {
      page.editor().commands.insertContent("c")
    })
    expect(page.value()).toBe(typed("abc"))
  })

  it.each([
    ["is refused", [{ saving: false }], undefined],
    [
      "kept the body, which is read again",
      [{ saving: false, stored: undefined }, { stored: OTHER_SPELLING }],
      undefined,
    ],
    ["stored the sent body", [{ saving: false, stored: typed("ab") }], STORED],
    ["stored another body", [{ saving: false, stored: "<p>Más</p>" }], STORED],
    [
      "stored another body, which is read",
      [{ saving: false, stored: undefined }, { stored: "<p>Más</p>" }],
      STORED,
    ],
  ] as const)(
    "takes an undo during a save as a change until the save %s",
    (_name, steps, value) => {
      const page = mountWaiting(OTHER_SPELLING)
      act(() => page.editor().view.dom.blur())
      page.set({ saving: true })
      act(() => {
        page.editor().commands.deleteRange({ from: 1, to: 3 })
      })
      expect(page.value()).toBe(STORED)
      for (const step of steps) {
        page.set(step)
      }
      expect(storedHtmlOf(page.editor())).toBe(STORED)
      expect(page.value()).toBe(value)
    }
  )

  it("still knows the saved body after a sentence that was typed during the save", () => {
    const page = mountWaiting()
    act(() => page.editor().view.dom.blur())
    page.set({ saving: true })
    const during = " c, amit a mentés közben ír valaki"
    typeLetters(page, during)
    expect(page.value()).toBe(typed(`ab${during}`))
    page.set({ saving: false, stored: typed("ab") })
    act(() => {
      page.editor().commands.deleteRange({ from: 3, to: 3 + during.length })
    })
    act(() => page.editor().view.dom.blur())
    expect(storedHtmlOf(page.editor())).toBe(typed("ab"))
    expect(page.value()).toBeUndefined()
  })

  it.each([
    ["another body than the sent one", "<p>Más</p>"],
    ["the sent body", typed("a")],
  ])(
    "keeps a change that waits when the server has stored %s, as typed meanwhile",
    (_name, stored) => {
      const page = mountWaiting()
      page.set({ value: undefined, stored })
      expect(storedHtmlOf(page.editor())).toBe(typed("ab"))
      expect(page.value()).toBe(typed("ab"))
      act(() => {
        vi.advanceTimersByTime(SEND_DELAY_MS)
      })
      expect(page.value()).toBe(typed("ab"))
    }
  )

  it("drops a change that waits with the form's body, when the form goes on to a newer version", () => {
    // „Újabb változat betöltése”: the newer version's body is read next, and
    // the old body must not come back over it.
    const page = mountWaiting()
    page.set({ value: undefined, stored: undefined })
    act(() => {
      vi.advanceTimersByTime(SEND_DELAY_MS)
    })
    expect(page.value()).toBeUndefined()
    page.set({ stored: "<p>Más</p>" })
    expect(storedHtmlOf(page.editor())).toBe("<p>Más</p>")
    expect(page.changes).toEqual([typed("a")])
  })

  it("replaces the document, with a change that waits, by a version that is loaded", () => {
    const page = mountWaiting()
    page.set({ value: "<p>Régi hír</p>" })
    act(() => {
      vi.advanceTimersByTime(SEND_DELAY_MS)
    })
    expect(storedHtmlOf(page.editor())).toBe("<p>Régi hír</p>")
    expect(page.value()).toBe("<p>Régi hír</p>")
  })
})

describe("a change between a render and its effects", () => {
  /** The stored body with `text` at the start of its heading. */
  const typed = (text: string) => STORED.replace("<h2>", `<h2>${text}`)

  /** What a person would notice of the editor, beside the text. */
  const place = (page: Mounted) => {
    const { selection } = page.editor().state
    return {
      html: storedHtmlOf(page.editor()),
      cursor: [selection.from, selection.to],
      undo: undoDepth(page.editor().state) > 0,
    }
  }

  /** Writes a text at the cursor, as a key does. */
  const type = (page: Mounted, text: string) => {
    page.editor().commands.insertContent(text)
  }

  /** Mounts the editor over {@link STORED}, the cursor before the heading. */
  function mountAtStart(): Mounted {
    const page = mountEditor(STORED)
    act(() => {
      page.editor().commands.setTextSelection(1)
    })
    return page
  }

  it("goes on at the cursor when the form still shows the letter before", () => {
    const page = mountAtStart()
    page.onceRendered(typed("a"), () => type(page, "b"))
    act(() => type(page, "a"))
    expect(place(page)).toEqual({
      html: typed("ab"),
      cursor: [3, 3],
      undo: true,
    })
    expect(page.changes).toEqual([typed("a"), typed("ab")])
    expect(page.value()).toBe(typed("ab"))
  })

  it("loses no letter when one comes at each render", () => {
    // The old letter's body, loaded again, took the cursor to the end of the
    // table, and the next letter with it.
    const page = mountAtStart()
    page.onceRendered(typed("a"), () => {
      page.onceRendered(typed("ab"), () => type(page, "c"))
      type(page, "b")
    })
    act(() => type(page, "a"))
    expect(place(page)).toEqual({
      html: typed("abc"),
      cursor: [4, 4],
      undo: true,
    })
    expect(page.value()).toBe(typed("abc"))
  })

  it("stays at the stored body when the change before is taken back then", () => {
    const page = mountAtStart()
    page.onceRendered(typed("a"), () => {
      page.editor().commands.deleteRange({ from: 1, to: 2 })
    })
    act(() => type(page, "a"))
    expect(place(page)).toEqual({ html: STORED, cursor: [1, 1], undo: true })
    expect(page.changes).toEqual([typed("a"), undefined])
    expect(page.value()).toBeUndefined()
  })

  it.each([
    ["the sent body", typed("a")],
    ["another body than the sent one", "<p>Más</p>"],
  ])(
    "keeps what is typed when the page shows that a save stored %s",
    (_name, stored) => {
      const page = mountAtStart()
      act(() => type(page, "a"))
      page.set({ value: undefined, stored }, () => type(page, "b"))
      expect(place(page)).toEqual({
        html: typed("ab"),
        cursor: [3, 3],
        undo: true,
      })
      expect(page.value()).toBe(typed("ab"))
    }
  )

  it("still loads a version after it", () => {
    const page = mountAtStart()
    page.onceRendered(typed("a"), () => type(page, "b"))
    act(() => type(page, "a"))
    // The body that the form held a moment ago, now as a version's.
    page.set({ value: typed("a") })
    expect(storedHtmlOf(page.editor())).toBe(typed("a"))
    page.set({ value: undefined })
    expect(storedHtmlOf(page.editor())).toBe(STORED)
  })
})

describe("the document of a closed form", () => {
  /** Puts a text at the start of the heading. */
  const type = (page: Mounted, text: string) => {
    act(() => {
      page.editor().commands.insertContentAt(1, text)
    })
  }

  it("takes no change, tells the form of none, and stays editable", () => {
    const page = mountEditor(STORED)
    type(page, "Új ")
    const edited = STORED.replace("<h2>Ó", "<h2>Új Ó")
    page.set({ closed: true })
    type(page, "Még ")
    act(() => {
      page.editor().commands.undo()
    })
    expect(storedHtmlOf(page.editor())).toBe(edited)
    expect(page.changes).toEqual([edited])
    expect(page.editor().isEditable).toBe(true)

    page.set({ closed: false })
    act(() => {
      page.editor().commands.undo()
    })
    expect(storedHtmlOf(page.editor())).toBe(STORED)
    expect(page.value()).toBeUndefined()
  })

  it("refuses a change from the moment that the form is drawn closed", () => {
    const page = mountEditor(STORED)
    page.set({ closed: true }, () => {
      page.editor().commands.insertContentAt(1, "Új ")
    })
    expect(storedHtmlOf(page.editor())).toBe(STORED)
    expect(page.changes).toEqual([])
  })

  it("still loads a body: the one that the save stored, or a version", () => {
    const page = mountEditor(STORED)
    page.set({ closed: true })
    page.set({ stored: "<p>Más</p>" })
    expect(storedHtmlOf(page.editor())).toBe("<p>Más</p>")
    page.set({ value: "<p>Régi hír</p>" })
    expect(storedHtmlOf(page.editor())).toBe("<p>Régi hír</p>")
    type(page, "Új ")
    expect(storedHtmlOf(page.editor())).toBe("<p>Régi hír</p>")
  })

  it("sends no file, which nobody would see go", async () => {
    const uploadImage = vi.fn(() => new Promise<never>(() => undefined))
    const page = mountEditor(STORED, undefined, false, uploadImage)
    vi.spyOn(page.editor().view, "posAtCoords").mockReturnValue({
      pos: 2,
      inside: -1,
    })
    /** Drops a file, and waits until its request would be on its way. */
    const drop = () =>
      act(async () => {
        fireEvent.drop(page.editor().view.dom, {
          dataTransfer: {
            files: [new File(["x"], "udvar.png", { type: "image/png" })],
            types: ["Files"],
            getData: () => "",
          },
        })
        await new Promise((resolve) => {
          setTimeout(resolve)
        })
      })
    page.set({ closed: true })
    await drop()
    expect(uploadImage).not.toHaveBeenCalled()
    expect(storedHtmlOf(page.editor())).toBe(STORED)
    page.set({ closed: false })
    await drop()
    expect(uploadImage).toHaveBeenCalledTimes(1)
  })
})
