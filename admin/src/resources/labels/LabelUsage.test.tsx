/**
 * The warning of a label's delete (parity LBL-04; ADR 0011 §3), in the whole
 * admin over the fake admin API of `src/test/labels-admin.tsx`: the question
 * about one label, in its row, on its edit page and for one selected row,
 * says how many live posts use it, read when the question opens and never
 * kept after it closes; the question about several selected labels says how
 * many use at least one of them, each post once (ADR 0056 §3, §4); one
 * sentence serves every number, 0 included; a read that fails says so and
 * leaves the delete possible; and a read that ended in a sign-out shows
 * nothing.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { CoreAdminContext, TestMemoryRouter, testDataProvider } from "ra-core"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import { hu } from "@/i18n/hu"
import {
  AFTER_NAVIGATION,
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type LabelFixture,
} from "@/test/labels-admin"

import {
  LabelUsageWarning,
  LabelsUsageWarning,
  answeredUsage,
} from "./LabelUsage"

/** Three live labels, all invented. */
const LABELS: readonly LabelFixture[] = [
  { id: 1, name: "Hírek", color: "#1E88E5" },
  { id: 2, name: "Sport", color: "#E53935" },
  { id: 3, name: "Zene", color: "#43A047" },
]

/** What an account with `edit labels` may do (ADR 0007 §4). */
const EDITOR: AccessAction[] = [
  "list",
  "show",
  "create",
  "edit",
  "delete",
  "restore",
]

const DELETE = hu.ra.action.delete

/**
 * The ids of `count` posts from `first` on.
 *
 * @param first - the first post's id.
 * @param count - how many.
 * @returns the ids.
 */
function posts(first: number, count: number): number[] {
  return Array.from({ length: count }, (_, index) => first + index)
}

/**
 * What the question about one label says of `count` live posts.
 *
 * @param count - how many.
 * @returns the warning.
 */
const livePosts = (count: number) =>
  `Ezt a címkét ${String(count)} élő bejegyzés használja.`

/**
 * What the question about several labels says of `count` live posts.
 *
 * @param count - how many.
 * @returns the warning.
 */
const livePostsOfMany = (count: number) =>
  `A kijelölt címkéket ${String(count)} élő bejegyzés használja.`

/**
 * Mounts the admin at `entry`, with the live posts 1 to 3 on „Hírek”, 3 to
 * 14 on „Sport” (12, one of them shared) and none on „Zene”.
 *
 * @param entry - the initial path.
 * @returns as `mountLabelsAdmin`.
 */
function mount(entry = "/admin/labels") {
  const mounted = mountLabelsAdmin(entry, LABELS, {
    ...LABEL_EDITOR,
    access: { labels: EDITOR },
  })
  mounted.api.usage.set(1, posts(1, 3))
  mounted.api.usage.set(2, posts(3, 12))
  return mounted
}

/**
 * A label's row of the list.
 *
 * @param name - the label's name.
 * @returns the queries of the row, once it is shown.
 */
async function rowOf(name: string) {
  const cell = await screen.findByRole("cell", { name }, AFTER_NAVIGATION)
  return within(cell.closest("tr") as HTMLElement)
}

/**
 * Opens the question of a row's „Törlés”.
 *
 * @param name - the label's name.
 * @returns the queries of the open question.
 */
async function askInRow(name: string) {
  const row = await rowOf(name)
  await userEvent.click(await row.findByRole("button", { name: DELETE }))
  return within(await screen.findByRole("dialog"))
}

/**
 * Selects rows and opens the question of the toolbar's „Törlés”.
 *
 * @param names - the labels' names.
 * @returns the queries of the open question.
 */
async function askForSelected(...names: string[]) {
  for (const name of names) {
    const row = await rowOf(name)
    await userEvent.click(
      await row.findByRole("checkbox", { name: hu.ra.action.select_row })
    )
  }
  return askForSelection(names.length)
}

/**
 * Opens the question of the toolbar's „Törlés” of the selected rows.
 *
 * @param count - how many rows are selected.
 * @returns the queries of the open question.
 */
async function askForSelection(count: number) {
  const text = await screen.findByText(`${String(count)} elem kijelölve`)
  const bar = within(text.closest('[data-slot="card"]') as HTMLElement)
  await userEvent.click(await bar.findByRole("button", { name: DELETE }))
  return within(await screen.findByRole("dialog"))
}

/** Closes the open question with „Mégse”. */
async function cancel(): Promise<void> {
  const dialog = within(screen.getByRole("dialog"))
  await userEvent.click(
    dialog.getByRole("button", { name: hu.ra.action.cancel })
  )
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("the question of a label's delete", () => {
  it("says how many live posts use the label, read only when it opens", async () => {
    const { api } = mount()
    await rowOf("Sport")
    expect(api.usageReads()).toEqual([])

    const dialog = await askInRow("Sport")
    expect(await dialog.findByText(livePosts(12))).toHaveAttribute(
      "role",
      "status"
    )
    // The question still says what the delete does.
    expect(
      dialog.getByText("Az elem a lomtárba kerül, onnan visszaállítható.")
    ).toBeInTheDocument()
    expect(api.usageReads()).toEqual([2])
  })

  it("keeps no number once it closes, and shows the new one of the next opening", async () => {
    const { api } = mount()
    await askInRow("Sport")
    await screen.findByText(livePosts(12))
    await cancel()

    // A post was labelled meanwhile; its answer is held back.
    api.usage.set(2, posts(3, 13))
    const letGo = api.holdNextUsage()
    const dialog = await askInRow("Sport")
    await waitFor(() => expect(api.usageReads()).toEqual([2, 2]))
    // Nothing of the first opening is shown while the new number is read.
    expect(dialog.getByRole("status")).toBeEmptyDOMElement()
    expect(dialog.queryByText(livePosts(12))).toBeNull()
    letGo()
    expect(await dialog.findByText(livePosts(13))).toBeInTheDocument()
  })

  it("says the number when no live post uses the label, with the same sentence", async () => {
    mount()
    const dialog = await askInRow("Zene")
    expect(await dialog.findByText(livePosts(0))).toBeInTheDocument()
  })

  it("deletes after the warning, and the label goes to the trash", async () => {
    const { api } = mount()
    const dialog = await askInRow("Sport")
    await dialog.findByText(livePosts(12))
    await userEvent.click(dialog.getByRole("button", { name: DELETE }))
    expect(
      await screen.findByText("A lomtárba került: „Sport”.")
    ).toBeInTheDocument()
    expect(api.steps).toEqual(["DELETE /labels/2"])
  })

  it("says that the number could not be read, and still deletes", async () => {
    // ra-core logs the rejected call, which the test setup would fail.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = mount()
    api.refuseNextUsage(refusal(500, "internal_error"))
    const dialog = await askInRow("Sport")
    expect(
      await dialog.findByText(
        "Nem sikerült lekérdezni, hány élő bejegyzés használja ezt a címkét."
      )
    ).toBeInTheDocument()
    await userEvent.click(dialog.getByRole("button", { name: DELETE }))
    expect(
      await screen.findByText("A lomtárba került: „Sport”.")
    ).toBeInTheDocument()
    expect(api.steps).toEqual(["DELETE /labels/2"])
  })

  it("warns on the edit page too", async () => {
    const { api } = mount("/admin/labels/2")
    await screen.findByRole("textbox", { name: /^Név/ }, AFTER_NAVIGATION)
    await userEvent.click(await screen.findByRole("button", { name: DELETE }))
    const dialog = within(await screen.findByRole("dialog"))
    expect(await dialog.findByText(livePosts(12))).toBeInTheDocument()
    expect(api.usageReads()).toEqual([2])
  })

  it("warns for one selected row, as its own „Törlés” does", async () => {
    const { api } = mount()
    const dialog = await askForSelected("Sport")
    expect(await dialog.findByText(livePosts(12))).toBeInTheDocument()
    expect(api.usageReads()).toEqual([2])
    expect(api.usageOfManyReads()).toEqual([])
  })
})

describe("the question of a delete of several selected labels", () => {
  it("gives their number and the live posts that use at least one, each once", async () => {
    const { api } = mount()
    const dialog = await askForSelected("Hírek", "Sport")
    expect(
      dialog.getByRole("heading", {
        name: "Törlöd a kijelölt elemeket (2)?",
      })
    ).toBeInTheDocument()
    expect(
      dialog.getByText("Az elemek a lomtárba kerülnek, onnan visszaállíthatók.")
    ).toBeInTheDocument()
    // 3 and 12 posts, one of them on both: 14, not 15.
    expect(await dialog.findByText(livePostsOfMany(14))).toHaveAttribute(
      "role",
      "status"
    )
    expect(api.usageOfManyReads()).toEqual([[1, 2]])
    expect(api.usageReads()).toEqual([])
  })

  it("reads the number of the moment at each opening, 0 included", async () => {
    const { api } = mount()
    let dialog = await askForSelected("Hírek", "Zene")
    expect(await dialog.findByText(livePostsOfMany(3))).toBeInTheDocument()
    await cancel()

    // The posts of „Hírek” went to the trash meanwhile.
    api.usage.delete(1)
    const letGo = api.holdNextUsage()
    dialog = await askForSelection(2)
    await waitFor(() => expect(api.usageOfManyReads()).toHaveLength(2))
    expect(dialog.getByRole("status")).toBeEmptyDOMElement()
    letGo()
    expect(await dialog.findByText(livePostsOfMany(0))).toBeInTheDocument()
    expect(api.usageOfManyReads()).toEqual([
      [1, 3],
      [1, 3],
    ])
  })

  it("says that the number could not be read, and still deletes them", async () => {
    // ra-core logs the rejected call, which the test setup would fail.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = mount()
    api.refuseNextUsage(refusal(500, "internal_error"))
    const dialog = await askForSelected("Hírek", "Sport")
    expect(
      await dialog.findByText(
        "Nem sikerült lekérdezni, hány élő bejegyzés használja a kijelölt címkéket."
      )
    ).toBeInTheDocument()
    await userEvent.click(dialog.getByRole("button", { name: DELETE }))
    expect(
      await screen.findByText("2 elem a lomtárba került.")
    ).toBeInTheDocument()
    expect(api.steps).toEqual(["POST /labels/delete labels/1 labels/2"])
  })
})

describe("a read that ended in a sign-out", () => {
  it("is an empty answer, which shows no number", () => {
    expect(answeredUsage({})).toBeNull()
    expect(answeredUsage({ live_posts: 0 })).toBe(0)
    expect(answeredUsage({ live_posts: 12 })).toBe(12)
  })

  it.each([
    ["one label", "getLabelUsage"],
    ["several labels", "getLabelUsageOfMany"],
  ] as const)(
    "shows neither a number nor a failure in the question about %s",
    async (_what, method) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`,
      // as if it had succeeded (`useDataProvider`; `use-trash-step.test.tsx`
      // signs out for real). The sign-out then leaves the page.
      const read = vi.fn(async () => ({ data: {} }))
      const queryClient = new QueryClient()
      render(
        <TestMemoryRouter>
          <CoreAdminContext
            dataProvider={testDataProvider({ [method]: read } as never)}
            queryClient={queryClient}
          >
            {method === "getLabelUsage" ? (
              <LabelUsageWarning resource="labels" id={2} />
            ) : (
              <LabelsUsageWarning resource="labels" ids={[1, 2]} />
            )}
          </CoreAdminContext>
        </TestMemoryRouter>
      )
      // The read settles as a success, not as a failure, with no number.
      await waitFor(() =>
        expect(
          queryClient
            .getQueryCache()
            .findAll({ queryKey: ["labels", "usage"] })
            .map((query) => [query.state.status, query.state.data])
        ).toEqual([["success", null]])
      )
      expect(read).toHaveBeenCalledTimes(1)
      expect(screen.getByRole("status")).toBeEmptyDOMElement()
    }
  )
})
