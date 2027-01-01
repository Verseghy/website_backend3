/**
 * The body editor's Hungarian toolbar (editor.md §4.5, parity POS-C02) on a
 * real editor with the site schema: every group of §4.5 by its Hungarian
 * name, and what each button, menu and dialog stores, checked on the stored
 * HTML that a save keeps. The marks, headings, alignments, lists with their
 * marker and start, quote, rule and clear formatting; the colour, highlight
 * and size menus with their fixed values; the link form with the server's
 * address rule; the table menu; the video, Padlet and image buttons, which
 * are closed where a media node cannot go (§4.2); the media library in the
 * link form and behind the image button (§5.4, parity FILE-02), with the
 * permission that both ask for; and the read-only toolbar. A button renders
 * again only when its look changes, and then always.
 * The YouTube input is a committed research fixture, whose `si` is invented
 * (`test/fixtures/youtube/README.md`).
 */
import type { Editor } from "@tiptap/core"
import { EditorContent } from "@tiptap/react"
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import fc from "fast-check"
import { CoreAdminContext, type AuthProvider, type DataProvider } from "ra-core"
import { useEffect, useRef, useState, type ComponentProps } from "react"
import { describe, expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import type {
  UploadedImage,
  UploadImage,
} from "@/rich-text/extensions/pending-images"
import type { LostFact } from "@/rich-text/loss-guard"
import { fadePopupsForever } from "@/test/fading-popups"
import { libraryAddress } from "@/test/library-address"
import { renderHungarian } from "@/test/render"
import { youtubeFixture } from "@/test/youtube-fixtures"

import { readListStart } from "./ListOptions"
import type { MeasureImage } from "./body-image"
import { SiteToolbar } from "./SiteToolbar"
import { storedHtmlOf, useSiteEditor } from "./use-site-editor"

/** The names of the buttons that rendered, in order. */
const drawn = vi.hoisted((): string[] => [])

vi.mock("@/components/ui/button", async (importOriginal) => {
  const original =
    await importOriginal<typeof import("@/components/ui/button")>()
  return {
    ...original,
    Button: (props: ComponentProps<typeof original.Button>) => {
      drawn.push(props["aria-label"] ?? "")
      return <original.Button {...props} />
    },
  }
})

const T = hu.editor.toolbar

/** The table's own style and its body's, as the serialiser writes them. */
const TABLE =
  '<table style="border-collapse: collapse; max-width: fit-content">'
const TBODY = '<tbody style="display: table-row-group">'

/** An invented library entry, with the address that the server gives it. */
function file(
  id: string,
  kind: MediaEntryResponse["kind"] = "image"
): MediaEntryResponse {
  const src = libraryAddress(id)
  return {
    id,
    name: id.slice(id.lastIndexOf("/") + 1),
    kind,
    size: 2048,
    modified_at: "2026-10-24T12:05:00Z",
    src,
    public_url: `https://example.org${src}`,
  }
}

/** A document whose name has every character that an address must encode. */
const INVITATION = file("uploads/Meghívó #1 (50%+).pdf", "pdf")

const PROGRAMME = file("uploads/Program.docx", "document")

/** The library: one folder with an image, one that no site shows, two
 * documents and a drawing that no body may link. */
const LIBRARY: Record<string, MediaEntryResponse[]> = {
  uploads: [
    file("uploads/kep.jpg"),
    file("uploads/regi.jfif"),
    INVITATION,
    PROGRAMME,
    file("uploads/rajz.svg", "other"),
  ],
}

/** What a mounted toolbar gives the test. */
interface Mounted {
  /** The editor, once it is made. */
  readonly editor: () => Editor
  /** The stored HTML of its document now. */
  readonly html: () => string
  /** The notices that the toolbar showed, by `hu.ts` key. */
  readonly notices: string[]
  /** The folders of the library that were read. */
  readonly read: string[]
  /** Makes the input read only, or open again, as `RecordBody` does. */
  readonly setDisabled: (disabled: boolean) => void
  /** Puts a new toolbar in the place of the old one, over the same editor. */
  readonly drawAnew: () => void
  /** Takes the page away, as leaving the form does. */
  readonly leave: () => void
}

/**
 * Mounts the toolbar over an editor that holds `stored`.
 *
 * @param stored - the body the editor loads.
 * @param options - `disabled`: the toolbar's prop; `measure`: the image
 *   measure, a 700 × 525 image by default; `uploadImage`: the request of the
 *   editor's upload path, none by default; `canAccess`: what the account may
 *   do, everything by default.
 * @returns the editor, the notices and the page's own controls.
 */
function mountToolbar(
  stored: string,
  {
    disabled: disabledAtFirst = false,
    measure = () => Promise.resolve({ width: 700, height: 525 }),
    uploadImage,
    canAccess,
  }: {
    readonly disabled?: boolean
    readonly measure?: MeasureImage
    readonly uploadImage?: UploadImage
    readonly canAccess?: AuthProvider["canAccess"]
  } = {}
): Mounted {
  let made: Editor | null = null
  let switchDisabled: ((disabled: boolean) => void) | undefined
  let replaceToolbar: (() => void) | undefined
  const notices: string[] = []
  const read: string[] = []
  function Page() {
    const [disabled, setDisabled] = useState(disabledAtFirst)
    const [toolbar, setToolbar] = useState(0)
    useEffect(() => {
      switchDisabled = setDisabled
      replaceToolbar = () => setToolbar((count) => count + 1)
    }, [])
    const lossRef = useRef<readonly LostFact[]>([])
    const [value, setValue] = useState<string | undefined>()
    const { editor, uploadFiles } = useSiteEditor({
      stored,
      value,
      onChange: setValue,
      editable: !disabled,
      lossRef,
      uploadImage,
    })
    made = editor
    return editor === null ? null : (
      <>
        <SiteToolbar
          key={toolbar}
          editor={editor}
          disabled={disabled}
          measureImage={measure}
          uploadFiles={uploadFiles}
          onNotice={(key) => notices.push(key)}
        />
        <EditorContent editor={editor} />
      </>
    )
  }
  const getList = async (
    _resource: string,
    { filter }: { filter: { path: string } }
  ) => {
    read.push(filter.path)
    const data = LIBRARY[filter.path] ?? []
    return { data, total: data.length }
  }
  const { unmount } = renderHungarian(
    <CoreAdminContext
      dataProvider={{ getList } as unknown as DataProvider}
      authProvider={
        canAccess === undefined ? undefined : ({ canAccess } as AuthProvider)
      }
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <Page />
    </CoreAdminContext>
  )
  const editor = () => {
    if (made === null) {
      throw new Error("The editor was not made.")
    }
    return made
  }
  return {
    editor,
    html: () => storedHtmlOf(editor()),
    notices,
    read,
    setDisabled: (disabled) => act(() => switchDisabled?.(disabled)),
    drawAnew: () => act(() => replaceToolbar?.()),
    leave: unmount,
  }
}

/**
 * Runs a command on the editor, as a selection by the mouse would.
 *
 * @param editor - the editor.
 * @param run - the command.
 */
function select(editor: Editor, run: (editor: Editor) => void): void {
  act(() => {
    run(editor)
  })
}

/**
 * Selects cells of the body's only table, as a drag of the mouse does.
 *
 * @param page - the mounted toolbar.
 * @param anchor - the first cell, counted from 0 in the order of the text.
 * @param head - the cell that the drag ends in.
 */
function selectCells(page: Mounted, anchor: number, head: number): void {
  const cells: number[] = []
  page.editor().state.doc.descendants((node, position) => {
    if (node.type.name === "tableCell") {
      cells.push(position)
    }
  })
  select(page.editor(), (editor) =>
    editor.commands.setCellSelection({
      anchorCell: cells[anchor],
      headCell: cells[head],
    })
  )
}

/**
 * Where a text of the body begins.
 *
 * @param page - the mounted toolbar.
 * @param text - the text.
 * @returns its position in the document.
 */
function positionOf(page: Mounted, text: string): number {
  let found = -1
  page.editor().state.doc.descendants((node, position) => {
    const index = node.isText ? node.text!.indexOf(text) : -1
    if (found < 0 && index >= 0) {
      found = position + index
    }
  })
  expect(found, text).toBeGreaterThan(0)
  return found
}

/** A toolbar button by its Hungarian name. */
const button = (name: string) => screen.getByRole("button", { name })

/**
 * Clicks a toolbar button by its Hungarian name.
 *
 * @param name - the name.
 */
async function press(name: string): Promise<void> {
  await userEvent.click(button(name))
}

/**
 * Picks an entry of a toolbar menu.
 *
 * @param menu - the menu button's name.
 * @param entry - the entry's name.
 * @param role - the entry's role.
 */
async function choose(
  menu: string,
  entry: string,
  role: "menuitem" | "menuitemradio" = "menuitemradio"
): Promise<void> {
  await press(menu)
  await userEvent.click(await screen.findByRole(role, { name: entry }))
  // A radio item leaves its menu open, as a menu of values does.
  if (screen.queryByRole("menu") !== null) {
    await userEvent.keyboard("{Escape}")
  }
  await waitFor(() => {
    expect(screen.queryByRole("menu")).toBeNull()
  })
}

/**
 * Picks a file in the open media library.
 *
 * @param name - the start of its button's name.
 */
async function pickFile(name: RegExp): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/** A link as the editor stores it. */
const linked = (href: string, text: string) =>
  `<a href="${href}" target="_blank" rel="noopener noreferrer">${text}</a>`

/** The library's image as the editor stores it, before its text is written. */
const IMAGE =
  '<p><img src="/storage/uploads/kep.jpg" width="700" height="525" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 700px"></p>'

/** An image of the disk. */
const PNG = new File(
  [new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])],
  "udvar.png",
  { type: "image/png" }
)

/**
 * Puts the cursor at a position of the document.
 *
 * @param page - the mounted toolbar.
 * @param position - the position.
 */
function cursorAt(page: Mounted, position: number): void {
  select(page.editor(), (editor) => editor.commands.setTextSelection(position))
}

describe("SiteToolbar", () => {
  it("offers the buttons of editor.md §4.5 by their Hungarian names", async () => {
    mountToolbar("<p>Szöveg</p>")
    const toolbar = await screen.findByRole("toolbar", { name: T.label })
    const names = within(toolbar)
      .getAllByRole("button")
      .map((element) => element.getAttribute("aria-label"))
    expect(names).toEqual([
      T.heading.replace("%{level}", "2"),
      T.heading.replace("%{level}", "3"),
      T.heading.replace("%{level}", "4"),
      T.bold,
      T.italic,
      T.underline,
      T.strike,
      T.subscript,
      T.superscript,
      T.color,
      T.highlight,
      T.size,
      T.align_left,
      T.align_center,
      T.align_right,
      T.align_justify,
      T.bullet_list,
      T.ordered_list,
      T.list_style,
      T.blockquote,
      T.rule,
      T.link,
      T.image,
      T.video,
      T.padlet,
      T.table,
      T.clear,
    ])
  })

  it("makes H2 to H4 and the marks, and says which is on at the cursor", async () => {
    const page = mountToolbar("<p>Cím</p><p>Szöveg</p>")
    cursorAt(page, 1)
    await press(T.heading.replace("%{level}", "3"))
    expect(page.html()).toBe("<h3>Cím</h3><p>Szöveg</p>")
    expect(button(T.heading.replace("%{level}", "3"))).toHaveAttribute(
      "aria-pressed",
      "true"
    )
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 6, to: 12 })
    )
    for (const name of [T.bold, T.italic, T.underline, T.strike, T.subscript]) {
      await press(name)
    }
    expect(page.html()).toBe(
      // The marks nest in the schema's order, which the serialiser keeps.
      "<h3>Cím</h3><p><strong><em><s><u><sub>Szöveg</sub></u></s></em></strong></p>"
    )
    expect(button(T.bold)).toHaveAttribute("aria-pressed", "true")
    // Sub- and superscript exclude each other, and the one applied last
    // wins (editor.md §4.3 row 3).
    await press(T.superscript)
    expect(page.html()).toContain("<sup>Szöveg</sup>")
    expect(page.html()).not.toContain("<sub>")
    expect(button(T.subscript)).toBeEnabled()
    await press(T.subscript)
    expect(page.html()).toContain("<sub>Szöveg</sub>")
    expect(page.html()).not.toContain("<sup>")
    await press(T.subscript)
    expect(page.html()).not.toContain("<sub>")
    await press(T.clear)
    expect(page.html()).toBe("<h3>Cím</h3><p>Szöveg</p>")
  })

  it("renders no button again for a letter, and after a change those that look different", () => {
    const page = mountToolbar("<p>alma <strong>körte</strong></p>")
    cursorAt(page, 3)
    drawn.length = 0
    select(page.editor(), (editor) => editor.commands.insertContent("x"))
    expect(page.html()).toBe("<p>alxma <strong>körte</strong></p>")
    expect(drawn).toEqual([])
    cursorAt(page, 10)
    expect(drawn).toEqual([T.bold])
    expect(button(T.bold)).toHaveAttribute("aria-pressed", "true")
  })

  it("shows at each place of the cursor what a new toolbar shows there", () => {
    const page = mountToolbar(
      `<h2>cím</h2><p style="text-align: center">al<strong>ma</strong> <a href="/a">link</a><sub>1</sub></p><ul><li>egy<ol><li>kettő</li></ol></li></ul><blockquote>idézet</blockquote><hr>${TABLE}${TBODY}<tr><td>cella</td><td style="text-align: right">másik</td></tr></tbody></table>${IMAGE}<p>vége</p>`
    )
    const look = () =>
      [
        ...screen
          .getByRole("toolbar")
          .querySelectorAll<HTMLButtonElement>("button"),
      ].map(
        (shown) =>
          `${shown.getAttribute("aria-label")}: ${shown.disabled ? "off" : "on"}, ${shown.getAttribute("aria-pressed")}`
      )
    const looks = new Set<string>()
    const check = () => {
      const now = look()
      page.drawAnew()
      expect(now).toEqual(look())
      looks.add(now.join())
    }
    page.editor().state.doc.descendants((node, position) => {
      if (node.isText) {
        cursorAt(page, position + 1)
        check()
      } else if (node.isAtom) {
        select(page.editor(), (editor) =>
          editor.commands.setNodeSelection(position)
        )
        check()
      }
    })
    select(page.editor(), (editor) => editor.commands.selectAll())
    check()
    page.setDisabled(true)
    check()
    page.setDisabled(false)
    check()
    expect(looks.size).toBeGreaterThan(10)
  })

  it("aligns a paragraph, and a cell instead of its paragraph", async () => {
    const page = mountToolbar(
      `<p>Szöveg</p>${TABLE}${TBODY}<tr><td>a</td></tr></tbody></table>`
    )
    cursorAt(page, 1)
    await press(T.align_center)
    expect(page.html()).toMatch(/^<p style="text-align: center">Szöveg<\/p>/)
    select(page.editor(), (editor) => {
      let cell = 0
      editor.state.doc.descendants((node, position) => {
        if (node.type.name === "tableCell") {
          cell = position
        }
      })
      editor.commands.setTextSelection(cell + 2)
    })
    await press(T.align_right)
    expect(page.html()).toContain('<td style="text-align: right">a</td>')
  })

  // With the list around it selected too, a second press would not take the
  // alignment off again, so there is none (research: DECISIONS R97 (D458)).
  it("offers an alignment only where it changes the text", async () => {
    const list = (align: string) =>
      `<ul><li><p style="text-align: ${align}">középre</p></li></ul>`
    const page = mountToolbar(list("center"))
    select(page.editor(), (editor) => editor.commands.selectAll())
    expect(button(T.align_center)).toBeDisabled()
    expect(button(T.align_right)).toBeEnabled()
    await press(T.align_right)
    expect(page.html()).toBe(list("right"))
    expect(button(T.align_right)).toBeDisabled()
    expect(button(T.align_center)).toBeEnabled()
    // In the text itself the second press takes it off, as it always does.
    cursorAt(page, 3)
    expect(button(T.align_right)).toBeEnabled()
    expect(button(T.align_right)).toHaveAttribute("aria-pressed", "true")
    await press(T.align_right)
    expect(page.html()).toBe("<ul><li>középre</li></ul>")
  })

  // Whether a press takes the alignment off is a matter of sizes, so of the
  // whole body and not of the smaller one that the answer is tried on.
  it("takes an alignment off again over everything, a centred table too", async () => {
    const row = '<tr><td style="text-align: center">név</td></tr>'
    const page = mountToolbar(
      `<ul>${"<li>egy</li>".repeat(3)}</ul><table><tbody>${row.repeat(6)}</tbody></table>`
    )
    const centred = () => {
      let count = 0
      page.editor().state.doc.descendants((node) => {
        count += node.isTextblock && node.attrs.textAlign === "center" ? 1 : 0
      })
      return count
    }
    select(page.editor(), (editor) => editor.commands.selectAll())
    await press(T.align_center)
    expect(centred()).toBe(3 + 6)
    expect(button(T.align_center)).toBeEnabled()
    expect(button(T.align_center)).toHaveAttribute("aria-pressed", "true")
    await press(T.align_center)
    expect(centred()).toBe(0)
  })

  it("makes both lists, and sets a numbered list's marker and start", async () => {
    const page = mountToolbar("<p>egy</p>")
    expect(button(T.list_style)).toBeDisabled()
    await press(T.bullet_list)
    expect(page.html()).toBe("<ul><li>egy</li></ul>")
    await press(T.list_style)
    await userEvent.click(
      await screen.findByRole("radio", { name: hu.editor.list.square })
    )
    expect(page.html()).toBe(
      '<ul style="list-style-type: square"><li>egy</li></ul>'
    )
    await userEvent.keyboard("{Escape}")
    await press(T.ordered_list)
    expect(page.html()).toBe("<ol><li>egy</li></ol>")
    await press(T.list_style)
    await userEvent.click(
      await screen.findByRole("radio", { name: hu.editor.list.lower_alpha })
    )
    const start = screen.getByRole("textbox", { name: T.list_start })
    await userEvent.clear(start)
    await userEvent.type(start, "5")
    expect(page.html()).toBe('<ol start="5" type="a"><li>egy</li></ol>')
    // A start that the server would not keep changes nothing.
    await userEvent.type(start, "x")
    expect(start).toHaveAttribute("aria-invalid", "true")
    expect(page.html()).toBe('<ol start="5" type="a"><li>egy</li></ol>')
  })

  it.each<[string, (editor: Editor) => void]>([
    ["everything", (editor) => editor.commands.selectAll()],
    ["the list", (editor) => editor.commands.setNodeSelection(8)],
    [
      "from the text before it",
      (editor) => editor.commands.setTextSelection({ from: 3, to: 12 }),
    ],
  ])("sets the marker and the start of a selected list: %s", async (_, run) => {
    const page = mountToolbar("<p>előtte</p><ol><li>egy</li></ol>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 1, to: 7 })
    )
    expect(button(T.list_style)).toBeDisabled()
    select(page.editor(), run)
    expect(button(T.list_style)).toBeEnabled()
    await press(T.list_style)
    await userEvent.click(
      await screen.findByRole("radio", { name: hu.editor.list.lower_alpha })
    )
    const start = screen.getByRole("textbox", { name: T.list_start })
    await userEvent.clear(start)
    await userEvent.type(start, "5")
    expect(page.html()).toBe(
      '<p>előtte</p><ol start="5" type="a"><li>egy</li></ol>'
    )
  })

  // The first change replaces the list, which must stay selected for the next.
  it("sets a list that is selected as a whole, and the ones in it, each time", async () => {
    const lists = (attributes: string) =>
      `<ol${attributes}><li>egy<ol${attributes}><li>belső</li></ol></li></ol>`
    const page = mountToolbar(lists(""))
    select(page.editor(), (editor) => editor.commands.setNodeSelection(0))
    await press(T.list_style)
    const start = await screen.findByRole("textbox", { name: T.list_start })
    await userEvent.clear(start)
    await userEvent.type(start, "25")
    expect(page.html()).toBe(lists(' start="25"'))
    for (const [name, type] of [
      [hu.editor.list.lower_alpha, "a"],
      [hu.editor.list.upper_roman, "I"],
    ]) {
      await userEvent.click(screen.getByRole("radio", { name }))
      expect(page.html()).toBe(lists(` start="25" type="${type}"`))
    }
    expect(page.editor().state.selection.toJSON()).toEqual({
      type: "node",
      anchor: 0,
    })
  })

  const circles =
    '<ul style="list-style-type: circle"><li>egy</li></ul><p>utána</p>'
  const cells = `<table><tbody><tr><td>${circles}</td><td><ol><li>kettő</li></ol></td></tr></tbody></table>`
  it.each<[string, string, (page: Mounted) => void]>([
    [
      "everything",
      `<p>előtte</p>${circles}<ol><li>kettő</li></ol>`,
      (page) => select(page.editor(), (editor) => editor.commands.selectAll()),
    ],
    ["cells", cells, (page) => selectCells(page, 0, 1)],
    ["cells, from the last one", cells, (page) => selectCells(page, 1, 0)],
  ])(
    "shows the options of the first selected list: %s",
    async (_, body, run) => {
      const page = mountToolbar(body)
      run(page)
      await press(T.list_style)
      expect(
        await screen.findByRole("radio", { name: hu.editor.list.circle })
      ).toBeChecked()
      expect(screen.queryByRole("textbox", { name: T.list_start })).toBeNull()
    }
  )

  // What the two buttons say is what the command does (editor.md §4.3 row 15;
  // research: DECISIONS R97 (D458)).
  it.each([
    [T.bullet_list, "<ul><li>Hírek</li></ul>"],
    [T.ordered_list, "<ol><li>Hírek</li></ol>"],
  ])("offers a list of a heading, and makes it: %s", async (name, list) => {
    const page = mountToolbar("<h2>Hírek</h2><p>szöveg</p>")
    for (const selection of [3, { from: 1, to: 6 }]) {
      select(page.editor(), (editor) =>
        editor.commands.setTextSelection(selection)
      )
      expect(button(name)).toBeEnabled()
      expect(button(name)).toHaveAttribute("aria-pressed", "false")
      await press(name)
      expect(page.html()).toBe(`${list}<p>szöveg</p>`)
      expect(button(name)).toHaveAttribute("aria-pressed", "true")
      select(page.editor(), (editor) => editor.commands.undo())
      expect(page.html()).toBe("<h2>Hírek</h2><p>szöveg</p>")
    }
  })

  it.each([
    ["ul", "<ol><li>utána</li></ol>", T.bullet_list, T.ordered_list],
    ["ul", "<hr>", T.bullet_list, T.ordered_list],
    ["ol", "<ul><li>utána</li></ul>", T.ordered_list, T.bullet_list],
    ["ol", "<hr>", T.ordered_list, T.bullet_list],
  ])(
    "closes the button of an inner list that its items cannot leave: %s before %s",
    async (list, after, own, other) => {
      const inner = `<${list}><li>belső</li><li>alatta</li></${list}>`
      const page = mountToolbar(`<ul><li>külső${inner}${after}</li></ul>`)
      const stored = page.html()
      select(page.editor(), (editor) => {
        let at = 0
        editor.state.doc.descendants((node, position) => {
          at = node.text === "belső" ? position : at
        })
        editor.commands.setTextSelection(at + 1)
      })
      expect(button(own)).toBeDisabled()
      expect(button(own)).toHaveAttribute("aria-pressed", "true")
      await press(own)
      expect(page.html()).toBe(stored)
      // The other kind can be made of it, so its button stays open.
      expect(button(other)).toBeEnabled()
      await press(other)
      expect(page.html()).not.toBe(stored)
    }
  )

  // A list is made in the cell of the selection's head. With whole rows
  // selected, a change of the table moves it to the last cell of its row.
  it.each([
    ["one", "<ul><li>egy</li></ul>", "kettő", "egy", "<ul><li>kettő</li></ul>"],
    ["none", "<h2>egy</h2>", "<hr>", "<h2>egy</h2>", "<hr>"],
  ])(
    "offers a list for whole rows with a merged cell as it is made: %s",
    (makes, first, last, firstAfter, lastAfter) => {
      const body = (...cells: string[]) =>
        `${TABLE}${TBODY}<tr><td colspan="2">Cím</td></tr><tr><td>${cells.join("</td><td>")}</td></tr></tbody></table>`
      const page = mountToolbar(body(first, last))
      selectCells(page, 0, 1)
      const enabled = [T.bullet_list, T.ordered_list].map(
        (name) => !button(name).hasAttribute("disabled")
      )
      expect(enabled).toEqual(Array(2).fill(makes === "one"))
      select(page.editor(), (editor) => editor.commands.toggleBulletList())
      expect(page.html()).toBe(body(firstAfter, lastAfter))
    }
  )

  // Research: DECISIONS R97 (D459).
  it("offers no list of a text with an image in it", () => {
    const page = mountToolbar(`<h2>Hírek</h2>${IMAGE}<p>szöveg</p>`)
    select(page.editor(), (editor) => editor.commands.selectAll())
    expect(button(T.bullet_list)).toBeDisabled()
    expect(button(T.ordered_list)).toBeDisabled()
  })

  it("offers a heading of a list item, and makes it", async () => {
    const page = mountToolbar("<ul><li>egy</li></ul>")
    cursorAt(page, 4)
    const heading = hu.editor.toolbar.heading.replace("%{level}", "2")
    expect(button(heading)).toBeEnabled()
    await press(heading)
    expect(page.html()).toBe("<h2>egy</h2>")
  })

  it("makes a quote and a rule", async () => {
    const page = mountToolbar("<p>Idézet</p>")
    await press(T.blockquote)
    expect(page.html()).toBe("<blockquote>Idézet</blockquote>")
    select(page.editor(), (editor) => editor.commands.setTextSelection(2))
    await press(T.blockquote)
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection(editor.state.doc.content.size - 1)
    )
    await press(T.rule)
    // TipTap's rule leaves a paragraph after it, as in the E1 golden file
    // `command-lists-and-quote`.
    expect(page.html()).toBe("<p>Idézet</p><hr><p></p>")
  })

  it("colours, highlights and sizes text with the fixed values only", async () => {
    const page = mountToolbar("<p>Szöveg</p>")
    select(page.editor(), (editor) => editor.commands.selectAll())
    await choose(T.color, hu.editor.palette.red)
    await choose(T.highlight, hu.editor.palette.yellow)
    await choose(T.size, hu.editor.size.large)
    expect(page.html()).toBe(
      '<p><span style="background-color: #ffff00; color: #c00000; font-size: 1.25em">Szöveg</span></p>'
    )
    // „Normál” and the menus' first entries take each value away.
    await choose(T.size, hu.editor.size.normal)
    await choose(T.highlight, hu.editor.palette.none_highlight)
    await choose(T.color, hu.editor.palette.none_color)
    expect(page.html()).toBe("<p>Szöveg</p>")
  })

  it("sets a link only to an address that the server keeps, and removes it", async () => {
    const page = mountToolbar("<p>Szöveg</p>")
    select(page.editor(), (editor) => editor.commands.selectAll())
    await press(T.link)
    const address = await screen.findByRole("textbox", {
      name: hu.editor.link.url_label,
    })
    await userEvent.type(address, "javascript:alert(1)")
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.link.save })
    )
    expect(await screen.findByRole("alert")).toHaveTextContent(
      hu.editor.link.invalid
    )
    expect(page.html()).toBe("<p>Szöveg</p>")
    await userEvent.clear(address)
    // linkifyjs never links this form while typing: the form is its way in.
    await userEvent.type(address, "tel:+3612345678")
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.link.save })
    )
    expect(page.html()).toBe(
      '<p><a href="tel:+3612345678" target="_blank" rel="noopener noreferrer">Szöveg</a></p>'
    )
    await press(T.link)
    await userEvent.click(
      await screen.findByRole("button", { name: hu.editor.link.remove })
    )
    expect(page.html()).toBe("<p>Szöveg</p>")
  })

  it("inserts a link with its own text where nothing is selected", async () => {
    const page = mountToolbar("<p>Lásd: .</p>")
    cursorAt(page, 7)
    await press(T.link)
    await userEvent.type(
      await screen.findByRole("textbox", { name: hu.editor.link.url_label }),
      "https://www.example.org/"
    )
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.editor.link.text_label }),
      "a honlap"
    )
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.link.save })
    )
    expect(page.html()).toBe(
      '<p>Lásd: <a href="https://www.example.org/" target="_blank" rel="noopener noreferrer">a honlap</a>.</p>'
    )
  })

  it("inserts a table with a header row and edits its cells from the menu", async () => {
    const page = mountToolbar("<p>Táblázat:</p>")
    cursorAt(page, 11)
    await choose(T.table, hu.editor.table.insert, "menuitem")
    // As the E1 golden file `command-table-insert` stores it.
    expect(page.html()).toBe(
      `<p>Táblázat:</p>${TABLE}${TBODY}<tr><th></th><th></th><th></th></tr><tr><td></td><td></td><td></td></tr><tr><td></td><td></td><td></td></tr></tbody></table>`
    )
    expect(button(T.table)).toHaveAttribute("aria-pressed", "true")
    await choose(T.table, hu.editor.table.column_delete, "menuitem")
    await choose(T.table, hu.editor.table.row_delete, "menuitem")
    expect(page.html()).toBe(
      `<p>Táblázat:</p>${TABLE}${TBODY}<tr><td></td><td></td></tr><tr><td></td><td></td></tr></tbody></table>`
    )
    await choose(T.table, hu.editor.table.borders_all, "menuitem")
    await choose(T.table, hu.editor.table.valign_middle, "menuitem")
    await choose(T.table, hu.editor.table.wrap, "menuitem")
    expect(page.html()).toContain(
      '<td style="border-bottom: 1px solid #000000; border-left: 1px solid #000000; border-right: 1px solid #000000; border-top: 1px solid #000000; vertical-align: middle; white-space: nowrap"></td>'
    )
    await press(T.table)
    await userEvent.click(
      await screen.findByRole("menuitem", { name: hu.editor.table.fill })
    )
    await userEvent.click(
      await screen.findByRole("menuitemradio", {
        name: hu.editor.palette.pale_blue,
      })
    )
    expect(page.html()).toContain("background-color: #ddebf7")
    // The colours stay open after a choice, over the menu. Escape closes one of
    // the two at a time, the colours first.
    expect(screen.getAllByRole("menu", { hidden: true })).toHaveLength(2)
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.getAllByRole("menu")).toHaveLength(1)
    })
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("menu")).toBeNull()
    })
    await choose(T.table, hu.editor.table.delete, "menuitem")
    expect(page.html()).toBe("<p>Táblázat:</p>")
  })

  it("offers only the insert outside a table", async () => {
    mountToolbar("<p>Szöveg</p>")
    await press(T.table)
    expect(
      await screen.findByRole("menuitem", { name: hu.editor.table.insert })
    ).not.toHaveAttribute("aria-disabled", "true")
    for (const name of [
      hu.editor.table.row_after,
      hu.editor.table.merge,
      hu.editor.table.borders_all,
      hu.editor.table.wrap,
      hu.editor.table.delete,
    ]) {
      expect(screen.getByRole("menuitem", { name })).toHaveAttribute(
        "aria-disabled",
        "true"
      )
    }
  })

  // The menu has an item of its own that deletes the whole table (research:
  // DECISIONS R97 (D458)).
  it.each<[string, number, number, string | null, string | null]>([
    ["every cell", 0, 8, null, null],
    ["a cell of every row", 0, 6, null, "bc ef hi"],
    ["a cell of every column", 0, 2, "def ghi", null],
    ["every row but one", 3, 8, "abc", null],
    ["every column but one", 1, 8, null, "a d g"],
    ["one cell", 4, 4, "abc ghi", "ac df gi"],
  ])(
    "offers the delete of rows and columns while one would be left: %s",
    async (_name, anchor, head, withoutRows, withoutColumns) => {
      const all = "abc def ghi"
      const rows = (cells: string) =>
        cells
          .split(" ")
          .map((row) => `<tr>${row.replace(/./g, "<td>$&</td>")}</tr>`)
          .join("")
      const body = (cells: string) =>
        `${TABLE}${TBODY}${rows(cells)}</tbody></table>`
      const page = mountToolbar(body(all))
      for (const [name, left] of [
        [hu.editor.table.row_delete, withoutRows],
        [hu.editor.table.column_delete, withoutColumns],
      ] as const) {
        selectCells(page, anchor, head)
        await press(T.table)
        const item = await screen.findByRole("menuitem", { name })
        expect(item.getAttribute("aria-disabled") === "true").toBe(
          left === null
        )
        expect(
          screen.getByRole("menuitem", { name: hu.editor.table.delete })
        ).not.toHaveAttribute("aria-disabled", "true")
        await userEvent.click(item)
        expect(page.html()).toBe(body(left ?? all))
        // An item that is off leaves the menu open.
        await userEvent.keyboard("{Escape}")
        await waitFor(() => {
          expect(screen.queryByRole("menu")).toBeNull()
        })
        if (left !== null) {
          select(page.editor(), (editor) => editor.commands.undo())
        }
      }
    }
  )

  /** Opens the table menu and finds an item in it. */
  const openTableMenu = async (name: string) => {
    await press(T.table)
    return screen.findByRole("menuitem", { name })
  }
  /** Expects that an item is off, and that a click on it does nothing. */
  const expectOff = async (page: Mounted, item: HTMLElement) => {
    const before = page.html()
    expect(item).toHaveAttribute("aria-disabled", "true")
    await userEvent.click(item)
    expect(page.html()).toBe(before)
    // An item that is off leaves the menu open.
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("menu")).toBeNull()
    })
  }

  // To put a table or a rule into a cell, one clicks into the cell first
  // (research: DECISIONS R98 (D463)).
  it.each<[string, (page: Mounted) => void]>([
    ["one cell", (page) => selectCells(page, 2, 2)],
    ["a row", (page) => selectCells(page, 2, 3)],
    ["a column", (page) => selectCells(page, 3, 1)],
    ["every cell", (page) => selectCells(page, 0, 3)],
    [
      "the table, from outside",
      (page) =>
        select(page.editor(), (editor) => editor.commands.setNodeSelection(0)),
    ],
  ])(
    "offers a rule and a new table at the cursor in a cell, not over selected cells: %s",
    async (_name, selectSome) => {
      const body = (last: string) =>
        `${TABLE}${TBODY}<tr><td>a</td><td>b</td></tr><tr><td>c</td><td>${last}</td></tr></tbody></table>`
      const page = mountToolbar(body("d"))
      selectSome(page)
      const { insert } = hu.editor.table
      expect(button(T.rule)).toBeDisabled()
      await expectOff(page, await openTableMenu(insert))

      cursorAt(page, positionOf(page, "d"))
      await press(T.rule)
      expect(page.html()).toBe(body("<hr><p>d</p>"))
      select(page.editor(), (editor) => editor.commands.undo())
      const item = await openTableMenu(insert)
      expect(item).not.toHaveAttribute("aria-disabled", "true")
      await userEvent.click(item)
      const row = (tag: string) => `<tr>${`<${tag}></${tag}>`.repeat(3)}</tr>`
      expect(page.html()).toBe(
        body(
          `${TABLE}${TBODY}${row("th")}${row("td").repeat(2)}</tbody></table><p>d</p>`
        )
      )
    }
  )

  it("splits the merged cell of the cursor, not one that a text selection leaves", async () => {
    const body = (cells: string) =>
      `${TABLE}${TBODY}<tr><td>a</td><td>b</td></tr><tr>${cells}</tr></tbody></table><p>utána</p>`
    const merged = body('<td colspan="2">cd</td>')
    const page = mountToolbar(merged)
    const { split } = hu.editor.table
    const from = positionOf(page, "cd")
    // As Shift and the down arrow select from the last row.
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from, to: positionOf(page, "tána") })
    )
    await expectOff(page, await openTableMenu(split))

    cursorAt(page, from)
    const item = await openTableMenu(split)
    expect(item).not.toHaveAttribute("aria-disabled", "true")
    await userEvent.click(item)
    expect(page.html()).toBe(body("<td>cd</td><td></td>"))
  })

  it("embeds YouTube's embed code with the video button, titled „Videó”", async () => {
    // editor.md §4.3 row 9: the dialog takes a URL or the embed code (D128),
    // and the generic English title becomes „Videó” (D135).
    const page = mountToolbar("<p>Videó:</p>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection(editor.state.doc.content.size - 1)
    )
    await press(T.video)
    await userEvent.click(
      await screen.findByLabelText(hu.editor.youtube.input_label)
    )
    await userEvent.paste(youtubeFixture("youtube-embed-dialog-default"))
    expect(screen.getByLabelText(hu.editor.youtube.title_label)).toHaveValue(
      "Videó"
    )
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.youtube.insert })
    )
    expect(page.html()).toBe(
      '<p>Videó:</p><p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ" width="640" height="360" title="Videó" style="aspect-ratio: 16 / 9; height: auto; max-width: 640px; min-height: 200px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>'
    )
  })

  it("embeds a Padlet board with its button", async () => {
    const page = mountToolbar("<p>Tábla:</p>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection(editor.state.doc.content.size - 1)
    )
    await press(T.padlet)
    await userEvent.type(
      await screen.findByLabelText(hu.editor.padlet.input_label),
      "https://padlet.com/embed/KEY"
    )
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.padlet.insert })
    )
    // As the E1 golden file `command-insert-padlet` stores it.
    expect(page.html()).toBe(
      '<p>Tábla:</p><p data-padlet-embed=""><iframe src="https://padlet.com/embed/KEY" width="100%" height="608" title="Padlet" style="height: 608px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>'
    )
  })

  it("inserts a library image at its natural size, without alternative text", async () => {
    const measure = vi.fn<MeasureImage>(() =>
      Promise.resolve({ width: 700, height: 525 })
    )
    const page = mountToolbar("<p>Kép:</p>", { measure })
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection(editor.state.doc.content.size - 1)
    )
    await press(T.image)
    await userEvent.click(
      await screen.findByRole("button", { name: /^kep\.jpg/ })
    )
    await waitFor(() => {
      expect(page.html()).toBe(
        '<p>Kép:</p><p><img src="/storage/uploads/kep.jpg" width="700" height="525" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 700px"></p>'
      )
    })
    expect(measure).toHaveBeenCalledWith(
      "/storage/uploads/kep.jpg",
      expect.anything()
    )
  })

  it("uploads a file of the disk after the selected text, which stays", async () => {
    const uploadImage = vi.fn<UploadImage>(() =>
      Promise.resolve({
        src: "/storage/uploads/posts/7/udvar.png",
        width: 350,
        height: 175,
      })
    )
    const page = mountToolbar("<p>Az udvar képe</p>", { uploadImage })
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 4, to: 9 })
    )
    await press(T.image)
    const png = new File(
      [new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])],
      "udvar.png",
      { type: "image/png" }
    )
    await userEvent.upload(
      await screen.findByLabelText(hu.editor.image.choose_file, {
        selector: "input",
      }),
      png
    )
    await waitFor(() => {
      expect(page.html()).toBe(
        '<p>Az udvar</p><p><img src="/storage/uploads/posts/7/udvar.png" width="350" height="175" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 350px"></p><p>képe</p>'
      )
    })
    expect(uploadImage).toHaveBeenCalledExactlyOnceWith(
      png,
      expect.any(AbortSignal)
    )
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(page.notices).toEqual([])
  })

  it("offers a library file that no site shows as an image as a link instead", async () => {
    const page = mountToolbar("<p>Kép: .</p>")
    cursorAt(page, 6)
    await press(T.image)
    await userEvent.click(
      await screen.findByRole("button", { name: /^regi\.jfif/ })
    )
    expect(await screen.findByText(hu.editor.media.not_an_image)).toBeVisible()
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.media.insert_link })
    )
    expect(page.html()).toBe(
      '<p>Kép: <a href="/storage/uploads/regi.jfif" target="_blank" rel="noopener noreferrer">regi.jfif</a>.</p>'
    )
  })

  it("says so when an image does not load, and inserts nothing", async () => {
    const page = mountToolbar("<p>Kép:</p>", {
      measure: () => Promise.reject(new Error("no image")),
    })
    await press(T.image)
    await userEvent.click(
      await screen.findByRole("button", { name: /^kep\.jpg/ })
    )
    await waitFor(() => {
      expect(page.notices).toEqual(["editor.media.unreadable"])
    })
    expect(page.html()).toBe("<p>Kép:</p>")
  })

  it("links the selected text to a library file that no site shows as an image", async () => {
    const page = mountToolbar("<p>A régi kép</p>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 3, to: 11 })
    )
    await press(T.image)
    await pickFile(/^regi\.jfif/)
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.media.insert_link })
    )
    expect(page.html()).toBe(
      `<p>A ${linked("/storage/uploads/regi.jfif", "régi kép")}</p>`
    )
  })

  it.each<[string, string, (editor: Editor) => void, string]>([
    [
      "links the whole text to such a file after Ctrl+A",
      "<p>A régi kép</p>",
      (editor) => editor.commands.selectAll(),
      `<p>${linked("/storage/uploads/regi.jfif", "A régi kép")}</p>`,
    ],
    [
      "puts such a link after a selected image, not in its place",
      IMAGE,
      (editor) => editor.commands.setNodeSelection(0),
      `${IMAGE}<p>${linked("/storage/uploads/regi.jfif", "regi.jfif")}</p>`,
    ],
    [
      "puts such a link after the images when Ctrl+A selects no text",
      IMAGE,
      (editor) => editor.commands.selectAll(),
      `${IMAGE}<p>${linked("/storage/uploads/regi.jfif", "regi.jfif")}</p>`,
    ],
  ])("%s", async (_name, stored, choice, expected) => {
    const page = mountToolbar(stored)
    select(page.editor(), choice)
    await press(T.image)
    await pickFile(/^regi\.jfif/)
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.media.insert_link })
    )
    expect(page.html()).toBe(expected)
    expect(page.notices).toEqual([])
  })

  it("inserts a library image after the selected text, which stays, in one undo step", async () => {
    const page = mountToolbar("<p>Az udvar képe</p>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 4, to: 9 })
    )
    await press(T.image)
    await pickFile(/^kep\.jpg/)
    await waitFor(() => {
      expect(page.html()).toBe(`<p>Az udvar</p>${IMAGE}<p>képe</p>`)
    })
    act(() => {
      page.editor().commands.undo()
    })
    expect(page.html()).toBe("<p>Az udvar képe</p>")
    act(() => {
      page.editor().commands.redo()
    })
    expect(page.html()).toBe(`<p>Az udvar</p>${IMAGE}<p>képe</p>`)
  })

  it("inserts a library image beside an upload that is running", async () => {
    let stored: (image: UploadedImage) => void = () => undefined
    const page = mountToolbar("<p>Az udvar:</p>", {
      uploadImage: () =>
        new Promise((resolve) => {
          stored = resolve
        }),
    })
    cursorAt(page, 10)
    await press(T.image)
    await userEvent.upload(
      await screen.findByLabelText(hu.editor.image.choose_file, {
        selector: "input",
      }),
      PNG
    )
    expect(await screen.findByText(hu.editor.image.uploading)).toBeVisible()
    cursorAt(page, 10)
    await press(T.image)
    await userEvent.click(
      await screen.findByRole("tab", { name: hu.editor.image.tab_library })
    )
    await pickFile(/^kep\.jpg/)
    await waitFor(() => {
      expect(page.html()).toBe(`<p>Az udvar:</p>${IMAGE}`)
    })
    expect(screen.getByText(hu.editor.image.uploading)).toBeVisible()
    stored({
      src: "/storage/uploads/posts/7/udvar.png",
      width: 350,
      height: 175,
    })
    await waitFor(() => {
      expect(page.html()).toBe(
        `<p>Az udvar:</p>${IMAGE}<p><img src="/storage/uploads/posts/7/udvar.png" width="350" height="175" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 350px"></p>`
      )
    })
    expect(page.notices).toEqual([])
  })

  it("changes no body that became read only while an image was picked, and says so", async () => {
    const page = mountToolbar("<p>Kép:</p>", {
      uploadImage: () => Promise.reject(new Error("never sent")),
    })
    // The library's image, the disk's image and the link to a library file.
    const picks: readonly (() => Promise<void>)[] = [
      () => pickFile(/^kep\.jpg/),
      async () => {
        await pickFile(/^regi\.jfif/)
        await userEvent.click(
          screen.getByRole("button", { name: hu.editor.media.insert_link })
        )
      },
      () =>
        userEvent.upload(
          screen.getByLabelText(hu.editor.image.choose_file, {
            selector: "input",
          }),
          PNG
        ),
    ]
    for (const [index, pick] of picks.entries()) {
      await press(T.image)
      await userEvent.click(
        await screen.findByRole("tab", {
          name: hu.editor.image[index === 2 ? "tab_upload" : "tab_library"],
        })
      )
      page.setDisabled(true)
      await pick()
      await waitFor(() => {
        expect(page.notices).toHaveLength(index + 1)
      })
      page.setDisabled(false)
    }
    expect(new Set(page.notices)).toEqual(new Set(["editor.media.read_only"]))
    expect(page.html()).toBe("<p>Kép:</p>")
  })

  it.each(["loads", "does not load"])(
    "says nothing when an image %s after the form was left",
    async (outcome) => {
      let settle: () => void = () => undefined
      const page = mountToolbar("<p>Kép:</p>", {
        measure: () =>
          new Promise((resolve, reject) => {
            settle = () =>
              outcome === "loads"
                ? resolve({ width: 700, height: 525 })
                : reject(new Error("no image"))
          }),
      })
      const editor = page.editor()
      await press(T.image)
      await pickFile(/^kep\.jpg/)
      page.leave()
      await waitFor(() => expect(editor.isDestroyed).toBe(true))
      settle()
      await act(() => new Promise((resolve) => setTimeout(resolve)))
      expect(page.notices).toEqual([])
    }
  )

  it("closes the media buttons where a media node cannot go", async () => {
    // editor.md §4.2: media only at the top level, never in a list item.
    mountToolbar("<ul><li>egy</li></ul>")
    for (const name of [T.image, T.video, T.padlet]) {
      expect(button(name)).toBeDisabled()
    }
  })

  it("closes every button while the input is read only", async () => {
    mountToolbar("<p>Szöveg</p>", { disabled: true })
    const toolbar = await screen.findByRole("toolbar", { name: T.label })
    for (const element of within(toolbar).getAllByRole("button")) {
      expect(element).toBeDisabled()
    }
  })
})

describe("the media library in the link form", () => {
  const L = hu.editor.link
  const LINK = T.link

  /** The form's address field, which the open library hides. */
  const address = () => screen.findByRole("textbox", { name: L.url_label })
  /** The field of a new link's text. */
  const text = () => screen.getByRole("textbox", { name: L.text_label })
  const library = () =>
    screen.findByRole("dialog", { name: hu.media.picker.title })

  /** Opens the library from the open link form. */
  const browse = async () => {
    await userEvent.click(await screen.findByRole("button", { name: L.browse }))
    return library()
  }
  /** Picks a file in the library, and waits for the form. */
  const take = async (name: RegExp) => {
    await browse()
    await pickFile(name)
    await waitFor(() => {
      expect(
        screen.queryByRole("dialog", { name: hu.media.picker.title })
      ).toBeNull()
    })
  }
  const set = () =>
    userEvent.click(screen.getByRole("button", { name: L.save }))

  it("links the selected text to a file of any kind, in one undo step", async () => {
    const page = mountToolbar("<p>A meghívó itt van.</p>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 3, to: 10 })
    )
    await press(LINK)
    await address()
    // The library is read when somebody looks into it, not before.
    expect(page.read).toEqual([])
    const names = within(await browse())
      .getAllByRole("listitem")
      .map((item) => item.textContent.replace(/2.kB$/, ""))
    expect(names).toEqual(LIBRARY.uploads.map(({ name }) => name))
    expect(page.read).toEqual(["uploads"])
    await pickFile(/^Meghívó/)

    // The address as the server spells it, encoded once.
    expect(await address()).toHaveValue(
      "/storage/uploads/Megh%C3%ADv%C3%B3%20%231%20%2850%25%2B%29.pdf"
    )
    expect(screen.queryByRole("textbox", { name: L.text_label })).toBeNull()
    expect(page.html()).toBe("<p>A meghívó itt van.</p>")
    await set()
    expect(page.html()).toBe(
      `<p>A ${linked(INVITATION.src!, "meghívó")} itt van.</p>`
    )
    expect(screen.queryByRole("textbox", { name: L.url_label })).toBeNull()
    act(() => {
      page.editor().commands.undo()
    })
    expect(page.html()).toBe("<p>A meghívó itt van.</p>")
  })

  it("gives a new link the name of its file, until somebody writes another text", async () => {
    const page = mountToolbar("<p>Lásd: .</p>")
    cursorAt(page, 7)
    await press(LINK)
    await take(/^Meghívó/)
    expect(text()).toHaveValue("Meghívó #1 (50%+).pdf")
    // Another file brings its own name.
    await take(/^Program/)
    expect(text()).toHaveValue("Program.docx")
    await set()
    expect(page.html()).toBe(
      `<p>Lásd: ${linked("/storage/uploads/Program.docx", "Program.docx")}.</p>`
    )
    act(() => {
      page.editor().commands.undo()
    })
    cursorAt(page, 7)
    await press(LINK)
    await take(/^Program/)
    await userEvent.clear(text())
    await userEvent.type(text(), "a meghívót")
    await take(/^Meghívó/)
    expect(text()).toHaveValue("a meghívót")
    await set()
    expect(page.html()).toBe(
      `<p>Lásd: ${linked(INVITATION.src!, "a meghívót")}.</p>`
    )
  })

  it("gives the link at the cursor the file's address, and keeps its text", async () => {
    const page = mountToolbar(
      `<p>A ${linked("https://www.example.org/", "meghívó")} itt van.</p>`
    )
    cursorAt(page, 5)
    await press(LINK)
    expect(await address()).toHaveValue("https://www.example.org/")
    await take(/^Meghívó/)
    expect(screen.queryByRole("textbox", { name: L.text_label })).toBeNull()
    await set()
    expect(page.html()).toBe(
      `<p>A ${linked(INVITATION.src!, "meghívó")} itt van.</p>`
    )
  })

  it("links two files one after the other: the second is a link of its own", async () => {
    const page = mountToolbar("<p>Lásd:</p>")
    cursorAt(page, 6)
    await press(LINK)
    await take(/^Program/)
    await set()
    // The cursor stands behind the first link, which the form leaves alone.
    expect(button(LINK)).toHaveAttribute("aria-pressed", "false")
    await press(LINK)
    expect(await address()).toHaveValue("")
    expect(screen.queryByRole("button", { name: L.remove })).toBeNull()
    await take(/^Meghívó/)
    expect(text()).toHaveValue("Meghívó #1 (50%+).pdf")
    await set()
    expect(page.html()).toBe(
      `<p>Lásd:${linked(PROGRAMME.src!, "Program.docx")}${linked(INVITATION.src!, "Meghívó #1 (50%+).pdf")}</p>`
    )
    // In the text of a link the form changes that link.
    cursorAt(page, 9)
    expect(button(LINK)).toHaveAttribute("aria-pressed", "true")
    await press(LINK)
    expect(await address()).toHaveValue(PROGRAMME.src!)
  })

  it("says why a file cannot be linked, and lets another one be picked", async () => {
    mountToolbar("<p>Szöveg</p>")
    await press(LINK)
    // The form's own refusal goes with the next address.
    await userEvent.type(await address(), "javascript:alert(1)")
    await set()
    expect(await screen.findByRole("alert")).toHaveTextContent(L.invalid)
    const dialog = await browse()
    await pickFile(/^rajz\.svg/)
    expect(within(dialog).getByRole("alert")).toHaveTextContent(L.file_refused)
    await pickFile(/^Program/)
    expect(await address()).toHaveValue("/storage/uploads/Program.docx")
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it("is worked from the keyboard: Escape closes the library alone, and the focus and the selection come back", async () => {
    const page = mountToolbar("<p>A meghívó itt van.</p>")
    select(page.editor(), (editor) =>
      editor.commands.setTextSelection({ from: 3, to: 10 })
    )
    act(() => button(LINK).focus())
    await userEvent.keyboard("{Enter}")
    const field = await address()
    await waitFor(() => expect(field).toHaveFocus())
    await userEvent.keyboard("/hirek")
    await userEvent.tab()
    const open = screen.getByRole("button", { name: L.browse })
    expect(open).toHaveFocus()
    await userEvent.keyboard("{Enter}")
    const dialog = await library()
    await waitFor(() => {
      expect(dialog).toContainElement(document.activeElement as HTMLElement)
    })

    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(
        screen.queryByRole("dialog", { name: hu.media.picker.title })
      ).toBeNull()
    })
    await waitFor(() => {
      expect(screen.getByRole("button", { name: L.browse })).toHaveFocus()
    })
    expect(await address()).toHaveValue("/hirek")

    await userEvent.keyboard("{Enter}")
    const image = await screen.findByRole("button", { name: /^kep\.jpg/ })
    act(() => image.focus())
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(screen.getByRole("button", { name: L.browse })).toHaveFocus()
    })
    act(() => screen.getByRole("textbox", { name: L.url_label }).focus())
    await userEvent.keyboard("{Enter}")
    expect(page.html()).toBe(
      `<p>A ${linked("/storage/uploads/kep.jpg", "meghívó")} itt van.</p>`
    )
  })

  it("gives the focus back as the library starts to close, and a held Enter opens and picks nothing", async () => {
    // One session, which knows that a key is still down.
    const user = userEvent.setup()
    mountToolbar("<p>Szöveg</p>")
    await press(LINK)
    await address()
    fadePopupsForever()
    const open = screen.getByRole("button", { name: L.browse })
    act(() => open.focus())
    await user.keyboard("{Enter>3}")
    const image = await screen.findByRole("button", { name: /^kep\.jpg/ })
    act(() => image.focus())
    // Still the first press: the browser presses no button for it.
    expect(fireEvent.keyDown(image, { key: "Enter", repeat: true })).toBe(false)
    await user.keyboard("{/Enter}{Enter>3/}")
    expect(open).toHaveFocus()
    expect(screen.getByLabelText(L.url_label)).toHaveValue(
      "/storage/uploads/kep.jpg"
    )
    await user.tab()
    expect(screen.getByLabelText(L.text_label)).toHaveFocus()
  })

  it("is not offered without „Médiatár kezelése”, and nothing of it is read", async () => {
    const canAccess = vi.fn<NonNullable<AuthProvider["canAccess"]>>(
      ({ resource }) => Promise.resolve(resource !== "media")
    )
    const page = mountToolbar("<p>Szöveg</p>", { canAccess })
    select(page.editor(), (editor) => editor.commands.selectAll())
    await press(LINK)
    // The rest of the form works as before.
    await userEvent.type(await address(), "https://www.example.org/")
    expect(canAccess).toHaveBeenCalledWith(
      expect.objectContaining({ resource: "media", action: "list" })
    )
    expect(screen.queryByRole("button", { name: L.browse })).toBeNull()
    expect(screen.queryByRole("button", { name: T.image })).toBeNull()
    await set()
    expect(page.html()).toBe(
      `<p>${linked("https://www.example.org/", "Szöveg")}</p>`
    )
    expect(page.read).toEqual([])
  })

  it("is not offered while the permission is still being read", async () => {
    let answer: (allowed: boolean) => void = () => undefined
    const page = mountToolbar("<p>Szöveg</p>", {
      canAccess: () =>
        new Promise<boolean>((resolve) => {
          answer = resolve
        }),
    })
    await press(LINK)
    await address()
    expect(screen.queryByRole("button", { name: L.browse })).toBeNull()
    expect(screen.queryByRole("button", { name: T.image })).toBeNull()
    expect(page.read).toEqual([])
    answer(true)
    expect(await screen.findByRole("button", { name: L.browse })).toBeEnabled()
  })

  it("changes no body that became read only while the form was open", async () => {
    const stored = `<p>A ${linked("/hirek", "meghívó")} itt van.</p>`
    const page = mountToolbar(stored)
    cursorAt(page, 5)
    await press(LINK)
    await take(/^Program/)
    page.setDisabled(true)
    expect(screen.getByRole("button", { name: L.save })).toBeDisabled()
    expect(screen.getByRole("button", { name: L.remove })).toBeDisabled()
    await userEvent.type(await address(), "{Enter}")
    expect(page.html()).toBe(stored)
    // What was picked is still there when the body can be changed again.
    page.setDisabled(false)
    await set()
    expect(page.html()).toBe(
      `<p>A ${linked("/storage/uploads/Program.docx", "meghívó")} itt van.</p>`
    )
  })
})

describe("readListStart", () => {
  it.each([
    ["0", 0],
    ["5", 5],
    [" 12 ", 12],
    ["9999", 9999],
  ])("reads %j as %d", (text, start) => {
    expect(readListStart(text)).toBe(start)
  })

  it.each(["", "-1", "1.5", "10000", "00001", "abc", "１"])(
    "refuses %j",
    (text) => {
      expect(readListStart(text)).toBeNull()
    }
  )

  it("reads every whole number from 0 to 9999 that it writes, and nothing larger", () => {
    fc.assert(
      fc.property(fc.integer({ min: 0, max: 99_999 }), (start) => {
        expect(readListStart(String(start))).toBe(start <= 9999 ? start : null)
      })
    )
  })
})
