/**
 * What an editor picks from in a low window, such as a phone's with its
 * keyboard open, in real browsers: jsdom lays nothing out. The popups of the
 * record picker and the dish picker have a search input above a list that
 * scrolls, so the list gets lower and the input stays, until there is room for
 * three entries only: then the popup scrolls as a whole. The library picker and
 * the move dialog scroll as a whole, as every dialog does, so a folder that is
 * opened far down shows its path first. What they ask, offer and give is in
 * `RecordPicker.test.tsx`, `dishes/DishPicker.test.tsx` and the tests of
 * `media/`; the dialog and the popover themselves are in
 * `src/components/dialog-scroll/dialog-scroll.browser.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor } from "@testing-library/react"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  testDataProvider,
} from "ra-core"
import type { ReactElement } from "react"
import { afterEach, describe, expect, it } from "vitest"
import { page, userEvent } from "vitest/browser"

import "@/index.css"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { expectInWindow, scrollAreas } from "@/test/in-window"

import { DishPickerControl } from "./dishes/DishPicker"
import { MediaLibraryPicker } from "./media/MediaLibraryPicker"
import { RelocateButtons } from "./media/RelocateButtons"
import { RecordPicker } from "./RecordPicker"

const { picker } = hu.app.form

/** How long a test may take, in ms: a loaded machine is slow with a mouse. */
const TIMEOUT = 60_000

/** The height of three entries of one line, in pixels. */
const THREE_ENTRIES = 96

/** The height of a text input everywhere in the admin, in pixels. */
const INPUT_HEIGHT = 36

/** Each picker, with the text of its button. */
const PICKERS: readonly (readonly [
  kind: string,
  button: string,
  field: ReactElement,
])[] = [
  [
    "record picker",
    picker.add,
    <RecordPicker
      key="records"
      source="held"
      reference="labels"
      label="resources.posts.fields.labels"
      multiple
    />,
  ],
  [
    "dish picker",
    picker.choose,
    <DishPickerControl
      key="dishes"
      id="slot"
      name="slot"
      source="slot"
      label="resources.canteen_days.slots.second"
      value={null}
      defaultCourse="soup"
      onChange={() => undefined}
    />,
  ],
]

/**
 * Mounts a picker over a server with a number of records, and opens it.
 *
 * @param field - the picker.
 * @param button - the text of its button.
 * @param count - how many labels and soups the server answers with. It has one
 *   label more, which the record picker says below its list.
 * @param above - the height of what stands above the picker, in pixels.
 * @returns the popup, its search input and its list, once the list is full.
 */
async function open(
  field: ReactElement,
  button: string,
  count: number,
  above = 0
) {
  const names = Array.from({ length: count }, (_, i) => `próba ${i + 1}`)
  const rows = names.map((name, index) => ({ id: index + 1, name }))
  render(
    <CoreAdminContext
      dataProvider={testDataProvider({
        getList: (() =>
          Promise.resolve({ data: rows, total: count + 1 })) as never,
        getMany: () => Promise.resolve({ data: [] }),
        getDishPicker: () =>
          Promise.resolve({
            data: {
              groups: [
                {
                  course: "soup",
                  dishes: rows.map((row) => ({
                    ...row,
                    course: "soup",
                    days: 3,
                    last_used: null,
                    exact: false,
                  })),
                },
              ],
            },
          }),
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={
        new QueryClient({ defaultOptions: { queries: { retry: false } } })
      }
    >
      <ResourceContextProvider value="posts">
        <div style={{ height: above }} />
        <Form record={{ id: 7, held: [] }}>{field}</Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  await userEvent.click(
    screen.getByRole("button", { name: new RegExp(` ${button}$`) })
  )
  const popup = await screen.findByRole("dialog")
  const input = screen.getByRole("combobox", { name: picker.search })
  const list = screen.getByRole("listbox", { name: picker.offered })
  await waitFor(() => {
    expect(screen.getAllByRole("option")).toHaveLength(count)
    expect(
      popup.getAnimations().filter((one) => one.playState === "running")
    ).toEqual([])
  })
  return { popup, input, list }
}

afterEach(async () => {
  // Vitest's own size, for the tests that set none.
  await page.viewport(414, 896)
})

describe.each(PICKERS)("the %s in a low window", (_kind, button, field) => {
  it(
    "has a lower list, and the input stays above it",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)

      const { popup, input, list } = await open(field, button, 20)

      expectInWindow(popup)
      expect(scrollAreas(popup)).toEqual([list])
      expect(list.clientHeight).toBeGreaterThanOrEqual(THREE_ENTRIES)
      expect(input.offsetHeight).toBe(INPUT_HEIGHT)
      const last = screen.getByRole("option", { name: /^próba 20/ })
      last.scrollIntoView({ block: "nearest" })
      expectInWindow(last)
      expectInWindow(input)
    }
  )

  it(
    "scrolls as a whole, and its list does not, where little room is left",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)

      // The button in the middle: neither side of it has room for the input,
      // three entries and what stands around them.
      const { popup, input, list } = await open(field, button, 20, 110)

      expectInWindow(popup)
      expect(scrollAreas(popup)).toEqual([popup])
      expect(input.offsetHeight).toBe(INPUT_HEIGHT)
      expectInWindow(input)
      const last = screen.getByRole("option", { name: /^próba 20/ })
      last.scrollIntoView({ block: "nearest" })
      expectInWindow(last)

      // A higher window gives the list its own height back.
      await page.viewport(390, 844)
      await waitFor(() => {
        expect(scrollAreas(popup)).toEqual([list])
      })
    }
  )

  it("gives a short list its own height", { timeout: TIMEOUT }, async () => {
    await page.viewport(390, 664)

    const { list } = await open(field, button, 1)

    expect(list.clientHeight).toBeLessThan(THREE_ENTRIES)
    expect(list.scrollHeight).toBe(list.clientHeight)
  })
})

/** A folder of the library's root, invented. */
const folderEntry = (index: number): MediaEntryResponse => ({
  id: `uploads/próba ${index}`,
  kind: "folder",
  name: `próba ${index}`,
  size: null,
  modified_at: "2026-10-24T10:00:00Z",
  src: null,
  public_url: null,
})

/** The two dialogs that browse folders, each with what opens it. */
const FOLDER_BROWSERS: readonly (readonly [
  kind: string,
  pathOf: (folder: string) => string,
  dialog: ReactElement,
  button: string | undefined,
])[] = [
  [
    "library picker",
    (folder) => hu.media.picker.folder.replace("%{path}", folder),
    <MediaLibraryPicker
      key="library"
      open
      onOpenChange={() => undefined}
      kinds={["pdf"]}
      onPick={() => undefined}
    />,
    undefined,
  ],
  [
    "move dialog",
    (folder) => hu.media.move.folder.replace("%{path}", folder),
    <RelocateButtons
      key="move"
      entry={{
        ...folderEntry(0),
        id: "uploads/Meghívó.pdf",
        kind: "pdf",
        name: "Meghívó.pdf",
      }}
    />,
    hu.media.move.open_for.replace("%{name}", "Meghívó.pdf"),
  ],
]

describe.each(FOLDER_BROWSERS)(
  "the %s in a low window",
  (_kind, pathOf, dialog, button) => {
    it(
      "shows the path of a folder that was opened far down",
      { timeout: TIMEOUT },
      async () => {
        await page.viewport(390, 340)
        const folders = Array.from({ length: 20 }, (_, i) => folderEntry(i + 1))
        render(
          <CoreAdminContext
            dataProvider={testDataProvider({
              // The same folders everywhere: only the path tells them apart.
              getList: (() =>
                Promise.resolve({ data: folders, total: 20 })) as never,
              getMediaReferences: () => Promise.resolve({ data: [] }),
            })}
            i18nProvider={createI18nProvider({ reportMissingKeys: true })}
            queryClient={new QueryClient()}
          >
            {dialog}
          </CoreAdminContext>
        )
        if (button !== undefined) {
          await userEvent.click(screen.getByRole("button", { name: button }))
        }
        /** Opens the last folder of the list, and expects its path in view. */
        const openLast = async () => {
          await userEvent.click(
            await screen.findByRole("button", { name: "próba 20" })
          )
          const path = await screen.findByText(pathOf("uploads/próba 20"))
          await screen.findByRole("button", { name: "próba 20" })
          await waitFor(() => {
            expectInWindow(path)
          })
        }
        await screen.findByText(pathOf("uploads"))

        await openLast()

        // Once more: the folder has been read by now, so that the list is
        // never empty in between, which alone would scroll the dialog back.
        await userEvent.click(
          screen.getByRole("button", { name: "Vissza a szülőmappába" })
        )
        await screen.findByText(pathOf("uploads"))
        await openLast()
      }
    )
  }
)
