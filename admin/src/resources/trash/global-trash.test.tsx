/**
 * The „Lomtár” screen (parity NEW-05; ADR 0011 §6, §8) in the whole admin
 * over the fake admin API of `src/test/labels-admin.tsx`: what it lists, the
 * restore and the permanent delete of one row and of the selected ones, a
 * request that the server does in part, and who sees which button.
 */
import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import type { MeResponse } from "@/bindings/MeResponse"
import { hu } from "@/i18n/hu"
import { filterSearch } from "@/resources/list-link"
import type { TrashRow } from "@/resources/trash/global-trash-handlers"
import { purgeConsequence } from "@/resources/trash/GlobalTrashButtons"
import { accessChecksAnswered } from "@/test/access-checks"
import {
  AFTER_NAVIGATION,
  DELETION,
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type LabelFixture,
} from "@/test/labels-admin"

/** A live label and two in the trash, all invented. */
const LABELS: readonly LabelFixture[] = [
  { id: 1, name: "Hírek", color: "#1E88E5" },
  { id: 3, name: "Régi ünnep", color: "#43A047", deleted: DELETION },
  {
    id: 4,
    name: "Régi tábor",
    color: "#43A047",
    deleted: { at: "2026-07-15T22:30:00Z", by: { kind: "system" } },
  },
]

/** What an admin may do, with a type of people beside the labels. */
const ADMIN: MeResponse["access"] = {
  trash: ["list", "restore", "purge"],
  labels: ["list", "restore", "purge"],
  users: ["list", "restore", "purge"],
}

const RESTORE = hu.trash.restore.action
const PURGE = hu.trash.purge.action

/**
 * Mounts the admin on the screen, with {@link LABELS} and a trashed account.
 *
 * @param access - the account's access map.
 * @param labels - the stored labels.
 * @param query - the query of the screen's address.
 * @returns as `mountLabelsAdmin`.
 */
function mount(access = ADMIN, labels = LABELS, query = "") {
  const mounted = mountLabelsAdmin(`/admin/trash${query}`, labels, {
    ...LABEL_EDITOR,
    access,
  })
  mounted.api.otherTrash.push({
    resource: "users",
    id: 5,
    label: null,
    deleted: DELETION,
  })
  return mounted
}

/**
 * A record's row of the list.
 *
 * @param label - what the row shows for the record.
 * @returns the queries of the row, once it is shown.
 */
async function rowOf(label: string) {
  const cell = await screen.findByRole(
    "cell",
    { name: label },
    AFTER_NAVIGATION
  )
  return within(cell.closest("tr") as HTMLElement)
}

/**
 * Selects rows.
 *
 * @param labels - what the rows show for their records.
 */
async function select(...labels: string[]): Promise<void> {
  for (const label of labels) {
    const row = await rowOf(label)
    await userEvent.click(
      row.getByRole("checkbox", { name: hu.ra.action.select_row })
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
 * Waits until a record is no longer listed.
 *
 * @param label - what its row showed for it.
 */
async function notListed(label: string): Promise<void> {
  await waitFor(() => {
    expect(screen.queryByRole("cell", { name: label })).toBeNull()
  })
}

beforeEach(() => {
  // Both outlive a test: ra-core's store and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

describe("the „Lomtár” screen", () => {
  it("lists every type, the newest deletion first, and people by their id", async () => {
    const { api, router } = mount()
    const label = await rowOf("Régi ünnep")
    expect(label.getByRole("cell", { name: "Címke" })).toBeInTheDocument()
    expect(label.getByText("2026. 11. 15. 09:30")).toBeInTheDocument()
    expect(label.getByText(LABEL_EDITOR.name)).toBeInTheDocument()
    const bySystem = await rowOf("Régi tábor")
    expect(bySystem.getByText(hu.history.actor.system)).toBeInTheDocument()
    const person = await rowOf("#5")
    expect(
      person.getByRole("cell", { name: "Felhasználó" })
    ).toBeInTheDocument()
    expect(screen.queryByRole("cell", { name: "Hírek" })).toBeNull()
    expect(api.listQueries("trash")).toEqual([
      "page=1&perPage=25&sort=deleted_at&order=DESC",
    ])

    // The server sorts on „Törölve” only, and no row opens.
    for (const [name, buttons] of [
      ["Típus", 0],
      ["Elem", 0],
      ["Törölve", 1],
      ["Törölte", 0],
    ] as const) {
      const header = screen.getByRole("columnheader", { name })
      expect(within(header).queryAllByRole("button")).toHaveLength(buttons)
    }
    await userEvent.click(label.getByText("Régi ünnep"))
    expect(router.state.location.pathname).toBe("/admin/trash")
  })

  it("lists an item of the media trash as a „Fájl” by its former path, and purges it after a question that says what stays", async () => {
    const { api } = mount({ ...ADMIN, media: ["list", "restore", "purge"] })
    api.otherTrash.push({
      resource: "media",
      id: 42,
      label: "uploads/docs/terv.pdf",
      deleted: DELETION,
    })
    const item = await rowOf("uploads/docs/terv.pdf")
    expect(item.getByRole("cell", { name: "Fájl" })).toBeInTheDocument()
    await userEvent.click(await item.findByRole("button", { name: PURGE }))
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(hu.trash.purge.media_consequence)
    ).toBeInTheDocument()
    await userEvent.click(dialog.getByRole("button", { name: PURGE }))
    await notListed("uploads/docs/terv.pdf")
    expect(api.steps).toEqual(["POST /trash/purge media/42"])
  })

  it("shows the record that a link of the activity log names, by its type and id", async () => {
    const { api } = mount(
      ADMIN,
      LABELS,
      filterSearch({ resource: "labels", id: 3 })
    )
    expect(
      await screen.findByRole("textbox", {
        name: hu.resources.trash.fields.id,
      })
    ).toHaveValue("3")
    expect(
      screen.getByRole("combobox", { name: hu.resources.trash.fields.resource })
    ).toHaveTextContent("Címke")
    expect(api.listQueries("trash")).toEqual([
      "page=1&perPage=25&sort=deleted_at&order=DESC&resource=labels&id=3",
    ])
  })

  it("restores one record", async () => {
    const { api } = mount()
    const row = await rowOf("Régi ünnep")
    await userEvent.click(await row.findByRole("button", { name: RESTORE }))
    expect(
      await screen.findByText("Visszaállítva: „Régi ünnep”.")
    ).toBeInTheDocument()
    await notListed("Régi ünnep")
    expect(api.steps).toEqual(["POST /trash/restore labels/3"])
  })

  it("deletes one record for good, after a question that names it", async () => {
    const { api } = mount()
    const row = await rowOf("Régi ünnep")
    await userEvent.click(await row.findByRole("button", { name: PURGE }))
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByRole("heading", { name: "Végleg törlöd ezt: „Régi ünnep”?" })
    ).toBeInTheDocument()
    expect(dialog.getByText(hu.trash.purge.consequence)).toBeInTheDocument()
    expect(dialog.queryByRole("list")).toBeNull()
    expect(api.steps).toEqual([])
    await userEvent.click(dialog.getByRole("button", { name: PURGE }))
    expect(
      await screen.findByText("Véglegesen törölve: „Régi ünnep”.")
    ).toBeInTheDocument()
    await notListed("Régi ünnep")
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(api.steps).toEqual(["POST /trash/purge labels/3"])
  })

  it("names a canteen day by its day as ADR 0021 §5 writes it, in its row, its question and its notice (D304)", async () => {
    // The server labels a canteen day with `YYYY-MM-DD` (research:
    // DECISIONS R65 (D291)); the screen shows the day as the canteen day
    // screens do (research: DECISIONS R66 (D304)).
    const { api } = mount({
      ...ADMIN,
      canteen_days: ["list", "restore", "purge"],
    })
    api.otherTrash.push({
      resource: "canteen_days",
      id: 7,
      label: "2026-09-01",
      deleted: DELETION,
    })
    const row = await rowOf("2026. 09. 01.")
    expect(row.getByRole("cell", { name: "Menzanap" })).toBeInTheDocument()
    expect(screen.queryByText("2026-09-01")).toBeNull()
    await userEvent.click(await row.findByRole("button", { name: PURGE }))
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByRole("heading", {
        name: "Végleg törlöd ezt: „2026. 09. 01.”?",
      })
    ).toBeInTheDocument()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.cancel })
    )
    await userEvent.click(await row.findByRole("button", { name: RESTORE }))
    expect(
      await screen.findByText("Visszaállítva: „2026. 09. 01.”.")
    ).toBeInTheDocument()
    await notListed("2026. 09. 01.")
    expect(api.steps).toEqual(["POST /trash/restore canteen_days/7"])
  })

  it("anonymises one account, after a question that says what stays of it", async () => {
    const { api } = mount()
    const row = await rowOf("#5")
    await userEvent.click(await row.findByRole("button", { name: PURGE }))
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByRole("heading", { name: "Végleg törlöd ezt: „#5”?" })
    ).toBeInTheDocument()
    expect(
      dialog.getByText(hu.trash.purge.account_consequence.replace("%{id}", "5"))
    ).toBeInTheDocument()
    expect(dialog.queryByText(hu.trash.purge.consequence)).toBeNull()
    expect(dialog.queryByText(hu.trash.purge.accounts_among)).toBeNull()
    await userEvent.click(dialog.getByRole("button", { name: PURGE }))
    expect(
      await screen.findByText("Véglegesen törölve: „#5”.")
    ).toBeInTheDocument()
    await notListed("#5")
    expect(api.steps).toEqual(["POST /trash/purge users/5"])
  })
})

describe("the selected rows", () => {
  it("are restored with one request", async () => {
    const { api } = mount()
    await select("Régi ünnep", "#5")
    const selected = await toolbar(2)
    await userEvent.click(
      await selected.findByRole("button", { name: RESTORE })
    )
    expect(await screen.findByText("2 elem visszaállítva.")).toBeInTheDocument()
    await notListed("Régi ünnep")
    await notListed("#5")
    await nothingSelected()
    await rowOf("Régi tábor")
    expect(api.steps).toEqual(["POST /trash/restore labels/3 users/5"])
  })

  it("are deleted for good after a question that names each of them", async () => {
    const { api } = mount()
    await rowOf("#5")
    await userEvent.click(
      screen.getByRole("checkbox", { name: hu.ra.action.select_all })
    )
    const selected = await toolbar(3)
    const ask = async () => {
      await userEvent.click(
        await selected.findByRole("button", { name: PURGE })
      )
      return within(await screen.findByRole("dialog"))
    }
    let dialog = await ask()
    expect(
      dialog.getByRole("heading", {
        name: "Végleg törlöd a kijelölt elemeket (3)?",
      })
    ).toBeInTheDocument()
    expect(
      dialog.getByText(hu.trash.purge.consequence_many)
    ).toBeInTheDocument()
    // The account among them stays, anonymised (ADR 0011 §6).
    expect(dialog.getByText(hu.trash.purge.accounts_among)).toBeInTheDocument()
    expect(
      dialog.getAllByRole("listitem").map(({ textContent }) => textContent)
    ).toEqual(["Címke: Régi ünnep", "Címke: Régi tábor", "Felhasználó: #5"])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.cancel })
    )
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    expect(api.steps).toEqual([])

    dialog = await ask()
    await userEvent.click(dialog.getByRole("button", { name: PURGE }))
    expect(
      await screen.findByText("3 elem véglegesen törölve.")
    ).toBeInTheDocument()
    await nothingSelected()
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(api.steps).toEqual(["POST /trash/purge labels/3 labels/4 users/5"])
  })

  it("that the server refuses are named with their reasons, and stay selected", async () => {
    const { api } = mount()
    api.refusedRecords.set(
      "labels/3",
      await refusal(409, "label.restore_name_taken", null, {
        name: "RÉGI ÜNNEP",
      })().json()
    )
    api.refusedRecords.set(
      "users/5",
      await refusal(409, "a_code_of_a_newer_server")().json()
    )
    await select("Régi ünnep", "Régi tábor", "#5")
    await userEvent.click(
      await (await toolbar(3)).findByRole("button", { name: RESTORE })
    )
    expect(
      await screen.findByText("Visszaállítva: „Régi tábor”.")
    ).toBeInTheDocument()
    const heading = await screen.findByText(hu.trash.restore.refused)
    const notice = within(heading.parentElement as HTMLElement)
    const reason = hu.errors["label.restore_name_taken"]
    expect(
      notice.getAllByRole("listitem").map(({ textContent }) => textContent)
    ).toEqual([
      `Címke: Régi ünnep – ${reason.replace("%{name}", "RÉGI ÜNNEP")}`,
      "Felhasználó: #5 – English text",
    ])
    await notListed("Régi tábor")
    await toolbar(2)
  })

  it("that the server refuses name a canteen day by its day as ADR 0021 §5 writes it (D304)", async () => {
    // The notice of the refused records names each one as the row does
    // (research: DECISIONS R66 (D304)), not by the stored `YYYY-MM-DD`.
    const { api } = mount({
      ...ADMIN,
      canteen_days: ["list", "restore", "purge"],
    })
    api.otherTrash.push({
      resource: "canteen_days",
      id: 7,
      label: "2026-09-01",
      deleted: DELETION,
    })
    // The server names the taken day as ADR 0021 §5 writes one.
    api.refusedRecords.set(
      "canteen_days/7",
      await refusal(409, "canteen.restore_date_taken", null, {
        date: "2026. 09. 01.",
      })().json()
    )
    await select("2026. 09. 01.", "Régi tábor")
    await userEvent.click(
      await (await toolbar(2)).findByRole("button", { name: RESTORE })
    )
    expect(
      await screen.findByText("Visszaállítva: „Régi tábor”.")
    ).toBeInTheDocument()
    const heading = await screen.findByText(hu.trash.restore.refused)
    const notice = within(heading.parentElement as HTMLElement)
    const reason = hu.errors["canteen.restore_date_taken"].replace(
      "%{date}",
      "2026. 09. 01."
    )
    expect(
      notice.getAllByRole("listitem").map(({ textContent }) => textContent)
    ).toEqual([`Menzanap: 2026. 09. 01. – ${reason}`])
    expect(screen.queryByText(/2026-09-01/)).toBeNull()
    await notListed("Régi tábor")
    await toolbar(1)
    // Both selected records, in one request.
    expect(api.steps).toEqual(["POST /trash/restore labels/4 canteen_days/7"])
  })

  it("that the account may no longer restore lose the button", async () => {
    const { api } = mount()
    await select("Régi ünnep", "Régi tábor")
    const selected = await toolbar(2)
    const button = await selected.findByRole("button", { name: RESTORE })
    // The account lost `edit labels` in another session: the server answers
    // `200`, refuses each label, and `/auth/me` no longer has the labels.
    const forbidden = await refusal(403, "forbidden")().json()
    api.refusedRecords.set("labels/3", forbidden)
    api.refusedRecords.set("labels/4", forbidden)
    api.me = { ...api.me, access: { trash: ["list", "restore"] } }
    await userEvent.click(button)
    expect(
      await screen.findByText(`Címke: Régi ünnep – ${hu.errors.forbidden}`)
    ).toBeInTheDocument()
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: RESTORE })).toBeNull()
    })
    // Still signed in, on the same page.
    await rowOf("Régi ünnep")
    await toolbar(2)
  })

  it("are read again when the whole request is refused", async () => {
    // ra-core logs the rejected call, which the test setup would fail.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = mount()
    await select("Régi ünnep", "#5")
    const before = api.listQueries("trash").length
    api.refuseNext(refusal(403, "forbidden"))
    await userEvent.click(
      await (await toolbar(2)).findByRole("button", { name: RESTORE })
    )
    expect(await screen.findByText(hu.errors.forbidden)).toBeInTheDocument()
    await waitFor(() => {
      expect(api.listQueries("trash").length).toBeGreaterThan(before)
    })
    await toolbar(2)
  })

  it("are those of the page on screen: another order or page empties them", async () => {
    const many = Array.from({ length: 12 }, (_, index) => ({
      id: index + 1,
      name: `Régi ${index + 1}`,
      color: "#43A047",
      deleted: DELETION,
    }))
    const { api } = mount(
      ADMIN,
      many,
      "?page=1&perPage=10&sort=deleted_at&order=DESC"
    )
    await select("Régi 1")
    await toolbar(1)
    const header = screen.getByRole("columnheader", { name: "Törölve" })
    await userEvent.click(within(header).getByRole("button"))
    await nothingSelected()
    expect(api.listQueries("trash").at(-1)).toBe(
      "page=1&perPage=10&sort=deleted_at&order=ASC"
    )

    await select("Régi 2")
    await toolbar(1)
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.navigation.next })
    )
    await rowOf("Régi 12")
    await nothingSelected()
    // Nor does ra-core keep them for the next visit.
    expect(Object.keys(localStorage).join()).not.toContain("selectedIds")
  })

  it("can be unselected at once", async () => {
    mount()
    await select("Régi ünnep", "#5")
    await userEvent.click(
      (await toolbar(2)).getByRole("button", { name: hu.ra.action.unselect })
    )
    await nothingSelected()
  })
})

describe("the buttons of the „Lomtár” screen", () => {
  /** The texts of a row's buttons, once every access question is answered. */
  const buttonsOf = async (
    label: string,
    queryClient: ReturnType<typeof mount>["queryClient"]
  ) => {
    const row = await rowOf(label)
    await accessChecksAnswered(queryClient)
    return row.queryAllByRole("button").map(({ textContent }) => textContent)
  }

  it.each<
    [
      string,
      Record<string, AccessAction[]>,
      readonly string[],
      readonly string[],
    ]
  >([
    ["`view logs` alone", { trash: ["list", "restore"] }, [], []],
    [
      "`view logs` and the labels' permission",
      { trash: ["list", "restore"], labels: ["list", "restore"] },
      [RESTORE],
      [],
    ],
    ["an admin", ADMIN, [RESTORE, PURGE], [RESTORE, PURGE]],
    [
      "a type's permanent delete without the global trash's",
      { ...ADMIN, trash: ["list", "restore"] },
      [RESTORE],
      [RESTORE],
    ],
    [
      "an admin, for a type without a permanent delete",
      { ...ADMIN, users: ["list", "restore"] },
      [RESTORE, PURGE],
      [RESTORE],
    ],
  ])("follow the access map: %s", async (_, access, onLabel, onPerson) => {
    const { queryClient } = mount(access)
    expect(await buttonsOf("Régi ünnep", queryClient)).toEqual(onLabel)
    expect(await buttonsOf("#5", queryClient)).toEqual(onPerson)
  })

  it("act on a selection only if the account may act on each of its types", async () => {
    const { queryClient } = mount({ ...ADMIN, users: ["list", "restore"] })
    await select("Régi ünnep")
    await (await toolbar(1)).findByRole("button", { name: PURGE })
    await select("#5")
    const both = await toolbar(2)
    await both.findByRole("button", { name: RESTORE })
    await accessChecksAnswered(queryClient)
    expect(both.queryByRole("button", { name: PURGE })).toBeNull()
  })
})

describe("purgeConsequence", () => {
  /**
   * A row of the global trash.
   *
   * @param resource - the record's type.
   * @param recordId - the record's id.
   * @returns the row.
   */
  const row = (resource: string, recordId: number): TrashRow => ({
    id: `${resource}/${recordId}`,
    recordId,
    resource,
    label: null,
    deleted: DELETION,
  })

  it.each([
    [[row("labels", 3)], "trash.purge.consequence", false],
    [
      [row("labels", 3), row("authors", 4)],
      "trash.purge.consequence_many",
      false,
    ],
    [[row("users", 5)], "trash.purge.account_consequence", false],
    [
      [row("users", 5), row("users", 6)],
      "trash.purge.account_consequence_many",
      false,
    ],
    [[row("labels", 3), row("users", 5)], "trash.purge.consequence_many", true],
    // Items of the media trash have no earlier versions (ADR 0111 §4).
    [[row("media", 7)], "trash.purge.media_consequence", false],
    [
      [row("media", 7), row("media", 8)],
      "trash.purge.media_consequence_many",
      false,
    ],
    [
      [row("media", 7), row("labels", 3)],
      "trash.purge.consequence_many",
      false,
    ],
  ] as const)(
    "says what the permanent delete of %j does",
    (rows, consequence, accountsAmong) => {
      expect(purgeConsequence(rows)).toEqual({ consequence, accountsAmong })
    }
  )
})
