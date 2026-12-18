/**
 * „Visszaállítás erre a változatra” (parity NEW-06; ADR 0011 §4, "Revert") on
 * the label edit page, in the whole admin over the fake admin API of
 * `src/test/labels-admin.tsx`. What a revision puts into the form is tested in
 * `revision-values.test.ts`.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  RecordContextProvider,
  ResourceContextProvider,
  testDataProvider,
} from "ra-core"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { MeResponse } from "@/bindings/MeResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import {
  AFTER_NAVIGATION,
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type StoredRevision,
} from "@/test/labels-admin"

import { HistoryPanel } from "./HistoryPanel"

/** An editor who is also offered the history. */
const HISTORIAN: MeResponse = {
  ...LABEL_EDITOR,
  access: { labels: ["list", "show", "create", "edit", "history"] },
}

const { save_and_back, save_and_edit } = hu.app.form
const { undo } = hu.history.revert

/** The versions of the two labels as the page reads them (ADR 0064). */
const [V1, V2] = ["2026-11-30T07:00:00.000001Z", "2026-11-30T07:00:00.000002Z"]

/** The version that the fake API gives the first save. */
const SAVED = "2026-11-30T08:00:00.000001Z"

/**
 * A stored revision.
 *
 * @param revision_no - its number.
 * @param name - the label's name then.
 * @param color - its colour then.
 * @param fields - the fields that the server sends, if not just those two.
 * @returns the revision.
 */
const revision = (
  revision_no: number,
  name: string,
  color: string,
  fields?: StoredRevision["fields"]
): StoredRevision => ({
  revision_no,
  created_at: "2026-10-24T09:00:00Z",
  reason: "update",
  actor: { kind: "system" },
  label: { name, color },
  fields,
})

/**
 * Mounts the edit page of label 1, which has three revisions, with its
 * history open.
 *
 * @param first - revision 1, if not the usual one.
 * @returns as `mountLabelsAdmin`.
 */
async function mount(first = revision(1, "Régi", "#000000")) {
  const admin = mountLabelsAdmin(
    "/admin/labels/1",
    [
      { id: 1, name: "Hírek", color: "#1E88E5", version: V1 },
      { id: 2, name: "Sport", color: "#E53935", version: V2 },
    ],
    HISTORIAN
  )
  admin.api.revisions.push(
    revision(3, "Hírek", "#1E88E5"),
    revision(2, "Hír", "#1E88E5"),
    first
  )
  await click(hu.history.title)
  return admin
}

/**
 * Clicks a button.
 *
 * @param name - its name.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/** The name of the button that loads a revision. */
const loadName = (number: number) =>
  `Visszaállítás erre a változatra: ${number}. változat`

const nameInput = () => screen.getByRole("textbox", { name: /^Név/ })
const colourInput = () => screen.getByRole("textbox", { name: /^Szín/ })

/** Waits for the notice of a loaded revision. */
const notice = (number: number) =>
  screen.findByText(new RegExp(`^Betöltve az űrlapba: ${number}\\. változat`))

/**
 * Waits for the form's values.
 *
 * @param name - the expected name.
 * @param color - the expected colour.
 */
async function expectForm(name: string, color: string): Promise<void> {
  await waitFor(() => expect(nameInput()).toHaveValue(name), AFTER_NAVIGATION)
  await waitFor(() => expect(colourInput()).toHaveValue(color))
}

beforeEach(() => {
  localStorage.clear()
  toast.dismiss()
})

describe("„Visszaállítás erre a változatra”", () => {
  it("fills the form without a save, and the save says which revision it was", async () => {
    const { api } = await mount()
    // Every revision but the newest, which the record holds already.
    await screen.findByRole("button", { name: loadName(2) })
    expect(screen.queryByRole("button", { name: loadName(3) })).toBeNull()

    await click(loadName(1))
    const text = await notice(1)
    await expectForm("Régi", "#000000")
    expect(text.parentElement).toHaveRole("status")
    expect(text.parentElement).toHaveFocus()
    expect(screen.queryByText(/kimaradtak/)).toBeNull()
    expect(api.saves).toEqual([])
    expect(api.revisions).toHaveLength(3)

    await userEvent.type(nameInput(), "bb")
    await click(save_and_edit)
    await screen.findByText("4. változat")
    expect(
      screen.getByRole("cell", { name: hu.history.reason.revert })
    ).toBeVisible()
    expect(screen.queryByRole("button", { name: undo })).toBeNull()

    // The next save is an edit again.
    await userEvent.type(nameInput(), "!")
    await click(save_and_edit)
    await screen.findByText("5. változat")
    expect(api.saves.map(({ body }) => body)).toEqual([
      { name: "Régibb", color: "#000000", revert_of: 1, version: V1 },
      { name: "Régibb!", color: "#000000", version: SAVED },
    ])
  })

  it("keeps an input that the server sends no value for, and names the fields that lost a purged item", async () => {
    const { api } = await mount(
      revision(1, "Régi", "", [{ name: "color", value: 7, purged_ids: [7] }])
    )
    await userEvent.type(nameInput(), " ma")
    await click(loadName(1))
    await notice(1)
    await expectForm("Hírek ma", "")
    expect(
      screen.getByText(
        "Az azóta véglegesen törölt elemek kimaradtak. Érintett mezők: Szín."
      )
    ).toBeVisible()
    expect(api.saves).toEqual([])
  })

  it("is taken back to what was typed, and to the record as it is by now", async () => {
    const { api, queryClient } = await mount()
    await userEvent.type(nameInput(), " ma")
    await click(loadName(2))
    await notice(2)
    // Another revision replaces the first one's values, not typed ones.
    await click(loadName(1))
    await notice(1)
    await expectForm("Régi", "#000000")

    // A new reading of the record leaves the loaded values alone.
    api.changeElsewhere({ id: 1, name: "Más", color: "#8E24AA" })
    await act(() => queryClient.invalidateQueries())
    await screen.findByRole("heading", { name: "Címke szerkesztése: Más" })
    await expectForm("Régi", "#000000")
    await notice(1)

    await click(undo)
    await expectForm("Hírek ma", "#8E24AA")
    expect(screen.queryByRole("button", { name: undo })).toBeNull()
    expect(document.activeElement).toHaveRole("status")
    expect(document.activeElement).toBeEmptyDOMElement()
    // The typed name would replace the name saved elsewhere, so the save,
    // based on the version that was typed into, is refused (ADR 0064).
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    expect(await screen.findByTestId("stale-save")).toBeVisible()
    expect(api.saves.map(({ body }) => body)).toEqual([
      { name: "Hírek ma", color: "#8E24AA", version: V1 },
    ])
    await expectForm("Hírek ma", "#8E24AA")
  })

  it("stays loaded in an input that the record agreed with, when the record is read again", async () => {
    const { api, queryClient } = await mount()
    // Revision 2 has the record's colour, so loading it changes only the name.
    await click(loadName(2))
    await notice(2)
    await expectForm("Hír", "#1E88E5")

    api.changeElsewhere({ id: 1, name: "Más", color: "#8E24AA" })
    await act(() => queryClient.invalidateQueries())
    await screen.findByRole("heading", { name: "Címke szerkesztése: Más" })
    await expectForm("Hír", "#1E88E5")
    await notice(2)
    // The loaded name would replace the one saved elsewhere: refused, and
    // saved over it on purpose, still as a revert (ADR 0064).
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const stale = await screen.findByTestId("stale-save")
    await notice(2)
    await userEvent.click(
      within(stale).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    const body = { name: "Hír", color: "#1E88E5", revert_of: 2, version: V1 }
    await waitFor(() =>
      expect(api.saves.map(({ body }) => body)).toEqual([
        body,
        { ...body, overwrite: true },
      ])
    )
    await screen.findByText("4. változat")
    expect(screen.queryByTestId("stale-save")).toBeNull()
  })

  it("does not come back over what was typed since, when the record is read again", async () => {
    const { api, queryClient } = await mount()
    await click(loadName(2))
    await notice(2)
    // The name goes back to the record's, so it follows the record, as in any
    // form. The colour happens to become the one that is saved elsewhere.
    await userEvent.clear(nameInput())
    await userEvent.type(nameInput(), "Hírek")
    await userEvent.clear(colourInput())
    await userEvent.type(colourInput(), "#8E24AA")

    api.changeElsewhere({ id: 1, name: "Más", color: "#8E24AA" })
    await act(() => queryClient.invalidateQueries())
    await screen.findByRole("heading", { name: "Címke szerkesztése: Más" })
    await expectForm("Más", "#8E24AA")
    await notice(2)
  })

  it("takes the message of a refused value away", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = await mount()
    await userEvent.type(nameInput(), "!")
    api.refuseNext(refusal(422, "field_invalid_character", "name"))
    await click(save_and_edit)
    await waitFor(() => expect(nameInput()).toBeInvalid())
    await click(loadName(1))
    await notice(1)
    await expectForm("Régi", "#000000")
    await waitFor(() => expect(nameInput()).toBeValid())
  })

  it("stays loaded after a refused save, and shows the refusal", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api, router } = await mount()
    await click(loadName(1))
    await notice(1)
    api.refuseNext(refusal(422, "invalid_revert_of", "revert_of"))
    await click(save_and_back)
    expect(
      await screen.findByText(hu.errors.invalid_revert_of)
    ).toBeInTheDocument()
    await notice(1)
    await click(save_and_back)
    await waitFor(() =>
      expect(router.state.location.pathname).toBe("/admin/labels")
    )
    const body = { name: "Régi", color: "#000000", revert_of: 1, version: V1 }
    expect(api.saves.map((save) => save.body)).toEqual([body, body])
  })

  it("leaves the form alone when the revision cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = await mount()
    await screen.findByRole("table", { name: hu.history.compare.title })
    expect(await screen.findByText(hu.activity.none)).toBeVisible()
    api.refuseNext(refusal(404, "not_found"))
    await click(loadName(2))
    expect(await screen.findByText(hu.errors.not_found)).toBeInTheDocument()
    await expectForm("Hírek", "#1E88E5")
    expect(screen.queryByRole("button", { name: undo })).toBeNull()
    expect(screen.getByRole("button", { name: loadName(2) })).toBeEnabled()
  })

  it("does not follow the editor to another record, nor does a late answer", async () => {
    const { api, router } = await mount()
    // Once both labels are cached, the page goes from one to the other
    // without a pause that would unmount the form and the panel.
    await act(() => router.navigate("/admin/labels/2"))
    await expectForm("Sport", "#E53935")
    await act(() => router.navigate("/admin/labels/1"))
    await expectForm("Hírek", "#1E88E5")
    await click(hu.history.title)
    await click(loadName(1))
    await notice(1)
    await act(() => router.navigate("/admin/labels/2"))
    await expectForm("Sport", "#E53935")
    expect(screen.queryByRole("button", { name: undo })).toBeNull()

    // The fake API keeps one history for all labels.
    const button = await screen.findByRole("button", { name: loadName(1) })
    const answerNow = api.fetch.getMockImplementation()!
    let letGo = () => {}
    const held = new Promise<void>((resolve) => {
      letGo = resolve
    })
    api.fetch.mockImplementationOnce(async (...request) => {
      await held
      return answerNow(...request)
    })
    await userEvent.click(button)
    expect(button).toBeDisabled()
    await act(() => router.navigate("/admin/labels/1"))
    await expectForm("Hírek", "#1E88E5")
    await act(async () => {
      letGo()
      await held
    })
    await screen.findByRole("button", { name: loadName(1) })
    await expectForm("Hírek", "#1E88E5")
    expect(screen.queryByRole("button", { name: undo })).toBeNull()
  })

  it("is not offered to an account that may not edit the record", async () => {
    const rows = [3, 2, 1].map((number) => revision(number, "Hírek", "#1E88E5"))
    const asked: string[] = []
    const dataProvider = {
      ...testDataProvider(),
      getRevisions: async () => ({ data: rows, total: rows.length }),
      getRevisionFields: async () => ({ data: { revision_no: 1, fields: [] } }),
      getActivity: async () => ({ data: [], total: 0 }),
    }
    render(
      <CoreAdminContext
        dataProvider={dataProvider}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        authProvider={{
          login: async () => undefined,
          logout: async () => undefined,
          checkAuth: async () => undefined,
          checkError: async () => undefined,
          getPermissions: async () => undefined,
          canAccess: async ({ action }) => {
            asked.push(action)
            return action === "history"
          },
        }}
      >
        <ResourceContextProvider value="labels">
          <RecordContextProvider value={{ id: 1 }}>
            <HistoryPanel />
          </RecordContextProvider>
        </ResourceContextProvider>
      </CoreAdminContext>
    )
    await click(hu.history.title)
    const table = await screen.findByRole("table", {
      name: hu.history.revisions,
    })
    await waitFor(() => expect(asked).toContain("edit"))
    await screen.findByText(hu.history.compare.same)
    expect(within(table).queryByRole("button")).toBeNull()
    expect(within(table).getAllByRole("columnheader")).toHaveLength(6)
  })
})
