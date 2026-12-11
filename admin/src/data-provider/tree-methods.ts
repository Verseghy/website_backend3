/**
 * The data provider's methods for a whole tree (ADR 0018 §3.3, §3.4): their
 * names and types. A tree screen needs every record at once, nested by
 * `parent_id`, which ra-core's paged `getList` does not give, and it moves a
 * record among its siblings, which no ra-core method does, so the methods
 * are backend3's own; the menu's are `GET /api/admin/menu-items/tree` and
 * `POST /api/admin/menu-items/{id}/move`. They are apart from their handler
 * (`./tree-handlers.ts`) because `./data-provider.ts`, which a handler's
 * module needs, lists them.
 */
import type { Identifier } from "ra-core"

import type { TreeRecord } from "@/components/tree/tree-model"

/** The names of the methods. */
export const TREE_METHODS = ["getTree", "moveInTree"] as const

/** What {@link TreeMethods.getTree} takes. */
export interface TreeParams {
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link TreeMethods.moveInTree} takes: the move of ADR 0018 §3.3. */
export interface TreeMoveParams {
  /** The record to move. */
  readonly id: Identifier
  /**
   * The record's parent, `null` on the top level. So far a move keeps the
   * parent: the server refuses another one
   * (`422 menu.parent_change_unsupported` for the menu).
   */
  readonly parentId: Identifier | null
  /**
   * Where the record goes among its siblings once it is taken out of their
   * list, from 0; the server clamps it to the list.
   */
  readonly index: number
}

/** The methods; they reject as every call of the provider does. */
export interface TreeMethods {
  /**
   * Every live record of the resource, flat, in the server's order: the
   * tree component nests them. Writes nothing.
   */
  getTree: <Row extends TreeRecord = TreeRecord>(
    resource: string,
    params: TreeParams
  ) => Promise<{ data: Row[] }>
  /**
   * Moves a record among its siblings, which the server renumbers, and
   * answers every live record as {@link TreeMethods.getTree} does, read in
   * the move's transaction: the tree that the screen shows next. A record
   * that is missing or in the trash is `404 not_found`.
   */
  moveInTree: <Row extends TreeRecord = TreeRecord>(
    resource: string,
    params: TreeMoveParams
  ) => Promise<{ data: Row[] }>
}
