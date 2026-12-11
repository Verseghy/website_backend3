// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { Weekday } from "@/bindings/Weekday"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  CANTEEN_DAYS_PATH,
  CANTEEN_DAYS_RESOURCE,
  WEEKDAYS,
  createCanteenDayHandlers,
  isWeekday,
  parseCanteenDay,
} from "./canteen-day-handlers"

/** An invented canteen day, as the server answers it. */
const DAY = {
  id: 7,
  date: "2026-09-01",
  weekday: "tuesday",
  dishes: [
    { id: 3, name: "Gulyásleves", course: "soup" },
    { id: 8, name: "Rántott sajt", course: "main_dish" },
    { id: 9, name: "Palacsinta", course: "dessert" },
  ],
}

/**
 * A provider of the canteen days over a `fetch` that answers `body`.
 *
 * @param body - every answer's body.
 * @returns the provider and its `fetch`.
 */
function provider(body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(() =>
    Promise.resolve(Response.json(body))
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
    }
    expect(parseCanteenDay(two_mains)).toEqual(two_mains)
    const two = { ...DAY, dishes: DAY.dishes.slice(0, 2) }
    expect(parseCanteenDay(two)).toEqual(two)
    const none = { ...DAY, dishes: [] }
    expect(parseCanteenDay(none)).toEqual(none)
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
  ])("refuses %s", (_what, value) => {
    expect(parseCanteenDay(value)).toBeUndefined()
  })
})

describe("the canteen days' handlers", () => {
  it("only read: the forms come with their own slices", () => {
    expect(Object.keys(createCanteenDayHandlers()).sort()).toEqual([
      "getList",
      "getMany",
      "getOne",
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
