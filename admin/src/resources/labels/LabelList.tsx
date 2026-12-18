/**
 * The „Címkék” list (parity LBL-01: "list shows name and colour"; SHR-02,
 * SHR-03, SHR-04).
 *
 * A `ResourceList` (25 rows to a page, 10, 25, 50 or 100 on offer, no "all")
 * over `GET /api/admin/labels`, with a sortable header on each column: a
 * click sorts by the column (`sort=name` or `sort=color`), a second click
 * turns the order round. The server sorts names and colours in the
 * Hungarian alphabet (`COLLATE hu_icu`, ADR 0020 §4) and breaks every tie
 * by id, descending (SHR-03), so rows with the same colour keep a fixed
 * order across pages. The labels open sorted by name, A to Zs, the
 * server's default (`domain::labels::LIST`).
 *
 * The search box above the table searches the names, whatever the case and
 * accents (`q`, ADR 0020 §3); ra-core sends the term once the editor stops
 * typing, and goes back to the first page.
 *
 * The column titles are `resources.labels.fields.*` of `hu.ts`; the page
 * title and the sidebar entry are `resources.labels.name`. A name longer
 * than 40 characters is cut (SHR-05). A click on a row opens the label's
 * edit page; so does the row's „Szerkesztés” link, which the keyboard
 * reaches too.
 *
 * „Törlés” moves the row's label to the trash, or the selected labels at once
 * (ADR 0056), and the „Lomtár” filter lists the trash (`trashed=true`,
 * ADR 0011 §8), where a row has „Visszaállítás” and, for an admin, „Végleges
 * törlés” (`src/resources/trash/`). The question of a label's „Törlés” says
 * how many live posts use it, and that of the selected labels how many use at
 * least one of them (`LABEL_DELETE`, parity LBL-04).
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { LabelResponse } from "@/bindings/LabelResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import { LabelColorField } from "./LabelColorField"
import { LABEL_DELETE } from "./LabelUsage"

/**
 * The labels' default order: by name, A to Zs, as the server orders them
 * when a request names no sort (`domain::labels::LIST`).
 */
export const LABEL_LIST_SORT: SortPayload = { field: "name", order: "ASC" }

/** The labels' filters, always in view. */
const LABEL_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * The list screen of the `labels` resource.
 *
 * @returns the list page.
 */
export function LabelList() {
  return (
    <ResourceList<LabelResponse>
      sort={LABEL_LIST_SORT}
      filters={LABEL_LIST_FILTERS}
    >
      <TrashDataTable
        rowButtons={<CanAccessEditButton />}
        deleteConsequence={LABEL_DELETE}
      >
        <DataTable.Col source="name" field={TruncatedTextField} />
        <DataTable.Col source="color">
          <LabelColorField />
        </DataTable.Col>
      </TrashDataTable>
    </ResourceList>
  )
}
