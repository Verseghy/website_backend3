// @vitest-environment node
/**
 * The dishes' handlers (parity DSH-01, DSH-02, DSH-04, and CAN-03 and DSH-03
 * for the dish picker): what they read of an answer, what a save sends, and
 * the routes they call, those of the trash and the dish picker included. The
 * rules are the server's (`tests/requests/admin_dishes_write.rs`,
 * `tests/requests/admin_dishes_trash.rs` and
 * `tests/requests/admin_dish_picker.rs`).
 */
import { HttpError } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { DishResponse } from "@/bindings/DishResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { UnreadableAnswerError } from "@/data-provider/list-handlers"

import {
  DISHES_PATH,
  DISHES_RESOURCE,
  DISH_COURSES,
  DISH_PICKER_PATH,
  createDishHandlers,
  dishPickerTarget,
  dishRequest,
  isDishCourse,
  parseDish,
  parseDishPicker,
  takenDish,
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

/** One dish of the picker's answer, which the refusals below change. */
const DISH_OPTION = {
  id: 3,
  name: "Gulyásleves",
  days: 1,
  last_used: null,
  exact: false,
}

/** How the list of the trash sends when and by whom a dish was deleted. */
const DELETED = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: "Próba Titkár", active: true },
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

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...DISH, deleted: DELETED }
    expect(parseDish(trashed)).toEqual(trashed)
    const by_system = {
      ...DISH,
      deleted: { ...DELETED, by: { kind: "system" } },
    }
    expect(parseDish(by_system)).toEqual(by_system)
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
    ["a deletion that is none", { ...DISH, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...DISH, deleted: null }],
    [
      "a deletion by nobody",
      { ...DISH, deleted: { at: DELETED.at, by: { kind: "user" } } },
    ],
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

describe("the dishes' trash", () => {
  /**
   * A provider of the dishes over a `fetch` that answers `body`, or a `204`
   * to a permanent delete.
   *
   * @param body - every other answer's body.
   * @returns the provider and its `fetch`.
   */
  function provider(body: unknown) {
    const fetch = vi.fn<typeof globalThis.fetch>((target, init) =>
      Promise.resolve(
        init?.method === "POST" && String(target).endsWith("/purge")
          ? new Response(null, { status: 204 })
          : Response.json(body)
      )
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { [DISHES_RESOURCE]: createDishHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  it("move a dish to the trash, back, and away for good", async () => {
    const { provider: data, fetch } = provider(DISH)
    await expect(
      data.delete(DISHES_RESOURCE, { id: 7, previousData: DISH })
    ).resolves.toEqual({ data: DISH })
    await expect(data.restore(DISHES_RESOURCE, { id: 7 })).resolves.toEqual({
      data: DISH,
    })
    await data.purge(DISHES_RESOURCE, { id: 7 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${DISHES_PATH}/7`],
      ["POST", `/api/admin${DISHES_PATH}/7/restore`],
      ["POST", `/api/admin${DISHES_PATH}/7/purge`],
    ])
  })

  it.each([
    ["trashMany", `/api/admin${DISHES_PATH}/delete`],
    ["restoreMany", `/api/admin${DISHES_PATH}/restore`],
  ] as const)(
    "send %s with the ids, and return what became of each, a dish that days use included",
    async (method, path) => {
      const records = [7, 8].map((id) => ({ resource: DISHES_RESOURCE, id }))
      const used = {
        error: "dish.has_live_days",
        field: null,
        params: { count: 2, days: "2027. 01. 04., 2026. 09. 01." },
        description: "English text",
      }
      const results = [
        { ...records[0], refusal: null },
        { ...records[1], refusal: used },
      ]
      const { provider: data, fetch } = provider({ results })
      await expect(data[method](DISHES_RESOURCE, { records })).resolves.toEqual(
        { data: results }
      )
      const [url, init] = fetch.mock.calls[0] ?? []
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 8] }),
      ])
    }
  )

  it("read a page of the trash with when and by whom each was deleted", async () => {
    const trashed = { ...DISH, deleted: DELETED }
    const { provider: data, fetch } = provider({ data: [trashed], total: 1 })
    await expect(
      data.getList(DISHES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: { trashed: true },
      })
    ).resolves.toEqual({ data: [trashed], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${DISHES_PATH}?page=1&perPage=25&sort=name&order=ASC&trashed=true`
    )
  })
})

/** An answer of the dish picker for a main dish's slot. */
const PICKER = {
  groups: [
    {
      course: "main_dish",
      dishes: [
        { id: 8, name: "Rántott sajt", days: 12, last_used: null, exact: true },
      ],
    },
    {
      course: "dessert",
      dishes: [
        {
          id: 9,
          name: "Palacsinta",
          days: 5,
          last_used: "2026-11-30",
          exact: false,
        },
        { id: 10, name: "Palacsinta", days: 0, last_used: null, exact: false },
      ],
    },
  ],
}

describe("dishPickerTarget", () => {
  it("sends the term as typed and the slot's course as a form query", () => {
    expect(DISH_PICKER_PATH).toBe("/dishes/picker")
    expect(dishPickerTarget("", "soup")).toBe("/dishes/picker?q=&course=soup")
    expect(dishPickerTarget(" rántott & sajt ", "main_dish")).toBe(
      "/dishes/picker?q=+r%C3%A1ntott+%26+sajt+&course=main_dish"
    )
  })
})

describe("parseDishPicker", () => {
  it("reads the groups with exactly the binding's fields, an empty answer included", () => {
    expect(parseDishPicker(PICKER)).toEqual(PICKER)
    expect(parseDishPicker({ groups: [] })).toEqual({ groups: [] })
  })

  it.each([
    ["no groups", {}],
    ["groups that are no array", { groups: {} }],
    ["an unknown course", { groups: [{ course: "starter", dishes: [] }] }],
    ["a course twice", { groups: [PICKER.groups[0], PICKER.groups[0]] }],
    ["dishes that are no array", { groups: [{ course: "soup", dishes: {} }] }],
    [
      "an id that is no record id",
      { groups: [{ course: "soup", dishes: [{ ...DISH_OPTION, id: 0 }] }] },
    ],
    [
      "a name that is no text",
      { groups: [{ course: "soup", dishes: [{ ...DISH_OPTION, name: 7 }] }] },
    ],
    [
      "a count that is no count",
      { groups: [{ course: "soup", dishes: [{ ...DISH_OPTION, days: -1 }] }] },
    ],
    [
      "a last day that is no calendar day",
      {
        groups: [
          {
            course: "soup",
            dishes: [{ ...DISH_OPTION, last_used: "2026-02-30" }],
          },
        ],
      },
    ],
    [
      "a last day with a time",
      {
        groups: [
          {
            course: "soup",
            dishes: [{ ...DISH_OPTION, last_used: "2026-11-30T00:00:00Z" }],
          },
        ],
      },
    ],
    [
      "a mark of the term's name that is no boolean",
      { groups: [{ course: "soup", dishes: [{ ...DISH_OPTION, exact: 1 }] }] },
    ],
    [
      "no mark of the term's name",
      {
        groups: [
          {
            course: "soup",
            dishes: [{ ...DISH_OPTION, exact: undefined }],
          },
        ],
      },
    ],
  ])("refuses an answer with %s", (_what, body) => {
    expect(parseDishPicker(body)).toBeUndefined()
  })
})

describe("takenDish", () => {
  it("reads the dish that refused an inline create, in the course of the create", () => {
    const taken = refusalError(409, {
      error: "dish.name_taken",
      description: "taken",
      field: "name",
      params: { id: 8, name: "Rántott sajt" },
    })
    expect(takenDish(taken, "main_dish")).toEqual({
      id: 8,
      name: "Rántott sajt",
      course: "main_dish",
    })
    // The envelope names no course: the dish has the one that the create asked for.
    expect(takenDish(taken, "soup")).toEqual({
      id: 8,
      name: "Rántott sajt",
      course: "soup",
    })
  })

  it.each([
    ["another code", 409, "dish.has_days", { id: 8, name: "Rántott sajt" }],
    ["another status", 422, "dish.name_taken", { id: 8, name: "Rántott sajt" }],
    ["params without an id", 409, "dish.name_taken", { name: "Rántott sajt" }],
    [
      "an id that is no record id",
      409,
      "dish.name_taken",
      { id: 0, name: "x" },
    ],
    ["a name that is no text", 409, "dish.name_taken", { id: 8, name: 8 }],
  ])("reads nothing from %s", (_what, status, error, params) => {
    expect(
      takenDish(
        refusalError(status, { error, description: "", field: null, params }),
        "main_dish"
      )
    ).toBeUndefined()
  })

  it("reads nothing from an error that is no refusal", () => {
    expect(takenDish(new Error("Failed to fetch"), "soup")).toBeUndefined()
    expect(takenDish(new HttpError("x", 409, null), "soup")).toBeUndefined()
  })
})

describe("the dish picker's handlers", () => {
  it("read /api/admin/dishes/picker with the term and the course, and create a dish there", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      init?.method === "POST"
        ? Response.json(DISH, { status: 201 })
        : Response.json(PICKER)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [DISHES_RESOURCE]: createDishHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    const signal = new AbortController().signal
    await expect(
      provider.getDishPicker(DISHES_RESOURCE, {
        term: "sajt",
        course: "main_dish",
        signal,
      })
    ).resolves.toEqual({ data: PICKER })
    const [read, readInit] = fetch.mock.calls[0] ?? []
    expect(String(read)).toBe(
      "/api/admin/dishes/picker?q=sajt&course=main_dish"
    )
    expect(readInit?.method ?? "GET").toBe("GET")

    await expect(
      provider.createDishInPicker(DISHES_RESOURCE, {
        name: "Rántott sajt",
        course: "main_dish",
      })
    ).resolves.toEqual({ data: DISH })
    const [created, createInit] = fetch.mock.calls[1] ?? []
    expect([String(created), createInit?.method]).toEqual([
      "/api/admin/dishes/picker",
      "POST",
    ])
    // A create states no version (ADR 0064).
    expect(JSON.parse(String(createInit?.body))).toEqual({
      name: "Rántott sajt",
      course: "main_dish",
    })
  })

  it("reject an answer that they cannot read, and pass a refusal on with its envelope", async () => {
    const envelope = {
      error: "dish.name_taken",
      description: "taken",
      field: "name",
      params: { id: 8, name: "Rántott sajt" },
    }
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      init?.method === "POST"
        ? Response.json(envelope, { status: 409 })
        : Response.json({ groups: {} })
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [DISHES_RESOURCE]: createDishHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    const unreadable = await provider
      .getDishPicker(DISHES_RESOURCE, { term: "", course: "soup" })
      .catch((error: unknown) => error)
    expect(unreadable).toBeInstanceOf(UnreadableAnswerError)
    const refused = await provider
      .createDishInPicker(DISHES_RESOURCE, {
        name: "rántott SAJT",
        course: "main_dish",
      })
      .catch((error: unknown) => error)
    expect(refused).toBeInstanceOf(HttpError)
    expect(takenDish(refused, "main_dish")).toEqual({
      id: 8,
      name: "Rántott sajt",
      course: "main_dish",
    })
  })
})
