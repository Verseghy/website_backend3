/**
 * The data-provider handlers of the labels, „címkék” (parity LBL-01,
 * LBL-02): the generic list reads of `src/data-provider/list-handlers.ts`
 * and saves of `src/data-provider/write-handlers.ts` over
 * `/api/admin/labels`, with the reader of one label and the writer of its
 * request, the trash of `src/data-provider/trash-handlers.ts`, the
 * history of `src/data-provider/history-handlers.ts`, and how many live posts
 * use a label, or at least one of several, which the question of a delete
 * shows (`getLabelUsage`, `getLabelUsageOfMany`, parity LBL-04).
 *
 * The server answers a label as the `LabelResponse` binding; the list and
 * the record routes let in `edit labels`, and `edit posts` for the post
 * form's label picker (ADR 0007 §4), which may not list the trash. A save
 * sends the `LabelRequest` binding and needs `edit labels`, as the delete,
 * the restore, the history and the number of live posts do. The permanent
 * delete needs the `admin` role.
 */
import type { Identifier } from "ra-core"

import type { LabelRequest } from "@/bindings/LabelRequest"
import type { LabelResponse } from "@/bindings/LabelResponse"
import type { LabelUsageResponse } from "@/bindings/LabelUsageResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import {
  ID_FILTER_PARAM,
  MAX_FILTER_IDS,
  isRecordId,
  recordId,
} from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  isCount,
  isRecord,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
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
 * @returns the label, with exactly the binding's fields, when `id` is a
 *   record id, `name` a string, `color` a `#rrggbb` colour, `version` a
 *   version (`isVersion`), and `deleted`, which only the list of the trash sends, a deletion if it is
 *   there; otherwise `undefined`.
 */
export function parseLabel(value: unknown): LabelResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, color, version, deleted } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isHexColour(color) ||
    !isVersion(version)
  ) {
    return undefined
  }
  if (deleted === undefined) {
    return { id, name, color, version }
  }
  const deletion = parseDeletion(deleted)
  return deletion && { id, name, color, version, deleted: deletion }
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
 * Reads how many live posts use a label, or at least one of several.
 *
 * @param value - the body of either usage route.
 * @returns the binding's one field when `live_posts` is a whole number, zero
 *   or more, that JavaScript holds exactly (`isCount`); otherwise
 *   `undefined`.
 */
export function parseLabelUsage(
  value: unknown
): LabelUsageResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { live_posts } = value
  return isCount(live_posts) ? { live_posts } : undefined
}

/**
 * The query of the usage of several labels: `id` once per label, as the
 * list's `getMany` sends ids, each once and in ascending order, so that one
 * selection always asks the same address.
 *
 * @param ids - ra-core's ids of the labels. An id that cannot name a label
 *   names none, so it is left out, as `getMany` leaves it out.
 * @returns the query, without its `?`, or `undefined` when no id is left.
 * @throws {RangeError} for more than {@link MAX_FILTER_IDS} labels, which no
 *   page of the list selects (ADR 0056 §1) and the server refuses: the posts
 *   of a larger set cannot be counted once each by adding up its parts.
 */
export function labelUsageQuery(
  ids: readonly Identifier[]
): string | undefined {
  const labels = [
    ...new Set(
      ids.map((id) => recordId(id)).filter((id): id is number => isRecordId(id))
    ),
  ].sort((first, second) => first - second)
  if (labels.length > MAX_FILTER_IDS) {
    throw new RangeError(
      `The usage of at most ${String(MAX_FILTER_IDS)} labels is read at once, as many as one page of the list selects; ${String(labels.length)} were given.`
    )
  }
  if (labels.length === 0) {
    return undefined
  }
  const search = new URLSearchParams()
  for (const id of labels) {
    search.append(ID_FILTER_PARAM, String(id))
  }
  return search.toString()
}

/**
 * Builds the labels' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, `delete`,
 *   `restore`, `purge`, the history methods, `getLabelUsage` and
 *   `getLabelUsageOfMany` for `labels`.
 */
export function createLabelHandlers(): ResourceHandlers {
  const resource = { path: LABELS_PATH, parseRow: parseLabel }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: labelRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(LABELS_PATH),
    async getLabelUsage({ id, signal }, context) {
      const target = `${recordPath(LABELS_PATH, id)}/usage`
      const { status, body } = await requestJson(context, target, signal)
      const data = parseLabelUsage(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async getLabelUsageOfMany({ ids, signal }, context) {
      const query = labelUsageQuery(ids)
      // No label, so no post carries one: the server would answer 0.
      if (query === undefined) {
        return { data: { live_posts: 0 } }
      }
      const target = `${LABELS_PATH}/usage?${query}`
      const { status, body } = await requestJson(context, target, signal)
      const data = parseLabelUsage(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
  }
}
