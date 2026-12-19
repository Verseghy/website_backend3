/**
 * The handlers of a resource's tree (`./tree-methods.ts`, ADR 0018 §3.3,
 * §3.4): `getTree`, the whole tree from `GET /api/admin/<resource>/tree`,
 * and `moveInTree`, the move of one record among its siblings or to another
 * parent, `POST /api/admin/<resource>/<id>/move`. Both answer every live
 * record as `{ data, total }` with the resource's list item.
 *
 * `getTree` asks without a query: the server answers the tree whole and
 * refuses any parameter (`422 unknown_filter`, recipe 11, "Fixed lists").
 * `moveInTree` sends `{ parentId, index }`, the body that ADR 0018 §3.3
 * gives every tree's move (the menu's `MenuItemMoveRequest` binding). The
 * requests go through the provider's `request`, the read with the caller's
 * signal, so they share the in-place sign-in and the abort of every other
 * call (`./list-handlers.ts`), and every row goes through the resource's own
 * `parseRow`: an answer that is not a list of its rows rejects with
 * `UnreadableAnswerError`.
 */
import { HttpError } from "ra-core"

import { errorCodeKey } from "@/api/error-envelope"
import type { MenuItemMoveRequest } from "@/bindings/MenuItemMoveRequest"
import type { TreeRecord } from "@/components/tree/tree-model"

import type { ResourceHandlers } from "./data-provider"
import { recordId } from "./list-contract"
import {
  getPage,
  parseListPage,
  recordPath,
  requestJson,
  UnreadableAnswerError,
  validateOptions,
  type ListHandlersOptions,
} from "./list-handlers"

/** The path of a resource's tree below the resource's own path. */
export const TREE_PATH = "/tree"

/** The path of a record's move below the record's own path. */
export const MOVE_PATH = "/move"

/**
 * Builds the `getTree` and `moveInTree` handlers of one resource.
 *
 * - `getTree` asks `<path>/tree` and returns its rows.
 * - `moveInTree` posts `{ parentId, index }` to `<path>/<id>/move` and
 *   returns the rows of the tree it answers. An id that cannot name a
 *   record, the record's or its parent's, rejects with the Hungarian
 *   `not_found` message and status `404`, as `getOne` does, without a
 *   request. The move is not sent again by itself: it is a write.
 *
 * @param options - the resource's path, for example `/menu-items`, and its
 *   row reader, as `createListHandlers` takes them.
 * @returns the handlers, for `createDataProvider`'s `resources`.
 * @throws {DataProviderConfigError} when the options are invalid.
 */
export function createTreeHandlers<Row extends TreeRecord>(
  options: ListHandlersOptions<Row>
): ResourceHandlers {
  validateOptions(options)
  const tree = { ...options, path: `${options.path}${TREE_PATH}` }
  return {
    async getTree({ signal }, context) {
      const { data } = await getPage(
        tree,
        context,
        new URLSearchParams(),
        signal
      )
      return { data }
    },
    async moveInTree({ id, parentId, index }, context) {
      const target = `${recordPath(options.path, id)}${MOVE_PATH}`
      const parent = parentId === null ? null : recordId(parentId)
      if (parent === undefined) {
        throw new HttpError(errorCodeKey("not_found"), 404, null)
      }
      const body = { parentId: parent, index } satisfies MenuItemMoveRequest
      const answer = await requestJson(context, target, undefined, body)
      const page = parseListPage(answer.body, options.parseRow)
      if (page === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          answer.status
        )
      }
      return { data: page.data }
    },
  }
}
