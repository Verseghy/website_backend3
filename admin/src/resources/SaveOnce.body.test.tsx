/**
 * The body editor in an edit form whose save leads away (`SaveOnce.tsx`;
 * `RecordBody.tsx`, editor.md §4.5).
 *
 * It is no ordinary input: ProseMirror listens on its text by itself, for the
 * keys, the clipboard and a drop, and reads back what a browser wrote into
 * the text. So each of these ways is tried on its own here, with the answer to
 * the save held back. The document is what counts: it is what the form holds
 * and the next save sends. Real keys, a real clipboard and an input method are
 * tried in browsers (`SaveOnce.browser.test.tsx`).
 */
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdmin,
  HttpError,
  Resource,
  testDataProvider,
  type DataProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { TextInput } from "@/components/admin"
import { SidebarProvider } from "@/components/ui/sidebar"
import type { ContentMethods } from "@/data-provider/content-methods"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { button, held, press, settled } from "@/test/saved-form"

import { RecordContent, type RecordBodyTexts } from "./RecordBody"
import { ResourceEdit, ResourceForm } from "./ResourceForms"

const { save_and_back, save_and_edit, save_and_new } = hu.app.form
const { toolbar } = hu.editor

/** The saves that lead away, „Mentés és vissza” as Enter sends it. */
const LEADING_AWAY = [save_and_back, save_and_new]

const TEXTS: RecordBodyTexts = {
  label: "resources.posts.fields.content",
  helperText: "resources.posts.help.content",
  afterCreate: "resources.posts.content.after_create",
  loading: "resources.posts.content.loading",
  unreadable: "resources.posts.content.unreadable",
  retry: "resources.posts.content.retry",
}

/** The stored body, and the one that the form holds when it is saved. */
const STORED = "<p>Az udvar tavasszal</p><p>Fák és padok</p>"
const EDITED = "<p>Az udvar tavasszal</p><h2>Fák és padok</h2>"

/** A file from the disk. */
const PNG = new File(
  [new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])],
  "udvar.png",
  { type: "image/png" }
)

/** The one file of the media library. */
const LIBRARY_FILE: MediaEntryResponse = {
  id: "uploads/fa.png",
  name: "fa.png",
  kind: "image",
  size: 1024,
  modified_at: "2026-12-18T08:00:00Z",
  src: "/storage/uploads/fa.png",
  public_url: "https://example.org/storage/uploads/fa.png",
}

/** What a save sends. */
interface Sent {
  readonly data: Readonly<Record<string, unknown>>
}

/** The answer to a save. */
type Answer = Awaited<ReturnType<DataProvider["update"]>>

/** The provider's `update`, which each test answers. */
const update = vi.fn<(resource: string, params: Sent) => Promise<Answer>>()

/** The provider's upload of an image into the body. */
const uploadEditorImage = vi.fn<ContentMethods["uploadEditorImage"]>()

/** The provider's read of the stored body. */
const getContent = vi.fn<ContentMethods["getContent"]>()

/** The body of each save, `undefined` for one that sent none. */
const sentBodies = () => update.mock.calls.map(([, { data }]) => data.content)

/**
 * Mounts the edit page of post 7 with a title and the body.
 *
 * @returns the current address, and what goes a step back.
 */
function mount() {
  const dataProvider = {
    ...testDataProvider({
      getOne: (() =>
        Promise.resolve({
          data: { id: 7, title: "Sport", version: "1" },
        })) as unknown as DataProvider["getOne"],
      getList: (() =>
        Promise.resolve({
          data: [LIBRARY_FILE],
          total: 1,
        })) as unknown as DataProvider["getList"],
      update: update as unknown as DataProvider["update"],
    }),
    getContent,
    uploadEditorImage,
  }
  const page = () => (
    <ResourceEdit>
      <ResourceForm>
        <TextInput source="title" />
        <RecordContent resource="posts" publicPage="post" texts={TEXTS} />
      </ResourceForm>
    </ResourceEdit>
  )
  const layout = ({ children }: { readonly children?: ReactNode }) => (
    <SidebarProvider>{children}</SidebarProvider>
  )
  const admin = (
    <CoreAdmin
      dataProvider={dataProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      layout={layout}
    >
      <Resource
        name="posts"
        list={() => <p>a lista</p>}
        edit={page}
        create={() => <p>új bejegyzés</p>}
      />
    </CoreAdmin>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: ["/posts/7"],
  })
  render(<RouterProvider router={router} />)
  return { address: () => router.state.location.pathname }
}

/** The body's text, once the stored body is read. */
const findBody = () =>
  screen.findByRole("textbox", { name: hu.resources.posts.fields.content })

/**
 * Turns the block of the cursor into a heading, or back. The cursor of a body
 * that was just read is at its end.
 */
const pressHeading = () => {
  press(toolbar.heading.replace("%{level}", "2"))
}

/** The texts of the body, in order. */
const textsOf = (body: HTMLElement): readonly Node[] =>
  [...body.querySelectorAll("h2, p")].map((block) => block.firstChild!)

/**
 * Selects from the start of the body's first text into its second one: a
 * letter over such a selection is ProseMirror's to write, not the browser's.
 *
 * @param body - the body.
 */
async function selectAcrossBlocks(body: HTMLElement): Promise<void> {
  const [first, second] = textsOf(body)
  body.focus()
  document.getSelection()?.setBaseAndExtent(first!, 0, second!, 3)
  // ProseMirror reads the selection when the browser says that it moved.
  fireEvent(document, new Event("selectionchange"))
  await settled()
}

/**
 * A transfer of the clipboard or of a drag, which jsdom has not.
 *
 * @param text - its text.
 * @param files - its files.
 */
const transfer = (text: string, files: readonly File[] = []) => ({
  files,
  types: files.length > 0 ? ["Files"] : ["text/plain"],
  getData: (type: string) => (type === "text/plain" ? text : ""),
  setData: () => undefined,
  clearData: () => undefined,
  dropEffect: "move",
})

/** Every way to change the body that ProseMirror or its toolbar takes. */
const WAYS: readonly (readonly [string, (body: HTMLElement) => unknown])[] = [
  ["Enter", (body) => fireEvent.keyDown(body, { key: "Enter", keyCode: 13 })],
  [
    "a shortcut",
    (body) => fireEvent.keyDown(body, { key: "b", keyCode: 66, ctrlKey: true }),
  ],
  [
    "the undo's shortcut",
    (body) => fireEvent.keyDown(body, { key: "z", keyCode: 90, ctrlKey: true }),
  ],
  [
    "a letter over a selection",
    (body) => fireEvent.keyPress(body, { key: "x", charCode: 120 }),
  ],
  [
    "a paste",
    (body) => fireEvent.paste(body, { clipboardData: transfer("beillesztve") }),
  ],
  ["a cut", (body) => fireEvent.cut(body, { clipboardData: transfer("") })],
  [
    "a dropped file",
    (body) => fireEvent.drop(body, { dataTransfer: transfer("", [PNG]) }),
  ],
  [
    "text that the browser wrote",
    (body) => {
      // As an input method leaves it, which no event holds up.
      const text = textsOf(body)[1]!
      text.nodeValue = `${text.nodeValue ?? ""} ékezet`
    },
  ],
  ["a button of the toolbar", pressHeading],
]

beforeEach(() => {
  update.mockReset()
  uploadEditorImage.mockReset()
  getContent.mockReset().mockResolvedValue({ data: { content: STORED } })
  // jsdom has no layout to find a place in, which a drop asks for.
  document.elementFromPoint = () => null
  // jsdom loads no image and tells nobody.
  vi.spyOn(HTMLImageElement.prototype, "src", "set").mockImplementation(
    function (this: HTMLImageElement) {
      queueMicrotask(() => this.onerror?.("not loaded"))
    }
  )
})

describe("the body of an edit form whose save leads away", () => {
  it.each(WAYS)(
    "takes nothing that would be lost, and works again after a refusal: %s",
    async (_way, change) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const answer = held<Answer>()
      update
        .mockReturnValueOnce(answer.promise)
        .mockReturnValue(held<Answer>().promise)
      mount()
      const body = await findBody()
      pressHeading()
      expect(body.innerHTML).toContain("<h2>")
      await selectAcrossBlocks(body)
      const before = body.innerHTML
      press(save_and_back)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(1)
      })

      change(body)
      await settled()
      expect(body.innerHTML).toBe(before)
      expect(uploadEditorImage).not.toHaveBeenCalled()
      // Neither read only nor without the focus: a refusal may come at once.
      expect(body).toHaveFocus()
      expect(body).toHaveAttribute("contenteditable", "true")
      expect(screen.queryByText(hu.editor.image.upload_failed)).toBeNull()

      answer.refuse(new HttpError("errors.forbidden", 403))
      await waitFor(() => {
        expect(button(save_and_back)).toBeEnabled()
      })
      expect(body.innerHTML).toBe(before)
      expect(body).toHaveFocus()
      change(body)
      await settled()
      expect(body.innerHTML).not.toBe(before)
      expect(sentBodies()[0]).toEqual(EDITED)
    }
  )

  it.each(LEADING_AWAY)(
    "keeps what the save sent, also after the answer: %s",
    async (name) => {
      const answer = held<Answer>()
      update.mockReturnValue(answer.promise)
      const { address } = mount()
      const body = await findBody()
      pressHeading()
      press(name)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(1)
      })
      pressHeading()
      expect(body.innerHTML).toContain("<h2>")
      answer.letGo({ data: { id: 7, title: "Sport", version: "2" } })
      await waitFor(() => {
        expect(address()).not.toBe("/posts/7")
      })
      expect(sentBodies()[0]).toEqual(EDITED)
    }
  )

  it("goes on taking changes during „Mentés és szerkesztés”, and keeps them", async () => {
    const answer = held<Answer>()
    update
      .mockReturnValueOnce(answer.promise)
      .mockReturnValue(held<Answer>().promise)
    const { address } = mount()
    const body = await findBody()
    pressHeading()
    await selectAcrossBlocks(body)
    press(save_and_edit)
    await waitFor(() => {
      expect(update).toHaveBeenCalledTimes(1)
    })
    fireEvent.keyDown(body, { key: "b", keyCode: 66, ctrlKey: true })
    await settled()
    expect(body.innerHTML).toContain("<strong>Fák</strong>")
    answer.letGo({ data: { id: 7, title: "Sport", version: "2" } })
    await waitFor(() => {
      expect(button(save_and_edit)).toBeEnabled()
    })
    expect(address()).toBe("/posts/7")
    expect(await findBody()).toBe(body)
    expect(body.innerHTML).toContain("<strong>Fák</strong>")
    press(save_and_edit)
    await waitFor(() => {
      expect(sentBodies()).toEqual([
        EDITED,
        "<p><strong>Az udvar tavasszal</strong></p><h2><strong>Fák</strong> és padok</h2>",
      ])
    })
  })
})

describe("an image that is on its way into the body at the press", () => {
  /** Opens the image button's dialog and chooses a file from the disk. */
  async function upload(): Promise<void> {
    await userEvent.click(
      await screen.findByRole("button", { name: toolbar.image })
    )
    await userEvent.upload(
      await screen.findByLabelText(hu.editor.image.choose_file, {
        selector: "input",
      }),
      PNG
    )
  }

  it("holds the save back while it is uploaded: nothing is sent, and the form stays open", async () => {
    const image =
      held<Awaited<ReturnType<ContentMethods["uploadEditorImage"]>>>()
    uploadEditorImage.mockReturnValue(image.promise)
    update.mockReturnValue(held<Answer>().promise)
    mount()
    const body = await findBody()
    await upload()
    // Once the dialog has gone, which hides the page behind it.
    await screen.findByRole("button", { name: save_and_back })
    press(save_and_back)
    expect(
      await screen.findByText(hu.editor.image.upload_running)
    ).toBeVisible()
    await settled()
    expect(update).not.toHaveBeenCalled()
    expect(body.closest('[aria-busy="true"]')).toBeNull()
    pressHeading()
    await settled()
    expect(body.innerHTML).toContain("<h2>")

    image.letGo({
      data: { src: "/storage/uploads/posts/7/udvar.png", width: 4, height: 3 },
    })
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.image.upload_running)).toBeNull()
    })
    expect(body.querySelector("img")).toHaveAttribute(
      "src",
      "/storage/uploads/posts/7/udvar.png"
    )
  })

  it("goes in from the media library once it is measured, and a refused save keeps it", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const answer = held<Answer>()
    update
      .mockReturnValueOnce(answer.promise)
      .mockReturnValue(held<Answer>().promise)
    const loads: (() => void)[] = []
    vi.spyOn(HTMLImageElement.prototype, "src", "set").mockImplementation(
      function (this: HTMLImageElement) {
        // Not the library's own picture of the file, which nobody measures.
        if (this.onload === null) {
          return
        }
        loads.push(() => {
          Object.defineProperties(this, {
            naturalWidth: { value: 400 },
            naturalHeight: { value: 300 },
          })
          this.onload?.(new Event("load"))
        })
      }
    )
    mount()
    const body = await findBody()
    await userEvent.click(
      await screen.findByRole("button", { name: toolbar.image })
    )
    await userEvent.click(
      await screen.findByRole("tab", { name: hu.editor.image.tab_library })
    )
    await userEvent.click(
      await screen.findByRole("button", { name: /^fa\.png/ })
    )
    await screen.findByRole("button", { name: save_and_back })
    expect(loads).toHaveLength(1)
    press(save_and_back)
    await waitFor(() => {
      expect(update).toHaveBeenCalledTimes(1)
    })
    loads[0]?.()
    await settled()
    answer.refuse(new HttpError("errors.forbidden", 403))
    await waitFor(() => {
      expect(button(save_and_back)).toBeEnabled()
    })
    expect(body.querySelector("img")).toHaveAttribute(
      "src",
      "/storage/uploads/fa.png"
    )
  })
})
