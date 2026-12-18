/**
 * The data-provider handlers of the issues of the student paper Diáktoll,
 * „Diáktoll-számok” (parity NEW-04; ADR 0019 §5): the generic list reads of
 * `src/data-provider/list-handlers.ts`, the saves of
 * `src/data-provider/write-handlers.ts`, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts` over `/api/admin/diaktoll-issues`.
 *
 * The ra-core resource is the table's name, `diaktoll_issues`, as the access
 * map names it, while the API's path keeps the hyphen (recipe 10 step 6 of
 * the project skill). The server answers an issue as the
 * `DiaktollIssueResponse` binding and takes the `DiaktollIssueRequest`
 * binding. Every route needs `edit diaktoll`, the permanent delete the
 * `admin` role (ADR 0007 §4). The PDF and the cover are files of the media
 * library, named by their paths (`library-files.ts`): the form picks them
 * with the library's picker, which needs `manage media`.
 */
import type { DiaktollIssueRequest } from "@/bindings/DiaktollIssueRequest"
import type { DiaktollIssueResponse } from "@/bindings/DiaktollIssueResponse"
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

/** The ra-core resource name of the issues, as the access map names it. */
export const DIAKTOLL_ISSUES_RESOURCE = "diaktoll_issues"

/** The issues' path below the admin API. */
export const DIAKTOLL_ISSUES_PATH = "/diaktoll-issues"

/** The root-relative prefix of the addresses of the library's files. */
const LIBRARY_SRC_PREFIX = "/storage/uploads/"

/**
 * Tells whether a member is an address of a file of the media library, or
 * `null`.
 *
 * @param value - the `pdf_src` or `cover_image_src` of an answer.
 * @returns whether it is `null` or a root-relative `/storage/uploads/...`
 *   address, the only kind that the admin's CSP lets it load (ADR 0015 §3).
 */
function isLibrarySrcOrNull(value: unknown): value is string | null {
  return (
    value === null ||
    (typeof value === "string" && value.startsWith(LIBRARY_SRC_PREFIX))
  )
}

/**
 * Reads one issue of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the issue, with exactly the binding's fields, when `id` is a
 *   record id, `title` and `pdf` strings, `date` a calendar day as the API
 *   writes it, `cover_image` a string or `null`, both addresses
 *   `/storage/uploads/...` or `null`, `published` a boolean, `version` a
 *   version (`isVersion`), and `deleted`, which only the list of the trash
 *   sends, a deletion if it is there; otherwise `undefined`. A cover's
 *   address goes with a cover: one without the other is refused.
 */
export function parseDiaktollIssue(
  value: unknown
): DiaktollIssueResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const {
    id,
    title,
    date,
    pdf,
    pdf_src,
    cover_image,
    cover_image_src,
    published,
    version,
    deleted,
  } = value
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    typeof date !== "string" ||
    parseDay(date) !== date ||
    typeof pdf !== "string" ||
    !isLibrarySrcOrNull(pdf_src) ||
    !(cover_image === null || typeof cover_image === "string") ||
    !isLibrarySrcOrNull(cover_image_src) ||
    (cover_image === null) !== (cover_image_src === null) ||
    typeof published !== "boolean" ||
    !isVersion(version)
  ) {
    return undefined
  }
  const issue: DiaktollIssueResponse = {
    id,
    title,
    date,
    pdf,
    pdf_src,
    cover_image,
    cover_image_src,
    published,
    version,
  }
  if (deleted === undefined) {
    return issue
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...issue, deleted: deletion }
}

/**
 * The request that saves an issue, from the issue form's values.
 *
 * @param data - ra-core's form values: the five fields and, on an edit, the
 *   rest of the record.
 * @returns the DTO's five members and nothing else, as typed: the server
 *   trims the title and checks every field. An emptied title or PDF is sent
 *   as `""` and an emptied date as `null`, which the server refuses at their
 *   inputs; an emptied cover is `null`, no cover. `published` is `false`
 *   unless the switch is on.
 */
export function diaktollIssueRequest(
  data: Readonly<Record<string, unknown>>
): DiaktollIssueRequest {
  const { title, date, pdf, cover_image, published } = data
  return {
    title: typeof title === "string" ? title : "",
    date: typeof date === "string" && date !== "" ? date : null,
    pdf: typeof pdf === "string" ? pdf : "",
    cover_image:
      typeof cover_image === "string" && cover_image !== ""
        ? cover_image
        : null,
    published: published === true,
  }
}

/**
 * Builds the issues' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, `delete`,
 *   `restore`, `purge` and the history methods for `diaktoll_issues`.
 */
export function createDiaktollIssueHandlers(): ResourceHandlers {
  const resource = {
    path: DIAKTOLL_ISSUES_PATH,
    parseRow: parseDiaktollIssue,
  }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: diaktollIssueRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(DIAKTOLL_ISSUES_PATH),
  }
}
