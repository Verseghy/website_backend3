/**
 * The data-provider handlers of the home page's notices, „értesítések”
 * (parity NEW-01, ADR 0019 §5): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/notices`, with the
 * reader of one notice and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The server answers a notice as the `NoticeResponse` binding and takes the
 * `NoticeRequest` binding. The end of the visibility goes both ways as the
 * Europe/Budapest wall time `YYYY-MM-DD HH:MM:SS`, as an event's start and
 * end (the `EventWallTime` binding; ADR 0010, as ADR 0097 §3 amends its "Wire
 * formats"; research: DECISIONS R62 (D279)): the server converts it to and
 * from the instant that it stores, and the admin sends the wall time that the
 * form holds, never converted. Every route needs `edit notices`
 * (ADR 0007 §4), which only the `admin` role holds in release 1, the delete,
 * the restore and the list of the trash included; the permanent delete needs
 * the `admin` role (ADR 0011 §6).
 */
import type { NoticePriority } from "@/bindings/NoticePriority"
import type { NoticeRequest } from "@/bindings/NoticeRequest"
import type { NoticeResponse } from "@/bindings/NoticeResponse"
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
import { isWallTime } from "@/i18n/dates"

/** The ra-core resource name of the notices, as the access map names it. */
export const NOTICES_RESOURCE = "notices"

/** The notices' path below the admin API. */
export const NOTICES_PATH = "/notices"

/**
 * The three priorities of a notice, the lowest first, the order in which the
 * form offers them (ADR 0019 §5: the values of the Angular enum).
 */
export const NOTICE_PRIORITIES = [
  "low",
  "medium",
  "high",
] as const satisfies readonly NoticePriority[]

/**
 * Tells whether a value is one of the priorities of the binding.
 *
 * @param value - the value of a member.
 * @returns whether it is `low`, `medium` or `high`.
 */
export function isNoticePriority(value: unknown): value is NoticePriority {
  return (NOTICE_PRIORITIES as readonly unknown[]).includes(value)
}

/**
 * Whether a value is an end of the visibility: `null` for never, or a wall
 * time in the API's form (`isWallTime`), as an event's start and end.
 *
 * @param value - the value of the member.
 * @returns `true` for `null` or such a wall time.
 */
function isVisibleUntil(value: unknown): value is string | null {
  return value === null || isWallTime(value)
}

/**
 * Reads one notice of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the notice, with exactly the binding's fields, when each has its
 *   type: `id` a record id, `message` a string, `link` a string or `null`,
 *   `priority` one of the three, `visible_until` `null` or a wall time
 *   (`isWallTime`), and `version` a text that is not empty (`isVersion`), which the
 *   admin only sends back, and `deleted`, which only the list of the trash
 *   sends, a deletion if it is there; otherwise `undefined`.
 */
export function parseNotice(value: unknown): NoticeResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, message, link, priority, visible_until, version, deleted } =
    value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof message !== "string" ||
    !(link === null || typeof link === "string") ||
    !isNoticePriority(priority) ||
    !isVisibleUntil(visible_until) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const notice = { id, message, link, priority, visible_until, version }
  if (deleted === undefined) {
    return notice
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...notice, deleted: deletion }
}

/**
 * The request that saves a notice, from the notice form's values.
 *
 * @param data - ra-core's form values: the four fields and, on an edit, the
 *   rest of the record.
 * @returns the DTO's four members and nothing else, as typed: the server
 *   trims and checks them. An emptied message (`null`) is sent as `""`,
 *   which the server refuses at its input; an emptied link as `null`, which
 *   it stores as none; a priority that is none of the three as `null`,
 *   which it refuses at the priority; and the end of the visibility as the
 *   wall time that the date and time input holds, or `null` for never: an
 *   emptied input holds `""` or `null`. The form starts a new notice with
 *   the `low` priority, its radio buttons cannot be cleared, and the input
 *   refuses a text that names no time before a save, so a `null` priority
 *   or a text that is no wall time comes only from a caller without the
 *   form, and the server refuses it.
 */
export function noticeRequest(
  data: Readonly<Record<string, unknown>>
): NoticeRequest {
  const { message, link, priority, visible_until } = data
  return {
    message: typeof message === "string" ? message : "",
    link: typeof link === "string" ? link : null,
    priority: isNoticePriority(priority) ? priority : null,
    visible_until:
      typeof visible_until === "string" && visible_until !== ""
        ? visible_until
        : null,
  }
}

/**
 * Builds the notices' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `deleteMany`, `restore`, `restoreMany` and `purge`, and the
 *   history methods for `notices`.
 */
export function createNoticeHandlers(): ResourceHandlers {
  const resource = { path: NOTICES_PATH, parseRow: parseNotice }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: noticeRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(NOTICES_PATH),
  }
}
