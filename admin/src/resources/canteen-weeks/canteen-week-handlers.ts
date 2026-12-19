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
 */
import { HttpError } from "ra-core"

import { errorCodeKey } from "@/api/error-envelope"
import type { CanteenWeekDefaultsResponse } from "@/bindings/CanteenWeekDefaultsResponse"
import type { CanteenWeekRef } from "@/bindings/CanteenWeekRef"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { CanteenWeekdayResponse } from "@/bindings/CanteenWeekdayResponse"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import {
  isRecord,
  requestJson,
  UnreadableAnswerError,
} from "@/data-provider/list-handlers"
import { parseDay } from "@/i18n/dates"
import {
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
 * Builds the week view's handlers. They send through the data provider's
 * `request`, as every handler does.
 *
 * - `getCanteenWeek` asks `/canteen-weeks/<isoYear>/<isoWeek>`. A year or
 *   week that no path of the server takes (not a whole number, a year
 *   outside 1 to 9999, a week outside 1 to 53) rejects with the Hungarian
 *   `not_found` message and status `404`, as the server would answer it,
 *   without a request.
 * - `getDefaults` asks `/canteen-weeks/defaults`.
 *
 * @returns `getCanteenWeek` and `getDefaults` for `canteen_weeks`.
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
