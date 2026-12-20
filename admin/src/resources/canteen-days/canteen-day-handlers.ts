/**
 * The data-provider handlers of the canteen's days, „menzanapok” (parity
 * CAN-01, CAN-02, CAN-04, NEW-05, NEW-06): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/canteen-days`, with
 * the reader of one day and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The ra-core resource is the table's name, `canteen_days`, as the access
 * map names it, while the API's path keeps the hyphen (recipe 10 step 6 of
 * the project skill). The server answers a day as the `CanteenDayResponse`
 * binding: its date as the calendar day `YYYY-MM-DD` (ADR 0010), the day of
 * the week of that date, which the server works out so that the admin never
 * turns a day into a JavaScript `Date`, and its dishes by course (ADR 0018
 * §4.6), and the ids of its dishes in the order of their slots, which the
 * single-day form edits. A save takes the `CanteenDayRequest` binding: the
 * day and the form's three slots. Every route needs `edit canteens`, the
 * trash's and the history's too, but the permanent delete, which needs the
 * `admin` role (ADR 0007 §2, §4, ADR 0011 §6). A day in the list of the
 * trash also carries `deleted`, when and by whom it was deleted. The week
 * editor comes with its own slice, and adds its handlers here.
 */
import type { CanteenDayDish } from "@/bindings/CanteenDayDish"
import type { CanteenDayRequest } from "@/bindings/CanteenDayRequest"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { Weekday } from "@/bindings/Weekday"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers, isRecord } from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"
import { parseDay } from "@/i18n/dates"
import { isDishCourse } from "@/resources/dishes/dish-handlers"

/** The ra-core resource name of the canteen days, as the access map names it. */
export const CANTEEN_DAYS_RESOURCE = "canteen_days"

/** The canteen days' path below the admin API. */
export const CANTEEN_DAYS_PATH = "/canteen-days"

/**
 * The slots of a day's dishes on the single-day form: a day has two or three
 * dishes (CAN-02), each in a slot of its own, in the order that the public
 * site shows two of one course in (ADR 0018 §4.1).
 */
export const DISH_SLOTS = 3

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
 *   seven days, `dishes` an array of dishes that each have the binding's
 *   fields, `dish_ids` an array of record ids and `version` a version
 *   (`isVersion`), and, in the list of the trash, `deleted` a deletion
 *   (`parseDeletion`); otherwise `undefined`. The dishes are kept in the
 *   server's order, by course, and the ids in the order of the slots: the
 *   admin never orders them itself. The number of dishes is not checked:
 *   the server's save keeps it at 2 or 3 (CAN-02), but a legacy day that the
 *   import keeps unchanged may have fewer (data-migration.md §8, D7), and a
 *   list shows what is stored.
 */
export function parseCanteenDay(
  value: unknown
): CanteenDayResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, date, weekday, dishes, dish_ids, version, deleted } = value
  if (
    !isRecordId(id) ||
    typeof date !== "string" ||
    parseDay(date) !== date ||
    !isWeekday(weekday) ||
    !Array.isArray(dishes) ||
    !Array.isArray(dish_ids) ||
    !dish_ids.every(isRecordId) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const parsed = dishes.map(parseDayDish)
  if (!parsed.every((dish) => dish !== undefined)) {
    return undefined
  }
  const day = {
    id,
    date,
    weekday,
    dishes: parsed,
    dish_ids: [...dish_ids],
    version,
  }
  if (deleted === undefined) {
    return day
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...day, deleted: deletion }
}

/**
 * The slots of a day's dishes as the form holds them, always
 * {@link DISH_SLOTS} long: the ids in their order, and `null` for an empty
 * slot.
 *
 * @param value - the form's `dish_ids`: the three slots of a form that the
 *   editor changed, the stored ids of a loaded day or of a loaded revision,
 *   which name only the dishes, or nothing on a new day.
 * @returns the slots: each id where the value has one, `null` elsewhere. A
 *   value that is no array gives three empty slots. A slot beyond the third
 *   is kept, so that the server refuses it (`canteen.dish_count`) rather
 *   than the admin dropping a dish.
 */
export function dishSlots(value: unknown): (number | null)[] {
  const held: readonly unknown[] = Array.isArray(value) ? value : []
  return Array.from(
    { length: Math.max(DISH_SLOTS, held.length) },
    (_, index) => {
      const one = held[index]
      return isRecordId(one) ? one : null
    }
  )
}

/**
 * The request that saves a canteen day, from the single-day form's values.
 *
 * @param data - ra-core's form values: the date, the slots and, on an edit,
 *   the rest of the record.
 * @returns the DTO's two members and nothing else: the date, or `null` for
 *   an emptied one, which the server refuses at the date, and the slots as
 *   {@link dishSlots} gives them, all three, so that the server's refusal of
 *   one slot (`dish_ids.2`) names a value that was sent and the form shows it
 *   at that slot. The server skips the empty slots and checks the rest
 *   (CAN-02).
 */
export function canteenDayRequest(
  data: Readonly<Record<string, unknown>>
): CanteenDayRequest {
  const { date, dish_ids } = data
  return {
    date: typeof date === "string" && date !== "" ? date : null,
    dish_ids: dishSlots(dish_ids),
  }
}

/**
 * Builds the canteen days' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash
 *   methods and the history methods for `canteen_days`.
 */
export function createCanteenDayHandlers(): ResourceHandlers {
  const resource = { path: CANTEEN_DAYS_PATH, parseRow: parseCanteenDay }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: canteenDayRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(CANTEEN_DAYS_PATH),
  }
}
