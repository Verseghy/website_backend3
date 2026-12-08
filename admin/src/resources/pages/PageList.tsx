/**
 * The „Oldalak” list (parity PAGE-01; ADR 0018 §2.5; SHR-02, SHR-03,
 * SHR-04): the live information pages, hidden ones included, the newest
 * first (`domain::pages::LIST`).
 *
 * The search box covers the titles, the internal notes, which the list does
 * not show, and the slugs. The filter button adds the state, „Közzétéve” or
 * „Rejtett”.
 *
 * A long title or slug is cut to about 40 characters, with the whole text in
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
 * A text cut to about 40 characters, on one line (SHR-05).
 *
 * @param props.text - the whole text, which the tooltip shows.
 * @returns the text.
 */
function CutText({ text }: { readonly text: string }) {
  return (
    <span title={text} className="block max-w-[40ch] truncate">
      {text}
    </span>
  )
}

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
          render={({ title }) => <CutText text={title} />}
        />
        <DataTable.Col<PageResponse>
          source="slug"
          render={({ slug }) => <CutText text={slug} />}
        />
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
