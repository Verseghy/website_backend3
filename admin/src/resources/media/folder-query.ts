/**
 * The `getList` parameters of one media library folder.
 *
 * Why shared: react-query caches a list under its parameters, so the table
 * and the folder tree, which both read the current folder, send one request
 * between them only when both ask with the same ones.
 */
import { DEFAULT_PER_PAGE } from "@/data-provider/list-contract"

/** The order that both name; the handler sorts, whatever it says. */
export const FOLDER_SORT = { field: "name", order: "ASC" } as const

/**
 * The parameters that read the folder `path`.
 *
 * @param path - the folder's path, such as `uploads/posts`.
 * @returns the parameters for `useGetList`, as a `ResourceList` with
 *   {@link FOLDER_SORT} and the filter `{ path }` asks.
 */
export function folderQuery(path: string) {
  return {
    pagination: { page: 1, perPage: DEFAULT_PER_PAGE },
    sort: FOLDER_SORT,
    filter: { path },
  }
}
