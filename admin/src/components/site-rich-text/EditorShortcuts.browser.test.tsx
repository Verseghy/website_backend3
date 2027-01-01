/**
 * The list shortcuts, the list buttons and the table menu of the body editor in
 * real browsers (editor.md §4.3 row 15).
 *
 * The shortcuts, under the browser's own keys over a whole body: a body with
 * an image cannot become a list, so they leave its text, the selection and the
 * undo history alone. Which shortcut a key means is the engine's to say, in
 * the key and the key code of its events, which a test under jsdom makes up.
 *
 * The buttons, under the mouse, where the cursor is after a click into the
 * text: open in a heading, which they make a list of, and closed in an inner
 * list that its items cannot leave.
 *
 * The table menu, over cells that the mouse has selected: it deletes some of
 * the rows, but for all of them it has the item that deletes the table. It puts
 * a new table into the cell that was clicked into, and into no selected one; the
 * rule's button is off over selected cells too.
 *
 * Every other command and selection is tested under jsdom
 * (`src/rich-text/extensions/whole-commands.test.ts`, `SiteToolbar.test.tsx`).
 */
import { render, screen, waitFor } from "@testing-library/react"
import type { TiptapEditorHTMLElement } from "@tiptap/core"
import { redoDepth, undoDepth } from "@tiptap/pm/history"
import { CoreAdminContext, Form, ResourceContextProvider } from "ra-core"
import { describe, expect, it, vi } from "vitest"
import { commands, userEvent } from "vitest/browser"

import { SidebarProvider } from "@/components/ui/sidebar"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"

import { SiteRichTextInput } from "./SiteRichTextInput"

const TEXT =
  "<h2>Hírek</h2><ul><li>egy</li><li>kettő</li></ul><blockquote>idézet</blockquote>"
const IMAGE =
  '<p><img src="/storage/uploads/a.jpg" width="350" height="175" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 350px"></p>'

/**
 * The key that the shortcuts go with, read as prosemirror-keymap reads it:
 * Playwright's WebKit calls itself a Mac, but its platform is the machine's.
 */
const CONTROL = /Mac/.test(navigator.platform) ? "Meta" : "Control"

/**
 * Presses a key together with Control, or with Command on a Mac.
 *
 * @param keys - the key, in the notation of `userEvent.keyboard`.
 */
const pressWithControl = (keys: string) =>
  userEvent.keyboard(`{${CONTROL}>}${keys}{/${CONTROL}}`)

/** How long a test may take, in ms: longer than Vitest's 15 seconds. */
const TIMEOUT = 60_000

/**
 * Shows a stored body in the body editor of a post form.
 *
 * @param stored - the body, which has a heading.
 * @returns the content's element.
 */
async function openBody(stored: string) {
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <SidebarProvider>
        <ResourceContextProvider value="posts">
          <Form record={{ id: 7 }} onSubmit={vi.fn()}>
            <SiteRichTextInput
              source="content"
              label="resources.posts.fields.content"
              publicPage="post"
              stored={stored}
            />
          </Form>
        </ResourceContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  const content = await screen.findByRole("textbox", {
    name: hu.resources.posts.fields.content,
  })
  await waitFor(() => {
    expect(content.querySelector("h2")).not.toBeNull()
  })
  return content
}

/**
 * Shows a stored body, types „!” after its heading and selects everything. One
 * key is one step to undo, however slow the machine is.
 *
 * @param stored - the body, which starts with the heading „Hírek”.
 * @returns the content's element, what the editor holds now, and the text of
 *   the heading.
 */
async function showBody(stored: string) {
  const content = await openBody(stored)
  const { editor } = content as TiptapEditorHTMLElement
  const held = () => ({
    doc: editor!.state.doc.toJSON() as unknown,
    selection: editor!.state.selection.toJSON() as unknown,
    undo: undoDepth(editor!.state),
    redo: redoDepth(editor!.state),
  })
  const heading = () => content.querySelector("h2")?.textContent
  await userEvent.click(content.querySelector("h2")!)
  await waitFor(() => {
    expect(document.activeElement).toBe(content)
  })
  // Not left to the click: the editor reads its place some time after it, and
  // a key may come first.
  editor!.commands.setTextSelection(1 + "Hírek".length)
  await userEvent.keyboard("!")
  await waitFor(() => {
    expect(heading()).toBe("Hírek!")
  })
  await pressWithControl("a")
  await waitFor(() => {
    expect(held().selection).toEqual({ type: "all" })
  })
  return { content, held, heading }
}

describe("the list shortcuts over a whole body", () => {
  it.each([
    ["bullets", "8"],
    ["numbers", "7"],
  ])(
    "change nothing when it holds an image: %s",
    async (_name, key) => {
      const { content, held, heading } = await showBody(TEXT + IMAGE)
      const before = held()
      await pressWithControl(`{Shift>}${key}{/Shift}`)
      expect(held()).toEqual(before)
      expect(content.querySelectorAll("h2, ul > li, blockquote")).toHaveLength(
        4
      )
      expect(document.activeElement).toBe(content)

      // The last step is still the typing, and it can be undone and redone.
      await pressWithControl("z")
      await waitFor(() => {
        expect(heading()).toBe("Hírek")
      })
      await pressWithControl("{Shift>}z{/Shift}")
      await waitFor(() => {
        expect(heading()).toBe("Hírek!")
      })
    },
    TIMEOUT
  )

  // The same keys, so that the test above cannot pass with keys that the
  // editor does not get.
  it.each([
    ["bullets", "8", "ul"],
    ["numbers", "7", "ol"],
  ])(
    "make one list of it without an image: %s",
    async (_name, key, list) => {
      const { content } = await showBody(TEXT)
      await pressWithControl(`{Shift>}${key}{/Shift}`)
      await waitFor(() => {
        expect(
          [...content.querySelectorAll(`:scope > ${list} > li`)].map(
            (item) => item.textContent
          )
        ).toEqual(["Hírek!", "egy", "kettő", "idézet"])
      })
      expect(content.childElementCount).toBe(1)
    },
    TIMEOUT
  )
})

describe("the list buttons at the cursor", () => {
  const { bullet_list, ordered_list } = hu.editor.toolbar
  const button = (name: string) => screen.getByRole("button", { name })

  it.each([
    ["bullets", bullet_list, "ul"],
    ["numbers", ordered_list, "ol"],
  ])(
    "make a list of a heading: %s",
    async (_name, label, list) => {
      const content = await openBody("<p>eleje</p><h2>Hírek</h2>")
      await userEvent.click(content.querySelector("h2")!)
      // Pressed once the editor has read the cursor's new place.
      const heading = hu.editor.toolbar.heading.replace("%{level}", "2")
      await waitFor(() => {
        expect(button(heading)).toHaveAttribute("aria-pressed", "true")
      })
      expect(button(label)).toBeEnabled()
      await userEvent.click(button(label))
      await waitFor(() => {
        expect(content.querySelector(`${list} > li`)?.textContent).toBe("Hírek")
      })
      expect(content.querySelector("h2")).toBeNull()
      expect(button(label)).toHaveAttribute("aria-pressed", "true")
    },
    TIMEOUT
  )

  it(
    "are off in an inner list that its items cannot leave",
    async () => {
      const content = await openBody(
        "<h2>Hírek</h2><ul><li>külső<ul><li>belső</li><li>alatta</li></ul><ol><li>utána</li></ol></li></ul>"
      )
      await userEvent.click(content.querySelector("ul ul > li")!)
      await waitFor(() => {
        expect(button(bullet_list)).toHaveAttribute("aria-pressed", "true")
      })
      expect(button(bullet_list)).toBeDisabled()
      expect(button(ordered_list)).toBeEnabled()
    },
    TIMEOUT
  )
})

describe("the table menu over cells selected with the mouse", () => {
  const rows = (...texts: string[]) =>
    `<h2>Hírek</h2><table><tbody>${texts.map((text) => `<tr><td>${text}</td><td>mellette</td></tr>`).join("")}</tbody></table>`

  /**
   * Opens the menu.
   *
   * @returns its items by name.
   */
  async function openMenu() {
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.toolbar.table })
    )
    await screen.findByRole("menuitem", { name: hu.editor.table.delete })
    return (name: string) => screen.getByRole("menuitem", { name })
  }

  /**
   * Selects the cells of the first column by dragging, and opens the menu.
   *
   * @param content - the content's element.
   * @param from - the row that the drag starts in, counted from 0.
   * @param to - the row that it ends in.
   * @returns the menu's items by name.
   */
  async function openMenuOver(content: HTMLElement, from: number, to: number) {
    const cells = content.querySelectorAll("td:first-child")
    const moveTo = async (cell: Element) => {
      const { left, top, width, height } = cell.getBoundingClientRect()
      await commands.mouse("move", left + width / 2, top + height / 2)
    }
    cells[from].scrollIntoView({ block: "center" })
    await moveTo(cells[from])
    await commands.mouse("down")
    for (let row = from + 1; row <= to; row += 1) {
      await moveTo(cells[row])
    }
    await commands.mouse("up")
    await waitFor(() => {
      expect(content.querySelectorAll(".selectedCell")).toHaveLength(
        to - from + 1
      )
    })
    return openMenu()
  }

  it(
    "deletes the table, not the rows, when every row is selected",
    async () => {
      const content = await openBody(rows("egy", "kettő", "három"))
      const item = await openMenuOver(content, 0, 2)
      expect(item(hu.editor.table.row_delete)).toHaveAttribute(
        "aria-disabled",
        "true"
      )
      expect(item(hu.editor.table.delete)).not.toHaveAttribute("aria-disabled")
      await userEvent.click(item(hu.editor.table.delete))
      await waitFor(() => {
        expect(content.querySelector("table")).toBeNull()
      })
    },
    TIMEOUT
  )

  it(
    "deletes the selected rows when one is left",
    async () => {
      const content = await openBody(rows("egy", "kettő", "három"))
      const item = await openMenuOver(content, 1, 2)
      expect(item(hu.editor.table.row_delete)).not.toHaveAttribute(
        "aria-disabled"
      )
      await userEvent.click(item(hu.editor.table.row_delete))
      await waitFor(() => {
        expect(content.querySelectorAll("tr")).toHaveLength(1)
      })
      expect(content.querySelector("tr")?.textContent).toBe("egymellette")
    },
    TIMEOUT
  )

  it(
    "puts a new table into the cell that was clicked into, not over selected ones",
    async () => {
      const content = await openBody(rows("egy", "kettő", "három"))
      const rule = screen.getByRole("button", { name: hu.editor.toolbar.rule })
      const { insert } = hu.editor.table
      const overCells = await openMenuOver(content, 0, 1)
      expect(overCells(insert)).toHaveAttribute("aria-disabled", "true")
      await userEvent.keyboard("{Escape}")
      await waitFor(() => {
        expect(screen.queryByRole("menu")).toBeNull()
      })
      expect(rule).toBeDisabled()

      // Not one of the selected cells: a click that lasts no time, as a test
      // makes it, can be lost there while the editor gets the focus back.
      const cell = content.querySelectorAll("td:first-child")[2]
      await userEvent.click(cell)
      await waitFor(() => {
        expect(content.querySelector(".selectedCell")).toBeNull()
        expect(rule).toBeEnabled()
      })
      const atCursor = await openMenu()
      expect(atCursor(insert)).not.toHaveAttribute("aria-disabled")
      await userEvent.click(atCursor(insert))
      await waitFor(() => {
        expect(content.querySelectorAll("td table")).toHaveLength(1)
      })
      // No text is lost, and the new table stands where the click was.
      expect(content.querySelector("td:has(table)")?.textContent).toBe("három")
      expect(content.textContent).toBe(
        "Hírekegymellettekettőmellettehárommellette"
      )
    },
    TIMEOUT
  )
})
