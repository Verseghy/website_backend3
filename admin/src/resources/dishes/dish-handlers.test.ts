// @vitest-environment node
/**
 * The dishes' handlers (parity DSH-01, DSH-02): what they read of an answer,
 * what a save sends, and the routes they call. The rules are the server's
 * (`tests/requests/admin_dishes_write.rs`).
 */
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { DishResponse } from "@/bindings/DishResponse"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  DISHES_PATH,
  DISHES_RESOURCE,
  DISH_COURSES,
  createDishHandlers,
  dishRequest,
  isDishCourse,
  parseDish,
} from "./dish-handlers"

/** A version of a dish, as backend3 sends it (ADR 0064). */
const V = "2026-12-11T08:00:00.000001Z"

/** An invented main dish. */
const DISH: DishResponse = {
  id: 7,
  name: "Rántott sajt",
  course: "main_dish",
  version: V,
}

describe("isDishCourse", () => {
  it("takes the three courses of the binding, in the order of a meal, and nothing else", () => {
    expect(DISH_COURSES.filter(isDishCourse)).toEqual([
      "soup",
      "main_dish",
      "dessert",
    ])
    for (const value of [
      "Soup",
      "leves",
      "main-dish",
      "",
      null,
      undefined,
      0,
      1,
      {},
    ]) {
      expect(isDishCourse(value), String(value)).toBe(false)
    }
  })
})

describe("parseDish", () => {
  it("reads a dish with exactly the binding's fields", () => {
    expect(parseDish({ ...DISH, created_at: "2026-12-11T08:00:00Z" })).toEqual(
      DISH
    )
    for (const course of DISH_COURSES) {
      expect(parseDish({ ...DISH, course })).toEqual({ ...DISH, course })
    }
    expect(parseDish({ ...DISH, name: "" })).toEqual({ ...DISH, name: "" })
  })

  it.each([
    ["no object", "étel"],
    ["null", null],
    ["an array", [7, "Rántott sajt", "main_dish"]],
    ["an id as text", { ...DISH, id: "7" }],
    ["id 0", { ...DISH, id: 0 }],
    ["an id above 2^53 − 1", { ...DISH, id: 2 ** 53 }],
    ["no name", { id: 7, course: "soup", version: V }],
    ["a name that is not text", { ...DISH, name: 7 }],
    ["no course", { id: 7, name: "a", version: V }],
    ["a course as its code", { ...DISH, course: 1 }],
    ["an unknown course", { ...DISH, course: "starter" }],
    ["a course in Hungarian", { ...DISH, course: "Főétel" }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { id: 7, name: "a", course: "soup" }],
    ["an empty version", { ...DISH, version: "" }],
  ])("refuses %s", (_what, value) => {
    expect(parseDish(value)).toBeUndefined()
  })
})

describe("dishRequest", () => {
  it("takes the two writable fields as typed, and nothing else", () => {
    expect(
      dishRequest({
        ...DISH,
        name: " Rántott sajt ",
        course: "dessert",
        extra: 1,
      })
    ).toEqual({ name: " Rántott sajt ", course: "dessert" })
  })

  it("sends an emptied name as empty text and a course that is none of the three as null", () => {
    expect(dishRequest({ name: null })).toEqual({ name: "", course: null })
    for (const course of [undefined, null, "", "Leves", 0]) {
      expect(dishRequest({ name: "Gulyásleves", course })).toEqual({
        name: "Gulyásleves",
        course: null,
      })
    }
  })
})

describe("the dishes' handlers", () => {
  it("read /api/admin/dishes, and create and edit a dish with its version", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      Response.json(
        (init?.method ?? "GET") === "GET" ? { data: [DISH], total: 1 } : DISH,
        { status: init?.method === "POST" ? 201 : 200 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [DISHES_RESOURCE]: createDishHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    expect(DISHES_RESOURCE).toBe("dishes")
    await expect(
      provider.getList(DISHES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: { q: "sajt" },
      })
    ).resolves.toEqual({ data: [DISH], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${DISHES_PATH}?page=1&perPage=25&sort=name&order=ASC&q=sajt`
    )

    await expect(
      provider.create(DISHES_RESOURCE, {
        data: { name: "Rántott sajt", course: "main_dish" },
      })
    ).resolves.toEqual({ data: DISH })
    const [created, createInit] = fetch.mock.calls[1] ?? []
    expect([String(created), createInit?.method]).toEqual([
      `/api/admin${DISHES_PATH}`,
      "POST",
    ])
    expect(JSON.parse(String(createInit?.body))).toEqual({
      name: "Rántott sajt",
      course: "main_dish",
    })

    await expect(
      provider.update(DISHES_RESOURCE, {
        id: 7,
        data: { ...DISH, name: "Rántott karfiol" },
        previousData: DISH,
      })
    ).resolves.toEqual({ data: DISH })
    const [updated, updateInit] = fetch.mock.calls[2] ?? []
    expect([String(updated), updateInit?.method]).toEqual([
      `/api/admin${DISHES_PATH}/7`,
      "PUT",
    ])
    expect(JSON.parse(String(updateInit?.body))).toEqual({
      name: "Rántott karfiol",
      course: "main_dish",
      version: V,
    })
  })
})

describe("the dishes' history", () => {
  it("reads the revisions, one revision and the entries under /api/admin/dishes", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      Response.json(
        String(input).includes("/revisions/")
          ? { revision_no: 1, fields: [] }
          : { data: [], total: 0 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [DISHES_RESOURCE]: createDishHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getRevisions(DISHES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    await expect(
      provider.getRevisionFields(DISHES_RESOURCE, { id: 7, revisionNo: 1 })
    ).resolves.toEqual({ data: { revision_no: 1, fields: [] } })
    await expect(
      provider.getActivity(DISHES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${DISHES_PATH}/7/revisions?page=1`,
      `/api/admin${DISHES_PATH}/7/revisions/1`,
      `/api/admin${DISHES_PATH}/7/activity?page=1`,
    ])
  })
})
