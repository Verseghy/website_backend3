// @vitest-environment node
/**
 * The handlers of the canteen's week view (`./canteen-week-handlers.ts`),
 * driven through backend3's data provider against a `fetch` stub that
 * answers as `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`, `PUT` on
 * the same path and `GET /api/admin/canteen-weeks/defaults` do. Every day is
 * invented.
 */
import { HttpError } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { CanteenWeekRequest } from "@/bindings/CanteenWeekRequest"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { UnreadableAnswerError } from "@/data-provider/list-handlers"

import {
  CANTEEN_WEEKS_PATH,
  CANTEEN_WEEKS_RESOURCE,
  createCanteenWeekHandlers,
  emptiedDates,
  isWeekNumber,
  parseCanteenWeek,
  parseCanteenWeekDefaults,
  parseCanteenWeekRef,
  weekFormValues,
  weekSaveRequest,
  weekValuesAfterSave,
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

/**
 * {@link WEEK} as the handlers read it.
 *
 * @returns the week.
 */
function parsedWeek() {
  const week = parseCanteenWeek(WEEK)
  if (week === undefined) {
    throw new Error("WEEK is a week")
  }
  return week
}

/** The save of {@link WEEK} as loaded: Monday's day, the rest empty. */
const AS_LOADED = {
  days: [
    {
      date: "2026-12-28",
      loaded: { id: 7, version: "2026-12-11T08:00:00.000001Z" },
      dish_ids: [8, 3, null],
    },
    { date: "2026-12-29", loaded: null, dish_ids: [null, null, null] },
    { date: "2026-12-30", loaded: null, dish_ids: [null, null, null] },
    { date: "2026-12-31", loaded: null, dish_ids: [null, null, null] },
    { date: "2027-01-01", loaded: null, dish_ids: [null, null, null] },
  ],
}

describe("weekFormValues", () => {
  it("holds each weekday's date, its loaded day with the version as sent, and three slots", () => {
    expect(weekFormValues(parsedWeek())).toEqual(AS_LOADED)
  })

  it("keeps a legacy day's one dish in the first slot", () => {
    const week = parseCanteenWeek(
      weekWith({
        weekdays: WEEK.weekdays.with(0, {
          ...WEEK.weekdays[0],
          day: { ...MONDAY_DAY, dishes: [MONDAY_DAY.dishes[1]], dish_ids: [8] },
        }),
      })
    )
    expect(week && weekFormValues(week).days[0]?.dish_ids).toEqual([
      8,
      null,
      null,
    ])
  })
})

describe("weekSaveRequest", () => {
  it("keeps exactly the request's members of every row, all three slots", () => {
    const values = {
      ...AS_LOADED,
      // ra-core and react-hook-form may add members of their own.
      id: undefined,
      days: AS_LOADED.days.map((row, index) => ({
        ...row,
        weekday: "monday",
        dish_ids: index === 1 ? [11, undefined, 12] : row.dish_ids,
      })),
    }
    expect(weekSaveRequest(values)).toEqual({
      days: AS_LOADED.days.map((row, index) =>
        index === 1 ? { ...row, dish_ids: [11, null, 12] } : row
      ),
    })
  })

  it.each([
    [undefined],
    [{}],
    [{ days: null }],
    [{ days: [{ date: 1, loaded: null, dish_ids: [] }] }],
    [{ days: [{ date: "2026-12-28", dish_ids: [] }] }],
    [{ days: [{ date: "2026-12-28", loaded: { id: 7 }, dish_ids: [] }] }],
  ])("refuses %j, which no week form holds", (values) => {
    expect(() => weekSaveRequest(values)).toThrow(TypeError)
  })
})

/**
 * {@link WEEK} with a day on its Wednesday and one on its Friday too, as the
 * handlers read it.
 *
 * @param wednesday - the dishes of Wednesday's day, id 40, of {@link
 *   MONDAY_DAY}'s; none for the imported day without a dish.
 * @returns the week, whose Friday's day, id 41, has one dish.
 */
function weekOfThreeDays(wednesday: readonly number[]): CanteenWeekResponse {
  const dishIds: Readonly<Record<string, [number, readonly number[]]>> = {
    wednesday: [40, wednesday],
    friday: [41, [8]],
  }
  const week = parseCanteenWeek(
    weekWith({
      weekdays: WEEK.weekdays.map((row) => {
        const stored = dishIds[row.weekday]
        if (stored === undefined) {
          return row
        }
        const [id, dish_ids] = stored
        return {
          ...row,
          day: {
            id,
            date: row.date,
            weekday: row.weekday,
            dishes: MONDAY_DAY.dishes.filter((dish) =>
              dish_ids.includes(dish.id)
            ),
            dish_ids,
            version: "2026-12-11T08:00:00Z",
          },
        }
      }),
    })
  )
  if (week === undefined) {
    throw new Error("the week is a week")
  }
  return week
}

/**
 * The save of a week with some of its rows emptied.
 *
 * @param week - the loaded week.
 * @param emptied - the dates of the rows whose slots are all empty now.
 * @returns the request.
 */
function saveWithEmptied(
  week: CanteenWeekResponse,
  ...emptied: readonly string[]
): CanteenWeekRequest {
  return {
    days: weekFormValues(week).days.map((row) =>
      emptied.includes(row.date)
        ? { ...row, dish_ids: [null, null, null] }
        : row
    ),
  }
}

describe("weekValuesAfterSave", () => {
  /** The save's answer: Wednesday's day 40 and Friday's day 41 are new. */
  const saved = weekOfThreeDays([3, 8])
  const asSaved = weekFormValues(saved)
  /** Wednesday as the editor sent it, with a gap that the server closed. */
  const sent: CanteenWeekRequest = {
    days: AS_LOADED.days.map((row, index) =>
      index === 2 ? { ...row, dish_ids: [null, 3, 8] } : row
    ),
  }

  /**
   * The sent rows with other slots in one of them.
   *
   * @param index - the row, 0 for Monday.
   * @param dish_ids - its slots as the form holds them now.
   */
  const held = (index: number, dish_ids: (number | null)[]) => ({
    days: sent.days.map((row, at) =>
      at === index ? { ...row, dish_ids } : row
    ),
  })

  it("is the saved week when nothing changed during the save", () => {
    expect(weekValuesAfterSave(saved, sent, sent)).toEqual(asSaved)
  })

  it.each([
    ["a row that the save filled", 2, [11, 3, 8]],
    ["a row that the save filled, emptied since", 2, [null, null, null]],
    ["a row that was sent empty", 1, [null, 12, null]],
    ["a row that was sent as loaded", 0, [3, 8, null]],
  ])(
    "keeps the slots of %s, over the saved day and version",
    (_row, index, slots) => {
      expect(weekValuesAfterSave(saved, sent, held(index, slots))).toEqual({
        days: asSaved.days.map((row, at) =>
          at === index ? { ...row, dish_ids: slots } : row
        ),
      })
    }
  )

  it("refuses values that no week form holds", () => {
    expect(() => weekValuesAfterSave(saved, sent, {})).toThrow(TypeError)
  })
})

describe("emptiedDates", () => {
  it("names the days that had dishes at load and whose slots are all empty now, in the rows' order", () => {
    const week = weekOfThreeDays([3, 8])
    expect(emptiedDates(weekFormValues(week), week)).toEqual([])
    // Friday's legacy day had one dish. Tuesday and Thursday are empty rows
    // without a loaded day, which save nothing.
    const request = saveWithEmptied(week, "2026-12-28", "2027-01-01")
    expect(emptiedDates(request, week)).toEqual(["2026-12-28", "2027-01-01"])
    expect(emptiedDates({ days: [...request.days].reverse() }, week)).toEqual([
      "2027-01-01",
      "2026-12-28",
    ])
    // A row without a slot is empty too.
    const slotless = request.days.map((row) => ({ ...row, dish_ids: [] }))
    expect(emptiedDates({ days: slotless }, week)).toEqual([
      "2026-12-28",
      "2026-12-30",
      "2027-01-01",
    ])
  })

  it("leaves out a day that was loaded without a dish (DECISIONS R78 (D359))", () => {
    const week = weekOfThreeDays([])
    const loaded = weekFormValues(week)
    expect(loaded.days[2]).toEqual({
      date: "2026-12-30",
      loaded: { id: 40, version: "2026-12-11T08:00:00Z" },
      dish_ids: [null, null, null],
    })
    expect(emptiedDates(loaded, week)).toEqual([])
    // An emptied row beside it is still asked about, alone.
    expect(emptiedDates(saveWithEmptied(week, "2027-01-01"), week)).toEqual([
      "2027-01-01",
    ])
  })

  it.each([
    ["at another version", { id: 40, version: "2026-12-12T08:00:00Z" }],
    ["at all", { id: 42, version: "2026-12-11T08:00:00Z" }],
  ])(
    "asks about an empty row whose loaded day the week does not hold %s",
    (_, loaded) => {
      const row = {
        date: "2026-12-30",
        loaded,
        dish_ids: [null, null, null],
      }
      expect(emptiedDates({ days: [row] }, weekOfThreeDays([]))).toEqual([
        "2026-12-30",
      ])
    }
  )
})

describe("saveCanteenWeek", () => {
  it("puts the request to /canteen-weeks/<year>/<week> and answers the saved week", async () => {
    const { fetch, provider: data } = provider(200, WEEK)
    await expect(
      data.saveCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
        isoYear: 2026,
        isoWeek: 53,
        data: AS_LOADED,
      })
    ).resolves.toEqual({ data: WEEK })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/canteen-weeks/2026/53",
      expect.objectContaining({
        method: "PUT",
        headers: {
          Accept: "application/json",
          "Content-Type": "application/json",
        },
      })
    )
    const init = fetch.mock.calls[0]?.[1]
    expect(JSON.parse(String(init?.body))).toEqual(AS_LOADED)
  })

  it.each([
    ["days.1.dish_ids", "canteen.dish_count"],
    ["days.0.dish_ids.2", "canteen.dish_repeated"],
    ["days.4.dish_ids.1", "field_unavailable_record"],
  ])(
    "rejects a refusal at %s with ra-core's errors there",
    async (field, code) => {
      const { provider: data } = provider(422, {
        error: code,
        description: "refused",
        field,
        params: {},
      })
      const error = await data
        .saveCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
          isoYear: 2026,
          isoWeek: 53,
          data: AS_LOADED,
        })
        .catch((e: unknown) => e)
      expect(error).toBeInstanceOf(HttpError)
      expect(error).toMatchObject({
        status: 422,
        message: `errors.${code}`,
        body: { errors: { [field]: expect.stringContaining(code) } },
      })
    }
  )

  it.each([
    [422, "canteen.date_outside_week", "days.0.date"],
    [422, "canteen.date_repeated", "days.3.date"],
    [409, "record_changed", null],
    [403, "forbidden", null],
  ])(
    "rejects %i %s, which has no input in the grid, with its message alone",
    async (status, code, field) => {
      const body = { error: code, description: "refused", field, params: {} }
      const { provider: data } = provider(status, body)
      const error = await data
        .saveCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
          isoYear: 2026,
          isoWeek: 53,
          data: AS_LOADED,
        })
        .catch((e: unknown) => e)
      expect(error).toBeInstanceOf(HttpError)
      expect(error).toMatchObject({ status, message: `errors.${code}`, body })
      expect((error as HttpError).body).not.toHaveProperty("errors")
    }
  )

  it("rejects a week that cannot exist as not found without a request", async () => {
    const { fetch, provider: data } = provider(200, WEEK)
    const error = await data
      .saveCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
        isoYear: 2026,
        isoWeek: 54,
        data: AS_LOADED,
      })
      .catch((e: unknown) => e)
    expect(error).toMatchObject({ status: 404, message: "errors.not_found" })
    expect(fetch).not.toHaveBeenCalled()
  })

  it.each([
    ["no week", { date: "2026-12-28" }],
    ["another week", weekWith({ iso_week: 52 })],
  ])("rejects an answer that is %s as unreadable", async (_, body) => {
    const { provider: data } = provider(200, body)
    const error = await data
      .saveCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
        isoYear: 2026,
        isoWeek: 53,
        data: AS_LOADED,
      })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(UnreadableAnswerError)
    expect(error).toMatchObject({ url: "/api/admin/canteen-weeks/2026/53" })
  })

  it("rejects a failed request with the provider's network message", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () => {
      throw new TypeError("offline")
    })
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [CANTEEN_WEEKS_RESOURCE]: createCanteenWeekHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.saveCanteenWeek(CANTEEN_WEEKS_RESOURCE, {
        isoYear: 2026,
        isoWeek: 53,
        data: AS_LOADED,
      })
    ).rejects.toThrow("ra.notification.http_error")
  })
})
