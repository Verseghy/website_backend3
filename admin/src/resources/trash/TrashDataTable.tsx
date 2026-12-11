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
 * - Live rows can be selected and deleted together (ADR 0056) by an account
 *   that may delete records of the resource. Rows of the trash cannot: the
 *   global trash restores and purges several at once. The selection is of the
 *   page on screen (`usePageSelection`) and of this tab (`LocalSelection`).
 *   A resource may add its own buttons for the selected live rows, such as
 *   the accounts' „Deaktiválás”, before „Törlés”; with them the rows can be
 *   selected also by an account that may not delete, and each button decides
 *   for itself whether it shows.
 */
import {
  useCanAccess,
  useListContext,
  useRecordContext,
  useResourceContext,
  type RaRecord,
} from "ra-core"
import type { MouseEvent, ReactNode } from "react"

import type { DeletionResponse } from "@/bindings/DeletionResponse"
import { DataTable } from "@/components/admin"
import { formatInstant } from "@/i18n/dates"
import type { MessageKey } from "@/i18n/keys"
import { ActorName } from "@/resources/ActorName"
import { LocalSelection } from "@/resources/LocalSelection"
import { usePageSelection } from "@/resources/use-page-selection"

import { DeleteSelectedButton } from "./DeleteSelectedButton"
import {
  MoveToTrashButton,
  PurgeButton,
  RestoreButton,
  type DeleteConsequence,
} from "./TrashButtons"

/** A record of a resource with a trash. */
export interface TrashableRecord extends RaRecord {
  /** When and by whom it was deleted; only a row of the trash has it. */
  readonly deleted?: DeletionResponse
}

/**
 * The buttons of one row.
 *
 * @param props.children - the resource's own buttons of a live record.
 * @param props.consequence - what the question of „Törlés” says will happen.
 * @param props.purgeConsequence - what the question of „Végleges törlés”
 *   says will happen.
 * @returns the buttons of a live or of a trashed record.
 */
function RowButtons({
  children,
  consequence,
  purgeConsequence,
}: {
  readonly children: ReactNode
  readonly consequence?: DeleteConsequence
  readonly purgeConsequence?: MessageKey
}) {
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
          <MoveToTrashButton consequence={consequence} />
        </>
      ) : (
        <>
          <RestoreButton />
          <PurgeButton consequence={purgeConsequence} />
        </>
      )}
    </div>
  )
}

/** Props of {@link TrashDataTable}. */
export interface TrashDataTableProps<
  RecordType extends TrashableRecord = TrashableRecord,
> {
  /** The resource's own columns. */
  readonly children: ReactNode
  /** The buttons of a live record before „Törlés”, such as „Szerkesztés”. */
  readonly rowButtons?: ReactNode
  /**
   * The resource's own buttons for the selected live rows, before „Törlés”.
   *
   * @param selected - the selected rows of the page on screen; empty while
   *   none is, when the toolbar is hidden.
   * @returns the buttons, each of which shows only when it may.
   */
  readonly bulkButtons?: (selected: readonly RecordType[]) => ReactNode
  /**
   * What the questions of „Törlés”, of a row and of the selected rows, say
   * will happen; by default that the records go to the trash.
   */
  readonly deleteConsequence?: DeleteConsequence
  /**
   * What the question of „Végleges törlés” of a row says will happen, with
   * the record's `name` and `id`; by default that the record and its
   * earlier versions are deleted. A resource whose permanent delete keeps
   * the record says what it does instead, as the accounts' anonymisation
   * (ADR 0011 §6).
   */
  readonly purgeConsequence?: MessageKey
}

/**
 * The table of the surrounding list.
 *
 * @param props - see {@link TrashDataTableProps}.
 * @returns the table, with the toolbar of the selected rows.
 */
export function TrashDataTable<
  RecordType extends TrashableRecord = TrashableRecord,
>(props: TrashDataTableProps<RecordType>) {
  return (
    <LocalSelection>
      <TrashTable<RecordType> {...props} />
    </LocalSelection>
  )
}

/**
 * {@link TrashDataTable} inside its selection.
 *
 * @param props - see {@link TrashDataTableProps}.
 * @returns the table, with the toolbar of the selected rows.
 * @throws {Error} outside a resource context, a mistake in the screen.
 */
function TrashTable<RecordType extends TrashableRecord>({
  children,
  rowButtons,
  bulkButtons,
  deleteConsequence,
  purgeConsequence,
}: TrashDataTableProps<RecordType>) {
  const resource = useResourceContext()
  if (resource === undefined) {
    throw new Error(
      "A TrashDataTable needs a resource context: use it in a list."
    )
  }
  const { data } = useListContext<RecordType>()
  const selected = usePageSelection<RecordType>()
  const { canAccess } = useCanAccess({ action: "delete", resource })
  const showsTrash = data?.some(({ deleted }) => deleted !== undefined) === true
  const mayDelete = canAccess === true
  return (
    <DataTable<RecordType>
      bulkActionButtons={
        !showsTrash && (mayDelete || bulkButtons !== undefined) ? (
          <>
            {bulkButtons?.(selected)}
            {mayDelete ? (
              <DeleteSelectedButton
                resource={resource}
                records={selected}
                consequence={deleteConsequence}
              />
            ) : null}
          </>
        ) : (
          false
        )
      }
      // Without one, ra-core opens the page that the account may see.
      rowClick={showsTrash ? false : undefined}
    >
      {children}
      {showsTrash ? (
        <>
          <DataTable.Col<RecordType>
            label="trash.deleted_at"
            disableSort
            render={({ deleted }) => deleted && formatInstant(deleted.at)}
          />
          <DataTable.Col<RecordType>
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
        <RowButtons
          consequence={deleteConsequence}
          purgeConsequence={purgeConsequence}
        >
          {rowButtons}
        </RowButtons>
      </DataTable.Col>
    </DataTable>
  )
}
