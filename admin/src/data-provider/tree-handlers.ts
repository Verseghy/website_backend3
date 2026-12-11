/**
 * The handler of `getTree` (`./tree-methods.ts`, ADR 0018 §3.4): a
 * resource's whole tree from `GET /api/admin/<resource>/tree`, which answers
 * every live record as `{ data, total }` with the resource's list item.
 *
 * It asks without a query: the server answers the tree whole and refuses
 * any parameter (`422 unknown_filter`, recipe 11, "Fixed lists"). The
 * request goes through the provider's `request` with the caller's signal,
 * so it shares the in-place sign-in and the abort of every other read
 * (`./list-handlers.ts`), and every row goes through the resource's own
 * `parseRow`: an answer that is not a list of its rows rejects with
 * `UnreadableAnswerError`.
 */
import type { TreeRecord } from "@/components/tree/tree-model"

import type { ResourceHandlers } from "./data-provider"
import {
  getPage,
  validateOptions,
  type ListHandlersOptions,
} from "./list-handlers"

/** The path of a resource's tree below the resource's own path. */
export const TREE_PATH = "/tree"

/**
 * Builds the `getTree` handler of one resource.
 *
 * @param options - the resource's path, for example `/menu-items`, and its
 *   row reader, as `createListHandlers` takes them.
 * @returns the handler, for `createDataProvider`'s `resources`.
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
  }
}
