/**
 * The data-provider handlers of the global trash, „Lomtár” (parity NEW-05;
 * ADR 0011 §6, §8): the list of the trashed records of every type, and the
 * restore and the permanent delete of several of them at once.
 *
 * ra-core needs one id per row, and a record's id is unique only within its
 * type, so a row's `id` names both, as in `labels/12`.
 *
 * The list lets in `view logs`, and so does the restore, where the server
 * also asks each record's own permission. The permanent delete needs the
 * `admin` role.
 */
import { parseErrorEnvelope } from "@/api/error-envelope"
import type { TrashRecordRef } from "@/bindings/TrashRecordRef"
import type { TrashRecordResponse } from "@/bindings/TrashRecordResponse"
import type {
  DataProviderContext,
  ResourceHandlers,
} from "@/data-provider/data-provider"
import { isRecordId, listSearchParams } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  getPage,
  isRecord,
  requestJson,
} from "@/data-provider/list-handlers"
import { parseDeletion } from "@/data-provider/trash-handlers"
import type { TrashStepOutcome } from "@/data-provider/trash-methods"

/** The ra-core resource name of the global trash, as the access map has it. */
export const TRASH_RESOURCE = "trash"

/** The global trash's path below the admin API. */
const TRASH_PATH = "/trash"

/** A row of the global trash. */
export interface TrashRow extends Omit<TrashRecordResponse, "id"> {
  /** The row's id: the record's type and id, as in `labels/12`. */
  readonly id: string
  /** The record's own id. */
  readonly recordId: number
}

/**
 * Reads one row of the list.
 *
 * @param value - one row of the answer's `data`.
 * @returns the row, or `undefined` for another shape than the
 *   `TrashRecordResponse` binding.
 */
export function parseTrashRow(value: unknown): TrashRow | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { resource, id, label } = value
  const deleted = parseDeletion(value.deleted)
  if (
    typeof resource !== "string" ||
    !isRecordId(id) ||
    (label !== null && typeof label !== "string") ||
    deleted === undefined
  ) {
    return undefined
  }
  return { id: `${resource}/${id}`, recordId: id, resource, label, deleted }
}

/**
 * Reads what the server did with one record.
 *
 * @param value - one item of the answer's `results`.
 * @param record - the record that the request named in its place.
 * @returns the outcome, or `undefined` for another shape than the
 *   `TrashStepResult` binding, or another record.
 */
function parseOutcome(
  value: unknown,
  { resource, id }: TrashRecordRef
): TrashStepOutcome | undefined {
  if (!isRecord(value) || value.resource !== resource || value.id !== id) {
    return undefined
  }
  if (value.refusal === null) {
    return { resource, id, refusal: null }
  }
  const refusal = parseErrorEnvelope(value.refusal)
  return refusal && { resource, id, refusal }
}

/**
 * Takes one step with several records.
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param step - the step's route below {@link TRASH_PATH}.
 * @param records - the records.
 * @returns one outcome per record, in their order.
 * @throws as `requestJson` does, and {@link UnreadableAnswerError} for an
 *   answer that does not say what happened to each of the records.
 */
async function takeStep(
  context: DataProviderContext,
  step: "restore" | "purge",
  records: readonly TrashRecordRef[]
): Promise<{ data: TrashStepOutcome[] }> {
  const target = `${TRASH_PATH}/${step}`
  const { status, body } = await requestJson(context, target, undefined, {
    // The server refuses a member that the binding does not have.
    records: records.map(({ resource, id }) => ({ resource, id })),
  })
  const results: unknown = isRecord(body) ? body.results : undefined
  const data = Array.isArray(results)
    ? records.flatMap(
        (record, index) => parseOutcome(results[index], record) ?? []
      )
    : []
  if (data.length !== records.length) {
    throw new UnreadableAnswerError(`${context.apiBaseUrl}${target}`, status)
  }
  return { data }
}

/**
 * Builds the global trash's handlers.
 *
 * @returns `getList`, `restoreMany` and `purgeMany` for `trash`.
 */
export function createGlobalTrashHandlers(): ResourceHandlers {
  return {
    async getList(params, context) {
      const { data, total } = await getPage(
        { path: TRASH_PATH, parseRow: parseTrashRow },
        context,
        listSearchParams(params),
        params.signal
      )
      return { data, total }
    },
    restoreMany: ({ records }, context) =>
      takeStep(context, "restore", records),
    purgeMany: ({ records }, context) => takeStep(context, "purge", records),
  }
}
