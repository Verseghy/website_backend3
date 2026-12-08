/**
 * The data-provider handlers of the labels, „címkék” (parity LBL-01,
 * LBL-02): the generic list reads of `src/data-provider/list-handlers.ts`
 * and saves of `src/data-provider/write-handlers.ts` over
 * `/api/admin/labels`, with the reader of one label and the writer of its
 * request, and the history of `src/data-provider/history-handlers.ts`.
 *
 * The server answers a label as the `LabelResponse` binding; the list and
 * the record routes let in `edit labels`, and `edit posts` for the post
 * form's label picker (ADR 0007 §4). A save sends the `LabelRequest`
 * binding and needs `edit labels`, as the history does.
 */
import type { LabelRequest } from "@/bindings/LabelRequest"
import type { LabelResponse } from "@/bindings/LabelResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"
import { isHexColour } from "@/resources/hex-colour"

/** The ra-core resource name of the labels, as the access map names it. */
export const LABELS_RESOURCE = "labels"

/** The labels' path below the admin API. */
export const LABELS_PATH = "/labels"

/**
 * Reads one label of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the label, with exactly the binding's three fields, when `id` is
 *   a record id, `name` a string and `color` a `#rrggbb` colour; otherwise
 *   `undefined`.
 */
export function parseLabel(value: unknown): LabelResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, color } = value as Record<string, unknown>
  if (!isRecordId(id) || typeof name !== "string" || !isHexColour(color)) {
    return undefined
  }
  return { id, name, color }
}

/**
 * The request that saves a label, from the label form's values.
 *
 * @param data - ra-core's form values: the two fields and, on an edit, the
 *   rest of the record.
 * @returns the DTO's two members and nothing else, as typed: the server
 *   trims and checks them. An emptied field (`null`) is sent as `""`,
 *   which the server refuses at that field.
 */
export function labelRequest(
  data: Readonly<Record<string, unknown>>
): LabelRequest {
  const { name, color } = data
  return {
    name: typeof name === "string" ? name : "",
    color: typeof color === "string" ? color : "",
  }
}

/**
 * Builds the labels' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update` and the
 *   history methods for `labels`.
 */
export function createLabelHandlers(): ResourceHandlers {
  const resource = { path: LABELS_PATH, parseRow: parseLabel }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: labelRequest }),
    ...createHistoryHandlers(LABELS_PATH),
  }
}
