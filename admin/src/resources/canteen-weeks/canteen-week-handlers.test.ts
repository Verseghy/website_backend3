// @vitest-environment node
/**
 * The handlers of the canteen's week view (`./canteen-week-handlers.ts`),
 * driven through backend3's data provider against a `fetch` stub that
 * answers as `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}` and
 * `GET /api/admin/canteen-weeks/defaults` do. Every day is invented.
 */
import { HttpError } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"
import { UnreadableAnswerError } from "@/data-provider/list-handlers"

import {
  CANTEEN_WEEKS_PATH,
  CANTEEN_WEEKS_RESOURCE,
  createCanteenWeekHandlers,
  isWeekNumber,
  parseCanteenWeek,
  parseCanteenWeekDefaults,
  parseCanteenWeekRef,
} from "./canteen-week-handlers"

/** A Monday with a day of two dishes, as the server answers it. */
const MONDAY_DAY = {
  id: 7,
  date: "2026-12-28",
  weekday: "monday",
  dishes: [
    { id: 3, name: "Gulyásleves", course: "soup" },
    { id: 8, name: "Rántott sajt", course: "main_dish" },
  ],
  dish_ids: [8, 3],
  version: "2026-12-11T08:00:00.000001Z",
}

/** A Saturday day of the week. */
const SATURDAY_DAY = {
  id: 9,
  date: "2027-01-02",
  weekday: "saturday",
  dishes: [{ id: 3, name: "Gulyásleves", course: "soup" }],
  dish_ids: [3],
  version: "2026-12-12T08:00:00Z",
}

/** 2026-W53 as the server answers it: a Monday and a Saturday day. */
const WEEK = {
  iso_year: 2026,
  iso_week: 53,
  weekdays: [
    { date: "2026-12-28", weekday: "monday", day: MONDAY_DAY },
    { date: "2026-12-29", weekday: "tuesday", day: null },
    { date: "2026-12-30", weekday: "wednesday", day: null },
    { date: "2026-12-31", weekday: "thursday", day: null },
    { date: "2027-01-01", weekday: "friday", day: null },
  ],
  weekend: [SATURDAY_DAY],
  previous: { iso_year: 2026, iso_week: 52 },
  next: { iso_year: 2027, iso_week: 1 },
}

/**
 * The provider with the week view's handlers over one canned answer.
 *
 * @param status - the answer's status.
 * @param body - its body.
 * @returns the provider and the `fetch` stub.
 */
function provider(status: number, body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () =>
    Response.json(body, { status })
  )
  return {
    fetch,
    provider: createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [CANTEEN_WEEKS_RESOURCE]: createCanteenWeekHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

/**
 * A copy of {@link WEEK} with `changes` laid over it.
 *
 * @param changes - the members to replace.
 * @returns the changed answer.
 */
function weekWith(changes: Record<string, unknown>) {
  return { ...WEEK, ...changes }
}

describe("the resource", () => {
  it("is named as the access map names it, while the path keeps the hyphen", () => {
    expect(CANTEEN_WEEKS_RESOURCE).toBe("canteen_weeks")
    expect(CANTEEN_WEEKS_PATH).toBe("/canteen-weeks")
  })
})

describe("isWeekNumber", () => {
  it.each([
    [2026, 53],
    [1, 1],
    [9999, 52],
    // The server decides that 2027 has no week 53.
    [2027, 53],
  ])("takes %i-W%i", (isoYear, isoWeek) => {
    expect(isWeekNumber(isoYear, isoWeek)).toBe(true)
  })

  it.each([
    [0, 1],
    [10000, 1],
    [2026, 0],
    [2026, 54],
    [2026.5, 1],
    [2026, 1.5],
    [Number.NaN, 1],
    [2026, Number.POSITIVE_INFINITY],
    ["2026", 1],
    [2026, null],
  ])("refuses %j-W%j", (isoYear, isoWeek) => {
    expect(isWeekNumber(isoYear, isoWeek)).toBe(false)
  })
})

describe("parseCanteenWeek", () => {
  it("keeps exactly the binding's members, the days as the single-day form reads them", () => {
    const extra = {
      ...WEEK,
      secret: "x",
      weekdays: WEEK.weekdays.map((row) => ({ ...row, secret: "x" })),
      weekend: [{ ...SATURDAY_DAY, secret: "x" }],
      next: { ...WEEK.next, secret: "x" },
    }
    expect(parseCanteenWeek(extra)).toEqual(WEEK)
  })

  it("reads the first and the last weeks, which have no week before or after", () => {
    expect(parseCanteenWeek(weekWith({ previous: null }))).toEqual(
      weekWith({ previous: null })
    )
    expect(parseCanteenWeek(weekWith({ next: null }))).toEqual(
      weekWith({ next: null })
    )
  })

  it.each([
    ["no object", []],
    ["a week out of range", weekWith({ iso_week: 54 })],
    ["a year as text", weekWith({ iso_year: "2026" })],
    ["four weekdays", weekWith({ weekdays: WEEK.weekdays.slice(0, 4) })],
    [
      "six weekdays",
      weekWith({ weekdays: [...WEEK.weekdays, WEEK.weekdays[0]] }),
    ],
    [
      "the weekdays out of order",
      weekWith({ weekdays: [...WEEK.weekdays].reverse() }),
    ],
    [
      "a weekday without its date",
      weekWith({
        weekdays: [
          { ...WEEK.weekdays[0], date: "2026. 12. 28." },
          ...WEEK.weekdays.slice(1),
        ],
      }),
    ],
    [
      "a day of another date than its row",
      weekWith({
        weekdays: [
          WEEK.weekdays[0],
          { ...WEEK.weekdays[1], day: MONDAY_DAY },
          ...WEEK.weekdays.slice(2),
        ],
      }),
    ],
    [
      "a day that the single-day form cannot read",
      weekWith({
        weekdays: [
          { ...WEEK.weekdays[0], day: { ...MONDAY_DAY, version: 3 } },
          ...WEEK.weekdays.slice(1),
        ],
      }),
    ],
    ["a weekday among the weekend", weekWith({ weekend: [MONDAY_DAY] })],
    ["a weekend that is no list", weekWith({ weekend: null })],
    ["a next week of another shape", weekWith({ next: { iso_year: 2027 } })],
    ["a missing previous week", weekWith({ previous: undefined })],
  ])("refuses %s", (_what, body) => {
    expect(parseCanteenWeek(body)).toBeUndefined()
  })
})

describe("parseCanteenWeekRef and parseCanteenWeekDefaults", () => {
  it("read a week and the opening week", () => {
    expect(parseCanteenWeekRef({ iso_year: 2027, iso_week: 1, x: 1 })).toEqual({
      iso_year: 2027,
      iso_week: 1,
    })
    expect(
      parseCanteenWeekDefaults({ week: { iso_year: 2026, iso_week: 52 } })
    ).toEqual({ week: { iso_year: 2026, iso_week: 52 } })
    expect(parseCanteenWeekDefaults({ date: "2026-12-19" })).toBeUndefined()
    expect(
      parseCanteenWeekDefaults({ week: { iso_year: 0, iso_week: 1 } })
    ).toBeUndefined()
    expect(parseCanteenWeekRef(null)).toBeUndefined()
  })
})

describe("getCanteenWeek", () => {
  it("asks /canteen-weeks/<year>/<week> with the caller's signal", async () => {
    const { signal } = new AbortController()
    const { fetch, provider: data } = provider(200, WEEK)
    await expect(
      data.getCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
        isoYear: 2026,
        isoWeek: 53,
        signal,
      })
    ).resolves.toEqual({ data: WEEK })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/canteen-weeks/2026/53",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("rejects the server's refusal of a week with its Hungarian message", async () => {
    const { provider: data } = provider(404, {
      error: "not_found",
      description: "Not found",
      field: null,
      params: {},
    })
    const error = await data
      .getCanteenWeek(CANTEEN_WEEKS_RESOURCE, { isoYear: 2027, isoWeek: 53 })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(HttpError)
    expect(error).toMatchObject({ status: 404, message: "errors.not_found" })
  })

  it.each([
    [0, 1],
    [2026, 0],
    [2026, 54],
    [10000, 1],
    [2026.5, 1],
  ])(
    "rejects %j-W%j as not found without a request",
    async (isoYear, isoWeek) => {
      const { fetch, provider: data } = provider(200, WEEK)
      const error = await data
        .getCanteenWeek(CANTEEN_WEEKS_RESOURCE, { isoYear, isoWeek })
        .catch((e: unknown) => e)
      expect(error).toMatchObject({ status: 404, message: "errors.not_found" })
      expect(fetch).not.toHaveBeenCalled()
    }
  )

  it("rejects an answer that is no week as unreadable", async () => {
    const { provider: data } = provider(200, weekWith({ weekdays: [] }))
    const error = await data
      .getCanteenWeek(CANTEEN_WEEKS_RESOURCE, { isoYear: 2026, isoWeek: 53 })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(UnreadableAnswerError)
    expect(error).toMatchObject({
      message: "ra.notification.http_error",
      url: "/api/admin/canteen-weeks/2026/53",
    })
  })
})

describe("getDefaults", () => {
  it("asks /canteen-weeks/defaults with the caller's signal", async () => {
    const { signal } = new AbortController()
    const { fetch, provider: data } = provider(200, {
      week: { iso_year: 2026, iso_week: 52 },
    })
    await expect(
      data.getDefaults(CANTEEN_WEEKS_RESOURCE, { signal })
    ).resolves.toEqual({ data: { week: { iso_year: 2026, iso_week: 52 } } })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/canteen-weeks/defaults",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("rejects an answer that is no week as unreadable", async () => {
    const { provider: data } = provider(200, { date: "2026-12-19" })
    const error = await data
      .getDefaults(CANTEEN_WEEKS_RESOURCE, {})
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(UnreadableAnswerError)
    expect(error).toMatchObject({
      url: "/api/admin/canteen-weeks/defaults",
    })
  })
})
