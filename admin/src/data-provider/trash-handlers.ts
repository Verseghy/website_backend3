/**
 * The trash handlers of an admin resource (parity NEW-05; ADR 0011 §3, §6,
 * §8; recipe 13 of the project skill): ra-core's `delete`, which moves a
 * record to the trash (`DELETE <path>/<id>`), and backend3's own `restore`
 * and `purge` (`POST <path>/<id>/restore` and `/purge`); and for the selected
 * rows of its list `trashMany` and `restoreMany` (`POST <path>/delete` and
 * `/restore`, ADR 0056). Every resource with a trash answers them the same
 * way, so a slice registers them with one call of {@link createTrashHandlers}.
 *
 * Those of one record send no body. A delete and a restore answer the record,
 * a purge `204`. They refuse as the reads of `./list-handlers.ts` do: a
 * refusal's message may have placeholders for the envelope's `params` (the
 * `409` of a restore names the record in the way), which the step's notice
 * fills (`src/resources/trash/refusal-notice.tsx`). The two that take several
 * records send their ids, and answer what became of each
 * ({@link takeBulkStep}, which the global trash uses too).
 *
 * There is no `deleteMany`: ra-core's cannot say that some records were
 * refused.
 */
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { TrashIdsRequest } from "@/bindings/TrashIdsRequest"
import type { TrashRecordRef } from "@/bindings/TrashRecordRef"
import type { TrashStepRequest } from "@/bindings/TrashStepRequest"
import { basePathProblem } from "@/api/base-path"
import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  parseErrorEnvelope,
  refusalError,
} from "@/api/error-envelope"
import { isInstant } from "@/i18n/dates"

import {
  DataProviderConfigError,
  type DataProviderContext,
  type ResourceHandlers,
} from "./data-provider"
import { parseActor } from "./history-handlers"
import {
  UnreadableAnswerError,
  isRecord,
  readJson,
  recordPath,
  requestJson,
  type ListRow,
} from "./list-handlers"
import type { TRASH_METHODS, TrashStepOutcome } from "./trash-methods"

/** Options of {@link createTrashHandlers}. */
export interface TrashHandlersOptions<Row extends ListRow> {
  /**
   * The resource's path below the admin API, for example `/labels`, as
   * `createListHandlers` takes it.
   */
  readonly path: string
  /** Reads the record of an answer, as `createListHandlers` does. */
  readonly parseRow: (value: unknown) => Row | undefined
}

/**
 * Reads the `deleted` member that a list of the trash sends with each row.
 *
 * @param value - the member.
 * @returns when the record was deleted and by whom, or `undefined` for
 *   another shape.
 */
export function parseDeletion(value: unknown): DeletionResponse | undefined {
  if (!isRecord(value) || !isInstant(value.at)) {
    return undefined
  }
  const by = parseActor(value.by)
  return by === undefined ? undefined : { at: value.at, by }
}

/**
 * Sends one trash step without a body: also the media trash's, whose items
 * are no records of a list (`src/resources/media/media-handlers.ts`).
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param method - the HTTP method.
 * @param target - the path below the API base path.
 * @returns the answer, which is not a refusal.
 * @throws {Error} with `ra.notification.http_error` on a network failure.
 * @throws {HttpError} from `refusalError` for a refused step.
 */
export async function sendTrashStep(
  context: DataProviderContext,
  method: "DELETE" | "POST",
  target: string
): Promise<Response> {
  let response: Response
  try {
    response = await context.request(target, {
      method,
      headers: { Accept: "application/json" },
    })
  } catch (error) {
    throw new Error(REFUSED_WITHOUT_ENVELOPE_KEY, { cause: error })
  }
  if (!response.ok) {
    throw refusalError(response.status, await readJson(response))
  }
  return response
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
 * Takes one step with several records, each of which the server does or
 * refuses on its own.
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param target - the step's route below the API base path.
 * @param records - the records.
 * @param body - the request's body, which names the records in their order.
 * @returns one outcome per record, in their order.
 * @throws as `requestJson` does, and {@link UnreadableAnswerError} for an
 *   answer that does not say what happened to each of the records.
 */
export async function takeBulkStep(
  context: DataProviderContext,
  target: string,
  records: readonly TrashRecordRef[],
  body: TrashStepRequest | TrashIdsRequest
): Promise<{ data: TrashStepOutcome[] }> {
  const answer = await requestJson(context, target, undefined, body)
  const results: unknown = isRecord(answer.body)
    ? answer.body.results
    : undefined
  const data = Array.isArray(results)
    ? records.flatMap(
        (record, index) => parseOutcome(results[index], record) ?? []
      )
    : []
  if (data.length !== records.length) {
    throw new UnreadableAnswerError(
      `${context.apiBaseUrl}${target}`,
      answer.status
    )
  }
  return { data }
}

/**
 * Builds the `delete`, `restore`, `purge`, `trashMany` and `restoreMany`
 * handlers of one resource.
 *
 * An id that cannot name a record rejects with the Hungarian `not_found`
 * message and status `404`, without a request.
 *
 * @param options - see {@link TrashHandlersOptions}.
 * @returns the five handlers, to be spread beside the resource's list
 *   handlers.
 * @throws {DataProviderConfigError} when `path` is not a root-relative path.
 */
export function createTrashHandlers<Row extends ListRow>({
  path,
  parseRow,
}: TrashHandlersOptions<Row>): Required<
  Pick<
    ResourceHandlers,
    "delete" | (typeof TRASH_METHODS)[number] | "trashMany" | "restoreMany"
  >
> {
  const problem = basePathProblem("path", path)
  if (problem !== undefined) {
    throw new DataProviderConfigError(problem)
  }

  /**
   * Reads the record that a delete or a restore answers.
   *
   * @param response - the answer.
   * @param context - the provider's context, for the error's URL.
   * @param target - the path that was asked.
   * @returns the record.
   * @throws {UnreadableAnswerError} for an answer that is not a record.
   */
  const readRecord = async (
    response: Response,
    context: DataProviderContext,
    target: string
  ): Promise<Row> => {
    const record = parseRow(await readJson(response))
    if (record === undefined) {
      throw new UnreadableAnswerError(
        `${context.apiBaseUrl}${target}`,
        response.status
      )
    }
    return record
  }

  return {
    async delete({ id }, context) {
      const target = recordPath(path, id)
      const response = await sendTrashStep(context, "DELETE", target)
      return { data: await readRecord(response, context, target) }
    },

    async restore({ id }, context) {
      const target = `${recordPath(path, id)}/restore`
      const response = await sendTrashStep(context, "POST", target)
      return { data: await readRecord(response, context, target) }
    },

    async purge({ id }, context) {
      await sendTrashStep(context, "POST", `${recordPath(path, id)}/purge`)
      return { data: { id } }
    },

    trashMany: ({ records }, context) =>
      takeBulkStep(context, `${path}/delete`, records, {
        ids: records.map(({ id }) => id),
      }),

    restoreMany: ({ records }, context) =>
      takeBulkStep(context, `${path}/restore`, records, {
        ids: records.map(({ id }) => id),
      }),
  }
}
