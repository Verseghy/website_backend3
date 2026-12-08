/**
 * The trash handlers of an admin resource (parity NEW-05; ADR 0011 §3, §6,
 * §8; recipe 13 of the project skill): ra-core's `delete`, which moves a
 * record to the trash (`DELETE <path>/<id>`), and backend3's own `restore`
 * and `purge` (`POST <path>/<id>/restore` and `/purge`). Every resource with
 * a trash answers them the same way, so a slice registers them with one call
 * of {@link createTrashHandlers}.
 *
 * None sends a body. A delete and a restore answer the record, a purge
 * `204`. They refuse as the reads of `./list-handlers.ts` do: a refusal's
 * message may have placeholders for the envelope's `params` (the `409` of a
 * restore names the record in the way), which `useNotifyRejection` fills.
 *
 * There is no `deleteMany`: only the global trash selects rows.
 */
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import { basePathProblem } from "@/api/base-path"
import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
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
  type ListRow,
} from "./list-handlers"
import type { TRASH_METHODS } from "./trash-methods"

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
 * Sends one trash step.
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param method - the HTTP method.
 * @param target - the path below the API base path.
 * @returns the answer, which is not a refusal.
 * @throws {Error} with `ra.notification.http_error` on a network failure.
 * @throws {HttpError} from `refusalError` for a refused step.
 */
async function send(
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
 * Builds the `delete`, `restore` and `purge` handlers of one resource.
 *
 * An id that cannot name a record rejects with the Hungarian `not_found`
 * message and status `404`, without a request.
 *
 * @param options - see {@link TrashHandlersOptions}.
 * @returns the three handlers, to be spread beside the resource's list
 *   handlers.
 * @throws {DataProviderConfigError} when `path` is not a root-relative path.
 */
export function createTrashHandlers<Row extends ListRow>({
  path,
  parseRow,
}: TrashHandlersOptions<Row>): Required<
  Pick<ResourceHandlers, "delete" | (typeof TRASH_METHODS)[number]>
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
      const response = await send(context, "DELETE", target)
      return { data: await readRecord(response, context, target) }
    },

    async restore({ id }, context) {
      const target = `${recordPath(path, id)}/restore`
      const response = await send(context, "POST", target)
      return { data: await readRecord(response, context, target) }
    },

    async purge({ id }, context) {
      await send(context, "POST", `${recordPath(path, id)}/purge`)
      return { data: { id } }
    },
  }
}
