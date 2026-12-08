/**
 * The „Szerzők” list (parity AUT-01: name, description and image, ordered by
 * name, searched by name and description; SHR-02, SHR-03, SHR-04).
 *
 * A `ResourceList` over `GET /api/admin/authors`, as the label list is over
 * its own endpoint. All three columns have sortable headers (SHR-03); a sort
 * on the image goes by its stored file name, which is random, so its use is
 * to bring the authors without one together. The server sorts in the
 * Hungarian alphabet (`COLLATE hu_icu`, ADR 0020 §4) and breaks every tie by
 * id, descending (`domain::authors::LIST`). The search
 * box searches the names and the descriptions, whatever the case and accents
 * (`q`, ADR 0020 §3).
 *
 * The column titles are `resources.authors.fields.*` of `hu.ts`; the page
 * title and the sidebar entry are `resources.authors.name`. A name or
 * description longer than 40 characters is cut (SHR-05). A row opens nothing
 * yet and the list selects no rows: the forms and the trash come with their
 * own slices.
 */
import type { SortPayload } from "ra-core"

import type { AuthorResponse } from "@/bindings/AuthorResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { ResourceList } from "@/resources/ResourceList"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import { AuthorImageField } from "./AuthorImageField"

/**
 * The authors' default order: by name, A to Zs, as the server orders them
 * when a request names no sort (`domain::authors::LIST`).
 */
const AUTHOR_LIST_SORT: SortPayload = { field: "name", order: "ASC" }

/** The authors' filters: the search box, always in view. */
const AUTHOR_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
]

/**
 * The list screen of the `authors` resource.
 *
 * @returns the list page.
 */
export function AuthorList() {
  return (
    <ResourceList<AuthorResponse>
      sort={AUTHOR_LIST_SORT}
      filters={AUTHOR_LIST_FILTERS}
    >
      <DataTable<AuthorResponse> rowClick={false} bulkActionButtons={false}>
        <DataTable.Col source="name" field={TruncatedTextField} />
        <DataTable.Col source="description" field={TruncatedTextField} />
        <DataTable.Col source="image">
          <AuthorImageField />
        </DataTable.Col>
      </DataTable>
    </ResourceList>
  )
}
