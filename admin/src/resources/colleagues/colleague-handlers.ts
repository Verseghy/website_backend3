/**
 * The data-provider handlers of the colleagues, „munkatársak” (parity
 * COL-01): the generic list reads of `src/data-provider/list-handlers.ts`
 * over `/api/admin/colleagues`, with the reader of one colleague.
 *
 * The server answers a colleague as the `ColleagueResponse` binding; the list
 * and the record routes let in `edit colleagues` (ADR 0007 §4). The forms,
 * the image upload and the trash come with their own slices.
 */
import type { ColleagueCategory } from "@/bindings/ColleagueCategory"
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"

/** The ra-core resource name of the colleagues, as the access map names it. */
export const COLLEAGUES_RESOURCE = "colleagues"

/** The colleagues' path below the admin API. */
export const COLLEAGUES_PATH = "/colleagues"

/**
 * What every colleague image's address starts with: the server sends it
 * root-relative, so the admin loads it from its own host (ADR 0015 §3).
 */
const COLLEAGUE_IMAGES = "/storage/colleagues_images/"

/**
 * The five categories the server sends, as the keys of an object whose
 * `satisfies` clause fails the typecheck when the binding gains or loses one.
 */
const CATEGORIES = {
  management: true,
  teachers: true,
  lecturers: true,
  administration: true,
  maintenance: true,
} as const satisfies Record<ColleagueCategory, true>

/**
 * Whether `value` is one of the categories the server sends.
 *
 * @param value - a member of an answer.
 * @returns `true` for one of the five categories of the binding.
 */
export function isColleagueCategory(
  value: unknown
): value is ColleagueCategory {
  // `Object.hasOwn`, not `in`: "toString" is no category.
  return typeof value === "string" && Object.hasOwn(CATEGORIES, value)
}

/**
 * Whether `value` is a text or `null`, as every optional text of a colleague
 * is.
 *
 * @param value - a member of an answer.
 * @returns `true` for a string or `null`.
 */
function isOptionalText(value: unknown): value is string | null {
  return value === null || typeof value === "string"
}

/**
 * Reads one colleague of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the colleague, with exactly the binding's fields, when `id` is a
 *   record id, `name` a string, `jobs`, `subjects`, `roles` and `awards` each
 *   a string or `null`, `image` an address below
 *   `/storage/colleagues_images/` or `null`, and `category` one of the five
 *   categories; otherwise `undefined`.
 */
export function parseColleague(value: unknown): ColleagueResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, jobs, subjects, roles, awards, image, category } =
    value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isOptionalText(jobs) ||
    !isOptionalText(subjects) ||
    !isOptionalText(roles) ||
    !isOptionalText(awards) ||
    (image !== null &&
      (typeof image !== "string" || !image.startsWith(COLLEAGUE_IMAGES))) ||
    !isColleagueCategory(category)
  ) {
    return undefined
  }
  return { id, name, jobs, subjects, roles, awards, image, category }
}

/**
 * Builds the colleagues' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne` and `getMany` for `colleagues`.
 */
export function createColleagueHandlers(): ResourceHandlers {
  return createListHandlers({
    path: COLLEAGUES_PATH,
    parseRow: parseColleague,
  })
}
