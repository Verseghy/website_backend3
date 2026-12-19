/**
 * The data-provider handlers of the colleagues, „munkatársak” (parity
 * COL-01 to COL-05): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/colleagues`, with
 * the reader of one colleague and the writers of its requests, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The server answers a colleague as the `ColleagueResponse` binding. A create
 * sends the `ColleagueRequest` binding, and then uploads a chosen image to
 * `/api/admin/colleagues/{id}/image`, as an author's (`imageField`); an
 * update sends the `ColleagueEditRequest` after the upload. Every route lets
 * in `edit colleagues` (ADR 0007 §4), the delete, the restore and the list of
 * the trash included; the permanent delete needs the `admin` role, and only
 * it removes the files of the colleague's images (ADR 0011 §6, parity
 * COL-05).
 */
import type { ColleagueCategory } from "@/bindings/ColleagueCategory"
import type { ColleagueEditRequest } from "@/bindings/ColleagueEditRequest"
import type { ColleagueRequest } from "@/bindings/ColleagueRequest"
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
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

/** The ra-core resource name of the colleagues, as the access map names it. */
export const COLLEAGUES_RESOURCE = "colleagues"

/** The colleagues' path below the admin API. */
export const COLLEAGUES_PATH = "/colleagues"

/**
 * The categories in the order of the public page's headings, the order that
 * the form offers them in.
 */
export const COLLEAGUE_CATEGORIES: readonly ColleagueCategory[] = [
  "management",
  "teachers",
  "lecturers",
  "administration",
  "maintenance",
]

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
 *   `/storage/colleagues_images/` or `null`, `category` one of the five
 *   categories, `version` a version (`isVersion`), and `deleted`, which only
 *   the list of the trash sends, a deletion if it is there; otherwise
 *   `undefined`.
 */
export function parseColleague(value: unknown): ColleagueResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    name,
    jobs,
    subjects,
    roles,
    awards,
    image,
    category,
    version,
    deleted,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isOptionalText(jobs) ||
    !isOptionalText(subjects) ||
    !isOptionalText(roles) ||
    !isOptionalText(awards) ||
    (image !== null &&
      (typeof image !== "string" || !image.startsWith(COLLEAGUE_IMAGES))) ||
    !isColleagueCategory(category) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const colleague = {
    id,
    name,
    jobs,
    subjects,
    roles,
    awards,
    image,
    category,
    version,
  }
  if (deleted === undefined) {
    return colleague
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...colleague, deleted: deletion }
}

/**
 * The text of an optional input, as the request sends it.
 *
 * @param value - the input's value in ra-core's form values.
 * @returns the text, or `null` for an emptied input (ra-core's `null`) or
 *   anything that is no text; the server stores an empty text as none too.
 */
function optionalText(value: unknown): string | null {
  return typeof value === "string" ? value : null
}

/**
 * The request that creates a colleague, from the form's values, and the
 * fields of an update.
 *
 * @param data - ra-core's form values: the six fields and, on an edit, the
 *   rest of the record, its image and version among them.
 * @returns the `ColleagueRequest` binding's six members and nothing else: an
 *   emptied name is sent as `""` and a category that is not chosen as
 *   `null`, which the server refuses at their inputs, and an emptied free
 *   text as `null`. The server trims the texts and keeps their inner line
 *   breaks, so the awards stay one per line. A create has no image: it is
 *   uploaded once the colleague exists.
 */
export function colleagueRequest(
  data: Readonly<Record<string, unknown>>
): ColleagueRequest {
  const { name, jobs, subjects, roles, category, awards } = data
  return {
    name: typeof name === "string" ? name : "",
    jobs: optionalText(jobs),
    subjects: optionalText(subjects),
    roles: optionalText(roles),
    category: isColleagueCategory(category) ? category : null,
    awards: optionalText(awards),
  }
}

/**
 * The request that updates a colleague, from the form's values.
 *
 * @param data - ra-core's form values: the fields and the rest of the record,
 *   whose `id` the server would refuse (SHR-10). A newly chosen image is
 *   uploaded first, so `image` is its address by now.
 * @returns the members of {@link colleagueRequest}, and the address of the
 *   image to keep or to bring back, or `null` to clear it. The server
 *   refuses any other address, and always wants the member, so that an older
 *   tab cannot clear the image by leaving it out.
 */
export function colleagueEditRequest(
  data: Readonly<Record<string, unknown>>
): ColleagueEditRequest {
  const { image } = data
  return {
    ...colleagueRequest(data),
    image: typeof image === "string" ? image : null,
  }
}

/**
 * Builds the colleagues' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `restore`, `purge`, `trashMany` and `restoreMany`, and the
 *   history methods for `colleagues`. A save with a newly chosen image
 *   uploads it first (`imageField`).
 */
export function createColleagueHandlers(): ResourceHandlers {
  const resource = { path: COLLEAGUES_PATH, parseRow: parseColleague }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({
      ...resource,
      toRequest: colleagueRequest,
      toUpdateRequest: colleagueEditRequest,
      imageField: "image",
    }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(COLLEAGUES_PATH),
  }
}
