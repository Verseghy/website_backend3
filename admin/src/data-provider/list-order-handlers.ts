/**
 * The handler of a list's hand-set order (`./list-order-methods.ts`, ADR
 * 0082): `moveInList`, the move of one record to an index of the list,
 * `POST /api/admin/<resource>/<id>/move` with `{ index }`, which answers the
 * moved record.
 *
 * The request goes through the provider's `request`, so it shares the
 * in-place sign-in of every other call (`./list-handlers.ts`), and the
 * answer goes through the resource's own `parseRow`: one that is not a
 * record of its binding, or another record than the moved one, rejects with
 * `UnreadableAnswerError`. The move is
 * not sent again by itself: it is a write.
 */
import type { RaRecord } from "ra-core"

import type { ResourceHandlers } from "./data-provider"
import { recordId } from "./list-contract"
import {
  recordPath,
  requestJson,
  UnreadableAnswerError,
  validateOptions,
  type ListHandlersOptions,
} from "./list-handlers"
import { MOVE_PATH } from "./tree-handlers"

/**
 * Builds the `moveInList` handler of one resource: it posts `{ index }` to
 * `<path>/<id>/move` and returns the record that the server answers. An id
 * that cannot name a record rejects with the Hungarian `not_found` message
 * and status `404`, as `getOne` does, without a request.
 *
 * @param options - the resource's path, for example `/banners`, and its row
 *   reader, as `createListHandlers` takes them.
 * @returns the handler, for `createDataProvider`'s `resources`.
 * @throws {DataProviderConfigError} when the options are invalid.
 */
export function createListOrderHandlers<Row extends RaRecord>(
  options: ListHandlersOptions<Row>
): ResourceHandlers {
  validateOptions(options)
  return {
    async moveInList({ id, index }, context) {
      const target = `${recordPath(options.path, id)}${MOVE_PATH}`
      const answer = await requestJson(context, target, undefined, { index })
      const data = options.parseRow(answer.body)
      // Another record than the one moved would be a defect on one side.
      if (data === undefined || data.id !== recordId(id)) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          answer.status
        )
      }
      return { data }
    },
  }
}
