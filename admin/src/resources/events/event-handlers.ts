/**
 * The data-provider handlers of the school calendar's events, „események”
 * (parity EVT-01 to EVT-04): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/events`, with the
 * reader of one event and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The server answers an event as the `EventResponse` binding, its start and
 * end as the Europe/Budapest wall times `YYYY-MM-DD HH:MM:SS` that it
 * converts from the stored instants (ADR 0010), so the admin shows them as
 * they come and never converts them. A save sends the `EventRequest`
 * binding, the start and the end as the wall times that the form holds, and
 * the server converts them. Every route needs `edit events` (ADR 0007 §4),
 * the delete, the restore and the list of the trash included; the permanent
 * delete needs the `admin` role (ADR 0011 §6).
 */
import type { EventRequest } from "@/bindings/EventRequest"
import type { EventResponse } from "@/bindings/EventResponse"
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
import { isHexColour } from "@/resources/hex-colour"

/** The ra-core resource name of the events, as the access map names it. */
export const EVENTS_RESOURCE = "events"

/** The events' path below the admin API. */
export const EVENTS_PATH = "/events"

/**
 * Reads one event of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the event, with exactly the binding's fields, when each has its
 *   type: `id` a record id, `title` a string, `description` a string or
 *   `null`, `color` a `#rrggbb` colour, `starts_at` and `ends_at` wall
 *   times (`isWallTime`), and `version` a text that is not empty
 *   (`isVersion`), which the admin only sends back, and `deleted`, which
 *   only the list of the trash sends, a deletion if it is there; otherwise
 *   `undefined`. The end may read earlier than the start in the repeated
 *   autumn hour, so their order is not checked: the server keeps it on the
 *   stored instants.
 */
export function parseEvent(value: unknown): EventResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    title,
    description,
    color,
    starts_at,
    ends_at,
    version,
    deleted,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    !(description === null || typeof description === "string") ||
    !isHexColour(color) ||
    !isWallTime(starts_at) ||
    !isWallTime(ends_at) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const event = { id, title, description, color, starts_at, ends_at, version }
  if (deleted === undefined) {
    return event
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...event, deleted: deletion }
}

/**
 * Reads a text input's value.
 *
 * @param value - the input's value: ra-core makes an emptied input `null`.
 * @returns the text as typed, or `""` for none.
 */
function text(value: unknown): string {
  return typeof value === "string" ? value : ""
}

/**
 * The request that saves an event, from the event form's values.
 *
 * @param data - ra-core's form values: the five fields and, on an edit, the
 *   rest of the record.
 * @returns the DTO's five members and nothing else, as typed: the server
 *   trims and checks them. An emptied title or colour is sent as `""`, which
 *   the server refuses at that field; an emptied description as `null`, which
 *   it stores as none; and the start and the end as the wall times that the
 *   date and time inputs hold, `YYYY-MM-DD HH:MM:SS`, unconverted. The form
 *   refuses an empty or unreadable time before it saves, so `""` is sent for
 *   one only by a caller without the form, and the server answers it
 *   `invalid_body`.
 */
export function eventRequest(
  data: Readonly<Record<string, unknown>>
): EventRequest {
  const { title, description, color, starts_at, ends_at } = data
  return {
    title: text(title),
    description: typeof description === "string" ? description : null,
    color: text(color),
    starts_at: text(starts_at),
    ends_at: text(ends_at),
  }
}

/**
 * Builds the events' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `deleteMany`, `restore`, `restoreMany` and `purge`, and the
 *   history methods for `events`.
 */
export function createEventHandlers(): ResourceHandlers {
  const resource = { path: EVENTS_PATH, parseRow: parseEvent }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: eventRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(EVENTS_PATH),
  }
}
