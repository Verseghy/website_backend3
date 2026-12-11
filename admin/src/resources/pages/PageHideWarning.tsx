/**
 * The warning under „Közzétéve” of the page form when it hides a published
 * page that live menu items link (parity PAGE-01, MENU-01; ADR 0018 §2.5):
 * „Ha elrejted az oldalt, a rá mutató menüpontok (N) … eltűnnek a honlap
 * Információk menüjéből …”, with the items' names, and on a line of its own
 * the names of the live items under them, which leave the menu with them
 * („Velük együtt eltűnnek az alájuk tartozó menüpontok is (M): …”): §2.5
 * names every item that will disappear from the site.
 *
 * Hiding such a page is allowed: the public menu leaves out an item whose
 * page is hidden, together with the items under it (ADR 0018 §3.5), and the
 * menu tree marks it „Rejtett oldal” (`src/resources/menu-items/MenuTree.tsx`),
 * whose wording the warning repeats. The warning says so before the save, so
 * that the editor hides the page knowing it. The delete of such a page is
 * refused instead, with the same items (`page.has_live_menu_items`).
 *
 * - The items are read when the switch goes off (`getPageMenuItems`), and
 *   never kept after it goes on again, so they are the items of that moment,
 *   those linked since the form opened included.
 * - Only a published page warns: the menu leaves out the items of a hidden
 *   page already, and a new page has no items.
 * - A read that fails says so, with what hiding does in general, and leaves
 *   the save possible: the warning informs, it does not decide.
 */
import { useQuery } from "@tanstack/react-query"
import { useDataProvider, useRecordContext, useResourceContext } from "ra-core"
import { useWatch } from "react-hook-form"

import type { PageMenuItemsResponse } from "@/bindings/PageMenuItemsResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"

import { PAGES_RESOURCE } from "./page-handlers"

/**
 * Tells whether the form hides a page that the public site shows.
 *
 * @param stored - the stored page, or `undefined` on the create form, which
 *   has none.
 * @param typed - the value of the „Közzétéve” switch.
 * @returns `true` when the stored page is published and the switch is off.
 */
export function hidesPage(
  stored: Pick<PageResponse, "published"> | undefined,
  typed: unknown
): boolean {
  return stored?.published === true && typed === false
}

/**
 * Reads a data-provider answer of the menu items: ra-core answers a call
 * that ended in a sign-out with `{ data: {} }`.
 *
 * @param data - the `data` of the answer.
 * @returns the items, or `null` for that empty answer.
 */
export function answeredMenuItems(
  data: Partial<PageMenuItemsResponse>
): PageMenuItemsResponse | null {
  const { count, items, under_count, under_items } = data
  return count === undefined ||
    items === undefined ||
    under_count === undefined ||
    under_items === undefined
    ? null
    : { count, items, under_count, under_items }
}

/**
 * The items of the page, read when it mounts, and the text that the warning
 * shows for them.
 *
 * @param props.id - the page.
 * @returns the warning, what failed, or nothing while the items are read,
 *   when none links the page, or after a read that ended in a sign-out.
 */
function MenuItemsText({ id }: { readonly id: PageResponse["id"] }) {
  const t = useT()
  const resource = useResourceContext() ?? PAGES_RESOURCE
  const dataProvider = useDataProvider<AdminDataProvider>()
  const read = useQuery({
    queryKey: [resource, "menu-items", id] as const,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getPageMenuItems(resource, {
        id,
        signal,
      })
      return answeredMenuItems(data)
    },
    // The items of the moment: nothing is kept once the switch is on again,
    // so the next switch-off reads them again and shows nothing until then.
    gcTime: 0,
    // A failure is shown at once; the form stays usable.
    retry: false,
    // Without a network it fails at once, as any other request.
    networkMode: "always",
  })
  if (read.isError) {
    return t("resources.pages.hide_warning_failed")
  }
  const items = read.data
  if (items === undefined || items === null || items.count === 0) {
    return null
  }
  const linking = t("resources.pages.hide_warning", {
    count: items.count,
    items: items.items,
  })
  if (items.under_count === 0) {
    return linking
  }
  // Each list ends its own line: a list of more than five names ends in „…”,
  // so no text may follow it on the same line.
  return (
    <>
      <span className="block">{linking}</span>
      <span className="block">
        {t("resources.pages.hide_warning_under", {
          count: items.under_count,
          items: items.under_items,
        })}
      </span>
    </>
  )
}

/**
 * The warning line under „Közzétéve” (see the module documentation).
 *
 * @returns a status line, empty unless the form hides a published page that
 *   live menu items link. It is always there, because a screen reader
 *   announces only a change inside it.
 */
export function PageHideWarning() {
  const page = useRecordContext<PageResponse>()
  const typed: unknown = useWatch({ name: "published" })
  return (
    <p role="status" className="text-sm text-destructive">
      {page !== undefined && hidesPage(page, typed) ? (
        <MenuItemsText id={page.id} />
      ) : null}
    </p>
  )
}
