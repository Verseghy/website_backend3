/**
 * The data-provider handlers of the school calendar's events, „események”
 * (parity EVT-01, EVT-03): the generic list reads of
 * `src/data-provider/list-handlers.ts` over `/api/admin/events`, with the
 * reader of one event.
 *
 * The server answers an event as the `EventResponse` binding, its start and
 * end as the Europe/Budapest wall times `YYYY-MM-DD HH:MM:SS` that it
 * converts from the stored instants (ADR 0010), so the admin shows them as
 * they come and never converts them. Both routes need `edit events`
 * (ADR 0007 §4). The forms, the trash and the history come with their own
 * slices, and add their handlers here.
 */
import type { EventResponse } from "@/bindings/EventResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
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
 *   `null`, `color` a `#rrggbb` colour, and `starts_at` and `ends_at` wall
 *   times (`isWallTime`); otherwise `undefined`. The end may read earlier
 *   than the start in the repeated autumn hour, so their order is not
 *   checked: the server keeps it on the stored instants.
 */
export function parseEvent(value: unknown): EventResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, title, description, color, starts_at, ends_at } = value as Record<
    string,
    unknown
  >
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    !(description === null || typeof description === "string") ||
    !isHexColour(color) ||
    !isWallTime(starts_at) ||
    !isWallTime(ends_at)
  ) {
    return undefined
  }
  return { id, title, description, color, starts_at, ends_at }
}

/**
 * Builds the events' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne` and `getMany` for `events`.
 */
export function createEventHandlers(): ResourceHandlers {
  return createListHandlers({ path: EVENTS_PATH, parseRow: parseEvent })
}
