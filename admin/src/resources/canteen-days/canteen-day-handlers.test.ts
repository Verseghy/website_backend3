// @vitest-environment node
/**
 * The canteen days' handlers (parity CAN-01, CAN-02, CAN-04, NEW-05): what
 * they read of an answer, what a save sends, and the routes they call, those
 * of the trash included. The rules are the server's
 * (`tests/requests/admin_canteen_days_write.rs` and
 * `tests/requests/admin_canteen_days_trash.rs`).
 */
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { Weekday } from "@/bindings/Weekday"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  CANTEEN_DAYS_PATH,
  CANTEEN_DAYS_RESOURCE,
  DISH_SLOTS,
  WEEKDAYS,
  canteenDayRequest,
  createCanteenDayHandlers,
  dishSlots,
  isWeekday,
  parseCanteenDay,
} from "./canteen-day-handlers"

/** The version of the invented day. */
const V = "2026-12-11T08:00:00.000001Z"

/**
 * An invented canteen day, as the server answers it: the dessert stands in
 * the first slot, so the slots' order is not the courses'.
 */
const DAY = {
  id: 7,
  date: "2026-09-01",
  weekday: "tuesday",
  dishes: [
    { id: 3, name: "Gulyásleves", course: "soup" },
    { id: 8, name: "Rántott sajt", course: "main_dish" },
    { id: 9, name: "Palacsinta", course: "dessert" },
  ],
  dish_ids: [9, 3, 8],
  version: V,
}

/** How the list of the trash sends when and by whom a day was deleted. */
const DELETED = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: "Próba Titkár", active: true },
}

/**
 * A provider of the canteen days over a `fetch` that answers `body`, or a
 * `204` to a permanent delete.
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
      resources: { [CANTEEN_DAYS_RESOURCE]: createCanteenDayHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

describe("the resource", () => {
  it("is named as the access map names it, while the path keeps the hyphen", () => {
    expect(CANTEEN_DAYS_RESOURCE).toBe("canteen_days")
    expect(CANTEEN_DAYS_PATH).toBe("/canteen-days")
  })
})

describe("isWeekday", () => {
  it("takes the seven days of the binding, Monday first", () => {
    expect(WEEKDAYS).toEqual([
      "monday",
      "tuesday",
      "wednesday",
      "thursday",
      "friday",
      "saturday",
      "sunday",
    ] satisfies Weekday[])
    for (const day of WEEKDAYS) {
      expect(isWeekday(day)).toBe(true)
    }
  })

  it.each([["Monday"], ["hétfő"], ["mon"], [1], [null], [undefined]])(
    "refuses %s",
    (value) => {
      expect(isWeekday(value)).toBe(false)
    }
  )
})

describe("parseCanteenDay", () => {
  it("reads a day with exactly the binding's fields, its dishes in the server's order", () => {
    expect(
      parseCanteenDay({
        ...DAY,
        created_by: 1,
        dishes: DAY.dishes.map((dish) => ({ ...dish, version: "x" })),
      })
    ).toEqual(DAY)
  })

  it("keeps two dishes of one course and a day of two or no dishes as sent", () => {
    // The 2 or 3 rule is the save's (CAN-02): a list shows what is stored.
    const two_mains = {
      ...DAY,
      dishes: [
        { id: 4, name: "Zöldborsóleves", course: "soup" },
        { id: 2, name: "Rakott krumpli", course: "main_dish" },
        { id: 5, name: "Lencsefőzelék", course: "main_dish" },
      ],
      dish_ids: [5, 4, 2],
    }
    expect(parseCanteenDay(two_mains)).toEqual(two_mains)
    const two = { ...DAY, dishes: DAY.dishes.slice(0, 2), dish_ids: [8, 3] }
    expect(parseCanteenDay(two)).toEqual(two)
    const none = { ...DAY, dishes: [], dish_ids: [] }
    expect(parseCanteenDay(none)).toEqual(none)
  })

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...DAY, deleted: DELETED }
    expect(parseCanteenDay(trashed)).toEqual(trashed)
    const by_system = {
      ...DAY,
      deleted: { ...DELETED, by: { kind: "system" } },
    }
    expect(parseCanteenDay(by_system)).toEqual(by_system)
  })

  it.each([
    ["no object", "menzanap"],
    ["null", null],
    ["an array", [DAY]],
    ["an id as text", { ...DAY, id: "7" }],
    ["id 0", { ...DAY, id: 0 }],
    ["no date", { ...DAY, date: undefined }],
    ["a date as an instant", { ...DAY, date: "2026-08-31T22:00:00Z" }],
    ["a date in the Hungarian form", { ...DAY, date: "2026. 09. 01." }],
    ["a date that names no day", { ...DAY, date: "2026-02-30" }],
    ["no weekday", { ...DAY, weekday: undefined }],
    ["a weekday in Hungarian", { ...DAY, weekday: "kedd" }],
    ["no dishes", { ...DAY, dishes: undefined }],
    ["dishes that are no list", { ...DAY, dishes: { 0: DAY.dishes[0] } }],
    ["a dish that is no object", { ...DAY, dishes: ["Gulyásleves"] }],
    [
      "a dish without an id",
      { ...DAY, dishes: [{ name: "Gulyásleves", course: "soup" }] },
    ],
    [
      "a dish whose name is no text",
      { ...DAY, dishes: [{ id: 3, name: 3, course: "soup" }] },
    ],
    [
      "a dish of an unknown course",
      { ...DAY, dishes: [{ id: 3, name: "Gulyásleves", course: "starter" }] },
    ],
    ["no slots", { ...DAY, dish_ids: undefined }],
    ["slots that are no list", { ...DAY, dish_ids: { 0: 9 } }],
    ["a slot's id as text", { ...DAY, dish_ids: [9, "3", 8] }],
    ["an empty slot", { ...DAY, dish_ids: [9, null, 8] }],
    ["no version", { ...DAY, version: undefined }],
    ["an empty version", { ...DAY, version: "" }],
    ["a deletion that is none", { ...DAY, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...DAY, deleted: null }],
    [
      "a deletion by nobody",
      { ...DAY, deleted: { at: DELETED.at, by: { kind: "user" } } },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parseCanteenDay(value)).toBeUndefined()
  })
})

describe("the canteen days' handlers", () => {
  it("read, create, edit, take the steps of the trash and read the history", () => {
    expect(Object.keys(createCanteenDayHandlers()).sort()).toEqual([
      "create",
      "delete",
      "getActivity",
      "getList",
      "getMany",
      "getOne",
      "getRevisionFields",
      "getRevisions",
      "purge",
      "restore",
      "restoreMany",
      "trashMany",
      "update",
    ])
  })

  it("read a page of /api/admin/canteen-days by date, the latest first", async () => {
    const { provider: data, fetch } = provider({ data: [DAY], total: 1 })
    await expect(
      data.getList(CANTEEN_DAYS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "date", order: "DESC" },
        filter: {},
      })
    ).resolves.toEqual({ data: [DAY], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${CANTEEN_DAYS_PATH}?page=1&perPage=25&sort=date&order=DESC`
    )
  })

  it("read one day, and refuse an answer that is no day", async () => {
    const { provider: data, fetch } = provider(DAY)
    await expect(
      data.getOne(CANTEEN_DAYS_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: DAY })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${CANTEEN_DAYS_PATH}/7`
    )
    const { provider: broken } = provider({ ...DAY, weekday: "holnap" })
    await expect(
      broken.getOne(CANTEEN_DAYS_RESOURCE, { id: 7 })
    ).rejects.toThrow()
  })

  it("read several days by id", async () => {
    const { provider: data, fetch } = provider({ data: [DAY], total: 1 })
    await expect(
      data.getMany(CANTEEN_DAYS_RESOURCE, { ids: [7, "7", "abc"] })
    ).resolves.toEqual({ data: [DAY] })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${CANTEEN_DAYS_PATH}?perPage=100&id=7`
    )
  })
})

describe("dishSlots", () => {
  it("is the three slots, the stored ids in their order and empty after them", () => {
    expect(DISH_SLOTS).toBe(3)
    expect(dishSlots([9, 3, 8])).toEqual([9, 3, 8])
    // A loaded day or revision names only its dishes.
    expect(dishSlots([9, 3])).toEqual([9, 3, null])
    expect(dishSlots([])).toEqual([null, null, null])
    expect(dishSlots([null, 3, null])).toEqual([null, 3, null])
  })

  it("empties a slot that holds no record id, and gives three empty slots for no list", () => {
    expect(dishSlots([0, "3", 2.5, -1])).toEqual([null, null, null, null])
    for (const value of [undefined, null, "9,3", { 0: 9 }, 9]) {
      expect(dishSlots(value)).toEqual([null, null, null])
    }
  })

  it("keeps a slot beyond the third, which the server refuses", () => {
    expect(dishSlots([9, 3, 8, 4])).toEqual([9, 3, 8, 4])
  })
})

describe("canteenDayRequest", () => {
  it("takes the date and the three slots, and nothing else", () => {
    expect(
      canteenDayRequest({ ...DAY, dish_ids: [9, null, 8], extra: 1 })
    ).toEqual({ date: "2026-09-01", dish_ids: [9, null, 8] })
    // A loaded day: its two dishes and an empty third slot.
    expect(canteenDayRequest({ ...DAY, dish_ids: [8, 3] })).toEqual({
      date: "2026-09-01",
      dish_ids: [8, 3, null],
    })
  })

  it("sends an emptied date as null and no slots as three empty ones", () => {
    for (const date of [undefined, null, ""]) {
      expect(canteenDayRequest({ date })).toEqual({
        date: null,
        dish_ids: [null, null, null],
      })
    }
  })
})

describe("the canteen days' saves", () => {
  it("create and edit a day with its slots and its version", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      Response.json(DAY, { status: init?.method === "POST" ? 201 : 200 })
    )
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [CANTEEN_DAYS_RESOURCE]: createCanteenDayHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.create(CANTEEN_DAYS_RESOURCE, {
        data: { date: "2026-09-01", dish_ids: [9, null, 8] },
      })
    ).resolves.toEqual({ data: DAY })
    const [created, createInit] = fetch.mock.calls[0] ?? []
    expect([String(created), createInit?.method]).toEqual([
      `/api/admin${CANTEEN_DAYS_PATH}`,
      "POST",
    ])
    expect(JSON.parse(String(createInit?.body))).toEqual({
      date: "2026-09-01",
      dish_ids: [9, null, 8],
    })

    await expect(
      data.update(CANTEEN_DAYS_RESOURCE, {
        id: 7,
        data: { ...DAY, dish_ids: [3, 9] },
        previousData: DAY,
      })
    ).resolves.toEqual({ data: DAY })
    const [updated, updateInit] = fetch.mock.calls[1] ?? []
    expect([String(updated), updateInit?.method]).toEqual([
      `/api/admin${CANTEEN_DAYS_PATH}/7`,
      "PUT",
    ])
    expect(JSON.parse(String(updateInit?.body))).toEqual({
      date: "2026-09-01",
      dish_ids: [3, 9, null],
      version: V,
    })
  })

  it("shows a slot's refusal at that slot and the count's at the slots", async () => {
    for (const [field, code] of [
      ["dish_ids.2", "canteen.dish_repeated"],
      ["dish_ids", "canteen.dish_count"],
      ["date", "canteen.date_taken"],
    ] as const) {
      const fetch = vi.fn<typeof globalThis.fetch>(async () =>
        Response.json(
          { error: code, description: code, field, params: {} },
          { status: code === "canteen.date_taken" ? 409 : 422 }
        )
      )
      const data = createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { [CANTEEN_DAYS_RESOURCE]: createCanteenDayHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      })
      // A loaded day of two dishes: the request still names three slots.
      const refusal: unknown = await data
        .create(CANTEEN_DAYS_RESOURCE, {
          data: { date: "2026-09-01", dish_ids: [9, 9] },
        })
        .catch((error: unknown) => error)
      expect(refusal).toMatchObject({
        body: { errors: { [field]: expect.stringContaining(code) } },
      })
    }
  })
})

describe("the canteen days' history", () => {
  it("reads the revisions, one revision and the entries under /api/admin/canteen-days", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      Response.json(
        String(input).includes("/revisions/")
          ? { revision_no: 1, fields: [] }
          : { data: [], total: 0 }
      )
    )
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [CANTEEN_DAYS_RESOURCE]: createCanteenDayHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.getRevisions(CANTEEN_DAYS_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    await expect(
      data.getRevisionFields(CANTEEN_DAYS_RESOURCE, { id: 7, revisionNo: 1 })
    ).resolves.toEqual({ data: { revision_no: 1, fields: [] } })
    await expect(
      data.getActivity(CANTEEN_DAYS_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${CANTEEN_DAYS_PATH}/7/revisions?page=1`,
      `/api/admin${CANTEEN_DAYS_PATH}/7/revisions/1`,
      `/api/admin${CANTEEN_DAYS_PATH}/7/activity?page=1`,
    ])
  })
})

describe("the canteen days' trash", () => {
  it("moves a day to the trash, back, and away for good", async () => {
    const { provider: data, fetch } = provider(DAY)
    await expect(
      data.delete(CANTEEN_DAYS_RESOURCE, { id: 7, previousData: DAY })
    ).resolves.toEqual({ data: DAY })
    await expect(
      data.restore(CANTEEN_DAYS_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: DAY })
    await data.purge(CANTEEN_DAYS_RESOURCE, { id: 7 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${CANTEEN_DAYS_PATH}/7`],
      ["POST", `/api/admin${CANTEEN_DAYS_PATH}/7/restore`],
      ["POST", `/api/admin${CANTEEN_DAYS_PATH}/7/purge`],
    ])
  })

  it.each([
    ["trashMany", `/api/admin${CANTEEN_DAYS_PATH}/delete`],
    ["restoreMany", `/api/admin${CANTEEN_DAYS_PATH}/restore`],
  ] as const)(
    "sends %s with the ids, and returns what became of each, a day whose date is taken included",
    async (method, path) => {
      const records = [7, 8].map((id) => ({
        resource: CANTEEN_DAYS_RESOURCE,
        id,
      }))
      const taken = {
        error: "canteen.restore_date_taken",
        field: null,
        params: { date: "2026. 09. 01." },
        description: "English text",
      }
      const results = [
        { ...records[0], refusal: null },
        { ...records[1], refusal: taken },
      ]
      const { provider: data, fetch } = provider({ results })
      await expect(
        data[method](CANTEEN_DAYS_RESOURCE, { records })
      ).resolves.toEqual({ data: results })
      const [url, init] = fetch.mock.calls[0] ?? []
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 8] }),
      ])
    }
  )

  it("reads a page of the trash with when and by whom each was deleted", async () => {
    const trashed = { ...DAY, deleted: DELETED }
    const { provider: data, fetch } = provider({ data: [trashed], total: 1 })
    await expect(
      data.getList(CANTEEN_DAYS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "date", order: "DESC" },
        filter: { trashed: true },
      })
    ).resolves.toEqual({ data: [trashed], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${CANTEEN_DAYS_PATH}?page=1&perPage=25&sort=date&order=DESC&trashed=true`
    )
  })
})
