/**
 * The „Oldalak” list (parity PAGE-01; ADR 0018 §2.5; SHR-02, SHR-03,
 * SHR-04): the live information pages, hidden ones included, the newest
 * first (`domain::pages::LIST`).
 *
 * The search box covers the titles, the internal notes, which the list does
 * not show, and the slugs. The filter button adds the state, „Közzétéve” or
 * „Rejtett”.
 *
 * A title or slug longer than 40 characters is cut, with the whole text in
 * its tooltip (SHR-05). A row opens the page's edit form, and „Új”
 * the create form, for an account that the access map offers them
 * (`./PageForm.tsx`). Each row ends with „Megnyitás a honlapon”, the page on
 * the public site, as backend1's „Open” button did (parity PAGE-01), disabled
 * for a hidden page (ADR 0018 §2.5), after „Másolat készítése”, which copies
 * the page and opens the copy (`./ClonePageButton.tsx`, ADR 0018 §2.4), for an
 * account that may create pages. The list selects no rows: the trash and the
 * menu item column come with their own slices.
 */
import type { SortPayload } from "ra-core"
import type { MouseEvent } from "react"

import type { PageResponse } from "@/bindings/PageResponse"
import { DataTable, SearchInput, SelectInput } from "@/components/admin"
import { Badge } from "@/components/ui/badge"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { formatInstant } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import { ClonePageButton } from "./ClonePageButton"
import { OpenOnSiteButton } from "./PageForm"

/**
 * The pages' default order: the newest first, as the server orders them when
 * a request names no sort (`domain::pages::LIST`).
 */
const PAGE_LIST_SORT: SortPayload = { field: "id", order: "DESC" }

/**
 * The choices of the state filter; ra-core translates the names. The ids are
 * text, because the select hands on only text; the query parameter reads the
 * same (`published=false`).
 */
const STATE_CHOICES = [
  { id: "true", name: "enums.page_state.published" satisfies MessageKey },
  { id: "false", name: "enums.page_state.hidden" satisfies MessageKey },
]

/** The pages' filters: the search box, and the state, which the button adds. */
const PAGE_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <SelectInput key="published" source="published" choices={STATE_CHOICES} />,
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
 * The buttons at the end of a row: „Másolat készítése” and „Megnyitás a
 * honlapon”.
 *
 * @returns the buttons, in the row's record context.
 */
function RowButtons() {
  return (
    <div
      className="flex justify-end gap-2"
      // A click on a button or the link must do that only, not also open the
      // row's edit form.
      onClick={(event: MouseEvent) => {
        event.stopPropagation()
      }}
    >
      <ClonePageButton />
      <OpenOnSiteButton inRow />
    </div>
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
      {/* No rowClick: ra-core then opens the edit form only for an account
          that the access map offers it, and the menu picker's `edit menu`
          reads the list without one. */}
      <DataTable<PageResponse> bulkActionButtons={false}>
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
          source="updated_at"
          render={({ updated_at: instant }) => (
            <time dateTime={instant} className="whitespace-nowrap">
              {formatInstant(instant)}
            </time>
          )}
        />
        <DataTable.Col cellClassName="text-right">
          <RowButtons />
        </DataTable.Col>
      </DataTable>
    </ResourceList>
  )
}
