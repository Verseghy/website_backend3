/**
 * The body editor's Hungarian toolbar (editor.md §4.5, parity POS-C02) on a
 * real editor with the site schema: every group of §4.5 by its Hungarian
 * name, and what each button, menu and dialog stores, checked on the stored
 * HTML that a save keeps. The marks, headings, alignments, lists with their
 * marker and start, quote, rule and clear formatting; the colour, highlight
 * and size menus with their fixed values; the link form with the server's
 * address rule; the table menu; the video, Padlet and image buttons, which
 * are closed where a media node cannot go (§4.2); and the read-only toolbar.
 * The YouTube input is a committed research fixture, whose `si` is invented
 * (`test/fixtures/youtube/README.md`).
 */
import type { Editor } from "@tiptap/core"
import { EditorContent } from "@tiptap/react"
import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import fc from "fast-check"
import { CoreAdminContext, type DataProvider } from "ra-core"
import { useRef, useState } from "react"
import { describe, expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import type { UploadImage } from "@/rich-text/extensions/pending-images"
import type { LostFact } from "@/rich-text/loss-guard"
import { renderHungarian } from "@/test/render"
import { youtubeFixture } from "@/test/youtube-fixtures"

import { readListStart } from "./ListOptions"
import type { MeasureImage } from "./body-image"
import { SiteToolbar } from "./SiteToolbar"
import { storedHtmlOf, useSiteEditor } from "./use-site-editor"

const T = hu.editor.toolbar

/** The table's own style and its body's, as the serialiser writes them. */
const TABLE =
  '<table style="border-collapse: collapse; max-width: fit-content">'
const TBODY = '<tbody style="display: table-row-group">'

/** An invented library entry. */
function file(id: string): MediaEntryResponse {
  return {
    id,
    name: id.slice(id.lastIndexOf("/") + 1),
    kind: "image",
    size: 2048,
    modified_at: "2026-10-24T12:05:00Z",
    src: `/storage/${id}`,
    public_url: `https://example.org/storage/${id}`,
  }
}

/** The library: one folder with an image and one that no site shows. */
const LIBRARY: Record<string, MediaEntryResponse[]> = {
  uploads: [file("uploads/kep.jpg"), file("uploads/regi.jfif")],
}

/** What a mounted toolbar gives the test. */
interface Mounted {
  /** The editor, once it is made. */
  readonly editor: () => Editor
  /** The stored HTML of its document now. */
  readonly html: () => string
  /** The notices that the toolbar showed, by `hu.ts` key. */
  readonly notices: string[]
}

/**
 * Mounts the toolbar over an editor that holds `stored`.
 *
 * @param stored - the body the editor loads.
 * @param options - `disabled`: the toolbar's prop; `measure`: the image
 *   measure, a 700 × 525 image by default; `uploadImage`: the request of the
 *   editor's upload path, none by default.
 * @returns the editor and the notices.
 */
function mountToolbar(
  stored: string,
  {
    disabled = false,
    measure = () => Promise.resolve({ width: 700, height: 525 }),
    uploadImage,
  }: {
    readonly disabled?: boolean
    readonly measure?: MeasureImage
    readonly uploadImage?: UploadImage
  } = {}
): Mounted {
  let made: Editor | null = null
  const notices: string[] = []
  function Page() {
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
    const data = LIBRARY[filter.path] ?? []
    return { data, total: data.length }
  }
  renderHungarian(
    <CoreAdminContext
      dataProvider={{ getList } as unknown as DataProvider}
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
  return { editor, html: () => storedHtmlOf(editor()), notices }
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
