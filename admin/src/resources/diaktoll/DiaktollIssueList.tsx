/**
 * The „Diáktoll-számok” list (parity NEW-04; SHR-02 to SHR-05; ADR 0019 §5).
 *
 * A `ResourceList` (25 rows to a page, 10, 25, 50 or 100 on offer, no "all")
 * over `GET /api/admin/diaktoll-issues`, with a sortable header on each
 * column: the title in the Hungarian alphabet (ADR 0020 §4), the day and
 * the state. The issues open by day, the latest first, the server's default
 * (`domain::diaktoll::LIST`), which breaks every tie by id, descending
 * (SHR-03). A day is shown as ADR 0021 §5 writes it, and the state in
 * words, as the page list shows it.
 *
 * The search box above the table searches the titles, whatever the case and
 * accents (`q`, ADR 0020 §3). „Törlés” moves the row's issue to the trash,
 * or the selected issues at once (ADR 0056), and the „Lomtár” filter lists
 * the trash (`trashed=true`, ADR 0011 §8), where a row has „Visszaállítás”
 * and, for an admin, „Végleges törlés” (`src/resources/trash/`). Neither
 * removes the issue's files, which belong to the media library (ADR 0011
 * §6).
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { DiaktollIssueResponse } from "@/bindings/DiaktollIssueResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { Badge } from "@/components/ui/badge"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { formatDay } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

/**
 * The issues' default order: by day, the latest first, as the server orders
 * them when a request names no sort (`domain::diaktoll::LIST`).
 */
export const DIAKTOLL_ISSUE_LIST_SORT: SortPayload = {
  field: "date",
  order: "DESC",
}

/** The issues' filters, always in view. */
const DIAKTOLL_ISSUE_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * Shows whether an issue is published or hidden, in words.
 *
 * @param props.published - the issue's state.
 * @returns the badge.
 */
function IssueState({ published }: { readonly published: boolean }) {
  const t = useT()
  return published ? (
    <Badge variant="secondary">
      {t("resources.diaktoll_issues.state.published")}
    </Badge>
  ) : (
    <Badge variant="outline">
      {t("resources.diaktoll_issues.state.hidden")}
    </Badge>
  )
}

/**
 * The list screen of the `diaktoll_issues` resource.
 *
 * @returns the list page.
 */
export function DiaktollIssueList() {
  return (
    <ResourceList<DiaktollIssueResponse>
      sort={DIAKTOLL_ISSUE_LIST_SORT}
      filters={DIAKTOLL_ISSUE_LIST_FILTERS}
    >
      <TrashDataTable rowButtons={<CanAccessEditButton />}>
        <DataTable.Col<DiaktollIssueResponse>
          source="title"
          field={TruncatedTextField}
        />
        <DataTable.Col<DiaktollIssueResponse>
          source="date"
          render={({ date }) => (
            <time dateTime={date} className="whitespace-nowrap">
              {formatDay(date)}
            </time>
          )}
        />
        <DataTable.Col<DiaktollIssueResponse>
          source="published"
          render={({ published }) => <IssueState published={published} />}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
