/**
 * The parent that an edit form finds its record under in the tree beside it
 * (`useTreeParent` of `./tree-queries.ts`): what the kept tree says, at once
 * when it changes, and never a request of its own. The form that shows it is
 * tested on its screen in `src/resources/menu-items/MenuTree.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, renderHook, waitFor } from "@testing-library/react"
import { CoreAdminContext, testDataProvider, type DataProvider } from "ra-core"
import type { ReactNode } from "react"
import { describe, expect, it, vi } from "vitest"

import type { TreeRecord } from "./tree-model"
import { treeQueryKey, useTreeParent, useTreeRecords } from "./tree-queries"

/** Two top-level records, the second of which moves under the first. */
const FIRST: TreeRecord = { id: 1, parent_id: null, position: 0 }
const SECOND: TreeRecord = { id: 2, parent_id: null, position: 1 }
const UNDER_FIRST: TreeRecord = { id: 2, parent_id: 1, position: 0 }

/**
 * What the hooks need around them.
 *
 * @returns the provider's `getTree`, which answers the two records, the
 *   query client, and the wrapper.
 */
function setUp() {
  const getTree = vi.fn(() => Promise.resolve({ data: [FIRST, SECOND] }))
  const queryClient = new QueryClient()
  const wrapper = ({ children }: { readonly children: ReactNode }) => (
    <CoreAdminContext
      dataProvider={testDataProvider({ getTree } as Partial<DataProvider>)}
      queryClient={queryClient}
    >
      {children}
    </CoreAdminContext>
  )
  return { getTree, queryClient, wrapper }
}

describe("useTreeParent", () => {
  it("says nothing without a tree, and reads none, also when the tree is asked for again", async () => {
    const { getTree, queryClient, wrapper } = setUp()
    const { result } = renderHook(() => useTreeParent("probes", 2), { wrapper })
    expect(result.current).toBeUndefined()
    await act(() =>
      queryClient.invalidateQueries({ queryKey: treeQueryKey("probes") })
    )
    expect(result.current).toBeUndefined()
    expect(getTree).not.toHaveBeenCalled()
  })

  it("follows the tree that the screen beside it has read", async () => {
    const { getTree, queryClient, wrapper } = setUp()
    const { result } = renderHook(
      () => {
        useTreeRecords("probes")
        return useTreeParent("probes", 2)
      },
      { wrapper }
    )
    await waitFor(() => {
      expect(result.current).toBeNull()
    })
    act(() => {
      queryClient.setQueryData(treeQueryKey("probes"), [FIRST, UNDER_FIRST])
    })
    await waitFor(() => {
      expect(result.current).toEqual(FIRST)
    })
    // A tree without the record does not tell.
    act(() => {
      queryClient.setQueryData(treeQueryKey("probes"), [FIRST])
    })
    await waitFor(() => {
      expect(result.current).toBeUndefined()
    })
    expect(getTree).toHaveBeenCalledOnce()
  })
})
