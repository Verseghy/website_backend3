/**
 * The „Lomtár” screen (parity NEW-05; ADR 0011 §8): the trashed records of
 * every type, newest deletion first, with the type, the label, when and by
 * whom each was deleted, and „Visszaállítás” and „Végleges törlés” for one
 * row and for the selected ones.
 *
 * People are listed by their id: the trash shows no names of theirs. A
 * canteen day is listed by its day, as `2026. 09. 01.` (`recordLabel`;
 * research: DECISIONS R66 (D304)). The server sorts on „Törölve” only. No
 * row opens, as a trashed record has no page.
 *
 * The selection is of the page on screen (`usePageSelection`), so the kit's
 * „Összes kijelölése” of the whole list and its export are not offered.
 *
 * The filter button adds the record's type and id. The activity log links to
 * a trashed record with both.
 */
import { useGetResourceLabel, type SortPayload } from "ra-core"

import { DataTable } from "@/components/admin"
import { formatInstant } from "@/i18n/dates"
import { ActorName } from "@/resources/ActorName"
import { RecordIdFilter, RecordTypeFilter } from "@/resources/record-filters"
import { ResourceList } from "@/resources/ResourceList"
import { TruncatedText } from "@/resources/TruncatedTextField"
import { usePageSelection } from "@/resources/use-page-selection"

import type { TrashRow } from "./global-trash-handlers"
import { GlobalTrashButtons } from "./GlobalTrashButtons"
import { trashRowLabel } from "./use-bulk-trash-step"

/** The server's default order (`domain::trash::LIST`). */
const TRASH_LIST_SORT: SortPayload = { field: "deleted_at", order: "DESC" }

/** The server's filters (`domain::trash::LIST`). */
const TRASH_LIST_FILTERS = [
  <RecordTypeFilter key="resource" source="resource" />,
  <RecordIdFilter key="id" source="id" />,
]

/**
 * The table of the surrounding list.
 *
 * @returns the table, with the toolbar of the selected rows.
 */
function GlobalTrashTable() {
  const typeName = useGetResourceLabel()
  const selected = usePageSelection<TrashRow>()
  return (
    <DataTable<TrashRow>
      rowClick={false}
      bulkActionButtons={<GlobalTrashButtons rows={selected} />}
    >
      <DataTable.Col<TrashRow>
        source="resource"
        disableSort
        render={({ resource }) => typeName(resource, 1)}
      />
      <DataTable.Col<TrashRow>
        source="label"
        disableSort
        render={(row) =>
          row.label === null ? (
            trashRowLabel(row)
          ) : (
            <TruncatedText text={trashRowLabel(row)} />
          )
        }
      />
      <DataTable.Col<TrashRow>
        // The server's name of the order.
        source="deleted_at"
        label="trash.deleted_at"
        render={({ deleted }) => formatInstant(deleted.at)}
      />
      <DataTable.Col<TrashRow>
        label="trash.deleted_by"
        disableSort
        cellClassName="wrap-break-word whitespace-normal"
        render={({ deleted }) => <ActorName actor={deleted.by} />}
      />
      <DataTable.Col<TrashRow>
        render={(row) => (
          <div className="flex justify-end gap-2">
            <GlobalTrashButtons rows={[row]} />
          </div>
        )}
      />
    </DataTable>
  )
}

/**
 * The list screen of the `trash` resource.
 *
 * @returns the list page.
 */
export function GlobalTrashList() {
  return (
    <ResourceList<TrashRow>
      sort={TRASH_LIST_SORT}
      filters={TRASH_LIST_FILTERS}
      storeKey={false}
    >
      <GlobalTrashTable />
    </ResourceList>
  )
}
