/**
 * What `useTrashStep` does that the trash screens cannot show: a step that
 * ended in a sign-out is not reported as done, no page that is opened next
 * starts from rows or a record cached before the step, and none keeps rows
 * that it asked for before the step. The screens are in `trash.test.tsx`.
 */
import { act, renderHook, waitFor } from "@testing-library/react"
import {
  CoreAdminContext,
  TestMemoryRouter,
  testDataProvider,
  type AuthProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { describe, expect, it, vi } from "vitest"

import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { overtakenRead } from "@/test/overtaken-read"
import { held } from "@/test/saved-form"

import { useTrashStep, type TrashStep } from "./use-trash-step"

/** An invented label. */
const RECORD = { id: 2, name: "Sport" }

/**
 * Prepares a step of {@link RECORD} in ra-core's context.
 *
 * @param step - the step.
 * @param request - the data provider's method of the step.
 * @param authProvider - the auth provider, if the test signs out.
 * @returns the hook's result, its `onDone`, and the query client.
 */
function renderStep(
  step: TrashStep,
  request: () => Promise<{ data: object }>,
  authProvider?: AuthProvider
) {
  const queryClient = createAdminQueryClient()
  const onDone = vi.fn()
  const { result } = renderHook(
    () =>
      useTrashStep({
        step,
        resource: "labels",
        record: RECORD,
        onDone,
      }),
    {
      wrapper: ({ children }: { readonly children: ReactNode }) => (
        <TestMemoryRouter>
          <CoreAdminContext
            dataProvider={testDataProvider({ [step]: request } as never)}
            authProvider={authProvider}
            queryClient={queryClient}
          >
            {children}
          </CoreAdminContext>
        </TestMemoryRouter>
      ),
    }
  )
  return { result, onDone, queryClient }
}

describe("useTrashStep", () => {
  it("does not report a step as done that ended in a sign-out", async () => {
    // ra-core logs the rejected call, which the test setup would fail.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    // ra-core signs out on this refusal and then answers the call with
    // `{ data: {} }`, as if it had succeeded.
    const logout = vi.fn(async () => undefined)
    const { result, onDone } = renderStep(
      "delete",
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
      result.current.take(onOver)
    })
    await waitFor(() => expect(onOver).toHaveBeenCalledWith(false))
    expect(logout).toHaveBeenCalled()
    expect(onDone).not.toHaveBeenCalled()
  })

  it("drops what is cached of the resource's lists and of the record", async () => {
    const { result, onDone, queryClient } = renderStep("delete", async () => ({
      data: RECORD,
    }))
    const stale = [
      ["labels", "getList", { filter: {} }],
      ["labels", "getMany", { ids: ["2"] }],
      ["labels", "getManyReference", { id: 1 }],
      ["labels", "getOne", { id: "2" }],
      ["trash", "getList", { filter: {} }],
    ]
    const kept = [
      ["labels", "getOne", { id: "1" }],
      ["posts", "getList", { filter: {} }],
    ]
    for (const queryKey of [...stale, ...kept]) {
      queryClient.setQueryData(queryKey, "a gyorsítótárból")
    }
    act(() => {
      result.current.take()
    })
    await waitFor(() => expect(onDone).toHaveBeenCalledTimes(1))
    for (const queryKey of stale) {
      expect(queryClient.getQueryData(queryKey)).toBeUndefined()
    }
    for (const queryKey of kept) {
      expect(queryClient.getQueryData(queryKey)).toBe("a gyorsítótárból")
    }
  })

  it.each(["delete", "restore", "purge"] as const)(
    "reads what is on its way again after a %s",
    async (step) => {
      const { promise, letGo } = held<{ data: object }>()
      const { result, queryClient } = renderStep(step, () => promise)
      act(() => {
        result.current.take()
      })
      const pages = [
        overtakenRead(queryClient, ["labels", "getList", { filter: {} }]),
        overtakenRead(queryClient, ["labels", "getMany", { ids: ["2"] }]),
        overtakenRead(queryClient, ["trash", "getList", { filter: {} }]),
      ]
      letGo({ data: RECORD })
      await waitFor(() => expect(queryClient.isMutating()).toBe(0))
      for (const page of pages) {
        await page.expectNewAnswer()
      }
    }
  )
})
