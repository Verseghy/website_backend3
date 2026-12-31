/**
 * The images that the „Tartalom” tab uploads into the body of its record
 * (editor.md §5.4, §10.1; ADR 0015 §5), over a stubbed data provider: the
 * request of a post and of a page, the media library's folders that are read
 * again, and what the text says when the request fails. The tab's reading and
 * saving are tested with the two forms (`posts/PostForm.test.tsx`,
 * `pages/PageForm.test.tsx`), and the editor's part of an upload in
 * `src/components/site-rich-text/` and `src/rich-text/`.
 */
import { screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  RecordContextProvider,
  ResourceContextProvider,
  type DataProvider,
} from "ra-core"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import type { ContentMethods } from "@/data-provider/content-methods"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { overtakenRead } from "@/test/overtaken-read"
import { renderHungarian } from "@/test/render"
import { SidebarProvider } from "@/components/ui/sidebar"

import { RecordContent, type RecordBodyTexts } from "./RecordBody"

const T = hu.editor.image

const TEXTS: RecordBodyTexts = {
  label: "resources.posts.fields.content",
  helperText: "resources.posts.help.content",
  afterCreate: "resources.posts.content.after_create",
  loading: "resources.posts.content.loading",
  unreadable: "resources.posts.content.unreadable",
  retry: "resources.posts.content.retry",
}

const PNG = new File(
  [new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])],
  "udvar.png",
  { type: "image/png" }
)

beforeEach(() => {
  // jsdom loads no image and tells nobody. The size is then the server's.
  vi.spyOn(HTMLImageElement.prototype, "src", "set").mockImplementation(
    function (this: HTMLImageElement) {
      queueMicrotask(() => this.onerror?.("not loaded"))
    }
  )
})

/**
 * Mounts the tab of record 7 of a resource and uploads {@link PNG}, while the
 * media library reads a folder for the first time.
 *
 * @param resource - the resource.
 * @param uploadEditorImage - the data provider's upload.
 * @returns the spy on what is read again, and the media library's read.
 */
async function upload(
  resource: string,
  uploadEditorImage: ContentMethods["uploadEditorImage"]
) {
  const queryClient = createAdminQueryClient()
  const invalidated = vi.spyOn(queryClient, "invalidateQueries")
  const library = overtakenRead(queryClient, ["media", "getList", {}])
  const dataProvider = {
    getContent: () => Promise.resolve({ data: { content: "<p>Az udvar</p>" } }),
    getList: () => Promise.resolve({ data: [], total: 0 }),
    uploadEditorImage,
  }
  const record = { id: 7, version: "2026-12-20T10:00:00.000000Z" }
  renderHungarian(
    <CoreAdminContext
      dataProvider={dataProvider as unknown as DataProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={queryClient}
    >
      <SidebarProvider>
        <ResourceContextProvider value={resource}>
          <RecordContextProvider value={record}>
            <Form record={record}>
              <RecordContent
                resource={resource}
                publicPage="post"
                texts={TEXTS}
              />
            </Form>
          </RecordContextProvider>
        </ResourceContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  await userEvent.click(
    await screen.findByRole("button", { name: hu.editor.toolbar.image })
  )
  await userEvent.upload(
    await screen.findByLabelText(T.choose_file, { selector: "input" }),
    PNG
  )
  return { invalidated, library }
}

describe("an image uploaded into a body", () => {
  it.each(["posts", "pages"])(
    "goes to the record of %s, and the media library reads its folders again",
    async (resource) => {
      const src = `/storage/uploads/${resource}/7/udvar.png`
      const send = vi.fn<ContentMethods["uploadEditorImage"]>(() =>
        Promise.resolve({ data: { src, width: 350, height: 175 } })
      )
      const { invalidated, library } = await upload(resource, send)
      const body = await screen.findByRole("textbox", {
        name: hu.resources.posts.fields.content,
      })
      await waitFor(() => {
        expect(body.querySelector("img")).toHaveAttribute("src", src)
      })
      expect(send).toHaveBeenCalledExactlyOnceWith(resource, {
        id: 7,
        file: PNG,
        signal: expect.any(AbortSignal) as AbortSignal,
      })
      expect(invalidated).toHaveBeenCalledWith({
        queryKey: ["media", "getList"],
      })
      await library.expectNewAnswer()
    }
  )

  it("says the server's refusal in the text", async () => {
    // ra-core logs every rejected call outside a production build.
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { invalidated } = await upload("posts", () =>
      Promise.reject(
        refusalError(422, {
          error: "image_too_many_pixels",
          description: "English text",
          field: "file",
          params: { width: 9000, height: 9000, max_megapixels: 50 },
        })
      )
    )
    expect(
      await screen.findByText(/A kép felbontása túl nagy \(9000 × 9000/)
    ).toBeVisible()
    expect(invalidated).not.toHaveBeenCalledWith({
      queryKey: ["media", "getList"],
    })
  })

  it("does not take the answer of a signed-out session for an image", async () => {
    // ra-core's useDataProvider answers `{ data: {} }` then.
    await upload("posts", () => Promise.resolve({ data: {} as never }))
    expect(await screen.findByText(hu.ra.notification.http_error)).toBeVisible()
  })
})
