/**
 * A list's selected rows, kept in the memory of the open page.
 *
 * ra-core keeps a list's selection in the browser's store, under the same
 * setting as its page, order and filters (`storeKey`). The store is shared by
 * all tabs, so a second tab with the same list would change what a bulk
 * delete in the first one takes. `storeKey={false}` turns both off, and then
 * the list also forgets its search and its page when the editor comes back
 * from a record. Inside this component only the selection is local.
 */
import {
  ListContextProvider,
  useListContext,
  useRecordSelection,
  type RaRecord,
} from "ra-core"
import type { ReactNode } from "react"

/**
 * Gives the surrounding list a selection of its own.
 *
 * @param props.children - the list's table, with the toolbar of its selected
 *   rows.
 * @returns the children, in the list's context with the local selection.
 */
export function LocalSelection<RecordType extends RaRecord = RaRecord>({
  children,
}: {
  readonly children: ReactNode
}) {
  const list = useListContext<RecordType>()
  const [selectedIds, { select, toggle, clearSelection }] =
    useRecordSelection<RecordType>({ disableSyncWithStore: true })
  return (
    <ListContextProvider
      value={{
        ...list,
        selectedIds,
        onSelect: select,
        onToggleItem: toggle,
        onUnselectItems: clearSelection,
      }}
    >
      {children}
    </ListContextProvider>
  )
}
