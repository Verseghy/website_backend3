/**
 * The data provider's method for the live menu items that leave the public
 * menu with a hidden page, those that link it and those under them (parity
 * PAGE-01, MENU-01; ADR 0018 §2.5): its name and types. ra-core has no
 * method for it, so it is backend3's own; it is apart from its handler
 * (`src/resources/pages/page-handlers.ts`) because `./data-provider.ts`,
 * which a handler's module needs, lists it.
 *
 * The page form reads them when „Közzétéve” of a published page is switched
 * off, so that its warning names the items of that moment: the public menu
 * leaves out an item whose page is hidden, with the items under it
 * (ADR 0018 §3.5). The refusal of a page's delete names the same linking
 * items, from the same query on the server.
 */
import type { Identifier } from "ra-core"

import type { PageMenuItemsResponse } from "@/bindings/PageMenuItemsResponse"

/** The names of the methods. */
export const PAGE_MENU_ITEMS_METHODS = ["getPageMenuItems"] as const

/** What {@link PageMenuItemsMethods.getPageMenuItems} takes. */
export interface PageMenuItemsParams {
  /** The page. */
  readonly id: Identifier
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every call of the provider does. */
export interface PageMenuItemsMethods {
  /**
   * How many live menu items link the live page, and the names of the
   * newest few, as the refusal of its delete gives them, and the same of the
   * live items under those. Writes nothing. The server answers
   * `404 not_found` for a page in the trash and asks for what hiding the
   * page asks, `edit pages`.
   */
  getPageMenuItems: (
    resource: string,
    params: PageMenuItemsParams
  ) => Promise<{ data: PageMenuItemsResponse }>
}
