/**
 * What `useBulkTrashStep` does that the „Lomtár” screen cannot show: a step
 * that ended in a sign-out is not reported as done, and no page that is
 * opened next starts from what was cached before the step, or keeps what it
 * asked for before the step. The screen is in `global-trash.test.tsx`, and the delete of a list's selected rows in
 * `delete-selected.test.tsx`. Also the names that the steps' questions and
 * notices give a record, `trashRowLabel` and `useTrashRowName`, for every
 * kind of label (research: DECISIONS R66 (D304)).
 */
import { act, renderHook, waitFor } from "@testing-library/react"
import fc from "fast-check"
import {
  CoreAdminContext,
  TestMemoryRouter,
  testDataProvider,
  useNotificationContext,
  type AuthProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { describe, expect, it, vi } from "vitest"

import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import type { TrashStepOutcome } from "@/data-provider/trash-methods"
import { createI18nProvider } from "@/i18n/provider"
import { CANTEEN_DAYS_RESOURCE } from "@/resources/canteen-days/canteen-day-handlers"
import { overtakenRead } from "@/test/overtaken-read"

import {
  trashRowLabel,
  useBulkTrashStep,
  useTrashRowName,
  type BulkTrashRow,
} from "./use-bulk-trash-step"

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
  const queryClient = createAdminQueryClient()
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

  it("reads what is on its way again", async () => {
    const { result, queryClient } = renderRestore(async () => ({
      data: [
        { resource: "labels", id: 2, refusal: null },
        { resource: "labels", id: 3, refusal: null },
      ],
    }))
    const pages = [
      overtakenRead(queryClient, ["trash", "getList", { filter: {} }]),
      overtakenRead(queryClient, ["labels", "getList", { filter: {} }]),
      overtakenRead(queryClient, ["labels", "getMany", { ids: ["2"] }]),
    ]
    const onOver = vi.fn()
    act(() => {
      result.current.step.take(onOver)
    })
    await waitFor(() => expect(onOver).toHaveBeenCalledWith(true))
    for (const page of pages) {
      await page.expectNewAnswer()
    }
  })
})

describe("trashRowLabel", () => {
  it("names a canteen day by its day as ADR 0021 §5 writes it (D304)", () => {
    // The server labels a canteen day with `YYYY-MM-DD` (research:
    // DECISIONS R65 (D291)).
    expect(
      trashRowLabel({
        resource: CANTEEN_DAYS_RESOURCE,
        recordId: 7,
        label: "2026-09-01",
      })
    ).toBe("2026. 09. 01.")
  })

  it("keeps a canteen day's label that a screen has written already", () => {
    // The canteen day list's own trash steps name a day so.
    expect(
      trashRowLabel({
        resource: CANTEEN_DAYS_RESOURCE,
        recordId: 7,
        label: "2026. 09. 01.",
      })
    ).toBe("2026. 09. 01.")
  })

  it("names a record of another type by its label as the server sent it", () => {
    expect(
      trashRowLabel({ resource: "labels", recordId: 3, label: "Sport" })
    ).toBe("Sport")
    // Only a canteen day's label is a day to write anew.
    expect(
      trashRowLabel({ resource: "posts", recordId: 9, label: "2026-09-01" })
    ).toBe("2026-09-01")
  })

  it("names a record without a label by its id, as the trash names people", () => {
    expect(trashRowLabel({ resource: "users", recordId: 5, label: null })).toBe(
      "#5"
    )
    expect(
      trashRowLabel({
        resource: CANTEEN_DAYS_RESOURCE,
        recordId: 7,
        label: null,
      })
    ).toBe("#7")
  })

  it("names every record without a label by its id, and keeps every label of another type", () => {
    fc.assert(
      fc.property(fc.string(), fc.nat(), (resource, recordId) => {
        expect(trashRowLabel({ resource, recordId, label: null })).toBe(
          `#${recordId}`
        )
      })
    )
    fc.assert(
      fc.property(
        fc.string().filter((type) => type !== CANTEEN_DAYS_RESOURCE),
        fc.nat(),
        fc.string(),
        (resource, recordId, text) => {
          expect(trashRowLabel({ resource, recordId, label: text })).toBe(text)
        }
      )
    )
  })
})

describe("useTrashRowName", () => {
  /**
   * The hook in ra-core's context with the Hungarian messages.
   *
   * @returns the function that the hook gives, and the message keys that it
   *   asked for and `hu.ts` lacks, which the test expects to be none.
   */
  function renderName() {
    const missingKeys: string[] = []
    const i18nProvider = createI18nProvider({
      reportMissingKeys: true,
      onMissingKey: (key) => {
        missingKeys.push(key)
      },
    })
    const { result } = renderHook(() => useTrashRowName(), {
      wrapper: ({ children }: { readonly children: ReactNode }) => (
        <TestMemoryRouter>
          <CoreAdminContext
            dataProvider={testDataProvider()}
            i18nProvider={i18nProvider}
          >
            {children}
          </CoreAdminContext>
        </TestMemoryRouter>
      ),
    })
    return { nameOf: result.current, missingKeys }
  }

  it("names a record by its type and its label, a canteen day by its day (D304)", () => {
    const { nameOf, missingKeys } = renderName()
    // The name that a refused step's notice gives each record.
    expect(
      nameOf({
        resource: CANTEEN_DAYS_RESOURCE,
        recordId: 7,
        label: "2026-09-01",
      })
    ).toBe("Menzanap: 2026. 09. 01.")
    expect(nameOf(label(3))).toBe("Címke: Sport")
    expect(nameOf({ resource: "users", recordId: 5, label: null })).toBe(
      "Felhasználó: #5"
    )
    expect(missingKeys).toEqual([])
  })
})
