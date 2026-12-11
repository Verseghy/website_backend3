/**
 * The „Oldalak” list (parity PAGE-01; ADR 0018 §2.5; SHR-02, SHR-03,
 * SHR-04; NEW-05): the live information pages, hidden ones included, the
 * newest first (`domain::pages::LIST`), or those in the trash.
 *
 * The search box covers the titles, the internal notes, which the list does
 * not show, and the slugs. The filter button adds the state, „Közzétéve” or
 * „Rejtett”. „Nincs menüpontja” keeps the pages that no live menu item links,
 * which the „Menüpont” column shows for each page (ADR 0018 §2.5), and
 * „Lomtár” lists the trash (`src/resources/trash/`).
 *
 * A title or slug longer than 40 characters is cut, with the whole text in
 * its tooltip (SHR-05). A row opens the page's edit form, and „Új”
 * the create form, for an account that the access map offers them
 * (`./PageForm.tsx`). Each live row ends with „Másolat készítése”, which
 * copies the page and opens the copy (`./ClonePageButton.tsx`, ADR 0018
 * §2.4), for an account that may create pages, „Megnyitás a honlapon”, the
 * page on the public site, as backend1's „Open” button did (parity PAGE-01),
 * disabled for a hidden page (ADR 0018 §2.5), and „Törlés”. The server
 * refuses to delete a page that a live menu item links, and the notice names
 * the items; a page in the trash is deleted for good only once no menu item,
 * live or trashed, refers to it.
 */
import type { SortPayload } from "ra-core"

import type { PageResponse } from "@/bindings/PageResponse"
import { DataTable, SearchInput, SelectInput } from "@/components/admin"
import { Badge } from "@/components/ui/badge"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { formatInstant } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { ToggleFilter } from "@/resources/ToggleFilter"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import { ClonePageButton } from "./ClonePageButton"
import { OpenOnSiteButton } from "./PageForm"

/**
 * The pages' default order: the newest first, as the server orders them when
 * a request names no sort (`domain::pages::LIST`).
 */
const PAGE_LIST_SORT: SortPayload = { field: "id", order: "DESC" }

/** The query parameter of „Nincs menüpontja”, which takes only `true`. */
export const WITHOUT_MENU_ITEM_FILTER = "without_menu_item"

/**
 * The choices of the state filter; ra-core translates the names. The ids are
 * text, because the select hands on only text; the query parameter reads the
 * same (`published=false`).
 */
const STATE_CHOICES = [
  { id: "true", name: "enums.page_state.published" satisfies MessageKey },
  { id: "false", name: "enums.page_state.hidden" satisfies MessageKey },
]

/**
 * The pages' filters: the search box, „Nincs menüpontja” and „Lomtár”,
 * always in view, and the state, which the button adds.
 */
const PAGE_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <SelectInput key="published" source="published" choices={STATE_CHOICES} />,
  // The pages without a live menu item (`without_menu_item=true`) while
  // pressed, else every page.
  <ToggleFilter
    key={WITHOUT_MENU_ITEM_FILTER}
    source={WITHOUT_MENU_ITEM_FILTER}
    value
    label="resources.pages.menu_item.without"
    alwaysOn
  />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * Shows whether a page is published or hidden, in words.
 *
 * @param props.published - the page's state.
 * @returns the badge.
 */
function PageState({ published }: { readonly published: boolean }) {
  const t = useT()
  return published ? (
    <Badge variant="secondary">{t("enums.page_state.published")}</Badge>
  ) : (
    <Badge variant="outline">{t("enums.page_state.hidden")}</Badge>
  )
}

/**
 * Shows whether a live menu item links a page, in words: „Van” or „Nincs”.
 *
 * @param props.linked - the page's `has_menu_item`.
 * @returns the badge.
 */
function PageMenuItem({ linked }: { readonly linked: boolean }) {
  const t = useT()
  return linked ? (
    <Badge variant="secondary">{t("resources.pages.menu_item.linked")}</Badge>
  ) : (
    <Badge variant="outline">{t("resources.pages.menu_item.none")}</Badge>
  )
}

/**
 * The list screen of the `pages` resource.
 *
 * @returns the list page.
 */
export function PageList() {
  return (
    <ResourceList<PageResponse>
      sort={PAGE_LIST_SORT}
      filters={PAGE_LIST_FILTERS}
    >
      {/* A live row opens the edit form only for an account that the access
          map offers it: the menu picker's `edit menu` reads the list without
          one, and may neither select nor delete. */}
      <TrashDataTable<PageResponse>
        rowButtons={
          <>
            <ClonePageButton />
            <OpenOnSiteButton inRow />
          </>
        }
      >
        <DataTable.Col<PageResponse>
          source="title"
          field={TruncatedTextField}
        />
        <DataTable.Col<PageResponse> source="slug" field={TruncatedTextField} />
        <DataTable.Col<PageResponse>
          source="published"
          render={({ published }) => <PageState published={published} />}
        />
        <DataTable.Col<PageResponse>
          source="has_menu_item"
          // The server sorts on no such column.
          disableSort
          render={({ has_menu_item }) => (
            <PageMenuItem linked={has_menu_item} />
          )}
        />
        <DataTable.Col<PageResponse>
          source="updated_at"
          render={({ updated_at: instant }) => (
            <time dateTime={instant} className="whitespace-nowrap">
              {formatInstant(instant)}
            </time>
          )}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
