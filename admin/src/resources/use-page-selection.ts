/**
 * The selected rows of a list with bulk actions: rows of the page on screen,
 * and no others.
 *
 * ra-core keeps a selection across pages, sorts and, in the browser's store,
 * visits, so a bulk action could reach records that nobody sees. Here the
 * selection empties when the list shows another page, page size, order or
 * filter, and a row that the list no longer has leaves it. A page has at most
 * 100 rows, which is also the most that a bulk request takes.
 *
 * The selection must also stay out of the browser's store, which every tab
 * shares: the table stands in a `LocalSelection`, or the list passes
 * `storeKey={false}`, which makes it forget its page and filters too.
 */
import { useListContext, type RaRecord } from "ra-core"
import { useEffect } from "react"

/**
 * Keeps the surrounding list's selection to the page on screen.
 *
 * @returns the selected rows, in the page's order.
 */
export function usePageSelection<
  RecordType extends RaRecord = RaRecord,
>(): RecordType[] {
  const { data, selectedIds, onSelect, page, perPage, sort, filterValues } =
    useListContext<RecordType>()
  const shown = JSON.stringify([page, perPage, sort, filterValues])
  const selected = (data ?? []).filter(({ id }) => selectedIds.includes(id))

  useEffect(() => {
    onSelect([])
  }, [shown, onSelect])

  useEffect(() => {
    // ra-core keeps the old rows on screen, where they can be selected, until
    // the new ones arrive.
    if (selected.length !== selectedIds.length) {
      onSelect(selected.map(({ id }) => id))
    }
  })

  return selected
}
