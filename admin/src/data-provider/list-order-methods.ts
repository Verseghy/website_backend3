/**
 * The data provider's method for the order of a flat list that the editors
 * set by hand, „Fel” and „Le” (ADR 0080, ADR 0082): its name and type. The
 * partner banners are the first such list (parity NEW-02); the server's
 * route is `POST /api/admin/<resource>/<id>/move` with `{ index }`. ra-core
 * has no method for it, so it is backend3's own; it is apart from its handler
 * (`./list-order-handlers.ts`) because `./data-provider.ts`, which a
 * handler's module needs, lists it.
 *
 * A tree's move is another method, `moveInTree` (`./tree-methods.ts`): it
 * names the parent and answers the whole tree.
 */
import type { Identifier, RaRecord } from "ra-core"

/** The names of the methods. */
export const LIST_ORDER_METHODS = ["moveInList"] as const

/** What {@link ListOrderMethods.moveInList} takes. */
export interface ListMoveParams {
  /** The record to move. */
  readonly id: Identifier
  /**
   * Where the record goes among the live records once it is taken out of
   * their list, from 0; the server clamps it to the list.
   */
  readonly index: number
}

/** The methods; they reject as every call of the provider does. */
export interface ListOrderMethods {
  /**
   * Moves a live record to an index of its list, which the server
   * renumbers, and answers the moved record as its record route does. The
   * move states no version and changes none (ADR 0082), so a form that is
   * open on the record still saves after it. A record that is missing or in
   * the trash is `404 not_found`.
   */
  moveInList: <Row extends RaRecord = RaRecord>(
    resource: string,
    params: ListMoveParams
  ) => Promise<{ data: Row }>
}
