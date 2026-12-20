/**
 * The data-provider handlers of the canteen's dishes, „ételek” (parity
 * DSH-01, DSH-02, DSH-04): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/dishes`, with the
 * reader of one dish and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The server answers a dish as the `DishResponse` binding and takes the
 * `DishRequest` binding. Every route needs `edit canteens` (ADR 0007 §4),
 * the delete, the restore, the list of the trash and the history included;
 * the permanent delete needs the `admin` role (ADR 0011 §6). Names are not
 * unique (DSH-03): no save of the „Ételek” form is refused for a name that
 * another dish has. The
 * server refuses to move a dish to the trash while a live canteen day uses
 * it, and to delete it for good while any day does (DSH-04), with a message
 * that gives the number of the days and names the latest by their dates
 * (`errors.dish.*` in `src/i18n/hu.ts`).
 *
 * The dish picker of a canteen day's slots (parity CAN-03, DSH-03; ADR 0018
 * §4.3) has two methods of its own (`src/data-provider/dish-picker-methods.ts`):
 * `getDishPicker`, which reads what it offers for a term in a slot of a
 * course (`GET /api/admin/dishes/picker`, the `DishPickerResponse` binding),
 * and `createDishInPicker`, its inline create, „Új étel: <név>”
 * (`POST /api/admin/dishes/picker`), which the server refuses with `409
 * dish.name_taken` when a live dish of the course has the name without
 * regard to case and accents; {@link takenDish} reads that dish from the
 * rejection. Only that create refuses a name: the „Ételek” form keeps
 * duplicates (DSH-03).
 */
import { HttpError } from "ra-core"

import { parseErrorEnvelope } from "@/api/error-envelope"
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerGroup } from "@/bindings/DishPickerGroup"
import type { DishPickerOption } from "@/bindings/DishPickerOption"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishRequest } from "@/bindings/DishRequest"
import type { DishResponse } from "@/bindings/DishResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  isCount,
  isRecord,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"
import { parseDay } from "@/i18n/dates"

/** The ra-core resource name of the dishes, as the access map names it. */
export const DISHES_RESOURCE = "dishes"

/** The dishes' path below the admin API. */
export const DISHES_PATH = "/dishes"

/**
 * The three courses of a dish, in the order of a meal, which is the order
 * the form offers them and the order of their codes on the server.
 */
export const DISH_COURSES = [
  "soup",
  "main_dish",
  "dessert",
] as const satisfies readonly DishCourse[]

/**
 * Tells whether a value is one of the courses of the binding.
 *
 * @param value - the value of a member.
 * @returns whether it is `soup`, `main_dish` or `dessert`.
 */
export function isDishCourse(value: unknown): value is DishCourse {
  return (DISH_COURSES as readonly unknown[]).includes(value)
}

/**
 * Reads one dish of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the dish, with exactly the binding's fields, when `id` is a
 *   record id, `name` a string, `course` one of the three courses,
 *   `version` a version (`isVersion`) and `deleted`, which only the list of
 *   the trash sends, a deletion if it is there; otherwise `undefined`.
 */
export function parseDish(value: unknown): DishResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, course, version, deleted } = value as Record<
    string,
    unknown
  >
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isDishCourse(course) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const dish = { id, name, course, version }
  if (deleted === undefined) {
    return dish
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...dish, deleted: deletion }
}

/**
 * The request that saves a dish, from the dish form's values.
 *
 * @param data - ra-core's form values: the two fields and, on an edit, the
 *   rest of the record.
 * @returns the DTO's two members and nothing else, as typed: the server
 *   trims and checks them. An emptied name (`null`) is sent as `""`, and a
 *   course that is none of the three as `null`, which the server refuses at
 *   their inputs. The form starts a new dish as a soup and its radio buttons
 *   cannot be cleared, so it always has a course to send.
 */
export function dishRequest(
  data: Readonly<Record<string, unknown>>
): DishRequest {
  const { name, course } = data
  return {
    name: typeof name === "string" ? name : "",
    course: isDishCourse(course) ? course : null,
  }
}

/** The dish picker's path below the admin API (ADR 0018 §4.3). */
export const DISH_PICKER_PATH = `${DISHES_PATH}/picker`

/**
 * The path and query of the picker's type-ahead.
 *
 * @param term - the search term as typed; the server trims it, and an empty
 *   one filters nothing.
 * @param course - the course of the slot.
 * @returns `/dishes/picker?q=<term>&course=<course>`, encoded as a form.
 */
export function dishPickerTarget(term: string, course: DishCourse): string {
  const query = new URLSearchParams({ q: term, course })
  return `${DISH_PICKER_PATH}?${query.toString()}`
}

/**
 * Reads one dish that the picker offers.
 *
 * @param value - one member of a group's `dishes`.
 * @returns the dish when `id` is a record id, `name` a string, `days` a
 *   count, `last_used` a calendar day `YYYY-MM-DD` or `null` and `exact` a
 *   boolean; otherwise `undefined`.
 */
function parsePickerOption(value: unknown): DishPickerOption | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, name, days, last_used, exact } = value
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isCount(days) ||
    !(
      last_used === null ||
      (typeof last_used === "string" && parseDay(last_used) === last_used)
    ) ||
    typeof exact !== "boolean"
  ) {
    return undefined
  }
  return { id, name, days, last_used, exact }
}

/**
 * Reads one course of the picker's answer.
 *
 * @param value - one member of the answer's `groups`.
 * @returns the group when `course` is one of the three and every member of
 *   `dishes` is a dish ({@link parsePickerOption}); otherwise `undefined`.
 */
function parsePickerGroup(value: unknown): DishPickerGroup | undefined {
  if (!isRecord(value) || !isDishCourse(value.course)) {
    return undefined
  }
  if (!Array.isArray(value.dishes)) {
    return undefined
  }
  const dishes = value.dishes.map(parsePickerOption)
  return dishes.every((dish) => dish !== undefined)
    ? { course: value.course, dishes }
    : undefined
}

/**
 * Reads the picker's answer.
 *
 * @param body - the parsed JSON body.
 * @returns the answer when `groups` is an array of groups
 *   ({@link parsePickerGroup}), each course at most once; otherwise
 *   `undefined`.
 */
export function parseDishPicker(body: unknown): DishPickerResponse | undefined {
  if (!isRecord(body) || !Array.isArray(body.groups)) {
    return undefined
  }
  const groups = body.groups.map(parsePickerGroup)
  if (!groups.every((group) => group !== undefined)) {
    return undefined
  }
  const courses = new Set(groups.map(({ course }) => course))
  return courses.size === groups.length ? { groups } : undefined
}

/** The live dish that refused an inline create, which the picker offers. */
export interface TakenDish {
  /** Its id. */
  readonly id: number
  /** Its name as stored; its case and accents may differ from the typed. */
  readonly name: string
  /**
   * Its course: the course that the refused create was for, since the server
   * refuses only a name that a live dish of that course has.
   */
  readonly course: DishCourse
}

/**
 * The dish that refused an inline create of the picker
 * (`409 dish.name_taken`, ADR 0018 §4.3).
 *
 * @param error - the rejection of `createDishInPicker`.
 * @param course - the course that the refused create asked for. The envelope
 *   does not name it, and the slot's course may have changed while the create
 *   ran (the chosen dish's record can arrive meanwhile), so the caller passes
 *   the create's own course and not the slot's current one.
 * @returns the `id` and the `name` of the envelope's `params` with `course`,
 *   or `undefined` for any other rejection, or one whose params are not
 *   those.
 */
export function takenDish(
  error: unknown,
  course: DishCourse
): TakenDish | undefined {
  if (!(error instanceof HttpError) || error.status !== 409) {
    return undefined
  }
  const envelope = parseErrorEnvelope(error.body)
  if (envelope?.error !== "dish.name_taken") {
    return undefined
  }
  const { id, name } = envelope.params
  return isRecordId(id) && typeof name === "string"
    ? { id, name, course }
    : undefined
}

/**
 * Builds the dishes' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `deleteMany`, `restore`, `restoreMany` and `purge`, the
 *   history methods, and the dish picker's `getDishPicker` and
 *   `createDishInPicker` for `dishes`.
 */
export function createDishHandlers(): ResourceHandlers {
  const resource = { path: DISHES_PATH, parseRow: parseDish }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: dishRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(DISHES_PATH),
    async getDishPicker({ term, course, signal }, context) {
      const target = dishPickerTarget(term, course)
      const { status, body } = await requestJson(context, target, signal)
      const data = parseDishPicker(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async createDishInPicker({ name, course }, context) {
      // A create, so it states no version (ADR 0064); the server answers the
      // new dish as the record route does, or `409 dish.name_taken`, which
      // `requestJson` rejects with its envelope (`takenDish` reads it).
      const payload: DishRequest = { name, course }
      const { status, body } = await requestJson(
        context,
        DISH_PICKER_PATH,
        undefined,
        payload
      )
      const data = parseDish(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${DISH_PICKER_PATH}`,
          status
        )
      }
      return { data }
    },
  }
}
