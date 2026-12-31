/**
 * The trash of a resource (parity NEW-05, SHR-12, LBL-01; ADR 0011 §3, §6,
 * §8) on the first screens that have it, the labels', in the whole admin
 * over the fake admin API of `src/test/labels-admin.tsx`: the delete with its
 * question and its „Visszavonás”, the „Lomtár” filter, the restore and the
 * permanent delete, and who sees which. That a sign-out closes the notice
 * of a delete is in `src/auth/sign-out-flows.test.tsx`.
 */
import { onlineManager } from "@tanstack/react-query"
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { toast } from "sonner"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import { hu } from "@/i18n/hu"
import { accessChecksAnswered } from "@/test/access-checks"
import {
  DELETION,
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type LabelFixture,
} from "@/test/labels-admin"

/** Two live labels and two in the trash, all invented. */
const LABELS: readonly LabelFixture[] = [
  { id: 1, name: "Hírek", color: "#1E88E5" },
  { id: 2, name: "Sport", color: "#E53935" },
  { id: 3, name: "Régi ünnep", color: "#43A047", deleted: DELETION },
  {
    id: 4,
    name: "Régi tábor",
    color: "#43A047",
    deleted: { at: "2026-07-15T22:30:00Z", by: { kind: "system" } },
  },
]

/** What an account with `edit labels` may do (ADR 0007 §4). */
const EDITOR: AccessAction[] = [
  "list",
  "show",
  "create",
  "edit",
  "delete",
  "restore",
  "history",
]

/** What an admin may do: the permanent delete too. */
const ADMIN: AccessAction[] = [...EDITOR, "purge"]

/** The address of the list with „Lomtár” pressed. */
const TRASH = `/admin/labels?filter=${encodeURIComponent('{"trashed":true}')}`

const DELETE = hu.ra.action.delete
const RESTORE = hu.trash.restore.action
const PURGE = hu.trash.purge.action
const UNDO = hu.ra.action.undo

/**
 * Mounts the admin at `entry` with {@link LABELS}.
 *
 * @param entry - the initial path.
 * @param access - the account's actions on labels.
 * @returns as `mountLabelsAdmin`.
 */
function mount(entry: string, access: AccessAction[] = EDITOR) {
  return mountLabelsAdmin(entry, LABELS, {
    ...LABEL_EDITOR,
    access: { labels: access },
  })
}

/**
 * A label's row of the list.
 *
 * @param name - the label's name.
 * @returns the queries of the row, once it is shown.
 */
async function rowOf(name: string) {
  const cell = await screen.findByRole("cell", { name })
  return within(cell.closest("tr") as HTMLElement)
}

/**
 * Clicks a button of a label's row.
 *
 * @param name - the label's name.
 * @param button - the button's text.
 */
async function clickInRow(name: string, button: string): Promise<void> {
  const row = await rowOf(name)
  await userEvent.click(await row.findByRole("button", { name: button }))
}

/**
 * The open question.
 *
 * @returns the queries of the dialog.
 */
async function question() {
  return within(await screen.findByRole("dialog"))
}

/**
 * Answers the open question with yes.
 *
 * @param button - the text of its confirming button.
 */
async function confirm(button: string): Promise<void> {
  const dialog = await question()
  await userEvent.click(dialog.getByRole("button", { name: button }))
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

/**
 * Silences ra-core's log of a rejected data-provider call, which the test
 * setup would fail the test for.
 */
function expectLoggedRejection(): void {
  vi.spyOn(console, "error").mockImplementation(() => undefined)
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

afterEach(() => {
  onlineManager.setOnline(true)
})

describe("„Törlés” in a list", () => {
  it("asks first, and „Mégse” and the backdrop delete nothing and open no row", async () => {
    const { api, router } = mount("/admin/labels")
    await clickInRow("Sport", DELETE)
    const dialog = await question()
    expect(
      dialog.getByRole("heading", { name: "Törlöd ezt: „Sport”?" })
    ).toBeInTheDocument()
    expect(
      dialog.getByText("Az elem a lomtárba kerül, onnan visszaállítható.")
    ).toBeInTheDocument()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.cancel })
    )
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())

    await clickInRow("Sport", DELETE)
    await question()
    await userEvent.click(
      document.querySelector('[data-slot="dialog-overlay"]') as HTMLElement
    )
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    expect(api.steps).toEqual([])
    expect(router.state.location.pathname).toBe("/admin/labels")
  })

  it("moves the label to the trash once, and „Visszavonás” brings it back", async () => {
    const { api, router } = mount("/admin/labels")
    const answer = api.holdNextSave()
    await clickInRow("Sport", DELETE)
    await confirm(DELETE)
    // Nothing is said or done before the server has answered.
    const confirming = (await question()).getByRole("button", { name: DELETE })
    await waitFor(() => expect(confirming).toBeDisabled())
    expect(screen.queryByText("A lomtárba került: „Sport”.")).toBeNull()
    answer()
    expect(
      await screen.findByText("A lomtárba került: „Sport”.")
    ).toBeInTheDocument()
    await notListed("Sport")
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(api.steps).toEqual(["DELETE /labels/2"])

    await undo()
    expect(await screen.findByText("Visszaállítva: „Sport”.")).toBeVisible()
    await rowOf("Sport")
    expect(api.steps).toEqual(["DELETE /labels/2", "POST /labels/2/restore"])
    expect(router.state.location.pathname).toBe("/admin/labels")
  })

  it("keeps the „Visszavonás” of another delete when one is pressed", async () => {
    const { api } = mount("/admin/labels")
    for (const name of ["Hírek", "Sport"]) {
      await clickInRow(name, DELETE)
      await confirm(DELETE)
      await notListed(name)
    }
    const notice = async (name: string) => {
      const text = await screen.findByText(`A lomtárba került: „${name}”.`)
      return within(text.closest("[data-sonner-toast]") as HTMLElement)
    }
    const undoOf = async (name: string) =>
      (await notice(name)).findByRole("button", { name: UNDO, hidden: true })
    fireEvent.click(await undoOf("Sport"))
    await rowOf("Sport")
    // The undo closes its notice, which would go by itself after ten seconds.
    await waitFor(
      () => {
        expect(screen.queryByText("A lomtárba került: „Sport”.")).toBeNull()
      },
      { timeout: 5_000 }
    )
    fireEvent.click(await undoOf("Hírek"))
    await rowOf("Hírek")
    expect(api.steps.slice(2)).toEqual([
      "POST /labels/2/restore",
      "POST /labels/1/restore",
    ])
  })

  it("offers no „Visszavonás” to an account that may not restore", async () => {
    const { queryClient } = mount("/admin/labels", ["list", "delete"])
    await clickInRow("Sport", DELETE)
    await confirm(DELETE)
    await screen.findByText("A lomtárba került: „Sport”.")
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: UNDO })).toBeNull()
  })

  it("says why „Visszavonás” was refused, with the name in the way, until the notice is closed", async () => {
    expectLoggedRejection()
    const { api } = mount("/admin/labels")
    await clickInRow("Sport", DELETE)
    await confirm(DELETE)
    api.refuseNext(
      refusal(409, "label.restore_name_taken", null, { name: "SPORT" })
    )
    await undo()
    expect(
      await screen.findByText(
        hu.errors["label.restore_name_taken"].replace("%{name}", "SPORT")
      )
    ).toBeInTheDocument()
    expect(toast.getToasts()).toEqual([
      expect.objectContaining({ duration: Infinity, position: "top-center" }),
    ])
  })

  it("says why a delete was refused, for the usual time, and reads the list again", async () => {
    expectLoggedRejection()
    const { api } = mount("/admin/labels")
    await rowOf("Sport")
    const before = api.listQueries().length
    api.refuseNext(refusal(404, "not_found"))
    await clickInRow("Sport", DELETE)
    await confirm(DELETE)
    expect(await screen.findByText(hu.errors.not_found)).toBeInTheDocument()
    // Without a duration of its own the notice closes by itself.
    expect(toast.getToasts()).toEqual([
      expect.objectContaining({
        title: hu.errors.not_found,
        duration: undefined,
      }),
    ])
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    expect(api.listQueries().length).toBeGreaterThan(before)
    expect(screen.queryByRole("button", { name: UNDO })).toBeNull()
  })

  it("fails at once without a network, and is not sent later", async () => {
    expectLoggedRejection()
    const { api } = mount("/admin/labels")
    await rowOf("Sport")
    onlineManager.setOnline(false)
    api.refuseNext(() => {
      throw new TypeError("Failed to fetch")
    })
    await clickInRow("Sport", DELETE)
    await confirm(DELETE)
    expect(
      await screen.findByText(hu.ra.notification.http_error)
    ).toBeInTheDocument()
    onlineManager.setOnline(true)
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    expect(api.steps).toEqual(["DELETE /labels/2"])
  })
})

describe("„Törlés” on an edit page", () => {
  it("leads to the list, which takes the page's place in the history", async () => {
    const { api, router, queryClient } = mount("/admin/labels")
    await userEvent.click(await screen.findByRole("cell", { name: "Sport" }))
    await screen.findByRole("textbox", { name: /^Név/ })
    await userEvent.click(await screen.findByRole("button", { name: DELETE }))
    await confirm(DELETE)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/labels")
    })
    await rowOf("Hírek")
    expect(screen.queryByRole("cell", { name: "Sport" })).toBeNull()
    expect(await screen.findByRole("button", { name: UNDO })).toBeEnabled()
    expect(api.steps).toEqual(["DELETE /labels/2"])
    // ra-core would open the deleted label's form from its cached copy.
    expect(
      queryClient.getQueryData(["labels", "getOne", { id: "2" }])
    ).toBeUndefined()

    await router.navigate(-1)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/labels")
    })
  })

  it("brings the label back into the list whose first answer is still on its way", async () => {
    // The read that is given up ends in an `AbortError`, which ra-core logs
    // here alone: jsdom's `DOMException` is not Node's.
    expectLoggedRejection()
    const { api } = mount("/admin/labels/2")
    await userEvent.click(await screen.findByRole("button", { name: DELETE }))
    // The page that the delete leads to asks for the list before the undo, and
    // is answered after it.
    const olderAnswer = api.holdNextRead("/labels")
    await confirm(DELETE)
    await waitFor(() => expect(api.listQueries()).toHaveLength(1))
    await undo()
    await screen.findByText("Visszaállítva: „Sport”.")
    expect(api.steps).toEqual(["DELETE /labels/2", "POST /labels/2/restore"])
    olderAnswer()
    await rowOf("Hírek")
    await rowOf("Sport")
    expect(api.listQueries()).toHaveLength(2)
    // No notice says that a read failed.
    expect(toast.getToasts()).toEqual([
      expect.objectContaining({ title: "Visszaállítva: „Sport”." }),
    ])
  })

  it("leaves no form open on the copy that the list of the trash has cached", async () => {
    expectLoggedRejection()
    const { router, queryClient } = mount("/admin/labels/2")
    await screen.findByRole("textbox", { name: /^Név/ })
    await act(() => router.navigate("/admin/labels"))
    await clickInRow("Sport", DELETE)
    await confirm(DELETE)
    await notListed("Sport")
    await userEvent.click(
      await screen.findByRole("button", { name: hu.trash.name })
    )
    await rowOf("Sport")
    // ra-core caches every listed row for the edit pages.
    await waitFor(() => {
      expect(
        queryClient.getQueryData(["labels", "getOne", { id: "2" }])
      ).toHaveProperty("deleted")
    })

    await act(() => router.navigate("/admin/labels/2"))
    expect(await screen.findByText(hu.errors.not_found)).toBeInTheDocument()
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/labels")
    })
  })

  it("stays on the page when the delete is refused", async () => {
    expectLoggedRejection()
    const { api, router } = mount("/admin/labels/2")
    const button = await screen.findByRole("button", { name: DELETE })
    api.refuseNext(refusal(403, "forbidden"))
    await userEvent.click(button)
    await confirm(DELETE)
    expect(await screen.findByText(hu.errors.forbidden)).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/labels/2")
  })
})

describe("the „Lomtár” filter", () => {
  it("lists the trash with when and by whom, and the live labels when it is off", async () => {
    const { api } = mount("/admin/labels")
    await rowOf("Sport")
    expect(screen.queryByRole("columnheader", { name: "Törölve" })).toBeNull()
    const filter = await screen.findByRole("button", { name: hu.trash.name })
    expect(filter).toHaveAttribute("aria-pressed", "false")
    await userEvent.click(filter)

    const byEditor = await rowOf("Régi ünnep")
    expect(filter).toHaveAttribute("aria-pressed", "true")
    expect(api.listQueries()).toContain(
      "page=1&perPage=25&sort=name&order=ASC&trashed=true"
    )
    for (const column of ["Törölve", "Törölte"]) {
      const header = screen.getByRole("columnheader", { name: column })
      // The server does not sort on them.
      expect(within(header).queryByRole("button")).toBeNull()
    }
    expect(byEditor.getByText("2026. 11. 15. 09:30")).toBeInTheDocument()
    expect(byEditor.getByText(LABEL_EDITOR.name)).toBeInTheDocument()
    const bySystem = await rowOf("Régi tábor")
    expect(bySystem.getByText("2026. 07. 16. 00:30")).toBeInTheDocument()
    expect(bySystem.getByText(hu.history.actor.system)).toBeInTheDocument()
    expect(screen.queryByRole("cell", { name: "Sport" })).toBeNull()

    await userEvent.click(filter)
    await rowOf("Sport")
    expect(screen.queryByRole("cell", { name: "Régi ünnep" })).toBeNull()
  })

  it("offers a trashed label „Visszaállítás” only, and no row opens", async () => {
    const { api, router, queryClient } = mount(TRASH)
    const row = await rowOf("Régi ünnep")
    await row.findByRole("button", { name: RESTORE })
    await accessChecksAnswered(queryClient)
    expect(row.getAllByRole("button")).toHaveLength(1)
    expect(row.queryByRole("link")).toBeNull()
    await userEvent.click(row.getByText("Régi ünnep"))
    expect(router.state.location.pathname).toBe("/admin/labels")

    await clickInRow("Régi ünnep", RESTORE)
    expect(
      await screen.findByText("Visszaállítva: „Régi ünnep”.")
    ).toBeInTheDocument()
    await notListed("Régi ünnep")
    expect(api.steps).toEqual(["POST /labels/3/restore"])
  })

  it("lets an admin delete for good, after a question of its own", async () => {
    const { api } = mount(TRASH, ADMIN)
    await clickInRow("Régi ünnep", PURGE)
    const dialog = await question()
    expect(
      dialog.getByRole("heading", { name: "Végleg törlöd ezt: „Régi ünnep”?" })
    ).toBeInTheDocument()
    expect(dialog.getByText(hu.trash.purge.consequence)).toBeInTheDocument()
    expect(api.steps).toEqual([])
    await confirm(PURGE)
    expect(
      await screen.findByText("Véglegesen törölve: „Régi ünnep”.")
    ).toBeInTheDocument()
    await notListed("Régi ünnep")
    expect(api.steps).toEqual(["POST /labels/3/purge"])
    expect(screen.queryByRole("button", { name: UNDO })).toBeNull()
  })

  it("offers no live label a permanent delete, not even to an admin", async () => {
    const { queryClient } = mount("/admin/labels", ADMIN)
    await (await rowOf("Sport")).findByRole("button", { name: DELETE })
    await accessChecksAnswered(queryClient)
    for (const name of [PURGE, RESTORE]) {
      expect(screen.queryByRole("button", { name })).toBeNull()
    }
  })

  it("is not shown to an account that may not restore, nor is „Törlés”", async () => {
    const { queryClient } = mount("/admin/labels", ["list", "show", "edit"])
    await rowOf("Sport")
    await accessChecksAnswered(queryClient)
    for (const name of [hu.trash.name, DELETE]) {
      expect(screen.queryByRole("button", { name })).toBeNull()
    }
  })
})
