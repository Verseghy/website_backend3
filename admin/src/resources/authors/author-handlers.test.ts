// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  AUTHORS_PATH,
  AUTHORS_RESOURCE,
  authorEditRequest,
  authorRequest,
  createAuthorHandlers,
  parseAuthor,
} from "./author-handlers"

/** An invented author with every field. */
const AUTHOR = {
  id: 7,
  name: "Próba szakkör",
  description: "Kitalált diákok",
  image: "/storage/authors_images/0f1e.png",
  version: "2026-11-30T08:00:00.000001Z",
}

describe("parseAuthor", () => {
  it("reads an author with exactly the binding's fields", () => {
    expect(parseAuthor({ ...AUTHOR, created_by: 1 })).toEqual(AUTHOR)
    const trashed = {
      ...AUTHOR,
      deleted: { at: "2026-12-01T08:00:00Z", by: { kind: "system" } },
    }
    expect(parseAuthor(trashed)).toEqual(trashed)
    const bare = {
      id: 1,
      name: "",
      description: null,
      image: null,
      version: AUTHOR.version,
    }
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
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...AUTHOR, version: undefined }],
    ["an empty version", { ...AUTHOR, version: "" }],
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
    ["a deletion of another shape", { ...AUTHOR, deleted: true }],
  ])("refuses %s", (_what, value) => {
    expect(parseAuthor(value)).toBeUndefined()
  })
})

describe("authorRequest", () => {
  it("sends the two fields as typed and nothing else of the record", () => {
    expect(authorRequest({ ...AUTHOR, name: " Alma ", created_by: 1 })).toEqual(
      { name: " Alma ", description: "Kitalált diákok" }
    )
  })

  it.each([
    ["emptied", { name: null, description: null }],
    ["left out", {}],
    ["not text", { name: 5, description: 5 }],
  ])(
    "sends fields that are %s as no name and no description",
    (_what, data) => {
      expect(authorRequest(data)).toEqual({ name: "", description: null })
    }
  )
})

describe("authorEditRequest", () => {
  it("adds the image's address, or null for none", () => {
    // The version goes beside the request, from the save's basis.
    const { id, version, ...fields } = AUTHOR
    expect(version).toBeDefined()
    expect(authorEditRequest({ ...fields, id })).toEqual(fields)
    for (const image of [null, undefined, 5]) {
      expect(authorEditRequest({ ...AUTHOR, image })).toEqual({
        ...fields,
        image: null,
      })
    }
  })
})

/**
 * The data provider with the authors' handlers, over one answer.
 *
 * @param body - the JSON body that every request is answered with.
 * @returns the provider and its `fetch` stub.
 */
function providerAnswering(body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () => Response.json(body))
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [AUTHORS_RESOURCE]: createAuthorHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

describe("the authors' handlers", () => {
  it("read /api/admin/authors for the authors resource", async () => {
    const { fetch, provider } = providerAnswering({ data: [AUTHOR], total: 1 })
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

  it("create an author without an image, and save one with it", async () => {
    const { fetch, provider } = providerAnswering(AUTHOR)
    const data = { ...AUTHOR, description: null }
    await expect(provider.create(AUTHORS_RESOURCE, { data })).resolves.toEqual({
      data: AUTHOR,
    })
    await expect(
      provider.update(AUTHORS_RESOURCE, { id: 7, data, previousData: AUTHOR })
    ).resolves.toEqual({ data: AUTHOR })
    const body = { name: AUTHOR.name, description: null }
    expect(
      fetch.mock.calls.map(([url, init]) => [
        init?.method,
        url,
        JSON.parse(String(init?.body)),
      ])
    ).toEqual([
      ["POST", `/api/admin${AUTHORS_PATH}`, body],
      [
        "PUT",
        `/api/admin${AUTHORS_PATH}/7`,
        { ...body, image: AUTHOR.image, version: AUTHOR.version },
      ],
    ])
  })

  it("move an author to the trash, and back", async () => {
    const { fetch, provider } = providerAnswering(AUTHOR)
    await expect(
      provider.delete(AUTHORS_RESOURCE, { id: 7, previousData: AUTHOR })
    ).resolves.toEqual({ data: AUTHOR })
    await expect(
      provider.restore(AUTHORS_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: AUTHOR })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${AUTHORS_PATH}/7`],
      ["POST", `/api/admin${AUTHORS_PATH}/7/restore`],
    ])
  })

  it("upload a newly chosen image for the author", async () => {
    const { fetch, provider } = providerAnswering(AUTHOR)
    const data = { ...AUTHOR, image: new File(["x"], "kep.png") }
    await provider.update(AUTHORS_RESOURCE, {
      id: 7,
      data,
      previousData: AUTHOR,
    })
    expect(fetch.mock.calls.map(([url]) => url)).toEqual([
      `/api/admin${AUTHORS_PATH}/7/image`,
    ])
  })
})
