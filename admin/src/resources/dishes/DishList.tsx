/**
 * The „Ételek” list (parity DSH-01: the dishes by name, with their course;
 * DSH-03, DSH-04; SHR-02 to SHR-05; NEW-05): the live dishes, or those in
 * the trash.
 *
 * A `ResourceList` (25 rows to a page, 10, 25, 50 or 100 on offer, no "all")
 * over `GET /api/admin/dishes`, with a sortable header on each column: the
 * name, in the Hungarian alphabet (`COLLATE hu_icu`, ADR 0020 §4), and the
 * course, soups first. The server breaks every tie by id, descending
 * (SHR-03), so the dishes of one name keep a fixed order, the newer first:
 * names are not unique (DSH-03). The dishes open sorted by name, A to Zs, the
 * server's default (`domain::dishes::LIST`).
 *
 * The search box above the table searches the names, whatever the case and
 * accents (`q`, ADR 0020 §3), and „Lomtár” lists the trash (`trashed=true`,
 * ADR 0011 §8) in the same order. A name longer than 40 characters is cut
 * (SHR-05). A row opens the dish's edit form (`./DishForm.tsx`), as its
 * „Szerkesztés” link does, and „Új” its create form, for an account that the
 * access map offers them. „Törlés” moves the row's dish to the trash, or the
 * selected dishes at once (ADR 0056); in the trash a row has
 * „Visszaállítás” and, for an admin, „Végleges törlés”, which deletes the
 * dish and its earlier versions (`src/resources/trash/`). The server refuses
 * the delete of a dish that a live canteen day uses, and the permanent
 * delete of one that any day uses, a day in the trash included (DSH-04,
 * ADR 0018 §4.1): the notice gives the number of the days and the dates of
 * the latest, so that the editor can choose another dish on them first.
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { DishResponse } from "@/bindings/DishResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

/**
 * The dishes' default order: by name, A to Zs, as the server orders them
 * when a request names no sort (`domain::dishes::LIST`).
 */
export const DISH_LIST_SORT: SortPayload = { field: "name", order: "ASC" }

/**
 * The dishes' filters, always in view: the search box over the names, and
 * „Lomtár”.
 */
const DISH_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * A dish's course, in words.
 *
 * @param props.dish - the row's dish.
 * @returns the cell's content.
 */
function Course({ dish }: { readonly dish: DishResponse }) {
  const t = useT()
  return <>{t(`enums.dish_course.${dish.course}`)}</>
}

/**
 * The list screen of the `dishes` resource.
 *
 * @returns the list page.
 */
export function DishList() {
  return (
    <ResourceList<DishResponse>
      sort={DISH_LIST_SORT}
      filters={DISH_LIST_FILTERS}
    >
      <TrashDataTable<DishResponse> rowButtons={<CanAccessEditButton />}>
        <DataTable.Col<DishResponse> source="name" field={TruncatedTextField} />
        <DataTable.Col<DishResponse>
          source="course"
          render={(dish) => <Course dish={dish} />}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
