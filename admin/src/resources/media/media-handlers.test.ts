// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  MEDIA_RESOURCE,
  createMediaHandlers,
  parseMediaEntry,
  type MediaUpload,
} from "./media-handlers"

const FOLDER: MediaEntryResponse = {
  id: "uploads/posts",
  name: "posts",
  kind: "folder",
  size: null,
  modified_at: "2026-10-24T12:05:00Z",
  src: null,
  public_url: null,
}

/** An invented file called `name`. */
function file(name: string): MediaEntryResponse {
  return {
    ...FOLDER,
    id: `uploads/${name}`,
    name,
    kind: "pdf",
    size: 5,
    src: `/storage/uploads/${name}`,
    public_url: `https://example.org/storage/uploads/${name}`,
  }
}

/** A provider whose `fetch` answers `status` and `body`. */
function provider(status: number, body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(
    async () => new Response(JSON.stringify(body), { status })
  )
  const dataProvider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [MEDIA_RESOURCE]: createMediaHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, dataProvider }
}

/** What ra-core's list asks with, over the filter `filter`. */
function listParams(filter: object) {
  return {
    pagination: { page: 1, perPage: 25 },
    sort: { field: "name", order: "ASC" as const },
    filter,
  }
}

describe("parseMediaEntry", () => {
  it("reads a folder and a file with exactly the binding's fields", () => {
    expect(parseMediaEntry({ ...FOLDER, mode: 493 })).toEqual(FOLDER)
    expect(parseMediaEntry(file("a.pdf"))).toEqual(file("a.pdf"))
  })

  it.each([
    ["no object", "uploads"],
    ["null", null],
    ["no id", { ...FOLDER, id: undefined }],
    ["a name that is not text", { ...FOLDER, name: 5 }],
    ["an unknown kind", { ...FOLDER, kind: "socket" }],
    ["a kind every object has", { ...FOLDER, kind: "toString" }],
    ["no time", { ...FOLDER, modified_at: "tegnap" }],
    ["a folder with a size", { ...FOLDER, size: 5 }],
    ["a folder with a URL", { ...FOLDER, public_url: "https://example.org" }],
    ["a folder with a source", { ...FOLDER, src: "/storage/uploads/a" }],
    ["a file without a source", { ...file("a.pdf"), src: null }],
    ["a file without a size", { ...file("a.pdf"), size: null }],
    ["a file without a URL", { ...file("a.pdf"), public_url: null }],
  ])("refuses %s", (_what, value) => {
    expect(parseMediaEntry(value)).toBeUndefined()
  })
})

describe("the media library's handlers", () => {
  it("read one folder by its path alone, in Hungarian order", async () => {
    const names = ["zebra.pdf", "2.pdf", "10.pdf", "ábra.pdf", "cím.pdf"]
    const { fetch, dataProvider } = provider(200, {
      data: [...names.map(file), FOLDER],
      total: 6,
    })
    const { data, total } = await dataProvider.getList(
      MEDIA_RESOURCE,
      listParams({ path: "uploads/a b" })
    )
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      "/api/admin/media?path=uploads%2Fa+b"
    )
    expect(total).toBe(6)
    expect(data.map(({ name }) => name)).toEqual([
      "posts",
      // Digit by digit, as the server's `hu_icu` order has them.
      "10.pdf",
      "2.pdf",
      "ábra.pdf",
      "cím.pdf",
      "zebra.pdf",
    ])
  })

  it("read the top folder without a path", async () => {
    const { fetch, dataProvider } = provider(200, { data: [], total: 0 })
    await dataProvider.getList(MEDIA_RESOURCE, listParams({}))
    expect(String(fetch.mock.calls[0]?.[0])).toBe("/api/admin/media")
  })

  it("post a new folder with exactly its two members", async () => {
    const { fetch, dataProvider } = provider(201, FOLDER)
    await expect(
      dataProvider.create(MEDIA_RESOURCE, {
        data: { parent: "uploads", name: "posts", extra: 1 },
      })
    ).resolves.toEqual({ data: FOLDER })
    const [url, init] = fetch.mock.calls[0] ?? []
    expect(String(url)).toBe("/api/admin/media/folders")
    expect(init?.method).toBe("POST")
    expect(new Headers(init?.headers).get("Content-Type")).toBe(
      "application/json"
    )
    expect(JSON.parse(String(init?.body))).toEqual({
      parent: "uploads",
      name: "posts",
    })
  })

  it.each([
    [undefined, "/api/admin/media/files?path=uploads%2Fa+b"],
    [
      "keep_both",
      "/api/admin/media/files?path=uploads%2Fa+b&conflict=keep_both",
    ],
  ] as const)(
    "post a file as a form, with the choice %s",
    async (conflict, url) => {
      const { fetch, dataProvider } = provider(201, file("a.pdf"))
      const { signal } = new AbortController()
      const data: MediaUpload = {
        file: new File(["invented"], "a.pdf"),
        folder: "uploads/a b",
        conflict,
      }
      await expect(
        dataProvider.create(MEDIA_RESOURCE, { data, meta: { signal } })
      ).resolves.toEqual({ data: file("a.pdf") })
      const [target, init] = fetch.mock.calls[0] ?? []
      expect(String(target)).toBe(url)
      expect(init?.method).toBe("POST")
      expect(init?.signal).toBe(signal)
      // The browser writes it, with the boundary.
      expect(new Headers(init?.headers).has("Content-Type")).toBe(false)
      const form = init?.body as FormData
      expect([...form.keys()]).toEqual(["file"])
      expect(form.get("file")).toMatchObject({ name: "a.pdf", size: 8 })
    }
  )

  it("reject a refused folder with its envelope, and an unreadable answer", async () => {
    const envelope = {
      error: "media.name_taken",
      description: "d",
      field: "name",
      params: { name: "posts" },
    }
    const create = { data: { parent: "uploads", name: "posts" } }
    await expect(
      provider(409, envelope).dataProvider.create(MEDIA_RESOURCE, create)
    ).rejects.toMatchObject({
      message: "errors.media.name_taken",
      status: 409,
      body: envelope,
    })
    await expect(
      provider(201, {}).dataProvider.create(MEDIA_RESOURCE, create)
    ).rejects.toThrow("ra.notification.http_error")
  })
})
