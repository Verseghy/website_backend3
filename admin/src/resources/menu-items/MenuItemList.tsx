/**
 * The „Információk menü” list (parity MENU-01; ADR 0018 §3; SHR-02 to
 * SHR-05): the live menu items as one flat list, the newest first
 * (`domain::menu::LIST`), until the tree of ADR 0018 §3.4 replaces it.
 *
 * Each row shows the item's name, its kind, where it leads, its menücsoport
 * („Felső szint” for a top-level item) and its place among the items of
 * that menücsoport, counted from 1. A page link shows the page's title and, when the public
 * site does not serve the page, „Rejtett oldal”: the public menu leaves the
 * item out until the page is published (ADR 0018 §3.4, §3.5).
 *
 * The search box covers the names, the links, the pages' titles and the
 * menücsoportok's names; „Felső szint” shows only the top-level items. A
 * row opens the item's edit form, and „Új” the create form
 * (`./MenuItemForm.tsx`). The list selects no rows: the trash and the moves
 * come with their own slices.
 */
import type { SortPayload } from "ra-core"

import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { Badge } from "@/components/ui/badge"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { ToggleFilter } from "@/resources/ToggleFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"
import { truncateText } from "@/resources/truncate-text"

import { TOP_LEVEL_FILTER } from "./menu-item-handlers"

/**
 * The items' default order: the newest first, as the server orders them when
 * a request names no sort (`domain::menu::LIST`).
 */
const MENU_ITEM_LIST_SORT: SortPayload = { field: "id", order: "DESC" }

/**
 * The items' filters: the search box, and „Felső szint”, the top-level items
 * only while pressed.
 */
const MENU_ITEM_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <ToggleFilter
    key={TOP_LEVEL_FILTER}
    source={TOP_LEVEL_FILTER}
    value
    label="resources.menu_items.top_level"
    alwaysOn
  />,
]

/**
 * Shows a text cut to 40 characters, with the whole text in its tooltip
 * when it is cut (SHR-05), as `TruncatedTextField` does for a field.
 *
 * @param props.text - the text.
 * @returns the text.
 */
function Cut({ text }: { readonly text: string }) {
  const shown = truncateText(text)
  return <span title={shown === text ? undefined : text}>{shown}</span>
}

/**
 * Where an item leads: its page's title, with „Rejtett oldal” when the
 * public site does not serve the page, or its link.
 *
 * @param props.item - the row's item.
 * @returns the cell's content.
 */
function MenuItemTarget({ item }: { readonly item: MenuItemResponse }) {
  const t = useT()
  if (item.kind !== "page_link") {
    return <Cut text={item.link ?? ""} />
  }
  return (
    <span className="flex flex-wrap items-center gap-2">
      <Cut text={item.page_title ?? `#${String(item.page_id)}`} />
      {item.page_hidden ? (
        <Badge
          variant="outline"
          title={t("resources.menu_items.page_hidden_help")}
        >
          {t("resources.menu_items.page_hidden")}
        </Badge>
      ) : null}
    </span>
  )
}

/**
 * An item's menücsoport: its name, or „Felső szint” for a top-level item.
 *
 * @param props.item - the row's item.
 * @returns the cell's content.
 */
function ParentName({ item }: { readonly item: MenuItemResponse }) {
  const t = useT()
  return item.parent_name === null ? (
    <span className="text-muted-foreground">
      {t("resources.menu_items.top_level")}
    </span>
  ) : (
    <Cut text={item.parent_name} />
  )
}

/**
 * An item's kind, in words.
 *
 * @param props.item - the row's item.
 * @returns the cell's content.
 */
function Kind({ item }: { readonly item: MenuItemResponse }) {
  const t = useT()
  return <>{t(`enums.menu_item_kind.${item.kind}`)}</>
}

/**
 * The list screen of the `menu_items` resource.
 *
 * @returns the list page.
 */
export function MenuItemList() {
  return (
    <ResourceList<MenuItemResponse>
      sort={MENU_ITEM_LIST_SORT}
      filters={MENU_ITEM_LIST_FILTERS}
    >
      <DataTable<MenuItemResponse> bulkActionButtons={false}>
        <DataTable.Col<MenuItemResponse>
          source="name"
          field={TruncatedTextField}
        />
        <DataTable.Col<MenuItemResponse>
          source="kind"
          render={(item) => <Kind item={item} />}
        />
        <DataTable.Col<MenuItemResponse>
          label="resources.menu_items.fields.target"
          disableSort
          render={(item) => <MenuItemTarget item={item} />}
        />
        <DataTable.Col<MenuItemResponse>
          source="parent_name"
          render={(item) => <ParentName item={item} />}
        />
        <DataTable.Col<MenuItemResponse>
          source="position"
          // The server counts from 0; an editor from 1.
          render={({ position }) => position + 1}
        />
        <DataTable.Col<MenuItemResponse>
          source="updated_at"
          render={({ updated_at: instant }) => (
            <time dateTime={instant} className="whitespace-nowrap">
              {formatInstant(instant)}
            </time>
          )}
        />
      </DataTable>
    </ResourceList>
  )
}
