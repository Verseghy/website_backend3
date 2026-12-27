// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  MEDIA_RESOURCE,
  createMediaHandlers,
  parseMediaDeleteResult,
  parseMediaEntry,
  parseMediaReference,
  parseMediaReferencesResult,
  parseMediaTrashEntry,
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

/** A post that links a file, with exactly the binding's fields. */
const POST = {
  resource: "posts",
  id: 7,
  title: "Meghívó",
  date: null,
  place: null,
  trashed: false,
  blocks: false,
}

describe("parseMediaReference", () => {
  it.each([
    POST,
    { ...POST, resource: "pages", trashed: true },
    { ...POST, resource: "menu_items" },
    { ...POST, resource: "notices" },
    { ...POST, resource: "events", trashed: true },
    {
      ...POST,
      resource: "diaktoll_issues",
      date: "2026-12-14",
      blocks: true,
    },
    { ...POST, resource: "banners", place: 2, blocks: true },
    { ...POST, resource: "banners", place: 2 },
  ])("reads one of $resource with exactly the binding's fields", (record) => {
    expect(parseMediaReference({ ...record, slug: "x" })).toEqual(record)
  })

  it.each([
    ["no object", "posts"],
    ["null", null],
    ["an unknown resource", { ...POST, resource: "dishes" }],
    ["a resource every object has", { ...POST, resource: "toString" }],
    ["an id that is not a whole number", { ...POST, id: 1.5 }],
    ["an id given as text", { ...POST, id: "7" }],
    ["no title", { ...POST, title: undefined }],
    ["a trash flag that is not a boolean", { ...POST, trashed: "false" }],
    ["no date", { ...POST, date: undefined }],
    ["a place given as text", { ...POST, place: "2" }],
    ["no word on whether it blocks", { ...POST, blocks: undefined }],
  ])("refuses %s", (_case, value) => {
    expect(parseMediaReference(value)).toBeUndefined()
  })
})

/** The refusal of an entry that is not there any more. */
const GONE = {
  error: "not_found",
  description: "d",
  field: null,
  params: {},
}

describe("parseMediaReferencesResult", () => {
  it("reads an entry with records, one without any and a refused one", () => {
    const path = "uploads/a.pdf"
    for (const value of [
      { path, references: [POST, { ...POST, id: 8 }], refusal: null },
      { path, references: [], refusal: null },
      { path, references: null, refusal: GONE },
    ]) {
      expect(parseMediaReferencesResult({ ...value, extra: 1 }, path)).toEqual(
        value
      )
    }
  })

  it("refuses another path, both records and a refusal, neither, and an unreadable record", () => {
    const path = "uploads/a.pdf"
    for (const value of [
      { path: "uploads/b.pdf", references: [], refusal: null },
      { path, references: [], refusal: GONE },
      { path, references: null, refusal: null },
      { path, references: null, refusal: {} },
      { path, references: [POST, { ...POST, id: "7" }], refusal: null },
      null,
    ]) {
      expect(parseMediaReferencesResult(value, path)).toBeUndefined()
    }
  })
})

describe("the rename, the move and the references", () => {
  it("read the references of one path, with the query's signal", async () => {
    const rows = [
      POST,
      { ...POST, resource: "banners", id: 2, place: 1, blocks: true },
    ]
    const { fetch, dataProvider } = provider(200, { data: rows, total: 2 })
    const { signal } = new AbortController()
    await expect(
      dataProvider.getMediaReferences(MEDIA_RESOURCE, {
        path: "uploads/a b/Meghívó (új).pdf",
        signal,
      })
    ).resolves.toEqual({ data: rows })
    const [url, init] = fetch.mock.calls[0] ?? []
    expect(String(url)).toBe(
      "/api/admin/media/references?path=uploads%2Fa+b%2FMegh%C3%ADv%C3%B3+%28%C3%BAj%29.pdf"
    )
    expect(init?.method ?? "GET").toBe("GET")
    expect(init?.signal).toBe(signal)
  })

  it("refuse an answer with an unreadable reference", async () => {
    const { dataProvider } = provider(200, {
      data: [{ ...POST, resource: "dishes" }],
      total: 1,
    })
    await expect(
      dataProvider.getMediaReferences(MEDIA_RESOURCE, { path: "uploads/a" })
    ).rejects.toThrow("ra.notification.http_error")
  })

  it("read those of several paths in one request, with the query's signal", async () => {
    const results = [
      { path: "uploads/a.pdf", references: [POST], refusal: null },
      { path: "uploads/nincs.pdf", references: null, refusal: GONE },
    ]
    const { fetch, dataProvider } = provider(200, { results })
    const { signal } = new AbortController()
    const paths = ["uploads/a.pdf", "uploads/nincs.pdf"]
    await expect(
      dataProvider.getManyMediaReferences(MEDIA_RESOURCE, { paths, signal })
    ).resolves.toEqual({ data: results })
    expect(fetch).toHaveBeenCalledTimes(1)
    const [url, init] = fetch.mock.calls[0] ?? []
    expect(String(url)).toBe("/api/admin/media/references")
    expect(init?.method).toBe("POST")
    expect(init?.signal).toBe(signal)
    expect(JSON.parse(String(init?.body))).toEqual({ paths })
  })

  it("refuse an answer that does not tell of each path", async () => {
    const paths = ["uploads/a.pdf", "uploads/b.pdf"]
    const first = { path: "uploads/a.pdf", references: [], refusal: null }
    for (const body of [
      { results: [first] },
      { results: [first, first] },
      { results: "x" },
      {},
    ]) {
      await expect(
        provider(200, body).dataProvider.getManyMediaReferences(
          MEDIA_RESOURCE,
          { paths }
        )
      ).rejects.toThrow("ra.notification.http_error")
    }
  })

  it("post a rename with exactly its two members and answer the entry", async () => {
    const { fetch, dataProvider } = provider(200, file("b.pdf"))
    // Only the binding's members go, whatever the caller passes.
    const data = { path: "uploads/a.pdf", name: "b.pdf", extra: 1 }
    await expect(
      dataProvider.renameMedia(MEDIA_RESOURCE, { data })
    ).resolves.toEqual({ data: file("b.pdf") })
    const [url, init] = fetch.mock.calls[0] ?? []
    expect(String(url)).toBe("/api/admin/media/rename")
    expect(init?.method).toBe("POST")
    expect(JSON.parse(String(init?.body))).toEqual({
      path: "uploads/a.pdf",
      name: "b.pdf",
    })
  })

  it("post a move with exactly its two members and answer the entry", async () => {
    const { fetch, dataProvider } = provider(200, file("a.pdf"))
    const data = { path: "uploads/a.pdf", folder: "uploads/posts", extra: 1 }
    await expect(
      dataProvider.moveMedia(MEDIA_RESOURCE, { data })
    ).resolves.toEqual({ data: file("a.pdf") })
    const [url, init] = fetch.mock.calls[0] ?? []
    expect(String(url)).toBe("/api/admin/media/move")
    expect(init?.method).toBe("POST")
    expect(JSON.parse(String(init?.body))).toEqual({
      path: "uploads/a.pdf",
      folder: "uploads/posts",
    })
  })

  it("reject a refused rename with its envelope, and an unreadable answer", async () => {
    const envelope = {
      error: "media.extension_changed",
      description: "d",
      field: "name",
      params: {},
    }
    const rename = { data: { path: "uploads/a.pdf", name: "a.html" } }
    await expect(
      provider(422, envelope).dataProvider.renameMedia(MEDIA_RESOURCE, rename)
    ).rejects.toMatchObject({
      message: "errors.media.extension_changed",
      status: 422,
      body: envelope,
    })
    await expect(
      provider(200, {}).dataProvider.renameMedia(MEDIA_RESOURCE, rename)
    ).rejects.toThrow("ra.notification.http_error")
  })
})

/** An item of the media trash: an invented PDF that an invented account deleted. */
const TRASHED = {
  id: 9007199254740991,
  path: "uploads/docs/terv.pdf",
  name: "terv.pdf",
  kind: "pdf",
  size: 4,
  deleted: {
    at: "2026-12-19T10:00:00Z",
    by: { kind: "user", name: "Próba Szerkesztő", active: true },
  },
} as const

/** A refusal's envelope. */
const FIXED = {
  error: "media.fixed_folder",
  description: "d",
  field: null,
  params: {},
}

describe("parseMediaTrashEntry", () => {
  it("reads a file and a folder with exactly the binding's fields", () => {
    expect(parseMediaTrashEntry({ ...TRASHED, extra: 1 })).toEqual(TRASHED)
    const folder = { ...TRASHED, kind: "folder", size: null }
    expect(parseMediaTrashEntry(folder)).toEqual(folder)
  })

  it("refuses a size that does not go with the kind, and a bad id", () => {
    for (const value of [
      { ...TRASHED, size: null },
      { ...TRASHED, kind: "folder" },
      { ...TRASHED, id: 0 },
      { ...TRASHED, id: "9" },
      { ...TRASHED, kind: "zip" },
      { ...TRASHED, deleted: null },
      { ...TRASHED, path: 1 },
      null,
    ]) {
      expect(parseMediaTrashEntry(value)).toBeUndefined()
    }
  })
})

describe("parseMediaDeleteResult", () => {
  it("reads a moved entry and a refused one", () => {
    expect(
      parseMediaDeleteResult(
        { path: "uploads/a.pdf", id: 12, refusal: null },
        "uploads/a.pdf"
      )
    ).toEqual({ path: "uploads/a.pdf", id: 12, refusal: null })
    expect(
      parseMediaDeleteResult(
        { path: "uploads/diaktoll", id: null, refusal: FIXED },
        "uploads/diaktoll"
      )
    ).toEqual({ path: "uploads/diaktoll", id: null, refusal: FIXED })
  })

  it("refuses another path, both an id and a refusal, and neither", () => {
    for (const [value, path] of [
      [{ path: "uploads/b.pdf", id: 12, refusal: null }, "uploads/a.pdf"],
      [{ path: "uploads/a.pdf", id: 12, refusal: FIXED }, "uploads/a.pdf"],
      [{ path: "uploads/a.pdf", id: null, refusal: null }, "uploads/a.pdf"],
      [{ path: "uploads/a.pdf", id: null, refusal: {} }, "uploads/a.pdf"],
    ] as const) {
      expect(parseMediaDeleteResult(value, path)).toBeUndefined()
    }
  })
})

describe("the delete and the media trash", () => {
  it("post the paths alone and answer one result per path", async () => {
    const results = [
      { path: "uploads/a.pdf", id: 12, refusal: null },
      { path: "uploads/diaktoll", id: null, refusal: FIXED },
    ]
    const { fetch, dataProvider } = provider(200, { results })
    await expect(
      dataProvider.deleteMedia(MEDIA_RESOURCE, {
        paths: ["uploads/a.pdf", "uploads/diaktoll"],
      })
    ).resolves.toEqual({ data: results })
    const [url, init] = fetch.mock.calls[0] ?? []
    expect(String(url)).toBe("/api/admin/media/delete")
    expect(init?.method).toBe("POST")
    expect(JSON.parse(String(init?.body))).toEqual({
      paths: ["uploads/a.pdf", "uploads/diaktoll"],
    })
  })

  it("refuse an answer that does not say what became of each path", async () => {
    const paths = ["uploads/a.pdf", "uploads/b.pdf"]
    for (const body of [
      { results: [{ path: "uploads/a.pdf", id: 12, refusal: null }] },
      { results: "x" },
      {},
    ]) {
      await expect(
        provider(200, body).dataProvider.deleteMedia(MEDIA_RESOURCE, { paths })
      ).rejects.toThrow("ra.notification.http_error")
    }
  })

  it("list the trash whole, without a query", async () => {
    const { fetch, dataProvider } = provider(200, {
      data: [TRASHED],
      total: 1,
    })
    await expect(
      dataProvider.getList(MEDIA_RESOURCE, listParams({ trash: true }))
    ).resolves.toEqual({ data: [TRASHED], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe("/api/admin/media/trash")
  })

  it("restore and purge an item by its trash id, and restore several", async () => {
    const restored = provider(200, file("a.pdf"))
    await expect(
      restored.dataProvider.restore(MEDIA_RESOURCE, { id: 12 })
    ).resolves.toEqual({ data: file("a.pdf") })
    expect(String(restored.fetch.mock.calls[0]?.[0])).toBe(
      "/api/admin/media/12/restore"
    )
    // No body: a `204` may have none.
    const purged = provider(204, undefined)
    await expect(
      purged.dataProvider.purge(MEDIA_RESOURCE, { id: 12 })
    ).resolves.toEqual({ data: { id: 12 } })
    expect(String(purged.fetch.mock.calls[0]?.[0])).toBe(
      "/api/admin/media/12/purge"
    )
    const results = [
      { resource: "media", id: 13, refusal: null },
      { resource: "media", id: 12, refusal: null },
    ]
    const many = provider(200, { results })
    await expect(
      many.dataProvider.restoreMany(MEDIA_RESOURCE, {
        records: [
          { resource: "media", id: 13 },
          { resource: "media", id: 12 },
        ],
      })
    ).resolves.toEqual({ data: results })
    const [url, init] = many.fetch.mock.calls[0] ?? []
    expect(String(url)).toBe("/api/admin/media/restore")
    expect(JSON.parse(String(init?.body))).toEqual({ ids: [13, 12] })
  })
})
