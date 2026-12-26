/**
 * The history panel (parity NEW-06, NEW-07; ADR 0011 §8) on the label edit
 * page, in the whole admin over the fake admin API of
 * `src/test/labels-admin.tsx`. The comparison's pure parts are tested in
 * `compare-revisions.test.ts`, and the buttons that load a revision into the
 * form in `LoadedRevision.test.tsx`.
 */
import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { ActivityEntryResponse } from "@/bindings/ActivityEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { hu } from "@/i18n/hu"
import { accessChecksAnswered } from "@/test/access-checks"
import {
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type StoredRevision,
} from "@/test/labels-admin"

/** An editor who is also offered the history, as the server offers it. */
const HISTORIAN: MeResponse = {
  ...LABEL_EDITOR,
  access: { labels: ["list", "show", "create", "edit", "history"] },
}

/**
 * A revision of the label, an hour after the one before it.
 *
 * @param number - its number.
 * @param name - the label's name then.
 * @param change - other members.
 * @returns the revision.
 */
function revision(
  number: number,
  name: string,
  change: Partial<StoredRevision> = {}
): StoredRevision {
  return {
    revision_no: number,
    created_at: new Date(Date.UTC(2026, 9, 24, 8 + number)).toISOString(),
    reason: "update",
    actor: { kind: "user", name: "Próba Szerkesztő", active: true },
    label: { name, color: "#1E88E5" },
    ...change,
  }
}

/** Three revisions; the second name would be markup if it were parsed. */
const REVISIONS = [
  revision(3, "Hírek"),
  revision(2, "<img src=x onerror=alert(1)>", {
    actor: { kind: "user", name: "Volt Író", active: false },
  }),
  revision(1, "Régi", { reason: "import", actor: { kind: "import" } }),
]

const ACTIVITY: ActivityEntryResponse = {
  id: 9,
  occurred_at: "2026-10-24T12:05:00Z",
  action: "update",
  actor: { kind: "system" },
  changed_fields: ["name", "color"],
  revision_no: 3,
  parent_change: null,
}

/**
 * Mounts the edit page of a label with a history.
 *
 * @param revisions - its revisions, newest first.
 * @param query - the query of the page's address.
 * @returns the fake API.
 */
function mount(revisions: readonly StoredRevision[], query = "") {
  const { api } = mountLabelsAdmin(
    `/admin/labels/1${query}`,
    [{ id: 1, name: "Hírek", color: "#1E88E5" }],
    HISTORIAN
  )
  api.revisions.push(...revisions)
  return api
}

/** Thirty revisions, so that the oldest five are on the second page. */
const TWO_PAGES = Array.from({ length: 30 }, (_, index) =>
  revision(30 - index, `Hírek ${30 - index}`)
)

/** Clicks the panel's heading. */
async function toggle(): Promise<void> {
  await userEvent.click(
    await screen.findByRole("button", { name: hu.history.title })
  )
}

/**
 * The text of every cell of a table, row by row.
 *
 * @param name - the table's name.
 * @returns the rows, the header first.
 */
async function table(name: string): Promise<string[][]> {
  const rows = within(await screen.findByRole("table", { name })).getAllByRole(
    "row"
  )
  return rows.map((row) =>
    [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
  )
}

/**
 * A radio button of the revision list.
 *
 * @param column - `Előtte` or `Utána`.
 * @param number - the revision's number.
 * @returns the button.
 */
const radio = (column: string, number: number) =>
  screen.getByRole("radio", { name: `${column}: ${number}. változat` })

/** The part of the panel that compares two revisions. */
const comparison = () =>
  screen.getByRole("region", { name: hu.history.compare.title })

/** The requests to the history routes so far. */
const historyRequests = (api: ReturnType<typeof mount>) =>
  api.fetch.mock.calls
    .map(([input]) => String(input))
    .filter((url) => /revisions|activity/.test(url))

beforeEach(() => {
  localStorage.clear()
})

describe("HistoryPanel", () => {
  it("asks for nothing until it is opened, and closes again", async () => {
    const api = mount(REVISIONS)
    const button = await screen.findByRole("button", {
      name: hu.history.title,
    })
    expect(button).toHaveAttribute("aria-expanded", "false")
    expect(button.closest("form")).toBeNull()
    expect(historyRequests(api)).toEqual([])
    await toggle()
    expect(button).toHaveAttribute("aria-expanded", "true")
    await screen.findByRole("table", { name: hu.history.revisions })
    await toggle()
    expect(screen.queryByRole("table")).toBeNull()
  })

  it("is not there for an account without the history", async () => {
    const { queryClient } = mountLabelsAdmin(
      "/admin/labels/1",
      [{ id: 1, name: "Hírek", color: "#1E88E5" }],
      LABEL_EDITOR
    )
    await screen.findByRole("textbox", { name: /^Név/ })
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: hu.history.title })).toBeNull()
  })

  it("lists the revisions with their time in Budapest, author and reason", async () => {
    mount(REVISIONS)
    await toggle()
    expect(await table(hu.history.revisions)).toEqual([
      [
        "Előtte",
        "Utána",
        "Változat",
        "Időpont",
        "Ki",
        "Miért készült",
        "Művelet",
      ],
      [
        "",
        "",
        "3. változat",
        "2026. 10. 24. 13:00",
        "Próba Szerkesztő",
        "Módosítás",
        "",
      ],
      [
        "",
        "",
        "2. változat",
        "2026. 10. 24. 12:00",
        "Volt ÍróInaktív",
        "Módosítás",
        hu.history.revert.action,
      ],
      [
        "",
        "",
        "1. változat",
        "2026. 10. 24. 11:00",
        "Importálás",
        "Importálás a régi honlapról",
        hu.history.revert.action,
      ],
    ])
  })

  it("compares the last two revisions first, then any two, as text", async () => {
    mount(REVISIONS)
    await toggle()
    const title = hu.history.compare.title
    expect(await table(title)).toEqual([
      ["Mező", "Előtte: 2. változat", "Utána: 3. változat"],
      ["Névmódosult", "<img src=x onerror=alert(1)>", "Hírek"],
      ["Szín", "#1E88E5", "#1E88E5"],
    ])
    expect(document.querySelector("img")).toBeNull()
    const announced = () => within(comparison()).getByRole("status").textContent
    expect(announced()).toBe(
      "2. és 3. változat összehasonlítva. Módosult: Név."
    )

    // The older one stays the older one.
    expect(radio("Előtte", 3)).toBeDisabled()
    expect(radio("Utána", 2)).toBeDisabled()
    await userEvent.click(radio("Előtte", 1))
    await screen.findByRole("cell", { name: "Régi" })
    expect((await table(title))[1]).toEqual(["Névmódosult", "Régi", "Hírek"])
    expect(announced()).toMatch(/^1\. és 3\. változat összehasonlítva\./)
    await userEvent.click(radio("Utána", 2))
    await screen.findByRole("cell", { name: "<img src=x onerror=alert(1)>" })
    expect((await table(title))[1]).toEqual([
      "Névmódosult",
      "Régi",
      "<img src=x onerror=alert(1)>",
    ])
  })

  it("keeps the last comparison while a newly picked revision loads", async () => {
    const api = mount(REVISIONS)
    await toggle()
    const title = hu.history.compare.title
    const last = await table(title)
    await screen.findByText(hu.activity.none)
    const answerNow = api.fetch.getMockImplementation()!
    let letGo = () => {}
    const held = new Promise<void>((resolve) => {
      letGo = resolve
    })
    api.fetch.mockImplementationOnce(async (...request) => {
      await held
      return answerNow(...request)
    })
    await userEvent.click(radio("Előtte", 1))
    expect(radio("Előtte", 1)).toBeChecked()
    expect(await table(title)).toEqual(last)
    letGo()
    await waitFor(async () =>
      expect((await table(title))[0]).toEqual([
        "Mező",
        "Előtte: 1. változat",
        "Utána: 3. változat",
      ])
    )
    expect((await table(title))[1]).toEqual(["Névmódosult", "Régi", "Hírek"])
  })

  it("says that two revisions hold the same", async () => {
    mount([revision(2, "Hírek"), revision(1, "Hírek")])
    await toggle()
    expect(await screen.findByText(hu.history.compare.same)).toBeVisible()
    expect(within(comparison()).getByRole("status")).toHaveTextContent(
      /^1\. és 2\. változat összehasonlítva\.$/
    )
  })

  it("says why a body was refused also in a field that it does not know as rich text", async () => {
    const fields = (refused: boolean): StoredRevision["fields"] => [
      {
        name: "name",
        value: refused ? "" : "Hírek",
        purged_ids: [],
        ...(refused ? { refusal: "content_too_deep" as const } : {}),
      },
    ]
    mount([
      revision(2, "Hírek", { fields: fields(false) }),
      revision(1, "", { fields: fields(true) }),
    ])
    await toggle()
    const reason = hu.history.compare.refused.replace(
      "%{reason}",
      hu.editor.refused.content_too_deep
    )
    // Never „üres”: the version had a body (research: DECISIONS R70 (D327)).
    expect((await table(hu.history.compare.title))[1]).toEqual([
      "Névmódosult",
      reason,
      "Hírek",
    ])
  })

  it("offers no file for a resource without a body", async () => {
    mount([
      revision(2, "Hírek", { reason: "import", actor: { kind: "import" } }),
      revision(1, "Régi", {
        reason: "import_original",
        actor: { kind: "import" },
      }),
    ])
    await toggle()
    expect(
      await screen.findByText(hu.history.reason.import_original)
    ).toBeVisible()
    expect(document.querySelector("a[href*='/raw']")).toBeNull()
  })

  it("has nothing to compare for one revision, and names an empty history", async () => {
    mount([revision(1, "Hírek")])
    await toggle()
    expect(await screen.findByText(hu.history.only_one)).toBeVisible()
    expect(screen.queryByRole("radio")).toBeNull()
    expect(await screen.findByText(hu.activity.none)).toBeVisible()
  })

  it("names a record without any revision", async () => {
    mount([])
    await toggle()
    expect(await screen.findByText(hu.history.no_revisions)).toBeVisible()
  })

  it("lists the record's activity entries", async () => {
    const api = mount(REVISIONS)
    api.activity.push(ACTIVITY, {
      ...ACTIVITY,
      id: 8,
      action: "restore",
      changed_fields: [],
      revision_no: null,
    })
    await toggle()
    expect(await table(hu.activity.title)).toEqual([
      ["Időpont", "Ki", "Művelet", "Módosult", "Változat"],
      [
        "2026. 10. 24. 14:05",
        "Rendszer",
        "Módosítás",
        "Név, Szín",
        "3. változat",
      ],
      ["2026. 10. 24. 14:05", "Rendszer", "Visszaállítás a lomtárból", "", ""],
    ])
  })

  it("says where a move to another parent took the record, and nothing for a move among the siblings", async () => {
    // The panel is generic over the resource: a label's page stands in for
    // a menu item's, whose entries alone carry the parents (ADR 0098).
    const api = mount(REVISIONS)
    const moved: ActivityEntryResponse = {
      ...ACTIVITY,
      action: "reorder",
      changed_fields: [],
      revision_no: null,
    }
    api.activity.push(
      {
        ...moved,
        parent_change: {
          old_parent: { id: 4, name: "Rólunk" },
          new_parent: null,
        },
      },
      {
        ...moved,
        id: 8,
        parent_change: {
          old_parent: null,
          new_parent: { id: 12, name: null },
        },
      },
      { ...moved, id: 7 }
    )
    await toggle()
    const changed = (await table(hu.activity.title))
      .slice(1)
      .map((row) => row[3])
    expect(changed).toEqual([
      "Áthelyezve: Rólunk → felső szint",
      "Áthelyezve: felső szint → #12",
      "",
    ])
  })

  it("opens on the revision that the address names, and stays where the editor then goes", async () => {
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView")
    mount(REVISIONS, "?revision=2")
    const compared = async () =>
      (await table(hu.history.compare.title))[0].slice(1)
    expect(await compared()).toEqual([
      "Előtte: 1. változat",
      "Utána: 2. változat",
    ])
    expect(scroll).toHaveBeenCalledTimes(1)
    await userEvent.click(radio("Utána", 3))
    await waitFor(async () => {
      expect(await compared()).toEqual([
        "Előtte: 1. változat",
        "Utána: 3. változat",
      ])
    })
    expect(scroll).toHaveBeenCalledTimes(1)
  })

  it("opens on the last two revisions when the address names one that is not there", async () => {
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView")
    const api = mount(REVISIONS, "?revision=9")
    expect((await table(hu.history.compare.title))[0].slice(1)).toEqual([
      "Előtte: 2. változat",
      "Utána: 3. változat",
    ])
    expect(scroll).not.toHaveBeenCalled()
    expect(historyRequests(api).join()).not.toContain("revisions/9")
  })

  it("loads the older revisions on demand, each once", async () => {
    const api = mount(TWO_PAGES)
    await toggle()
    await screen.findByRole("table", { name: hu.history.revisions })
    expect(screen.queryByText("5. változat")).toBeNull()
    // Saved elsewhere meanwhile: page 2 now starts with revision 6 again.
    api.revisions.unshift(revision(31, "Hírek 31"))
    await userEvent.click(
      screen.getByRole("button", { name: hu.history.older_revisions })
    )
    expect(await screen.findByText("1. változat")).toBeVisible()
    expect(screen.getAllByText("6. változat")).toHaveLength(1)
    expect(
      screen.queryByRole("button", { name: hu.history.older_revisions })
    ).toBeNull()
    await userEvent.click(radio("Előtte", 1))
    await screen.findByRole("cell", { name: "Hírek 1" })
    expect((await table(hu.history.compare.title))[1]).toEqual([
      "Névmódosult",
      "Hírek 1",
      "Hírek 30",
    ])
  })

  it("asks for the older revisions again after a failure, not for the first", async () => {
    // ra-core logs the rejection.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const api = mount(TWO_PAGES)
    await toggle()
    const older = await screen.findByRole("button", {
      name: hu.history.older_revisions,
    })
    expect(await screen.findByText(hu.activity.none)).toBeVisible()
    await screen.findByRole("table", { name: hu.history.compare.title })
    api.refuseNext(refusal(500, "internal_error"))
    await userEvent.click(older)
    const alert = await screen.findByRole("alert")
    expect(screen.getByText("30. változat")).toBeVisible()
    await userEvent.click(
      within(alert).getByRole("button", { name: hu.ra.action.refresh })
    )
    expect(await screen.findByText("1. változat")).toBeVisible()
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it("drops the picked pair when the page moves to another record", async () => {
    const { api, router } = mountLabelsAdmin(
      "/admin/labels/2",
      [
        { id: 1, name: "Hírek", color: "#1E88E5" },
        { id: 2, name: "Sport", color: "#1E88E5" },
      ],
      HISTORIAN
    )
    api.revisions.push(...REVISIONS)
    const name = await screen.findByRole("textbox", { name: /^Név/ })
    expect(name).toHaveValue("Sport")
    // Label 2 is cached now, so the page goes from 1 to 2 without a pause
    // that would unmount the panel.
    await act(() => router.navigate("/admin/labels/1"))
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: /^Név/ })).toHaveValue("Hírek")
    )
    await toggle()
    await screen.findByRole("table", { name: hu.history.compare.title })
    await userEvent.click(radio("Előtte", 1))
    expect(radio("Előtte", 1)).toBeChecked()

    await act(() => router.navigate("/admin/labels/2"))
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: /^Név/ })).toHaveValue("Sport")
    )
    // The panel itself stayed open.
    await screen.findByRole("table", { name: hu.history.compare.title })
    expect(radio("Előtte", 2)).toBeChecked()
    expect(radio("Utána", 3)).toBeChecked()
  })

  it("shows the new revision after „Mentés és szerkesztés”", async () => {
    mount(REVISIONS)
    await toggle()
    await screen.findByRole("table", { name: hu.history.compare.title })
    const name = screen.getByRole("textbox", { name: /^Név/ })
    await userEvent.clear(name)
    await userEvent.type(name, "Friss hírek")
    await userEvent.click(
      screen.getByRole("button", { name: hu.app.form.save_and_edit })
    )
    await screen.findByText("4. változat")
    await screen.findByRole("cell", { name: "Friss hírek" })
    expect((await table(hu.history.compare.title))[1]).toEqual([
      "Névmódosult",
      "Hírek",
      "Friss hírek",
    ])
  })

  it("says that the history could not be read and asks again", async () => {
    // ra-core logs the rejection.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const api = mount([])
    await screen.findByRole("button", { name: hu.history.title })
    api.refuseNext(refusal(500, "internal_error"))
    await toggle()
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(hu.history.failed)
    await userEvent.click(
      within(alert).getByRole("button", { name: hu.ra.action.refresh })
    )
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull())
    expect(await screen.findByText(hu.history.no_revisions)).toBeVisible()
  })
})
