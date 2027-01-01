/**
 * Commands that change nothing when they cannot do their whole work
 * (`whole-commands.ts`, editor.md §4.3 row 15), under the keys of the site's
 * editor. `src/components/site-rich-text/EditorShortcuts.browser.test.tsx`
 * presses the lists' in real browsers.
 *
 * The second half goes over bodies of every kind with the same selections in
 * two editors, the site's and one without the guard: a key that the editor
 * does not take leaves everything as it was, and one that works does what
 * TipTap does. The last part asks what the toolbar asks (`can()`), over every
 * committed body, for the lists, a heading, the alignments, a rule, a new
 * table, the deletes of a table's rows and columns and the split of a cell: a
 * yes is a change, and a no is none. That the buttons ask it is
 * `src/components/site-rich-text/SiteToolbar.test.tsx`.
 */
import { Editor, getExtensionField } from "@tiptap/core"
import { closeHistory, redoDepth, undoDepth } from "@tiptap/pm/history"
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import {
  AllSelection,
  EditorState,
  NodeSelection,
  Selection,
  TextSelection,
} from "@tiptap/pm/state"
import { CellSelection } from "@tiptap/pm/tables"
import {
  afterAll,
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
} from "vitest"

import { loadDocument } from "../load-document"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"
import { thinSelection } from "./thin-selection"
import {
  answeredByTrial,
  WholeCommands,
  wholeOrNothing,
} from "./whole-commands"
import {
  CANONICAL_BODIES,
  MEDIA_BODIES,
  MEDIA_INPUTS,
  TABLE_INPUTS,
  TABLE_SHAPES,
} from "@/test/editor-fixtures"
import {
  normaliserOutputs,
  regressionFixtures,
  storedHtmlHarness,
} from "@/test/stored-html"

const IMAGE = MEDIA_BODIES.image
const TABLE = TABLE_SHAPES["header-row"]

/** A body with everything that the lists' first step takes apart. */
const NEWS = `<h2>Hírek</h2><ul><li>egy</li><li>kettő</li></ul>${IMAGE}<blockquote>idézet</blockquote><p>vége</p>`

/** A list item whose heading Enter cannot split as TipTap splits an item. */
const HEADING_IN_ITEM = "<ul><li><p>egy</p><h3>cím</h3></li><li>kettő</li></ul>"

/**
 * An inner list with another one after it, which no item can begin with. So
 * none of its items can move into the outer list, but the ones below an item
 * can be hung under it.
 */
const LIST_BEFORE_LIST =
  "<ul><li>külső<ul><li>belső</li><li>alatta</li></ul><ol><li>utána</li></ol></li></ul>"

/** An item of an inner list that no heading can stand in. */
const RULE_IN_INNER_ITEM =
  "<ol><li>külső<ol><li><p>belső</p><hr></li><li>alatta</li></ol></li></ol>"

/** An editor of the site, or one of TipTap's own commands without the guard. */
function createEditor({ guarded = true } = {}): Editor {
  return new Editor({
    element: document.createElement("div"),
    extensions: siteExtensions({ policy: CONTENT_V1_POLICY }).filter(
      (extension) => guarded || extension !== WholeCommands
    ),
  })
}

/**
 * Presses a key in the editor, as a browser does.
 *
 * @param editor - the editor.
 * @param shortcut - the key in TipTap's notation, such as `Mod-Shift-8`.
 * @returns whether the editor took it, so the browser does nothing more.
 */
function press(editor: Editor, shortcut: string): boolean {
  const modifiers = shortcut.split("-")
  const key = modifiers.pop()!
  const event = new KeyboardEvent("keydown", {
    key,
    ctrlKey: modifiers.includes("Mod"),
    shiftKey: modifiers.includes("Shift"),
    altKey: modifiers.includes("Alt"),
    bubbles: true,
    cancelable: true,
  })
  editor.view.dom.dispatchEvent(event)
  return event.defaultPrevented
}

/** What a key that does nothing leaves alone. */
const snapshot = ({ state }: Editor) => ({
  doc: state.doc.toJSON() as unknown,
  selection: state.selection.toJSON() as unknown,
  undo: undoDepth(state),
  redo: redoDepth(state),
})

/** The positions before the nodes of a type, in document order. */
function positions(doc: ProseMirrorNode, type: string): number[] {
  const found: number[] = []
  doc.descendants((node, position) => {
    if (node.type.name === type) {
      found.push(position)
    }
    return true
  })
  return found
}

/** Where a text stands in a document. */
function find(doc: ProseMirrorNode, text: string) {
  let from = -1
  doc.descendants((node, position) => {
    const index = node.isText ? node.text!.indexOf(text) : -1
    if (from < 0 && index >= 0) {
      from = position + index
    }
    return from < 0
  })
  expect(from, text).toBeGreaterThan(0)
  return { from, to: from + text.length }
}

type Select = (doc: ProseMirrorNode) => Selection

const everything: Select = (doc) => new AllSelection(doc)
const between =
  (first: string, last: string): Select =>
  (doc) =>
    TextSelection.create(doc, find(doc, first).from, find(doc, last).to)
const cursorBefore =
  (text: string): Select =>
  (doc) =>
    TextSelection.create(doc, find(doc, text).from)
const theRule: Select = (doc) =>
  NodeSelection.create(doc, positions(doc, "horizontalRule")[0])

describe("a command that cannot do its whole work", () => {
  let editor: Editor
  beforeEach(() => {
    editor = createEditor()
  })
  afterEach(() => editor.destroy())

  const stored = () =>
    toStoredHtml(editor.state.doc, { policy: CONTENT_V1_POLICY, document })
  const select = (selection: Select) =>
    editor.view.dispatch(
      editor.state.tr.setSelection(selection(editor.state.doc))
    )

  /** Loads a body with a step to undo and one to redo. */
  function load(html: string) {
    loadDocument(editor, html)
    for (const text of ["első", "második"]) {
      const { tr, doc, schema } = editor.state
      const line = schema.nodes.paragraph.create(null, schema.text(text))
      editor.view.dispatch(closeHistory(tr.insert(doc.content.size, line)))
    }
    editor.commands.undo()
    expect(snapshot(editor)).toMatchObject({ undo: 1, redo: 1 })
  }

  it.each<[string, string, Select, readonly string[]]>([
    [
      "lists of a whole body with an image",
      NEWS,
      everything,
      ["Mod-Shift-8", "Mod-Shift-7"],
    ],
    [
      "lists of a heading, a list and an image",
      NEWS,
      between("Hírek", "idézet"),
      ["Mod-Shift-8", "Mod-Shift-7"],
    ],
    [
      "lists of a video and a heading",
      `${MEDIA_BODIES["youtube-video"]}<h2>Hírek</h2>`,
      everything,
      ["Mod-Shift-8", "Mod-Shift-7"],
    ],
    [
      "lists that would begin with a rule",
      "<hr><h2>Hírek</h2>",
      everything,
      ["Mod-Shift-8", "Mod-Shift-7"],
    ],
    [
      "text of a rule in a quote",
      "<blockquote><p>elöl</p><hr><p>hátul</p></blockquote>",
      theRule,
      ["Mod-Alt-0", "Mod-Alt-2", "Mod-Alt-3", "Mod-Alt-4"],
    ],
    [
      "text of a rule in a list",
      "<ul><li><p>elöl</p><hr></li></ul>",
      theRule,
      ["Mod-Alt-0", "Mod-Alt-2"],
    ],
    [
      "heading of a text before a rule in an inner list",
      RULE_IN_INNER_ITEM,
      cursorBefore("belső"),
      ["Mod-Alt-2", "Mod-Alt-3", "Mod-Alt-4"],
    ],
    [
      "outer item of one whose list has another after it",
      LIST_BEFORE_LIST,
      cursorBefore("belső"),
      ["Shift-Tab", "Mod-Shift-8"],
    ],
    [
      "paragraph of a paragraph",
      "<p>szó</p>",
      cursorBefore("szó"),
      ["Mod-Alt-0"],
    ],
  ])("makes no %s, and changes nothing", (_name, html, selection, keys) => {
    load(html)
    select(selection)
    const before = snapshot(editor)
    for (const key of keys) {
      expect(press(editor, key), key).toBe(false)
      expect(snapshot(editor), key).toEqual(before)
    }
    editor.commands.redo()
    expect(stored()).toContain("<p>második</p>")
  })

  // It stays so by the maintainer's decision (research: DECISIONS R97 (D459)).
  it("answers no to the toolbar, whose button is off", () => {
    load(NEWS)
    select(everything)
    expect(editor.can().toggleBulletList()).toBe(false)
    expect(editor.can().toggleOrderedList()).toBe(false)
    const before = snapshot(editor)
    expect(editor.chain().focus().toggleBulletList().run()).toBe(false)
    expect(snapshot(editor)).toEqual(before)
  })

  it("keeps what a chain did before it", () => {
    load(NEWS)
    const selected = editor
      .chain()
      .selectAll()
      .command(({ tr }) => {
        tr.insertText("Friss ", 1)
        return true
      })
      .toggleBulletList()
      .run()
    expect(selected).toBe(false)
    expect(stored()).toBe(`${NEWS.replace("Hírek", "Friss Hírek")}<p>első</p>`)
  })

  // TipTap's own `can()` answers no here, so a guard that asked it would lose
  // these. The site's answers from the guard's trial run.
  it.each<[string, string, Select, string, string]>([
    [
      "a list of a heading",
      "<h2>cím</h2>",
      everything,
      "Mod-Shift-8",
      "<ul><li>cím</li></ul>",
    ],
    [
      "a numbered list of a heading and a quote",
      "<h2>cím</h2><blockquote>idézet</blockquote>",
      everything,
      "Mod-Shift-7",
      "<ol><li>cím</li><li>idézet</li></ol>",
    ],
    [
      "a paragraph of a list item",
      "<ul><li>egy</li><li>kettő</li></ul>",
      between("kettő", "kettő"),
      "Mod-Alt-0",
      "<ul><li>egy</li></ul><p>kettő</p>",
    ],
    [
      "a heading of a quoted text",
      "<blockquote>idézet</blockquote>",
      everything,
      "Mod-Alt-2",
      "<blockquote><h2>idézet</h2></blockquote>",
    ],
    [
      "two headings of one in a list item",
      HEADING_IN_ITEM,
      between("í", "í"),
      "Enter",
      HEADING_IN_ITEM.replace("cím", "c</h3><h3>m"),
    ],
  ])("still makes %s", (_name, html, selection, key, expected) => {
    loadDocument(editor, html)
    select(selection)
    const asked: Partial<Record<string, () => boolean>> = {
      "Mod-Shift-8": () => editor.can().toggleBulletList(),
      "Mod-Shift-7": () => editor.can().toggleOrderedList(),
      "Mod-Alt-0": () => editor.can().setParagraph(),
      "Mod-Alt-2": () => editor.can().toggleHeading({ level: 2 }),
    }
    expect(asked[key]?.() ?? true).toBe(true)
    expect(stored()).toBe(html)
    expect(press(editor, key)).toBe(true)
    expect(stored()).toBe(expected)
    expect(undoDepth(editor.state)).toBe(1)
    editor.commands.undo()
    expect(stored()).toBe(html)
  })

  // TipTap's own since 3.35.3. Before, Enter deleted the text and gave up, and the
  // next command for the key took the empty heading out of the list.
  it("keeps a heading in its list item when Enter replaces all its text", () => {
    loadDocument(editor, HEADING_IN_ITEM)
    select(between("cím", "cím"))
    expect(press(editor, "Enter")).toBe(true)
    expect(stored()).toBe(HEADING_IN_ITEM.replace("cím</h3>", "</h3><p></p>"))
    editor.commands.undo()
    expect(stored()).toBe(HEADING_IN_ITEM)
  })

  // TipTap hung the item below under this one and gave up; the next command
  // for the key then selected the whole outer item.
  it("moves no item below when Backspace takes an item out of its list", () => {
    loadDocument(editor, LIST_BEFORE_LIST)
    select(cursorBefore("belső"))
    expect(press(editor, "Backspace")).toBe(true)
    expect(stored()).toBe(
      "<ul><li><p>külső</p><p>belső</p><ul><li>alatta</li></ul><ol><li>utána</li></ol></li></ul>"
    )
    expect(undoDepth(editor.state)).toBe(1)
    editor.commands.undo()
    expect(stored()).toBe(LIST_BEFORE_LIST)
  })
})

describe("wholeOrNothing", () => {
  const editor = createEditor()
  afterAll(() => editor.destroy())
  beforeEach(() => loadDocument(editor, "<p>szó</p>"))

  it("answers can() from one trial run, and changes nothing", () => {
    const before = editor.state
    const trials: boolean[] = []
    const ask = (answer: boolean, isDone?: () => boolean) =>
      editor.can().command(
        wholeOrNothing(({ tr, dispatch }) => {
          trials.push(dispatch !== undefined)
          tr.insertText("új", 1)
          return answer
        }, isDone)
      )
    expect(ask(true)).toBe(true)
    expect(ask(false)).toBe(false)
    expect(ask(false, () => true)).toBe(true)
    expect(trials).toEqual([true, true, true])
    expect(editor.state).toBe(before)
  })

  it("answers no to can() when the document would be the same after it", () => {
    const same = wholeOrNothing(({ tr }) => {
      tr.insertText("szó", 1, 4)
      return true
    })
    expect(editor.can().command(same)).toBe(false)
    expect(editor.commands.command(same)).toBe(true)
  })

  it("takes the marks that the next text gets into account", () => {
    editor.commands.setTextSelection(1)
    editor.commands.toggleBold()
    const seen: (string[] | undefined)[] = []
    editor.commands.command(
      wholeOrNothing(({ state }) => {
        seen.push(state.storedMarks?.map(({ type }) => type.name))
        return true
      })
    )
    expect(seen).toEqual([["bold"], ["bold"]])
  })

  it("does the work that isDone finds, and says so", () => {
    const halfway = (isDone: () => boolean) =>
      editor.commands.command(
        wholeOrNothing(({ tr }) => {
          tr.insertText("új", 1)
          return false
        }, isDone)
      )
    expect(halfway(() => false)).toBe(false)
    expect(editor.state.doc.textContent).toBe("szó")
    expect(halfway(() => true)).toBe(true)
    expect(editor.state.doc.textContent).toBe("újszó")
  })
})

describe("answeredByTrial", () => {
  const editor = createEditor()
  afterAll(() => editor.destroy())
  beforeEach(() => loadDocument(editor, "<p>szó</p>".repeat(9)))

  it("answers can() with whether the document would be different", () => {
    const before = editor.state
    const ask = (text: string, answer: boolean) =>
      editor.can().command(
        answeredByTrial(({ tr }) => {
          tr.insertText(text, 1, 4)
          return answer
        })
      )
    expect(ask("új", true)).toBe(true)
    expect(ask("szó", true)).toBe(false)
    expect(ask("új", false)).toBe(false)
    expect(editor.state).toBe(before)
  })

  it("tries the command on the whole document, or on the smaller one", () => {
    editor.commands.selectAll()
    const blocks: number[] = []
    const count: Parameters<typeof answeredByTrial>[0] = ({ state }) =>
      blocks.push(state.doc.childCount) > 0
    editor.can().command(answeredByTrial(count))
    editor.can().command(answeredByTrial(count, thinSelection))
    expect(blocks[0]).toBe(9)
    expect(blocks[1]).toBeLessThan(9)
  })

  it("runs the command once when it is not only asked about", () => {
    const dispatched: boolean[] = []
    const ran = editor.commands.command(
      answeredByTrial(({ tr, dispatch }) => {
        dispatched.push(dispatch !== undefined)
        tr.insertText("új", 1)
        return true
      })
    )
    expect(ran).toBe(true)
    expect(dispatched).toEqual([true])
    expect(editor.state.doc.firstChild?.textContent).toBe("újszó")
  })
})

/** Every shortcut of the editor's extensions, in TipTap's notation. */
function shortcuts(editor: Editor): string[] {
  const { extensionManager, extensionStorage, schema } = editor
  const names = extensionManager.extensions.flatMap((extension) => {
    const bindings = getExtensionField<() => Record<string, unknown>>(
      extension,
      "addKeyboardShortcuts",
      {
        name: extension.name,
        options: extension.options as unknown,
        storage: extensionStorage[extension.name as never] as unknown,
        editor,
        type: schema.nodes[extension.name] ?? schema.marks[extension.name],
      }
    )
    return Object.keys(bindings?.() ?? {})
  })
  return [...new Set(names)]
}

/**
 * The selections that the keys are tried with: from the start of a text block
 * to the end of the same or a later one, for up to five blocks of the body,
 * each node that can be selected, and everything.
 */
function selectionsOf(doc: ProseMirrorNode): Selection[] {
  const blocks: { from: number; to: number }[] = []
  const selections: Selection[] = [new AllSelection(doc)]
  doc.descendants((node, position) => {
    if (node.isTextblock) {
      blocks.push({
        from: position + 1,
        to: position + 1 + node.content.size,
      })
    }
    if (node.isAtom && node.isBlock) {
      selections.push(NodeSelection.create(doc, position))
    }
    return true
  })
  const some = blocks.filter(
    (_, index) => index % Math.ceil(blocks.length / 5) === 0
  )
  some.forEach(({ from }, index) => {
    selections.push(TextSelection.create(doc, from))
    for (const { to } of some.slice(index)) {
      selections.push(TextSelection.create(doc, from, to))
    }
  })
  return selections
}

/** Bodies of every kind, some with blocks that no list or heading can take. */
const BODIES: Readonly<Record<string, string>> = {
  news: NEWS,
  "image between lists": `<ul><li>egy</li></ul>${IMAGE}<ol><li>kettő</li></ol>`,
  "table beside an image": `<h3>cím</h3>${TABLE}${IMAGE}`,
  "rules in a list and a quote":
    "<ul><li><p>egy</p><hr><p>még</p></li></ul><blockquote><hr><p>vég</p></blockquote>",
  "heading in a list": "<ul><li><p>egy</p><h3>cím</h3></li><li>kettő</li></ul>",
  "nested lists": CANONICAL_BODIES["nested-mixed-lists"],
  "list after an inner list": LIST_BEFORE_LIST,
  "rule in an inner list": RULE_IN_INNER_ITEM,
  "lists before lists": CANONICAL_BODIES["empty-paragraph-before-bullet-list"],
  "list in a quote": CANONICAL_BODIES["quote-list"],
  "blocks in cells": TABLE_SHAPES["cell-blocks"],
  "tables in a list": TABLE_SHAPES["table-in-list-item"],
  "merged cell before a text":
    '<table><tbody><tr><td>egy</td><td>kettő</td></tr><tr><td colspan="2">három</td></tr></tbody></table><p>vég</p>',
  "media alone": Object.values(MEDIA_BODIES).slice(0, 2).join(""),
}

describe("the keys over bodies of every kind", () => {
  const site = createEditor()
  const stock = createEditor({ guarded: false })
  afterAll(() => {
    site.destroy()
    stock.destroy()
  })

  /** Puts a document and a selection into an editor, without a history. */
  function show(editor: Editor, doc: ProseMirrorNode, selection: unknown) {
    editor.view.updateState(
      EditorState.create({
        doc,
        selection: Selection.fromJSON(doc, selection),
        plugins: editor.state.plugins,
      })
    )
    // A table's plugin narrows a selection at the next change of any kind.
    editor.view.dispatch(editor.state.tr)
  }

  // The keys of the two scripts are left out: over text that is all in the
  // other script they do their work, and TipTap answers no all the same.
  const keys = shortcuts(site).filter(
    (key) => !["Mod-,", "Mod-."].includes(key)
  )

  it("has the keys that need the guard among them", () => {
    expect(keys).toEqual(
      expect.arrayContaining([
        ...["Mod-Shift-8", "Mod-Shift-7", "Mod-Alt-0", "Mod-Alt-2"],
        ...["Enter", "Tab", "Shift-Tab"],
      ])
    )
  })

  it.each(Object.entries(BODIES))(
    "leaves everything alone when it does not take a key: %s",
    (_name, html) => {
      loadDocument(site, html)
      const { doc } = site.state
      for (const selection of selectionsOf(doc)) {
        show(site, doc, selection.toJSON())
        const before = snapshot(site)
        for (const key of keys) {
          if (press(site, key)) {
            show(site, doc, selection.toJSON())
          } else {
            const place = `${key} from ${selection.from} to ${selection.to}`
            expect(snapshot(site), place).toEqual(before)
          }
        }
      }
    }
  )

  it.each(Object.entries(BODIES))(
    "does what TipTap does where that works: %s",
    (_name, html) => {
      loadDocument(site, html)
      loadDocument(stock, html)
      const doc = site.state.doc
      const stockDoc = stock.state.doc
      for (const selection of selectionsOf(doc)) {
        for (const key of [
          "Mod-Shift-8",
          "Mod-Shift-7",
          "Mod-Alt-0",
          "Mod-Alt-2",
          "Shift-Tab",
        ]) {
          show(site, doc, selection.toJSON())
          show(stock, stockDoc, selection.toJSON())
          const taken = press(site, key)
          if (press(stock, key) || taken) {
            const place = `${key} from ${selection.from} to ${selection.to}`
            expect(snapshot(site), place).toEqual(snapshot(stock))
          }
        }
      }
    }
  )
})

/** Every committed body, by the name of its fixture. */
function committedBodies(): [string, string][] {
  return [
    ...Object.entries(BODIES),
    ...[CANONICAL_BODIES, TABLE_SHAPES, TABLE_INPUTS].flatMap(Object.entries),
    ...[MEDIA_BODIES, MEDIA_INPUTS].flatMap(Object.entries),
    ...regressionFixtures().map(({ name, output }) => [name, output]),
    ...normaliserOutputs().map(({ name, html }) => [name, html]),
  ] as [string, string][]
}

/** Each selection of a table's first cell with another one of its cells. */
function cellSelectionsOf(doc: ProseMirrorNode): Selection[] {
  const [table] = positions(doc, "table")
  if (table === undefined) {
    return []
  }
  const cells: number[] = []
  doc.nodeAt(table)!.descendants((node, position) => {
    const isCell = ["tableCell", "tableHeader"].includes(node.type.name)
    if (isCell) {
      cells.push(table + 1 + position)
    }
    return !isCell
  })
  return cells.map((cell) => CellSelection.create(doc, cells[0], cell))
}

describe("the toolbar's question over every committed body", () => {
  // No page is needed, and without one the many documents are not drawn.
  const editor = new Editor({
    element: null,
    extensions: siteExtensions({ policy: CONTENT_V1_POLICY }),
  })
  /** The bodies, but one of those that differ in texts and addresses alone. */
  const docs = new Map<string, { name: string; doc: ProseMirrorNode }>()
  beforeAll(() => {
    const harness = storedHtmlHarness()
    for (const [name, html] of committedBodies()) {
      const doc = editor.schema.nodeFromJSON(harness.load(html).toJSON())
      const blocks = JSON.stringify(doc, (key, value: unknown) =>
        ["text", "src", "href"].includes(key) ? "" : value
      )
      if (!docs.has(blocks)) {
        docs.set(blocks, { name, doc })
      }
    }
    harness.destroy()
  })
  afterAll(() => editor.destroy())

  // The number: how many selections get a yes at least, 100 if none is given.
  it.each<[string, (commands: Editor["commands"]) => boolean, number?]>([
    ["bullet list", (commands) => commands.toggleBulletList()],
    ["numbered list", (commands) => commands.toggleOrderedList()],
    ["heading", (commands) => commands.toggleHeading({ level: 2 })],
    ["centred text", (commands) => commands.toggleTextAlign("center")],
    ["text to the right", (commands) => commands.toggleTextAlign("right")],
    ["delete of rows", (commands) => commands.deleteRow()],
    ["delete of columns", (commands) => commands.deleteColumn()],
    ["rule", (commands) => commands.setHorizontalRule()],
    ["new table", (commands) => commands.insertTable()],
    // Only the few merged cells of the bodies can be split.
    ["split of a cell", (commands) => commands.splitCell(), 25],
  ])("is answered with what the command does: %s", (_name, run, some = 100) => {
    const answers = { yes: 0, no: 0 }
    for (const { name, doc } of docs.values()) {
      for (const selection of [
        ...selectionsOf(doc),
        ...cellSelectionsOf(doc),
      ]) {
        editor.view.updateState(EditorState.create({ doc, selection }))
        const can = run(editor.can())
        run(editor.commands)
        const place = `${name} from ${selection.from} to ${selection.to}`
        expect(can, place).toBe(!editor.state.doc.eq(doc))
        answers[can ? "yes" : "no"]++
      }
    }
    expect(answers.yes).toBeGreaterThan(some)
    expect(answers.no).toBeGreaterThan(100)
  })
})
