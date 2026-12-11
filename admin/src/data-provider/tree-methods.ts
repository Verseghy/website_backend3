/**
 * The data provider's method for a whole tree (ADR 0018 §3.4): its name and
 * types. A tree screen needs every record at once, nested by `parent_id`,
 * which ra-core's paged `getList` does not give, so the method is
 * backend3's own; the menu's tree is `GET /api/admin/menu-items/tree`. It is
 * apart from its handler (`./tree-handlers.ts`) because `./data-provider.ts`,
 * which a handler's module needs, lists it.
 */
import type { TreeRecord } from "@/components/tree/tree-model"

/** The names of the methods. */
export const TREE_METHODS = ["getTree"] as const

/** What {@link TreeMethods.getTree} takes. */
export interface TreeParams {
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every read of the provider does. */
export interface TreeMethods {
  /**
   * Every live record of the resource, flat, in the server's order: the
   * tree component nests them. Writes nothing.
   */
  getTree: <Row extends TreeRecord = TreeRecord>(
    resource: string,
    params: TreeParams
  ) => Promise<{ data: Row[] }>
}
