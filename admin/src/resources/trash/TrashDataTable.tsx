/**
 * The table of a list that can show the trash (parity NEW-05; ADR 0011 §8):
 * the kit's `DataTable` with the buttons of each row and, for trashed
 * records, the columns „Törölve” and „Törölte”.
 *
 * - A live record has the resource's own buttons, then „Törlés”. A trashed
 *   one has „Visszaállítás” and „Végleges törlés”, and no click opens it:
 *   its record route answers `404` (ADR 0011 §3).
 * - The rows decide which of the two the table shows, not the list's filter:
 *   ra-core keeps the old rows on screen until the new ones arrive, so live
 *   records stand for a moment in a list that is already filtered to the
 *   trash. The server sends `deleted` only with the rows of the trash.
 * - The server sorts on neither of the two columns.
 * - No row can be selected: the lists have no bulk action.
 */
import { useListContext, useRecordContext, type RaRecord } from "ra-core"
import type { MouseEvent, ReactNode } from "react"

import type { DeletionResponse } from "@/bindings/DeletionResponse"
import { DataTable } from "@/components/admin"
import { formatInstant } from "@/i18n/dates"
import { ActorName } from "@/resources/ActorName"

import { MoveToTrashButton, PurgeButton, RestoreButton } from "./TrashButtons"

/** A record of a resource with a trash. */
export interface TrashableRecord extends RaRecord {
  /** When and by whom it was deleted; only a row of the trash has it. */
  readonly deleted?: DeletionResponse
}

/**
 * The buttons of one row.
 *
 * @param props.children - the resource's own buttons of a live record.
 * @returns the buttons of a live or of a trashed record.
 */
function RowButtons({ children }: { readonly children: ReactNode }) {
  const record = useRecordContext<TrashableRecord>()
  return (
    <div
      className="flex justify-end gap-2"
      // A click on a button must not open the row, nor one on a dialog's
      // backdrop, which React passes up through the button that opened it.
      onClick={(event: MouseEvent) => {
        event.stopPropagation()
      }}
    >
      {record?.deleted === undefined ? (
        <>
          {children}
          <MoveToTrashButton />
        </>
      ) : (
        <>
          <RestoreButton />
          <PurgeButton />
        </>
      )}
    </div>
  )
}

/** Props of {@link TrashDataTable}. */
export interface TrashDataTableProps {
  /** The resource's own columns. */
  readonly children: ReactNode
  /** The buttons of a live record before „Törlés”, such as „Szerkesztés”. */
  readonly rowButtons?: ReactNode
}

/**
 * The table of the surrounding list.
 *
 * @param props - see {@link TrashDataTableProps}.
 * @returns the table.
 */
export function TrashDataTable({ children, rowButtons }: TrashDataTableProps) {
  const { data } = useListContext<TrashableRecord>()
  const showsTrash = data?.some(({ deleted }) => deleted !== undefined) === true
  return (
    <DataTable<TrashableRecord>
      bulkActionButtons={false}
      // Without one, ra-core opens the page that the account may see.
      rowClick={showsTrash ? false : undefined}
    >
      {children}
      {showsTrash ? (
        <>
          <DataTable.Col<TrashableRecord>
            label="trash.deleted_at"
            disableSort
            render={({ deleted }) => deleted && formatInstant(deleted.at)}
          />
          <DataTable.Col<TrashableRecord>
            label="trash.deleted_by"
            disableSort
            cellClassName="wrap-break-word whitespace-normal"
            render={({ deleted }) =>
              deleted && <ActorName actor={deleted.by} />
            }
          />
        </>
      ) : null}
      <DataTable.Col cellClassName="text-right">
        <RowButtons>{rowButtons}</RowButtons>
      </DataTable.Col>
    </DataTable>
  )
}
