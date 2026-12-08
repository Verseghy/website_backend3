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
import type { TrashRecordRef } from "@/bindings/TrashRecordRef"
import type { TrashRecordResponse } from "@/bindings/TrashRecordResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId, listSearchParams } from "@/data-provider/list-contract"
import { getPage, isRecord } from "@/data-provider/list-handlers"
import { parseDeletion, takeBulkStep } from "@/data-provider/trash-handlers"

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
 * Names a record in a request: the server refuses a member that the binding
 * does not have.
 *
 * @param record - the record.
 * @returns its type and id only.
 */
function recordRef({ resource, id }: TrashRecordRef): TrashRecordRef {
  return { resource, id }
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
      takeBulkStep(context, `${TRASH_PATH}/restore`, records, {
        records: records.map(recordRef),
      }),
    purgeMany: ({ records }, context) =>
      takeBulkStep(context, `${TRASH_PATH}/purge`, records, {
        records: records.map(recordRef),
      }),
  }
}
