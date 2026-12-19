// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"

import {
  COLLEAGUES_PATH,
  COLLEAGUES_RESOURCE,
  COLLEAGUE_CATEGORIES,
  colleagueEditRequest,
  colleagueRequest,
  createColleagueHandlers,
  isColleagueCategory,
  parseColleague,
} from "./colleague-handlers"

/** A version of a colleague, as backend3 sends it (ADR 0064). */
const V = "2026-12-10T08:00:00.000001Z"

/** An invented colleague with every field. */
const COLLEAGUE: ColleagueResponse = {
  id: 7,
  name: "Dr. Próba Csiga",
  jobs: "Igazgató",
  subjects: "Matematika",
  roles: "Osztályfőnök",
  awards: "Első díj\nMásodik díj",
  image: "/storage/colleagues_images/0f1e.png",
  category: "management",
  version: V,
}

/** How the list of the trash sends when and by whom a colleague was deleted. */
const DELETED = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: "Próba Titkár", active: true },
}

describe("isColleagueCategory", () => {
  it.each([
    "management",
    "teachers",
    "lecturers",
    "administration",
    "maintenance",
  ])("takes %s", (category) => {
    expect(isColleagueCategory(category)).toBe(true)
  })

  it.each([
    ["a code", 0],
    ["another case", "Management"],
    ["an unknown name", "brass"],
    ["a name of Object's prototype", "toString"],
    ["null", null],
  ])("refuses %s", (_what, value) => {
    expect(isColleagueCategory(value)).toBe(false)
  })
})

describe("parseColleague", () => {
  it("reads a colleague with exactly the binding's fields", () => {
    expect(parseColleague({ ...COLLEAGUE, created_by: 1 })).toEqual(COLLEAGUE)
    const bare = {
      id: 1,
      name: "",
      jobs: null,
      subjects: null,
      roles: null,
      awards: null,
      image: null,
      category: "maintenance",
      version: V,
    }
    expect(parseColleague(bare)).toEqual(bare)
  })

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...COLLEAGUE, deleted: DELETED }
    expect(parseColleague(trashed)).toEqual(trashed)
    const by_system = {
      ...COLLEAGUE,
      deleted: { ...DELETED, by: { kind: "system" } },
    }
    expect(parseColleague(by_system)).toEqual(by_system)
  })

  it.each([
    ["no object", "munkatárs"],
    ["null", null],
    ["an array", [COLLEAGUE]],
    ["an id as text", { ...COLLEAGUE, id: "7" }],
    ["id 0", { ...COLLEAGUE, id: 0 }],
    ["no name", { ...COLLEAGUE, name: undefined }],
    ["jobs that are not text", { ...COLLEAGUE, jobs: 7 }],
    ["no jobs", { ...COLLEAGUE, jobs: undefined }],
    ["no subjects", { ...COLLEAGUE, subjects: undefined }],
    ["roles that are not text", { ...COLLEAGUE, roles: ["a"] }],
    ["no awards", { ...COLLEAGUE, awards: undefined }],
    ["no image", { ...COLLEAGUE, image: undefined }],
    ["a bare file name", { ...COLLEAGUE, image: "0f1e.png" }],
    [
      "an image on another host",
      {
        ...COLLEAGUE,
        image: "https://media.example/storage/colleagues_images/a.png",
      },
    ],
    [
      "an image of another folder",
      { ...COLLEAGUE, image: "/storage/authors_images/a.png" },
    ],
    ["the stored code of a category", { ...COLLEAGUE, category: 0 }],
    ["an unknown category", { ...COLLEAGUE, category: "brass" }],
    ["no category", { ...COLLEAGUE, category: undefined }],
    ["no version", { ...COLLEAGUE, version: undefined }],
    ["an empty version", { ...COLLEAGUE, version: "" }],
    ["a version that is not text", { ...COLLEAGUE, version: 1 }],
    ["a deletion that is none", { ...COLLEAGUE, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...COLLEAGUE, deleted: null }],
    [
      "a deletion by nobody",
      { ...COLLEAGUE, deleted: { at: DELETED.at, by: { kind: "user" } } },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parseColleague(value)).toBeUndefined()
  })
})

describe("COLLEAGUE_CATEGORIES", () => {
  it("offers every category of the binding once, in the order of the public page's headings", () => {
    expect(COLLEAGUE_CATEGORIES).toEqual([
      "management",
      "teachers",
      "lecturers",
      "administration",
      "maintenance",
    ])
    expect(COLLEAGUE_CATEGORIES.every(isColleagueCategory)).toBe(true)
    // Each has the public page's heading in hu.ts (parity COL-02).
    expect(
      COLLEAGUE_CATEGORIES.map(
        (category) => hu.enums.colleague_category[category]
      )
    ).toEqual([
      "Vezetőség",
      "Tanárok",
      "Óraadók",
      "Nevelő, oktató munkát közvetlenül segítők",
      "Karbantartók, portások, takarítók",
    ])
  })
})

describe("colleagueRequest", () => {
  it("sends the six fields as typed, line breaks included, and nothing else of the record", () => {
    // The server trims; the admin sends what the editor typed.
    expect(
      colleagueRequest({ ...COLLEAGUE, name: " Dr. Próba Csiga " })
    ).toEqual({
      name: " Dr. Próba Csiga ",
      jobs: "Igazgató",
      subjects: "Matematika",
      roles: "Osztályfőnök",
      category: "management",
      awards: "Első díj\nMásodik díj",
    })
  })

  it("sends what is missing so that the server refuses it at its input or stores none", () => {
    // ra-core's `null` for an emptied input: an emptied name is refused at
    // its input as `""`, an unchosen category as `null`, and an emptied free
    // text is none.
    expect(
      colleagueRequest({
        name: null,
        jobs: null,
        subjects: "",
        category: null,
      })
    ).toEqual({
      name: "",
      jobs: null,
      subjects: "",
      roles: null,
      category: null,
      awards: null,
    })
    expect(
      colleagueRequest({
        name: 5,
        jobs: ["Igazgató"],
        category: "Vezetőség",
        awards: 1,
      })
    ).toEqual({
      name: "",
      jobs: null,
      subjects: null,
      roles: null,
      category: null,
      awards: null,
    })
  })
})

describe("colleagueEditRequest", () => {
  it("adds the image's address, or null for none, to the six fields", () => {
    // The version goes beside the request, from the save's basis; the id is
    // not sent (SHR-10).
    const { id, version, image, ...fields } = COLLEAGUE
    expect([id, version]).toEqual([7, V])
    expect(colleagueEditRequest(COLLEAGUE)).toEqual({ ...fields, image })
    for (const none of [null, undefined, 5, new File(["x"], "kep.png")]) {
      expect(colleagueEditRequest({ ...COLLEAGUE, image: none })).toEqual({
        ...fields,
        image: null,
      })
    }
  })
})

describe("the colleagues' handlers", () => {
  /**
   * A data provider with the colleagues' handlers over a `fetch` that
   * answers `body`.
   *
   * @param body - the answer's JSON.
   * @returns the provider and the `fetch` mock.
   */
  function provider(body: unknown) {
    const fetch = vi.fn<typeof globalThis.fetch>(
      async () =>
        new Response(JSON.stringify(body), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        })
    )
    return {
      fetch,
      dataProvider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { [COLLEAGUES_RESOURCE]: createColleagueHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  it("read /api/admin/colleagues for the colleagues resource", async () => {
    const { fetch, dataProvider } = provider({ data: [COLLEAGUE], total: 1 })
    await expect(
      dataProvider.getList(COLLEAGUES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: { q: "igazgato" },
      })
    ).resolves.toEqual({ data: [COLLEAGUE], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${COLLEAGUES_PATH}?page=1&perPage=25&sort=name&order=ASC&q=igazgato`
    )
  })

  it("read one colleague from its record route", async () => {
    const { fetch, dataProvider } = provider(COLLEAGUE)
    await expect(
      dataProvider.getOne(COLLEAGUES_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: COLLEAGUE })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${COLLEAGUES_PATH}/7`
    )
  })

  it("read, save, take the steps of the trash and read the history", () => {
    const methods = Object.keys(createColleagueHandlers())
    for (const method of [
      "getList",
      "getMany",
      "getOne",
      "create",
      "update",
      "delete",
      "trashMany",
      "restore",
      "restoreMany",
      "purge",
      "getRevisions",
      "getRevisionFields",
    ]) {
      expect(methods).toContain(method)
    }
  })

  it("move a colleague to the trash, back, and away for good", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>((target, init) =>
      Promise.resolve(
        init?.method === "POST" && String(target).endsWith("/purge")
          ? new Response(null, { status: 204 })
          : Response.json(COLLEAGUE)
      )
    )
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [COLLEAGUES_RESOURCE]: createColleagueHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.delete(COLLEAGUES_RESOURCE, { id: 7, previousData: COLLEAGUE })
    ).resolves.toEqual({ data: COLLEAGUE })
    await expect(data.restore(COLLEAGUES_RESOURCE, { id: 7 })).resolves.toEqual(
      { data: COLLEAGUE }
    )
    await data.purge(COLLEAGUES_RESOURCE, { id: 7 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${COLLEAGUES_PATH}/7`],
      ["POST", `/api/admin${COLLEAGUES_PATH}/7/restore`],
      ["POST", `/api/admin${COLLEAGUES_PATH}/7/purge`],
    ])
  })

  it.each([
    ["trashMany", `/api/admin${COLLEAGUES_PATH}/delete`],
    ["restoreMany", `/api/admin${COLLEAGUES_PATH}/restore`],
  ] as const)(
    "send %s with the ids, and return what became of each",
    async (method, path) => {
      const records = [7, 8].map((id) => ({
        resource: COLLEAGUES_RESOURCE,
        id,
      }))
      const gone = {
        error: "not_found",
        field: null,
        params: {},
        description: "Not found",
      }
      const results = [
        { ...records[0], refusal: null },
        { ...records[1], refusal: gone },
      ]
      const { fetch, dataProvider } = provider({ results })
      await expect(
        dataProvider[method](COLLEAGUES_RESOURCE, { records })
      ).resolves.toEqual({ data: results })
      const [url, init] = fetch.mock.calls[0] ?? []
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 8] }),
      ])
    }
  )

  it("read a page of the trash with when and by whom each was deleted", async () => {
    const trashed = { ...COLLEAGUE, deleted: DELETED }
    const { fetch, dataProvider } = provider({ data: [trashed], total: 1 })
    await expect(
      dataProvider.getList(COLLEAGUES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: { trashed: true },
      })
    ).resolves.toEqual({ data: [trashed], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${COLLEAGUES_PATH}?page=1&perPage=25&sort=name&order=ASC&trashed=true`
    )
  })

  it("refuse an answer whose row is no colleague", async () => {
    const { dataProvider } = provider({
      data: [{ ...COLLEAGUE, category: 1 }],
      total: 1,
    })
    await expect(
      dataProvider.getList(COLLEAGUES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: {},
      })
    ).rejects.toThrow()
  })
})

describe("the colleagues' writes", () => {
  it("create a colleague without an image, and save one with its image and the version", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      Response.json(COLLEAGUE, { status: init?.method === "POST" ? 201 : 200 })
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [COLLEAGUES_RESOURCE]: createColleagueHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.create(COLLEAGUES_RESOURCE, {
        data: { name: "Próba Alma", category: "teachers", awards: "A\nB" },
      })
    ).resolves.toEqual({ data: COLLEAGUE })
    const [created, createInit] = fetch.mock.calls[0] ?? []
    expect([String(created), createInit?.method]).toEqual([
      `/api/admin${COLLEAGUES_PATH}`,
      "POST",
    ])
    expect(JSON.parse(String(createInit?.body))).toEqual({
      name: "Próba Alma",
      jobs: null,
      subjects: null,
      roles: null,
      category: "teachers",
      awards: "A\nB",
    })

    await expect(
      provider.update(COLLEAGUES_RESOURCE, {
        id: 7,
        data: { ...COLLEAGUE, category: "lecturers" },
        previousData: COLLEAGUE,
      })
    ).resolves.toEqual({ data: COLLEAGUE })
    const [updated, updateInit] = fetch.mock.calls[1] ?? []
    expect([String(updated), updateInit?.method]).toEqual([
      `/api/admin${COLLEAGUES_PATH}/7`,
      "PUT",
    ])
    // The address of the image to keep: a new file is the upload's.
    expect(JSON.parse(String(updateInit?.body))).toEqual({
      name: "Dr. Próba Csiga",
      jobs: "Igazgató",
      subjects: "Matematika",
      roles: "Osztályfőnök",
      category: "lecturers",
      awards: "Első díj\nMásodik díj",
      image: COLLEAGUE.image,
      version: V,
    })
  })

  it("upload a newly chosen image for the colleague, with the version first, and send nothing else", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(COLLEAGUE)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [COLLEAGUES_RESOURCE]: createColleagueHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    const file = new File(["x"], "kep.png", { type: "image/png" })
    await expect(
      provider.update(COLLEAGUES_RESOURCE, {
        id: 7,
        data: { ...COLLEAGUE, image: file },
        previousData: COLLEAGUE,
      })
    ).resolves.toEqual({ data: COLLEAGUE })
    expect(fetch).toHaveBeenCalledTimes(1)
    const [url, init] = fetch.mock.calls[0] ?? []
    expect([String(url), init?.method]).toEqual([
      `/api/admin${COLLEAGUES_PATH}/7/image`,
      "POST",
    ])
    const body = init?.body
    expect(body).toBeInstanceOf(FormData)
    const parts = body as FormData
    expect(JSON.parse(String(parts.get("fields")))).toEqual({ version: V })
    expect(parts.get("file")).toBeInstanceOf(File)
  })
})

describe("the colleagues' history", () => {
  it("reads the revisions, one revision and the entries under /api/admin/colleagues", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      Response.json(
        String(input).includes("/revisions/")
          ? { revision_no: 1, fields: [] }
          : { data: [], total: 0 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [COLLEAGUES_RESOURCE]: createColleagueHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getRevisions(COLLEAGUES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    await expect(
      provider.getRevisionFields(COLLEAGUES_RESOURCE, {
        id: 7,
        revisionNo: 1,
      })
    ).resolves.toEqual({ data: { revision_no: 1, fields: [] } })
    await expect(
      provider.getActivity(COLLEAGUES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${COLLEAGUES_PATH}/7/revisions?page=1`,
      `/api/admin${COLLEAGUES_PATH}/7/revisions/1`,
      `/api/admin${COLLEAGUES_PATH}/7/activity?page=1`,
    ])
  })
})
