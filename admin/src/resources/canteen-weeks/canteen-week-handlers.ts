/**
 * The data-provider handlers of the canteen's week view, „Heti étlap” (ADR
 * 0018 §4.2, §4.4): `getCanteenWeek`, one ISO week of canteen days from
 * `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`
 * (`src/data-provider/canteen-week-methods.ts`), and `getDefaults`, the week
 * that the page opens on, from `GET /api/admin/canteen-weeks/defaults`
 * (`src/data-provider/defaults-methods.ts`): the ISO week after today's by
 * the server's clock in Budapest, never the browser's (ADR 0010 point 7).
 *
 * The ra-core resource is the screen's own, `canteen_weeks`, as the access
 * map names it, while the API's path keeps the hyphen (recipe 10 step 6 of
 * the project skill). The requests go through the provider's `request`, the
 * reads with the caller's signal, as every handler's do
 * (`src/data-provider/list-handlers.ts`). An answer is read against its
 * binding, every day of it with the single-day form's reader
 * (`parseCanteenDay`), so a day that the week shows is one that the form can
 * open; an answer that is not its binding rejects with
 * `UnreadableAnswerError`. A week that the server refuses (`404 not_found`
 * for 2027-W53, which does not exist, or a week after 2099) rejects with its
 * Hungarian message, as every refusal does.
 *
 * `saveCanteenWeek` is the week save, `PUT` on the week's path (ADR 0018
 * §4.4): the grid's form holds exactly its request, a
 * `CanteenWeekRequest` ({@link weekFormValues}), one row for each weekday
 * with its date, the day that the page loaded on it with that day's
 * version, and its three slots, and sends what {@link weekSaveRequest}
 * keeps of it. Its answer is the saved week, read as `getCanteenWeek`
 * reads one. A refusal of a row's slots (`days.2.dish_ids` or
 * `days.2.dish_ids.1`) rejects with ra-core's `errors` at that path, as
 * every write handler's does (`saveRefusalError`), so the form shows it at
 * the row's slots; any other refusal, `409 record_changed` for a week that
 * changed since it was loaded among them, rejects with its Hungarian
 * message.
 */
import isEqual from "lodash/isEqual"
import { HttpError } from "ra-core"

import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  errorCodeKey,
} from "@/api/error-envelope"
import type { CanteenWeekDayRequest } from "@/bindings/CanteenWeekDayRequest"
import type { CanteenWeekRequest } from "@/bindings/CanteenWeekRequest"
import type { CanteenWeekDefaultsResponse } from "@/bindings/CanteenWeekDefaultsResponse"
import type { CanteenWeekRef } from "@/bindings/CanteenWeekRef"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { CanteenWeekdayResponse } from "@/bindings/CanteenWeekdayResponse"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import {
  isRecord,
  readJson,
  requestJson,
  UnreadableAnswerError,
} from "@/data-provider/list-handlers"
import { saveRefusalError } from "@/data-provider/write-handlers"
import { parseDay } from "@/i18n/dates"
import {
  dishSlots,
  parseCanteenDay,
  WEEKDAYS,
} from "@/resources/canteen-days/canteen-day-handlers"

/** The ra-core resource name of the week view, as the access map names it. */
export const CANTEEN_WEEKS_RESOURCE = "canteen_weeks"

/** The week view's path below the admin API. */
export const CANTEEN_WEEKS_PATH = "/canteen-weeks"

/** The path of the opening week below {@link CANTEEN_WEEKS_PATH}. */
export const DEFAULTS_PATH = "/defaults"

/** The first ISO year that the server takes in a week's path. */
export const FIRST_ISO_YEAR = 1

/** The last ISO year that the server takes in a week's path. */
export const LAST_ISO_YEAR = 9999

/** The most weeks an ISO year has. */
export const MAX_ISO_WEEK = 53

/** The days of a week that the view has a row for: Monday to Friday. */
const ROW_WEEKDAYS = WEEKDAYS.slice(0, 5)

/** The days of a week that the view shows only when they have a day. */
const WEEKEND_DAYS = WEEKDAYS.slice(5)

/**
 * Whether a value is a whole number from `least` to `most`.
 *
 * @param value - the value of a member, or a parameter.
 * @param least - the smallest allowed value.
 * @param most - the largest allowed value.
 * @returns whether it is such a number.
 */
function isWholeBetween(
  value: unknown,
  least: number,
  most: number
): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= least &&
    value <= most
  )
}

/**
 * Whether an ISO year and week can name a week of the server's path: an
 * ISO year from 1 to 9999 and a week from 1 to 53. Whether the year has the
 * week, and whether its days can be stored, only the server says.
 *
 * @param isoYear - the ISO year.
 * @param isoWeek - the week's number.
 * @returns whether the pair is worth a request.
 */
export function isWeekNumber(isoYear: unknown, isoWeek: unknown): boolean {
  return (
    isWholeBetween(isoYear, FIRST_ISO_YEAR, LAST_ISO_YEAR) &&
    isWholeBetween(isoWeek, 1, MAX_ISO_WEEK)
  )
}

/**
 * Reads a week of an answer, its ISO year and number.
 *
 * @param value - a member that names a week.
 * @returns the week, with exactly the binding's fields, when both are
 *   numbers that a week's path takes; otherwise `undefined`.
 */
export function parseCanteenWeekRef(
  value: unknown
): CanteenWeekRef | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { iso_year, iso_week } = value
  return isWeekNumber(iso_year, iso_week)
    ? { iso_year: iso_year as number, iso_week: iso_week as number }
    : undefined
}

/**
 * Reads a member that names a week or holds `null`.
 *
 * @param value - the `previous` or `next` of a week.
 * @returns `null` for `null`, the week for a week, and `undefined` for
 *   anything else.
 */
function parseWeekOrNull(value: unknown): CanteenWeekRef | null | undefined {
  return value === null ? null : parseCanteenWeekRef(value)
}

/**
 * Reads one weekday row of a week.
 *
 * @param value - one member of the week's `weekdays`.
 * @param weekday - the day of the week that the row must be, by its place.
 * @returns the row, with exactly the binding's fields, when `date` is a
 *   calendar day as the API writes it, `weekday` the expected one, and
 *   `day` `null` or a canteen day of that date and day of the week;
 *   otherwise `undefined`.
 */
function parseWeekday(
  value: unknown,
  weekday: (typeof ROW_WEEKDAYS)[number]
): CanteenWeekdayResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { date, day } = value
  if (
    typeof date !== "string" ||
    parseDay(date) !== date ||
    value.weekday !== weekday
  ) {
    return undefined
  }
  if (day === null) {
    return { date, weekday, day: null }
  }
  const parsed = parseCanteenDay(day)
  if (parsed?.date !== date || parsed.weekday !== weekday) {
    return undefined
  }
  return { date, weekday, day: parsed }
}

/**
 * Reads one weekend day of a week.
 *
 * @param value - one member of the week's `weekend`.
 * @returns the day when it is a canteen day of a Saturday or a Sunday;
 *   otherwise `undefined`.
 */
function parseWeekendDay(value: unknown): CanteenDayResponse | undefined {
  const day = parseCanteenDay(value)
  return day !== undefined &&
    (WEEKEND_DAYS as readonly string[]).includes(day.weekday)
    ? day
    : undefined
}

/**
 * Reads the answer of a week.
 *
 * @param value - the body of `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`.
 * @returns the week, with exactly the binding's fields, when its ISO year
 *   and number are a week's, `weekdays` holds Monday to Friday in that
 *   order, each with `null` or its day, `weekend` holds Saturday and Sunday
 *   days only, and `previous` and `next` are `null` or a week; otherwise
 *   `undefined`. The days of the week come as the server works them out:
 *   the admin never turns a day into a JavaScript `Date`.
 */
export function parseCanteenWeek(
  value: unknown
): CanteenWeekResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { iso_year, iso_week, weekdays, weekend, previous, next } = value
  if (
    !isWeekNumber(iso_year, iso_week) ||
    !Array.isArray(weekdays) ||
    weekdays.length !== ROW_WEEKDAYS.length ||
    !Array.isArray(weekend)
  ) {
    return undefined
  }
  const rows = ROW_WEEKDAYS.map((weekday, index) =>
    parseWeekday(weekdays[index], weekday)
  )
  const weekendDays = weekend.map(parseWeekendDay)
  const before = parseWeekOrNull(previous)
  const after = parseWeekOrNull(next)
  if (
    !rows.every((row) => row !== undefined) ||
    !weekendDays.every((day) => day !== undefined) ||
    before === undefined ||
    after === undefined
  ) {
    return undefined
  }
  return {
    iso_year: iso_year as number,
    iso_week: iso_week as number,
    weekdays: rows,
    weekend: weekendDays,
    previous: before,
    next: after,
  }
}

/**
 * Reads the answer of the opening week.
 *
 * @param value - the body of `GET /api/admin/canteen-weeks/defaults`.
 * @returns the binding when its `week` is a week; otherwise `undefined`.
 */
export function parseCanteenWeekDefaults(
  value: unknown
): CanteenWeekDefaultsResponse | undefined {
  const week = isRecord(value) ? parseCanteenWeekRef(value.week) : undefined
  return week === undefined ? undefined : { week }
}

/**
 * The values of the week's form: the request of a save that changes
 * nothing, one row for each weekday with its date, the day that the week
 * holds there with that day's version, and its dishes in three slots.
 *
 * @param week - the week, as the server answered it.
 * @returns the form's values. A day's dishes fill the slots in the order of
 *   its slots, the slots after them empty ({@link dishSlots}); a weekday
 *   without a day has no loaded day and three empty slots. A day keeps its
 *   version as the server sent it, so that the save states it unchanged
 *   (ADR 0064: compared as text).
 */
export function weekFormValues(week: CanteenWeekResponse): CanteenWeekRequest {
  return {
    days: week.weekdays.map(({ date, day }) => ({
      date,
      loaded: day === null ? null : { id: day.id, version: day.version },
      dish_ids: dishSlots(day?.dish_ids),
    })),
  }
}

/**
 * Reads one row of the form's values.
 *
 * @param value - a member of the values' `days`.
 * @returns the row with exactly the request's members, its slots as
 *   {@link dishSlots} reads them, or `undefined` for a value that is no
 *   row: a date or a loaded day that the form never holds.
 */
function formRow(value: unknown): CanteenWeekDayRequest | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { date, loaded } = value
  if (typeof date !== "string") {
    return undefined
  }
  if (loaded === null) {
    return { date, loaded: null, dish_ids: dishSlots(value.dish_ids) }
  }
  if (
    !isRecord(loaded) ||
    typeof loaded.id !== "number" ||
    typeof loaded.version !== "string"
  ) {
    return undefined
  }
  return {
    date,
    loaded: { id: loaded.id, version: loaded.version },
    dish_ids: dishSlots(value.dish_ids),
  }
}

/**
 * The request of a week save, from the form's values.
 *
 * @param values - the form's values, as {@link weekFormValues} made them and
 *   the slots changed them; ra-core may add members of its own.
 * @returns the request with exactly its members, each row with its date,
 *   its loaded day and all three slots, so that a refusal of one slot
 *   (`days.2.dish_ids.1`) names a value that was sent. Every row goes,
 *   also one that the editor left alone: the server compares each loaded
 *   day's version with the stored one, so a week that someone changed
 *   meanwhile is refused whole (ADR 0018 §4.4).
 * @throws {TypeError} for values that hold no rows, which only a defect of
 *   the screen gives.
 */
export function weekSaveRequest(values: unknown): CanteenWeekRequest {
  const days = isRecord(values) ? values.days : undefined
  const rows = Array.isArray(days) ? days.map(formRow) : undefined
  if (rows === undefined || !rows.every((row) => row !== undefined)) {
    throw new TypeError("the week's form holds no rows of a week save")
  }
  return { days: rows }
}

/**
 * The values of the week's form right after a stored save: the saved week,
 * but in each row that changed while the save was under way the slots as the
 * form holds them, which are not saved yet.
 *
 * A row counts as a whole, because the server closes the gaps between its
 * dishes: a stored slot beside one that was changed meanwhile may hold
 * another dish than the editor sees there.
 *
 * @param saved - the save's answer.
 * @param sent - the save's request.
 * @param held - the form's values now, as {@link weekSaveRequest} takes them.
 * @returns the form's values. Every row has its day and version of the saved
 *   week, also one that keeps its slots, so that the next save is based on
 *   this one.
 * @throws {TypeError} for values that hold no rows, as
 *   {@link weekSaveRequest}.
 */
export function weekValuesAfterSave(
  saved: CanteenWeekResponse,
  sent: CanteenWeekRequest,
  held: unknown
): CanteenWeekRequest {
  const now = weekSaveRequest(held).days
  return {
    days: weekFormValues(saved).days.map((row, index) => {
      const slots = now[index]?.dish_ids
      return slots === undefined || isEqual(slots, sent.days[index]?.dish_ids)
        ? row
        : { ...row, dish_ids: slots }
    }),
  }
}

/**
 * The rows whose day a save moves to the trash: those whose day held a dish
 * when the week was loaded and whose slots are all empty now (ADR 0018 §4.4:
 * the editor confirms the affected dates first).
 *
 * The row of a day that was loaded without a dish, as the one such imported
 * day is, is untouched while its slots are empty: the server leaves that day
 * alone (`src/domain/canteen/week_save.rs`), so the question does not list
 * it (research: DECISIONS R78 (D359)). The server compares the row with the
 * day that it stores, and this function with the day that the page loaded;
 * a day that changed in between refuses the save, so the two agree on every
 * save that goes through.
 *
 * @param request - the save's request.
 * @param week - the week that the form was filled with, whose days tell
 *   which rows were empty at load. A loaded day that it does not hold at the
 *   row's version counts as one with dishes, so that the editor is asked
 *   once too often rather than not at all.
 * @returns their dates, `YYYY-MM-DD`, in the rows' order.
 */
export function emptiedDates(
  request: CanteenWeekRequest,
  week: CanteenWeekResponse
): string[] {
  return request.days
    .filter(
      ({ loaded, dish_ids }) =>
        loaded !== null &&
        dish_ids.every((slot) => slot === null) &&
        !week.weekdays.some(
          ({ day }) =>
            day !== null &&
            day.id === loaded.id &&
            day.version === loaded.version &&
            day.dish_ids.length === 0
        )
    )
    .map((row) => row.date)
}

/**
 * What of a week save's request the grid has inputs for: each row's slots.
 * A refusal that names one of them is shown there; one of a row's `date`,
 * which the grid sends as the server gave it and has no input for, is a
 * message of the page instead: react-hook-form would keep an error at a
 * path without an input, and refuse every later save in the browser.
 *
 * @param request - the save's request.
 * @returns the rows with their slots only.
 */
function inputsOf(request: CanteenWeekRequest): object {
  return { days: request.days.map(({ dish_ids }) => ({ dish_ids })) }
}

/**
 * Builds the week view's handlers. They send through the data provider's
 * `request`, as every handler does.
 *
 * - `getCanteenWeek` asks `/canteen-weeks/<isoYear>/<isoWeek>`. A year or
 *   week that no path of the server takes (not a whole number, a year
 *   outside 1 to 9999, a week outside 1 to 53) rejects with the Hungarian
 *   `not_found` message and status `404`, as the server would answer it,
 *   without a request.
 * - `getDefaults` asks `/canteen-weeks/defaults`.
 * - `saveCanteenWeek` sends {@link weekSaveRequest} of its `data` with `PUT`
 *   to the week's path, after the same check of the week as
 *   `getCanteenWeek`. ra-core gives a mutation no abort signal.
 *
 * @returns `getCanteenWeek`, `getDefaults` and `saveCanteenWeek` for
 *   `canteen_weeks`.
 */
export function createCanteenWeekHandlers(): ResourceHandlers {
  return {
    async getCanteenWeek({ isoYear, isoWeek, signal }, context) {
      if (!isWeekNumber(isoYear, isoWeek)) {
        throw new HttpError(errorCodeKey("not_found"), 404, null)
      }
      const target = `${CANTEEN_WEEKS_PATH}/${isoYear}/${isoWeek}`
      const { status, body } = await requestJson(context, target, signal)
      const data = parseCanteenWeek(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async saveCanteenWeek({ isoYear, isoWeek, data }, context) {
      if (!isWeekNumber(isoYear, isoWeek)) {
        throw new HttpError(errorCodeKey("not_found"), 404, null)
      }
      const target = `${CANTEEN_WEEKS_PATH}/${isoYear}/${isoWeek}`
      const request = weekSaveRequest(data)
      let response: Response
      try {
        response = await context.request(target, {
          method: "PUT",
          headers: {
            Accept: "application/json",
            "Content-Type": "application/json",
          },
          body: JSON.stringify(request),
        })
      } catch (error) {
        // No answer at all: nothing reached checkError, the session stays.
        throw new Error(REFUSED_WITHOUT_ENVELOPE_KEY, { cause: error })
      }
      const body = await readJson(response)
      if (!response.ok) {
        throw saveRefusalError(response.status, body, inputsOf(request))
      }
      const week = parseCanteenWeek(body)
      if (
        week === undefined ||
        week.iso_year !== isoYear ||
        week.iso_week !== isoWeek
      ) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          response.status
        )
      }
      return { data: week }
    },
    async getDefaults({ signal }, context) {
      const target = `${CANTEEN_WEEKS_PATH}${DEFAULTS_PATH}`
      const { status, body } = await requestJson(context, target, signal)
      const data = parseCanteenWeekDefaults(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
  }
}
