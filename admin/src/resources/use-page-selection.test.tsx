import { fireEvent, render, screen } from "@testing-library/react"
import {
  ListContextProvider,
  type Identifier,
  type ListControllerResult,
} from "ra-core"
import { useState } from "react"
import { describe, expect, it } from "vitest"

import { usePageSelection } from "./use-page-selection"

/** Shows the ids that the hook returns. */
function Selected() {
  const rows = usePageSelection()
  return <output>{rows.map(({ id }) => id).join(" ")}</output>
}

/**
 * A list with ra-core's selection, which knows nothing of pages.
 *
 * @param props.ids - the rows on screen, or `undefined` while none is loaded.
 * @param props.view - what the list shows, where it is not the default.
 * @returns what the hook returns, what the list counts, and a button that
 *   selects the rows 1 and 3, as the table's checkboxes would.
 */
function List({
  ids,
  view = {},
}: {
  readonly ids: readonly number[] | undefined
  readonly view?: Partial<ListControllerResult>
}) {
  const [selectedIds, setSelectedIds] = useState<Identifier[]>([])
  const value = {
    data: ids?.map((id) => ({ id })),
    selectedIds,
    onSelect: setSelectedIds,
    page: 1,
    perPage: 25,
    sort: { field: "id", order: "ASC" },
    filterValues: {},
    ...view,
  } as ListControllerResult
  return (
    <ListContextProvider value={value}>
      <Selected />
      <p>{`${selectedIds.length} kijelölve`}</p>
      <button onClick={() => setSelectedIds([1, 3])}>Kijelölés</button>
    </ListContextProvider>
  )
}

/** Selects the rows 1 and 3. */
function select(): void {
  fireEvent.click(screen.getByRole("button"))
}

/**
 * Checks the selection, as the hook returns it and as the list counts it.
 *
 * @param ids - the ids that must be selected.
 */
function expectSelected(...ids: number[]): void {
  expect(screen.getByRole("status")).toHaveTextContent(
    new RegExp(`^${ids.join(" ")}$`)
  )
  expect(screen.getByText(`${ids.length} kijelölve`)).toBeInTheDocument()
}

describe("usePageSelection", () => {
  it("returns the selected rows in the page's order", () => {
    render(<List ids={[3, 2, 1]} />)
    expectSelected()
    select()
    expectSelected(3, 1)
  })

  it.each<[string, Partial<ListControllerResult>]>([
    ["page", { page: 2 }],
    ["page size", { perPage: 50 }],
    ["order", { sort: { field: "id", order: "DESC" } }],
    ["filter", { filterValues: { q: "sport" } }],
  ])("empties the selection with another %s", (_, view) => {
    const { rerender } = render(<List ids={[1, 2, 3]} />)
    select()
    // The same rows with the same view keep it.
    rerender(<List ids={[1, 2, 3]} />)
    expectSelected(1, 3)
    rerender(<List ids={[1, 2, 3]} view={view} />)
    expectSelected()
  })

  it("drops a row that the list no longer has", () => {
    const { rerender } = render(<List ids={[1, 2, 3]} />)
    select()
    rerender(<List ids={[2, 3]} />)
    expectSelected(3)
    rerender(<List ids={undefined} />)
    expectSelected()
  })
})
