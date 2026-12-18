/**
 * The data-provider handlers of the canteen's days, „menzanapok” (parity
 * CAN-01): the generic list reads of `src/data-provider/list-handlers.ts`
 * over `/api/admin/canteen-days`, with the reader of one day.
 *
 * The ra-core resource is the table's name, `canteen_days`, as the access
 * map names it, while the API's path keeps the hyphen (recipe 10 step 6 of
 * the project skill). The server answers a day as the `CanteenDayResponse`
 * binding: its date as the calendar day `YYYY-MM-DD` (ADR 0010), the day of
 * the week of that date, which the server works out so that the admin never
 * turns a day into a JavaScript `Date`, and its dishes by course (ADR 0018
 * §4.6). Both routes need `edit canteens` (ADR 0007 §4). The single-day
 * form, the week editor, the trash and the history come with their own
 * slices, and add their handlers here.
 */
import type { CanteenDayDish } from "@/bindings/CanteenDayDish"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { Weekday } from "@/bindings/Weekday"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers, isRecord } from "@/data-provider/list-handlers"
import { parseDay } from "@/i18n/dates"
import { isDishCourse } from "@/resources/dishes/dish-handlers"

/** The ra-core resource name of the canteen days, as the access map names it. */
export const CANTEEN_DAYS_RESOURCE = "canteen_days"

/** The canteen days' path below the admin API. */
export const CANTEEN_DAYS_PATH = "/canteen-days"

/**
 * The seven days of the week, Monday first, as weeks start in Hungary
 * (ADR 0021 §5) and as the server spells them.
 */
export const WEEKDAYS = [
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
  "sunday",
] as const satisfies readonly Weekday[]

/**
 * Tells whether a value is one of the days of the week of the binding.
 *
 * @param value - the value of a member.
 * @returns whether it is one of {@link WEEKDAYS}.
 */
export function isWeekday(value: unknown): value is Weekday {
  return (WEEKDAYS as readonly unknown[]).includes(value)
}

/**
 * Reads one dish of a day.
 *
 * @param value - one member of a day's `dishes`.
 * @returns the dish, with exactly the binding's fields, when `id` is a
 *   record id, `name` a string and `course` one of the three courses;
 *   otherwise `undefined`.
 */
function parseDayDish(value: unknown): CanteenDayDish | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, name, course } = value
  if (!isRecordId(id) || typeof name !== "string" || !isDishCourse(course)) {
    return undefined
  }
  return { id, name, course }
}

/**
 * Reads one canteen day of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the day, with exactly the binding's fields, when `id` is a record
 *   id, `date` a calendar day as the API writes it, `weekday` one of the
 *   seven days and `dishes` an array of dishes that each have the binding's
 *   fields; otherwise `undefined`. The dishes are kept in the server's
 *   order, by course: the admin never orders them itself. The number of
 *   dishes is not checked: the server's save keeps it at 2 or 3 (CAN-02),
 *   but a legacy day that the import keeps unchanged may have fewer
 *   (data-migration.md §8, D7), and a list shows what is stored.
 */
export function parseCanteenDay(
  value: unknown
): CanteenDayResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, date, weekday, dishes } = value
  if (
    !isRecordId(id) ||
    typeof date !== "string" ||
    parseDay(date) !== date ||
    !isWeekday(weekday) ||
    !Array.isArray(dishes)
  ) {
    return undefined
  }
  const parsed = dishes.map(parseDayDish)
  if (!parsed.every((dish) => dish !== undefined)) {
    return undefined
  }
  return { id, date, weekday, dishes: parsed }
}

/**
 * Builds the canteen days' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne` and `getMany` for `canteen_days`.
 */
export function createCanteenDayHandlers(): ResourceHandlers {
  return createListHandlers({
    path: CANTEEN_DAYS_PATH,
    parseRow: parseCanteenDay,
  })
}
