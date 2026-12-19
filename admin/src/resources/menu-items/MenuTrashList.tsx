/**
 * The menu items in the trash (parity MENU-01, NEW-05; ADR 0011 §8): the
 * trash of the „Információk menü” screen, which the tree screen shows in
 * place of the tree (`TreeTrash` of `src/components/tree/TreeWithDetails.tsx`).
 * The tree shows only live items, and an item in the trash has no place in
 * it, so the trash is a list: `GET /api/admin/menu-items?trashed=true`, the
 * newest item first, as the list's default order is (`domain::menu::LIST`).
 *
 * Each row shows the item's name, the menücsoport that it was in
 * („Felső szint” for none), where it leads, and when and by whom it was
 * deleted, with „Visszaállítás” and, for an admin, „Végleges törlés”
 * (`src/resources/trash/TrashDataTable.tsx`). The server refuses a restore
 * while the item's menücsoport or page is in the trash, or while the
 * menücsoport has gone under another one meanwhile, and a permanent delete
 * while any item, one in the trash included, is under it; the step's
 * notification says which (ADR 0011 §3, §6, ADR 0018 §3.3). A restored item
 * goes last into its menücsoport, and the tree is read again
 * (`src/resources/trash/trash-cache.ts`).
 */
import { ListBase, useTranslate, type SortPayload } from "ra-core"

import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import { DataTable } from "@/components/admin"
import { DEFAULT_PER_PAGE, TRASH_PARAM } from "@/data-provider/list-contract"
import { ResourceListPagination } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { truncateText } from "@/resources/truncate-text"

import { MENU_ITEMS_RESOURCE, menuItemTarget } from "./menu-item-handlers"

/** The newest deleted item's row first: the list's default order. */
const MENU_TRASH_SORT: SortPayload = { field: "id", order: "DESC" }

/** The list's fixed filter: the items in the trash. */
const MENU_TRASH_FILTER = { [TRASH_PARAM]: true }

/**
 * Shows a text cut to the lists' 40 characters, with the whole text in its
 * tooltip when it is cut (SHR-05).
 *
 * @param props.text - the text.
 * @returns the text.
 */
function Cut({ text }: { readonly text: string }) {
  const shown = truncateText(text)
  return <span title={shown === text ? undefined : text}>{shown}</span>
}

/**
 * The menücsoport column of a row: the parent's name, „Felső szint” for an
 * item without one.
 *
 * @param props.item - the row's item.
 * @returns the cell's text.
 */
function ParentCell({ item }: { readonly item: MenuItemResponse }) {
  const translate = useTranslate()
  return item.parent_name === null ? (
    <span className="text-muted-foreground">
      {translate("resources.menu_items.top_level")}
    </span>
  ) : (
    <Cut text={item.parent_name} />
  )
}

/**
 * The menu items in the trash, one page at a time, with the trash's
 * buttons. The page and its size are the list's own, not the address's:
 * the address holds the tree screen's place.
 *
 * @returns the list.
 */
export function MenuTrashList() {
  const translate = useTranslate()
  return (
    <ListBase<MenuItemResponse>
      resource={MENU_ITEMS_RESOURCE}
      filter={MENU_TRASH_FILTER}
      sort={MENU_TRASH_SORT}
      perPage={DEFAULT_PER_PAGE}
      disableSyncWithLocation
    >
      <TrashDataTable<MenuItemResponse>>
        <DataTable.Col<MenuItemResponse>
          source="name"
          disableSort
          render={(item) => <Cut text={item.name} />}
        />
        <DataTable.Col<MenuItemResponse>
          source="parent_name"
          disableSort
          render={(item) => <ParentCell item={item} />}
        />
        <DataTable.Col<MenuItemResponse>
          source="kind"
          disableSort
          render={(item) => translate(`enums.menu_item_kind.${item.kind}`)}
        />
        {/* The page's title or the link, whichever the kind uses: no
            field of the row holds both, so the column has a header of its
            own, „Hová mutat”, not `link`'s. */}
        <DataTable.Col<MenuItemResponse>
          label="resources.menu_items.fields.target"
          disableSort
          render={(item) => <Cut text={menuItemTarget(item)} />}
        />
      </TrashDataTable>
      <ResourceListPagination />
    </ListBase>
  )
}
