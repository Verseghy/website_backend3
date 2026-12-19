/**
 * The „Munkatársak” list (parity COL-01: name, jobs, image and category,
 * ordered by name, searched by name and jobs; COL-05; SHR-02, SHR-03,
 * SHR-04, SHR-05; NEW-05): the live colleagues, or those in the trash.
 *
 * A `ResourceList` over `GET /api/admin/colleagues`, as the author list is
 * over its own endpoint. Every column has a sortable header (SHR-03). The
 * name sorts as the public page orders the colleagues (parity COL-06, ADR
 * 0020 §4): in the Hungarian alphabet (`COLLATE hu_icu`), without one exact
 * leading „Dr. ”, so „Dr. Csiga” sorts among the names that start with
 * „Cs”; the admin breaks every tie by id, descending
 * (`domain::colleagues::LIST`). A sort on the image goes by its stored file
 * name, which is random, so its use is to bring the colleagues without one
 * together; a sort on the category follows the order of the public page's
 * headings. The search box searches the names and the jobs, whatever the
 * case and accents (`q`, ADR 0020 §3).
 *
 * The column titles are `resources.colleagues.fields.*` of `hu.ts`, the page
 * title and the sidebar entry `resources.colleagues.name`, and a category
 * is shown by the public page's heading for it (`enums.colleague_category`,
 * parity COL-02, ADR 0021 §6). A name or jobs longer than 40 characters is
 * cut (SHR-05). For an account that the access map offers the forms, „Új”
 * opens the create form, and a row, or its „Szerkesztés” link, the
 * colleague's edit form (`./ColleagueForm.tsx`); for any other account a row
 * opens nothing.
 *
 * „Törlés”, the selection and the „Lomtár” filter are those of the label list
 * (ADR 0011 §8, ADR 0056; `src/resources/trash/`): „Törlés” moves the row's
 * colleague to the trash, or the selected colleagues at once, and „Lomtár”
 * lists the trash (`trashed=true`) in the same order, with the same search.
 * In the trash a row has „Visszaállítás”, which brings the colleague back
 * with its image, and, for an admin, „Végleges törlés”, which deletes the
 * colleague and its earlier versions and then the files of its images that
 * nothing else names (parity COL-05, ADR 0011 §6). No other record refers to
 * a colleague, so the server refuses none of these steps but for a colleague
 * that is no longer where the step expects it.
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import { ColleagueImageField } from "./ColleagueImageField"

/**
 * The colleagues' default order: by name, A to Zs, without a leading
 * „Dr. ”, as the server orders them when a request names no sort
 * (`domain::colleagues::LIST`).
 */
const COLLEAGUE_LIST_SORT: SortPayload = { field: "name", order: "ASC" }

/**
 * The colleagues' filters, always in view: the search box over the names and
 * the jobs, and „Lomtár”.
 */
const COLLEAGUE_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * A colleague's category, by the public page's heading for it.
 *
 * @param props.colleague - the row's colleague.
 * @returns the cell's content.
 */
function Category({ colleague }: { readonly colleague: ColleagueResponse }) {
  const t = useT()
  return <>{t(`enums.colleague_category.${colleague.category}`)}</>
}

/**
 * The list screen of the `colleagues` resource.
 *
 * @returns the list page.
 */
export function ColleagueList() {
  return (
    <ResourceList<ColleagueResponse>
      sort={COLLEAGUE_LIST_SORT}
      filters={COLLEAGUE_LIST_FILTERS}
    >
      <TrashDataTable<ColleagueResponse> rowButtons={<CanAccessEditButton />}>
        <DataTable.Col source="name" field={TruncatedTextField} />
        <DataTable.Col source="jobs" field={TruncatedTextField} />
        <DataTable.Col source="image">
          <ColleagueImageField />
        </DataTable.Col>
        <DataTable.Col<ColleagueResponse>
          source="category"
          render={(colleague) => <Category colleague={colleague} />}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
