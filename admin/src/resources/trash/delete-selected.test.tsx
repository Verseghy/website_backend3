/**
 * The delete of a list's selected rows (ADR 0056) on the first list that has
 * it, the labels', in the whole admin over the fake admin API of
 * `src/test/labels-admin.tsx`: the question with the number of records, the
 * one „Visszavonás”, what the notice says when the server refuses some
 * records, when the selection empties, and who may select rows; and the
 * notices at the bottom, which stand above the toolbar while it is shown
 * (`src/components/notification-clearance/`).
 */
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import { hu } from "@/i18n/hu"
import { accessChecksAnswered } from "@/test/access-checks"
import {
  AFTER_NAVIGATION,
  DELETION,
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type LabelFixture,
} from "@/test/labels-admin"

import { LASTING_NOTICE } from "./refusal-notice"

/** Three live labels and one in the trash, all invented. */
const LABELS: readonly LabelFixture[] = [
  { id: 1, name: "Hírek", color: "#1E88E5" },
  { id: 2, name: "Sport", color: "#E53935" },
  { id: 3, name: "Zene", color: "#43A047" },
  { id: 4, name: "Régi ünnep", color: "#43A047", deleted: DELETION },
]

/** What an account with `edit labels` may do (ADR 0007 §4). */
const EDITOR: AccessAction[] = ["list", "show", "edit", "delete", "restore"]

const DELETE = hu.ra.action.delete
const UNDO = hu.ra.action.undo

/**
 * Mounts the admin at `entry`.
 *
 * @param entry - the initial path.
 * @param labels - the stored labels.
 * @param access - the account's actions on labels.
 * @returns as `mountLabelsAdmin`.
 */
function mount(
  entry = "/admin/labels",
  labels = LABELS,
  access: AccessAction[] = EDITOR
) {
  return mountLabelsAdmin(entry, labels, {
    ...LABEL_EDITOR,
    access: { labels: access },
  })
}

/**
 * A label's cell of the list.
 *
 * @param name - the label's name.
 * @returns the cell, once it is shown.
 */
const cellOf = (name: string) =>
  screen.findByRole("cell", { name }, AFTER_NAVIGATION)

/**
 * Selects rows.
 *
 * @param names - the labels' names.
 */
async function select(...names: string[]): Promise<void> {
  for (const name of names) {
    const row = within((await cellOf(name)).closest("tr") as HTMLElement)
    await userEvent.click(
      await row.findByRole("checkbox", { name: hu.ra.action.select_row })
    )
  }
}

/**
 * The toolbar of the selected rows.
 *
 * @param count - how many rows it must say are selected.
 * @returns its queries.
 */
async function toolbar(count: number) {
  const text = await screen.findByText(`${count} elem kijelölve`)
  return within(text.closest('[data-slot="card"]') as HTMLElement)
}

/** Waits until no row is selected. */
async function nothingSelected(): Promise<void> {
  await waitFor(() => {
    expect(screen.queryByText(/ elem kijelölve$/)).toBeNull()
  }, AFTER_NAVIGATION)
}

/**
 * Clicks „Törlés” in the toolbar.
 *
 * @param count - how many rows are selected.
 * @returns the queries of the open question.
 */
async function askToDelete(count: number) {
  const bar = await toolbar(count)
  await userEvent.click(await bar.findByRole("button", { name: DELETE }))
  return within(await screen.findByRole("dialog"))
}

/**
 * Deletes the selected rows.
 *
 * @param count - how many rows are selected.
 */
async function deleteSelected(count: number): Promise<void> {
  const dialog = await askToDelete(count)
  await userEvent.click(dialog.getByRole("button", { name: DELETE }))
}

/**
 * The notice with a text.
 *
 * @param text - the text.
 * @returns the notice, once it is shown.
 */
async function notice(text: string): Promise<HTMLElement> {
  const found = await screen.findByText(text)
  return found.closest("[data-sonner-toast]") as HTMLElement
}

/**
 * Clicks „Visszavonás”. Not with user-event, whose pointer events sonner
 * answers with `setPointerCapture`, which jsdom does not have.
 */
async function undo(): Promise<void> {
  fireEvent.click(await screen.findByRole("button", { name: UNDO }))
}

/**
 * Waits until a label is no longer listed.
 *
 * @param name - its name.
 */
async function notListed(name: string): Promise<void> {
  await waitFor(() => {
    expect(screen.queryByRole("cell", { name })).toBeNull()
  })
}

beforeEach(() => {
  // Both outlive a test: ra-core's store and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

describe("„Törlés” of the selected rows", () => {
  it("asks once with the number of records, and „Mégse” deletes nothing", async () => {
    const { api } = mount()
    await select("Hírek", "Zene")
    const dialog = await askToDelete(2)
    expect(
      dialog.getByRole("heading", {
        name: "Törlöd a kijelölt elemeket (2)?",
      })
    ).toBeInTheDocument()
    expect(
      dialog.getByText("Az elemek a lomtárba kerülnek, onnan visszaállíthatók.")
    ).toBeInTheDocument()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.cancel })
    )
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    expect(api.steps).toEqual([])
    await toolbar(2)
  })

  it("moves them with one request, and one „Visszavonás” restores them, the last first", async () => {
    const { api } = mount()
    const answer = api.holdNextSave()
    await select("Zene", "Hírek")
    await deleteSelected(2)
    // Nothing is said or done before the server has answered.
    await waitFor(() => expect(api.steps).toHaveLength(1))
    expect(screen.queryByText("2 elem a lomtárba került.")).toBeNull()
    answer()
    await notice("2 elem a lomtárba került.")
    await notListed("Hírek")
    await notListed("Zene")
    await nothingSelected()
    expect(screen.queryByRole("dialog")).toBeNull()

    await undo()
    expect(await screen.findByText("2 elem visszaállítva.")).toBeInTheDocument()
    await cellOf("Hírek")
    await cellOf("Zene")
    expect(api.steps).toEqual([
      "POST /labels/delete labels/1 labels/3",
      "POST /labels/restore labels/3 labels/1",
    ])
    await nothingSelected()
  })

  it("names a single selected record, as the delete of one row does", async () => {
    const { api } = mount()
    await select("Sport")
    const dialog = await askToDelete(1)
    expect(
      dialog.getByRole("heading", { name: "Törlöd ezt: „Sport”?" })
    ).toBeInTheDocument()
    await userEvent.click(dialog.getByRole("button", { name: DELETE }))
    await notice("A lomtárba került: „Sport”.")
    expect(api.steps).toEqual(["POST /labels/delete labels/2"])
  })

  it("says how many moved, and which were refused and why, and undoes only the first", async () => {
    const { api } = mount()
    const warning = vi.spyOn(toast, "warning")
    for (const [record, error] of [
      ["labels/1", "not_found"],
      ["labels/3", "label.from_a_newer_server"],
    ]) {
      api.refusedRecords.set(record, {
        error,
        description: "English text",
        field: null,
        params: {},
      })
    }
    await select("Hírek", "Sport", "Zene")
    await deleteSelected(3)

    const shown = await notice("A lomtárba került: „Sport”.")
    expect(shown).toHaveAttribute("data-type", "warning")
    // Out of the way of the toolbar, whose rows are the refused ones.
    expect(shown).toHaveAttribute("data-y-position", "top")
    // Only this notice names the refused records, so it stays until closed.
    expect(warning).toHaveBeenCalledExactlyOnceWith(
      expect.anything(),
      expect.objectContaining({ duration: Infinity })
    )
    expect(within(shown).getByText(hu.trash.delete.refused)).toBeInTheDocument()
    expect(
      within(shown)
        .getAllByRole("listitem")
        .map((item) => item.textContent)
    ).toEqual([
      `Címke: Hírek – ${hu.errors.not_found}`,
      // A code that this build does not know: the server's own text.
      "Címke: Zene – English text",
    ])
    await toolbar(2)

    api.refusedRecords.clear()
    await undo()
    await cellOf("Sport")
    expect(api.steps.at(-1)).toBe("POST /labels/restore labels/2")
  })

  it("offers no „Visszavonás” when every record was refused", async () => {
    const { api } = mount()
    const envelope = {
      error: "not_found",
      description: "d",
      field: null,
      params: {},
    }
    api.refusedRecords.set("labels/1", envelope)
    api.refusedRecords.set("labels/2", envelope)
    await select("Hírek", "Sport")
    await deleteSelected(2)
    const shown = await notice(hu.trash.delete.refused)
    expect(shown).toHaveAttribute("data-type", "error")
    expect(within(shown).getAllByRole("listitem")).toHaveLength(2)
    expect(screen.queryByRole("button", { name: UNDO })).toBeNull()
  })

  it("reads the access again after a record was refused as `forbidden`", async () => {
    const { api } = mount()
    api.refusedRecords.set("labels/1", {
      error: "forbidden",
      description: "d",
      field: null,
      params: {},
    })
    await select("Hírek", "Sport")
    api.me = { ...api.me, access: { labels: ["list"] } }
    await deleteSelected(2)
    await notice(hu.trash.delete.refused)
    // The account may no longer delete, so nothing can be selected.
    await waitFor(() => {
      expect(screen.queryAllByRole("checkbox")).toHaveLength(0)
    })
    expect(screen.queryByRole("button", { name: UNDO })).toBeNull()
    await cellOf("Hírek")
  })

  it("says why the whole request was refused, and reads the list again", async () => {
    // ra-core logs a rejected data-provider call.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = mount()
    await select("Hírek", "Sport")
    const before = api.listQueries().length
    api.refuseNext(refusal(403, "forbidden"))
    await deleteSelected(2)
    expect(await screen.findByText(hu.errors.forbidden)).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    expect(api.listQueries().length).toBeGreaterThan(before)
    expect(screen.queryByRole("button", { name: UNDO })).toBeNull()
  })

  it("leads to the page before when a whole last page was deleted", async () => {
    const labels = Array.from({ length: 27 }, (_, index) => ({
      id: index + 1,
      name: `Próbacímke ${index + 1}`,
      color: "#1E88E5",
    }))
    mount("/admin/labels?page=2&perPage=25&sort=name&order=ASC", labels)
    await cellOf("Próbacímke 27")
    await userEvent.click(
      await screen.findByRole("checkbox", { name: hu.ra.action.select_all })
    )
    await deleteSelected(2)
    await cellOf("Próbacímke 1")
    await undo()
    expect(
      await screen.findByText("1–25 / 27", {}, AFTER_NAVIGATION)
    ).toBeInTheDocument()
  })
})

describe("the selection of a list", () => {
  it("empties when the list shows another order or filter", async () => {
    mount()
    await select("Hírek", "Sport")
    await toolbar(2)
    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await nothingSelected()
    await select("Hírek")
    await toolbar(1)
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await cellOf("Régi ünnep")
    await nothingSelected()
  })

  it("is not offered in the trash", async () => {
    const { queryClient } = mount()
    await select("Hírek")
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await cellOf("Régi ünnep")
    await accessChecksAnswered(queryClient)
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0)
  })

  it("is not offered to an account that may not delete", async () => {
    const { queryClient } = mount("/admin/labels", LABELS, ["list", "edit"])
    await cellOf("Hírek")
    await accessChecksAnswered(queryClient)
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0)
  })

  it("stays out of the browser's store, while the list remembers its order", async () => {
    const { api, router } = mount()
    await select("Hírek")
    await toolbar(1)
    expect(JSON.stringify({ ...localStorage })).not.toContain("selectedIds")
    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await waitFor(() => {
      expect(api.listQueries().at(-1)).toContain("sort=color")
    }, AFTER_NAVIGATION)
    await select("Hírek")

    await act(() => router.navigate("/admin/labels/2"))
    await screen.findByRole("textbox", { name: /^Név/ }, AFTER_NAVIGATION)
    const before = api.listQueries().length
    await act(() => router.navigate("/admin/labels"))
    await cellOf("Hírek")
    await nothingSelected()
    await waitFor(() => {
      expect(api.listQueries().slice(before).at(-1)).toContain("sort=color")
    }, AFTER_NAVIGATION)
  })
})

describe("the notices beside the toolbar of the selected rows", () => {
  /** The height of the screen. */
  const SCREEN = 720

  beforeEach(() => {
    // jsdom lays nothing out: the toolbar stands 8 pixels above the bottom
    // edge of a 720-pixel screen, 54 pixels high, as in a 1280 × 720 window.
    // It computes no `bottom` from the toolbar's classes either, so the
    // screen is the root element's (NotificationClearance.test.tsx measures
    // a bar with a `bottom`).
    vi.spyOn(document.documentElement, "clientHeight", "get").mockReturnValue(
      SCREEN
    )
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
      function (this: HTMLElement) {
        const isToolbar =
          this.dataset.slot === "card" &&
          this.textContent?.includes(" elem kijelölve") === true
        const [top, height] = isToolbar ? [SCREEN - 62, 54] : [0, 0]
        const box = { x: 0, y: top, top, left: 0, width: 0, height }
        return { ...box, right: 0, bottom: top + height, toJSON: () => box }
      }
    )
  })

  /**
   * The bottom offsets of the notices that `shown` stands among, as sonner
   * applies them.
   *
   * @param shown - a notice.
   * @returns the offset of a wide and of a narrow window.
   */
  function offsetsOf(shown: HTMLElement) {
    const list = shown.closest<HTMLElement>("[data-sonner-toaster]")
    return [
      list?.style.getPropertyValue("--offset-bottom"),
      list?.style.getPropertyValue("--mobile-offset-bottom"),
    ]
  }

  it("stand above it while rows are selected, a row's delete with its „Visszavonás” included, and go back down without it", async () => {
    const { api } = mount()
    const row = within((await cellOf("Hírek")).closest("tr") as HTMLElement)
    await userEvent.click(await row.findByRole("button", { name: DELETE }))
    const dialog = within(await screen.findByRole("dialog"))
    await userEvent.click(dialog.getByRole("button", { name: DELETE }))
    const shown = await notice("A lomtárba került: „Hírek”.")
    expect(shown).toHaveAttribute("data-y-position", "bottom")
    expect(offsetsOf(shown)).toEqual(["24px", "16px"])

    // The toolbar's 62 pixels on top of sonner's own offsets.
    await select("Sport", "Zene")
    await waitFor(() => {
      expect(offsetsOf(shown)).toEqual(["86px", "78px"])
    })
    await toolbar(2)
    expect(within(shown).getByRole("button", { name: UNDO })).toBeEnabled()

    // The toolbar's „Törlés” deletes beside the open notice, and once
    // its rows are gone, the notices go back down.
    await deleteSelected(2)
    const both = await notice("2 elem a lomtárba került.")
    expect(api.steps).toEqual([
      "DELETE /labels/1",
      "POST /labels/delete labels/2 labels/3",
    ])
    await nothingSelected()
    await waitFor(() => {
      expect(offsetsOf(both)).toEqual(["24px", "16px"])
    })
  })

  it("go back down when the selection is cleared", async () => {
    mount()
    await select("Hírek")
    const bar = await toolbar(1)
    act(() => {
      toast("Próba")
    })
    const shown = await notice("Próba")
    await waitFor(() => {
      expect(offsetsOf(shown)).toEqual(["86px", "78px"])
    })
    await userEvent.click(
      bar.getByRole("button", { name: hu.ra.action.unselect })
    )
    await nothingSelected()
    await waitFor(() => {
      expect(offsetsOf(shown)).toEqual(["24px", "16px"])
    })
  })

  it("at the top, the lasting ones, stay where they are", async () => {
    mount()
    await select("Hírek")
    await toolbar(1)
    // A lasting notice, as a refused step shows it.
    act(() => {
      toast.error("Hosszú", LASTING_NOTICE)
    })
    const shown = await notice("Hosszú")
    expect(shown).toHaveAttribute("data-y-position", "top")
    const list = shown.closest<HTMLElement>("[data-sonner-toaster]")
    expect(list?.style.getPropertyValue("--offset-top")).toBe("24px")
  })
})
