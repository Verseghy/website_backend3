/**
 * What `useBulkTrashStep` does that the „Lomtár” screen cannot show: a step
 * that ended in a sign-out is not reported as done, and no page that is
 * opened next starts from what was cached before the step. The screen is in
 * `global-trash.test.tsx`, and the delete of a list's selected rows in
 * `delete-selected.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, renderHook, waitFor } from "@testing-library/react"
import {
  CoreAdminContext,
  TestMemoryRouter,
  testDataProvider,
  useNotificationContext,
  type AuthProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { describe, expect, it, vi } from "vitest"

import type { TrashStepOutcome } from "@/data-provider/trash-methods"

import { useBulkTrashStep, type BulkTrashRow } from "./use-bulk-trash-step"

/**
 * An invented trashed label.
 *
 * @param recordId - its id.
 * @returns its row.
 */
const label = (recordId: number): BulkTrashRow => ({
  recordId,
  resource: "labels",
  label: "Sport",
})

/**
 * Prepares the restore of the labels 2 and 3 in ra-core's context.
 *
 * @param restoreMany - the data provider's method.
 * @param authProvider - the auth provider, if the test signs out.
 * @returns the hook's result with ra-core's notices, and the query client.
 */
function renderRestore(
  restoreMany: () => Promise<{ data: TrashStepOutcome[] }>,
  authProvider?: AuthProvider
) {
  const queryClient = new QueryClient()
  const { result } = renderHook(
    () => ({
      step: useBulkTrashStep({
        step: "restore",
        rows: [label(2), label(3)],
        through: "trash",
      }),
      notices: useNotificationContext().notifications,
    }),
    {
      wrapper: ({ children }: { readonly children: ReactNode }) => (
        <TestMemoryRouter>
          <CoreAdminContext
            dataProvider={testDataProvider({ restoreMany } as never)}
            authProvider={authProvider}
            queryClient={queryClient}
          >
            {children}
          </CoreAdminContext>
        </TestMemoryRouter>
      ),
    }
  )
  return { result, queryClient }
}

describe("useBulkTrashStep", () => {
  it("does not report a step as done that ended in a sign-out", async () => {
    // ra-core logs the rejected call, which the test setup would fail.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    // ra-core signs out on this refusal and then answers the call with
    // `{ data: {} }`, as if it had succeeded.
    const logout = vi.fn(async () => undefined)
    const { result } = renderRestore(
      () => Promise.reject(new Error("A munkamenet véget ért.")),
      {
        login: async () => undefined,
        logout,
        checkAuth: async () => undefined,
        checkError: () => Promise.reject(),
        getPermissions: async () => undefined,
      }
    )
    const onOver = vi.fn()
    act(() => {
      result.current.step.take(onOver)
    })
    await waitFor(() => expect(onOver).toHaveBeenCalledWith(false))
    expect(logout).toHaveBeenCalled()
    expect(
      result.current.notices.filter(({ type }) => type === "success")
    ).toEqual([])
  })

  it("drops the cached lists, and the cached copies of the records it moved", async () => {
    const refusal = {
      error: "not_found",
      description: "",
      field: null,
      params: {},
    }
    const { result, queryClient } = renderRestore(async () => ({
      data: [
        { resource: "labels", id: 2, refusal: null },
        { resource: "labels", id: 3, refusal },
      ],
    }))
    const stale = [
      ["trash", "getList", { filter: {} }],
      ["labels", "getList", { filter: {} }],
      ["labels", "getMany", { ids: ["2"] }],
      ["labels", "getOne", { id: "2" }],
    ]
    const kept = [
      ["labels", "getOne", { id: "3" }],
      ["posts", "getList", { filter: {} }],
    ]
    for (const queryKey of [...stale, ...kept]) {
      queryClient.setQueryData(queryKey, "a gyorsítótárból")
    }
    const onOver = vi.fn()
    act(() => {
      result.current.step.take(onOver)
    })
    // One record was refused, so the step was not done for all of them.
    await waitFor(() => expect(onOver).toHaveBeenCalledWith(false))
    for (const queryKey of stale) {
      expect(queryClient.getQueryData(queryKey)).toBeUndefined()
    }
    for (const queryKey of kept) {
      expect(queryClient.getQueryData(queryKey)).toBe("a gyorsítótárból")
    }
  })
})
