// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  COLLEAGUES_PATH,
  COLLEAGUES_RESOURCE,
  createColleagueHandlers,
  isColleagueCategory,
  parseColleague,
} from "./colleague-handlers"

/** An invented colleague with every field. */
const COLLEAGUE = {
  id: 7,
  name: "Dr. Próba Csiga",
  jobs: "Igazgató",
  subjects: "Matematika",
  roles: "Osztályfőnök",
  awards: "Első díj\nMásodik díj",
  image: "/storage/colleagues_images/0f1e.png",
  category: "management",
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
    }
    expect(parseColleague(bare)).toEqual(bare)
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
  ])("refuses %s", (_what, value) => {
    expect(parseColleague(value)).toBeUndefined()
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
