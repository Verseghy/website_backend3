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
 * its tooltip (SHR-05). A row opens nothing yet and the list selects no
 * rows: the forms, Clone, the trash and the menu item column come with their
 * own slices.
 */
import type { SortPayload } from "ra-core"

import type { PageResponse } from "@/bindings/PageResponse"
import { DataTable, SearchInput, SelectInput } from "@/components/admin"
import { Badge } from "@/components/ui/badge"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { formatInstant } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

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
      <DataTable<PageResponse> rowClick={false} bulkActionButtons={false}>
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
      </DataTable>
    </ResourceList>
  )
}
