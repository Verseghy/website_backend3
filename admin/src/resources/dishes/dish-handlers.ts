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
 * unique (DSH-03): no save is refused for a name that another dish has. The
 * server refuses to move a dish to the trash while a live canteen day uses
 * it, and to delete it for good while any day does (DSH-04), with a message
 * that gives the number of the days and names the latest by their dates
 * (`errors.dish.*` in `src/i18n/hu.ts`). The dish picker of the canteen days
 * comes with its own slice.
 */
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishRequest } from "@/bindings/DishRequest"
import type { DishResponse } from "@/bindings/DishResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"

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

/**
 * Builds the dishes' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `deleteMany`, `restore`, `restoreMany` and `purge`, and the
 *   history methods for `dishes`.
 */
export function createDishHandlers(): ResourceHandlers {
  const resource = { path: DISHES_PATH, parseRow: parseDish }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: dishRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(DISHES_PATH),
  }
}
