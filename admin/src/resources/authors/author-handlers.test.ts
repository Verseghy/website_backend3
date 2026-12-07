// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  AUTHORS_PATH,
  AUTHORS_RESOURCE,
  createAuthorHandlers,
  parseAuthor,
} from "./author-handlers"

/** An invented author with every field. */
const AUTHOR = {
  id: 7,
  name: "Próba szakkör",
  description: "Kitalált diákok",
  image: "/storage/authors_images/0f1e.png",
}

describe("parseAuthor", () => {
  it("reads an author with exactly the binding's four fields", () => {
    expect(parseAuthor({ ...AUTHOR, created_by: 1 })).toEqual(AUTHOR)
    const bare = { id: 1, name: "", description: null, image: null }
    expect(parseAuthor(bare)).toEqual(bare)
  })

  it.each([
    ["no object", "szerző"],
    ["null", null],
    ["an array", [AUTHOR]],
    ["an id as text", { ...AUTHOR, id: "7" }],
    ["id 0", { ...AUTHOR, id: 0 }],
    ["no name", { ...AUTHOR, name: undefined }],
    ["a description that is not text", { ...AUTHOR, description: 7 }],
    ["no description", { ...AUTHOR, description: undefined }],
    ["no image", { ...AUTHOR, image: undefined }],
    ["a bare file name", { ...AUTHOR, image: "0f1e.png" }],
    [
      "an image on another host",
      {
        ...AUTHOR,
        image: "https://media.example/storage/authors_images/a.png",
      },
    ],
    [
      "an image of another folder",
      { ...AUTHOR, image: "/storage/uploads/a.png" },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parseAuthor(value)).toBeUndefined()
  })
})

describe("the authors' handlers", () => {
  it("read /api/admin/authors for the authors resource", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(
      async () =>
        new Response(JSON.stringify({ data: [AUTHOR], total: 1 }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        })
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [AUTHORS_RESOURCE]: createAuthorHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getList(AUTHORS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: {},
      })
    ).resolves.toEqual({ data: [AUTHOR], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${AUTHORS_PATH}?page=1&perPage=25&sort=name&order=ASC`
    )
  })
})
