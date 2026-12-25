/**
 * The „Oldalbeállítások” screen (parity NEW-03; SHR-07, SHR-13, SHR-18;
 * ADR 0064) in the whole admin over one `fetch` stub that keeps the record:
 * the empty record before the first save, which saves with the never-saved
 * version, the list of phones, the record as stored after a save, the
 * refusals at their inputs, a phone's at its place in the list, the history
 * with the phones as text, and the address of record 1 that the activity
 * log links. The rules are the server's
 * (`tests/requests/admin_site_settings.rs`, and `e2e/site-settings.spec.ts`
 * against backend3). Every value is invented.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import type { SiteSettingsRequest } from "@/bindings/SiteSettingsRequest"
import type { SiteSettingsResponse } from "@/bindings/SiteSettingsResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"
import { held, settled } from "@/test/saved-form"

/** The version of a record that was never saved, as backend3 sends it. */
const NEVER_SAVED = "1970-01-01T00:00:00Z"

/** The record before its first save. */
const EMPTY: SiteSettingsResponse = {
  id: 1,
  address: null,
  phones: [],
  contact_email: null,
  footer_email: null,
  om_identifier: null,
  version: NEVER_SAVED,
}

/** A saved record: two phones, one labelled, and the leading zero. */
const FILLED: SiteSettingsResponse = {
  id: 1,
  address: "6000 Kecskemét, Próba utca 1.",
  phones: [
    { number: "56/514-953", label: "Titkárság" },
    { number: "20/540-4896", label: null },
  ],
  contact_email: "iroda@example.test",
  footer_email: null,
  om_identifier: "035992",
  version: "2026-12-11T08:00:00.000001Z",
}

/** An invented account with `edit site settings`, as the admin role has it. */
const ME: MeResponse = {
  pid: "3e5d7c9b-1a2f-4b6c-8d0e-2f4a6b8c0d1e",
  name: "Próba Beállító",
  email: "beallito@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit site settings"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { site_settings: ["list", "edit", "history"] },
}

/** The first two revisions of the record, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-11T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  revert_of: null,
  actor: { kind: "user", name: ME.name, active: true },
}))

const { fields, phone, help } = hu.resources.site_settings

/**
 * The record as the server stores a save: the texts trimmed, an empty one
 * `null`, and a new version.
 *
 * @param body - the save's body.
 * @param saves - how many saves there were, this one included.
 * @returns the stored record.
 */
function stored(body: SiteSettingsRequest, saves: number) {
  const text = (value: string | null) =>
    value === null || value.trim() === "" ? null : value.trim()
  return {
    id: 1,
    address: text(body.address),
    phones: body.phones.map(({ number, label }) => ({
      number: number.trim(),
      label: text(label),
    })),
    contact_email: text(body.contact_email),
    footer_email: text(body.footer_email),
    om_identifier: text(body.om_identifier),
    version: `2026-12-11T09:00:00.00000${String(saves)}Z`,
  } satisfies SiteSettingsResponse
}

/**
 * Mounts the admin at `entry` over a stub that keeps the record.
 *
 * @param entry - the initial path.
 * @param options - `record`: the stored record, {@link EMPTY} by default;
 *   `refuse`: the answer to the first save, if it is refused; `release`:
 *   what every answer to a save waits for, a refusal too, nothing by default.
 * @returns the memory router and the saves received so far, each as its
 *   method and path and its body, parsed.
 */
function mount(
  entry: string,
  {
    record = EMPTY,
    refuse,
    release,
  }: {
    record?: SiteSettingsResponse
    refuse?: () => Response
    release?: Promise<void>
  } = {}
) {
  let current = record
  const saves: [string, SiteSettingsRequest][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const body = JSON.parse(String(init?.body)) as SiteSettingsRequest
      saves.push([`${method} ${path}`, body])
      if (saves.length === 1 && refuse !== undefined) {
        await release
        return refuse()
      }
      const answer = stored(body, saves.length)
      current = answer
      await release
      return Response.json(answer)
    }
    switch (path) {
      case "/auth/me":
        return Response.json(ME)
      case "/site-settings":
        return Response.json(current)
      // The history panel's reads, once it is opened.
      case "/site-settings/1/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/site-settings/1/revisions/1":
        return Response.json({
          revision_no: 1,
          fields: [
            { name: "address", value: null, purged_ids: [] },
            {
              name: "phones",
              value: [{ number: "56/514-953", label: null }],
              purged_ids: [],
            },
          ],
        })
      case "/site-settings/1/revisions/2":
        return Response.json({
          revision_no: 2,
          fields: [
            { name: "address", value: FILLED.address, purged_ids: [] },
            { name: "phones", value: FILLED.phones, purged_ids: [] },
          ],
        })
      case "/site-settings/1/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={new QueryClient()}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { router, saves }
}

/**
 * A text input of the form, once it is on screen.
 *
 * @param label - its label, without the marker of a required field.
 * @returns the input.
 */
const input = (label: string) =>
  screen.findByRole("textbox", { name: new RegExp(`^${label}`) })

/**
 * The inputs of one phone in the list.
 *
 * @param index - its place, from 0.
 * @returns its number's and its label's input.
 */
function phoneInputs(index: number) {
  return {
    number: screen.getAllByRole("textbox", {
      name: new RegExp(`^${phone.number}`),
    })[index],
    label: screen.getAllByRole("textbox", { name: phone.label })[index],
  }
}

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

beforeEach(() => {
  // Both outlive a test: ra-core's store in localStorage, and sonner's
  // toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("the site settings before their first save", () => {
  it("show the empty record with „Mentés” alone, and save it with the never-saved version", async () => {
    const { router, saves } = mount("/admin/site_settings")
    expect(
      await screen.findByRole("heading", { name: "Oldalbeállítások" })
    ).toBeInTheDocument()
    expect(await input(fields.address)).toHaveValue("")
    expect(await input(fields.om_identifier)).toHaveAccessibleDescription(
      help.om_identifier
    )
    expect(screen.queryAllByRole("textbox", { name: phone.label })).toEqual([])
    // No list to go back to, no new record, no delete.
    for (const name of [
      hu.app.form.save_and_back,
      hu.app.form.save_and_edit,
      hu.app.form.save_and_new,
      hu.ra.action.cancel,
      hu.ra.action.delete,
    ]) {
      expect(screen.queryByRole("button", { name })).toBeNull()
    }

    await userEvent.type(await input(fields.address), " Próba utca 1. ")
    await click(hu.ra.action.add)
    await click(hu.ra.action.add)
    await userEvent.type(phoneInputs(0).number, "56/514-953")
    await userEvent.type(phoneInputs(0).label, "Titkárság")
    await userEvent.type(phoneInputs(1).number, "20/540-4896")
    await userEvent.type(await input(fields.om_identifier), "035992")
    await click(hu.ra.action.save)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /site-settings",
          {
            address: " Próba utca 1. ",
            phones: [
              { number: "56/514-953", label: "Titkárság" },
              { number: "20/540-4896", label: null },
            ],
            contact_email: null,
            footer_email: null,
            om_identifier: "035992",
            version: NEVER_SAVED,
          },
        ],
      ])
    })
    // The page stays, with the record as stored, and the next save is
    // based on the stored version.
    await waitFor(async () => {
      expect(await input(fields.address)).toHaveValue("Próba utca 1.")
    })
    expect(router.state.location.pathname).toBe("/admin/site_settings")
    await userEvent.type(
      await input(fields.contact_email),
      "iroda@example.test"
    )
    await click(hu.ra.action.save)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).toMatchObject({
      address: "Próba utca 1.",
      contact_email: "iroda@example.test",
      version: "2026-12-11T09:00:00.000001Z",
    })
  })

  it("refuse a phone without a number before a request", async () => {
    const { saves } = mount("/admin/site_settings")
    await input(fields.address)
    await click(hu.ra.action.add)
    await click(hu.ra.action.save)
    await waitFor(() => {
      expect(phoneInputs(0).number).toHaveAccessibleDescription(
        expect.stringContaining(hu.ra.validation.required)
      )
    })
    expect(saves).toEqual([])
  })
})

describe("the saved site settings", () => {
  it("show the stored record at record 1's address, and save the phones moved and removed in their new order", async () => {
    const { saves } = mount("/admin/site_settings/1", { record: FILLED })
    expect(await input(fields.address)).toHaveValue(FILLED.address)
    expect(phoneInputs(0).number).toHaveValue("56/514-953")
    expect(phoneInputs(0).label).toHaveValue("Titkárság")
    expect(phoneInputs(1).number).toHaveValue("20/540-4896")
    expect(await input(fields.om_identifier)).toHaveValue("035992")
    // A new phone goes last, and its arrow moves it above the second one:
    // the footer shows the phones in the list's order.
    await click(hu.ra.action.add)
    await userEvent.type(phoneInputs(2).number, "76/481-222")
    await userEvent.type(phoneInputs(2).label, "Gondnokság")
    const moveUp = screen.getAllByRole("button", { name: hu.ra.action.move_up })
    expect(moveUp).toHaveLength(3)
    // The first phone has nowhere to go up to.
    expect(moveUp[0]).toBeDisabled()
    const third = moveUp[2]
    if (third === undefined) {
      throw new Error("no move up button of the third phone")
    }
    await userEvent.click(third)
    await waitFor(() => {
      expect(phoneInputs(1).number).toHaveValue("76/481-222")
    })
    expect(phoneInputs(2).number).toHaveValue("20/540-4896")
    const [first] = screen.getAllByRole("button", { name: hu.ra.action.remove })
    if (first === undefined) {
      throw new Error("no remove button")
    }
    await userEvent.click(first)
    await click(hu.ra.action.save)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /site-settings",
          expect.objectContaining({
            phones: [
              { number: "76/481-222", label: "Gondnokság" },
              { number: "20/540-4896", label: null },
            ],
            version: FILLED.version,
          }),
        ],
      ])
    })
  })

  /** The phones on the screen, each as its number and its label. */
  const shownPhones = () =>
    screen
      .queryAllByRole<HTMLInputElement>("textbox", { name: phone.label })
      .map((label, index) => [
        (phoneInputs(index).number as HTMLInputElement).value,
        label.value,
      ])

  /** The buttons that take a phone out of the list, in its order. */
  const removeButtons = () =>
    screen.queryAllByRole("button", { name: hu.ra.action.remove })

  it.each<[string, () => Promise<void>, [string, string][]]>([
    [
      "added",
      async () => {
        await click(hu.ra.action.add)
        await userEvent.type(phoneInputs(2).number, "76/481-222")
      },
      [
        ["56/514-953", "Titkárság"],
        ["20/540-4896", ""],
        ["76/481-222", ""],
      ],
    ],
    [
      "changed",
      () => userEvent.type(phoneInputs(1).label, "Porta"),
      [
        ["56/514-953", "Titkárság"],
        ["20/540-4896", "Porta"],
      ],
    ],
    [
      "removed",
      async () => {
        for (const remove of removeButtons().slice(0, 1)) {
          await userEvent.click(remove)
        }
      },
      [["20/540-4896", ""]],
    ],
    [
      "all removed",
      async () => {
        for (const remove of removeButtons().reverse()) {
          await userEvent.click(remove)
        }
      },
      [],
    ],
  ])(
    "keep the phones that were %s during a save, on the screen and for the next save",
    async (_what, change, phones) => {
      const { promise: release, letGo } = held<void>()
      const { saves } = mount("/admin/site_settings", {
        record: FILLED,
        release,
      })
      await userEvent.type(await input(fields.address), " ")
      await click(hu.ra.action.save)
      await waitFor(() => {
        expect(saves).toHaveLength(1)
      })
      await change()
      expect(shownPhones()).toEqual(phones)

      letGo()
      // As stored, without the space.
      await waitFor(async () => {
        expect(await input(fields.address)).toHaveValue(FILLED.address)
      })
      await settled()
      expect(shownPhones()).toEqual(phones)

      await click(hu.ra.action.save)
      await waitFor(() => {
        expect(saves).toHaveLength(2)
      })
      expect(saves[1]?.[1]).toMatchObject({
        address: FILLED.address,
        phones: phones.map(([number, label]) => ({
          number,
          label: label === "" ? null : label,
        })),
        version: "2026-12-11T09:00:00.000001Z",
      })
    }
  )

  it("show the phones of a revision as text", async () => {
    mount("/admin/site_settings", { record: FILLED })
    await input(fields.address)
    await click(hu.history.title)
    const { compare } = hu.history
    await waitFor(() => {
      const rows = within(
        screen.getByRole("table", { name: compare.title })
      ).getAllByRole("row")
      expect(
        rows.map((row) =>
          [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
        )
      ).toEqual([
        ["Mező", "Előtte: 1. változat", "Utána: 2. változat"],
        [`${fields.address}${compare.changed}`, compare.empty, FILLED.address],
        [
          `${fields.phones}${compare.changed}`,
          "56/514-953",
          "56/514-953 (Titkárság), 20/540-4896",
        ],
      ])
    })
  })
})

describe("refused site settings", () => {
  it.each([
    [
      "a phone's number of another character",
      refusal(422, "site_settings.phone_invalid", "phones.1.number"),
      () => phoneInputs(1).number,
      hu.errors["site_settings.phone_invalid"],
    ],
    [
      "a phone's label that is too long",
      refusal(422, "field_too_long", "phones.0.label", { max: 64 }),
      () => phoneInputs(0).label,
      "Legfeljebb 64 karakter lehet.",
    ],
    [
      "an OM identifier of five digits",
      refusal(422, "site_settings.om_identifier_invalid", "om_identifier"),
      () => screen.getByRole("textbox", { name: fields.om_identifier }),
      hu.errors["site_settings.om_identifier_invalid"],
    ],
    [
      "an e-mail address that is none",
      refusal(422, "field_invalid_email", "contact_email"),
      () => screen.getByRole("textbox", { name: fields.contact_email }),
      hu.errors.field_invalid_email,
    ],
  ])("show %s at its input", async (_what, refuse, field, message) => {
    const { saves } = mount("/admin/site_settings", { record: FILLED, refuse })
    await input(fields.address)
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(hu.ra.action.save)
    await waitFor(() => {
      expect(field()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(saves).toHaveLength(1)
  })

  it("show a number without a digit at its phone, naming the digit it needs", async () => {
    // The server refuses the allowed punctuation alone with the format's one
    // code (research: DECISIONS R59 (D267)); the form checks nothing itself.
    const { saves } = mount("/admin/site_settings", {
      record: FILLED,
      refuse: refusal(422, "site_settings.phone_invalid", "phones.1.number"),
    })
    expect(await input(fields.address)).toHaveValue(FILLED.address)
    const { number } = phoneInputs(1)
    await userEvent.clear(number)
    await userEvent.type(number, "( )")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(hu.ra.action.save)
    await waitFor(() => {
      expect(phoneInputs(1).number).toHaveAccessibleDescription(
        expect.stringContaining("legalább egy számjegy")
      )
    })
    expect(saves).toHaveLength(1)
    expect(saves[0]?.[1].phones[1]).toEqual({ number: "( )", label: null })
    // Only that phone shows it, and what was typed stays.
    expect(phoneInputs(0).number).not.toHaveAccessibleDescription(
      expect.stringContaining("legalább egy számjegy")
    )
    expect(phoneInputs(1).number).toHaveValue("( )")
  })

  /** Every phone's number that shows a refusal, by its place in the list. */
  const refusedNumbers = () =>
    screen
      .queryAllByRole("textbox", { name: new RegExp(`^${phone.number}`) })
      .map((number) => number.getAttribute("aria-invalid") === "true")

  /**
   * A button of a phone's row.
   *
   * @param name - the button's label.
   * @param index - the row's place, from 0.
   */
  async function clickInRow(name: string, index: number) {
    const button = screen.getAllByRole("button", { name })[index]
    if (button === undefined) {
      throw new Error(`no „${name}” in row ${String(index)}`)
    }
    await userEvent.click(button)
  }

  it.each<[string, () => Promise<void>, readonly boolean[]]>([
    [
      "corrected",
      async () => {
        await userEvent.type(phoneInputs(1).number, "{Backspace}")
      },
      [false, false],
    ],
    ["taken out", () => clickInRow(hu.ra.action.remove, 1), [false]],
    [
      "corrected and moved",
      async () => {
        await userEvent.type(phoneInputs(1).number, "{Backspace}")
        await clickInRow(hu.ra.action.move_up, 1)
      },
      [false, false],
    ],
  ])(
    "tell of a phone's number that was %s during the save in a notice, and can be saved again",
    async (_what, change, refused) => {
      const { promise: release, letGo } = held<void>()
      const { saves } = mount("/admin/site_settings", {
        record: FILLED,
        refuse: refusal(422, "site_settings.phone_invalid", "phones.1.number"),
        release,
      })
      await input(fields.address)
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await userEvent.type(phoneInputs(1).number, "x")
      await click(hu.ra.action.save)
      await waitFor(() => {
        expect(saves).toHaveLength(1)
      })
      await change()
      letGo()
      await waitFor(() => {
        expect(
          screen.getByRole("button", { name: hu.ra.action.save })
        ).toBeEnabled()
      })
      await settled()
      expect(refusedNumbers()).toEqual(refused)
      expect(
        await screen.findByText(
          `A mentés nem sikerült. ${phone.number}: ${hu.errors["site_settings.phone_invalid"]} Ha közben már javítottad, mentsd el újra!`
        )
      ).toBeVisible()
      await click(hu.ra.action.save)
      await waitFor(() => {
        expect(saves).toHaveLength(2)
      })
    }
  )

  it.each<[string, () => Promise<void>, readonly boolean[]]>([
    [
      "taken out",
      () => clickInRow(hu.ra.action.remove, 0),
      // The refused number is the first one now.
      [true],
    ],
    [
      "moved below it",
      () => clickInRow(hu.ra.action.move_down, 0),
      [true, false],
    ],
    [
      "relabelled",
      async () => {
        await userEvent.type(phoneInputs(0).label, "2")
      },
      [false, true],
    ],
    [
      "taken out, and its own label changed,",
      async () => {
        await clickInRow(hu.ra.action.remove, 0)
        await userEvent.type(phoneInputs(0).label, "2")
      },
      [true],
    ],
    [
      "moved below it, and both labels changed,",
      async () => {
        await clickInRow(hu.ra.action.move_down, 0)
        await userEvent.type(phoneInputs(0).label, "2")
        await userEvent.type(phoneInputs(1).label, "3")
      },
      [true, false],
    ],
  ])(
    "show a phone's refusal at its row when the row above was %s during the save",
    async (_what, change, refused) => {
      const { promise: release, letGo } = held<void>()
      const { saves } = mount("/admin/site_settings", {
        record: FILLED,
        refuse: refusal(422, "site_settings.phone_invalid", "phones.1.number"),
        release,
      })
      await input(fields.address)
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(hu.ra.action.save)
      await waitFor(() => {
        expect(saves).toHaveLength(1)
      })
      await change()
      letGo()
      await waitFor(() => {
        expect(refusedNumbers()).toEqual(refused)
      })
      expect(screen.queryByText(/^A mentés nem sikerült\./)).toBeNull()
    }
  )

  it("show a list of too many phones at the list", async () => {
    mount("/admin/site_settings", {
      record: FILLED,
      refuse: refusal(422, "site_settings.too_many_phones", "phones", {
        max: 10,
      }),
    })
    await input(fields.address)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(hu.ra.action.save)
    expect(
      await screen.findByText("Legfeljebb 10 telefonszám adható meg.")
    ).toBeVisible()
  })

  it("keep what was typed when the record was saved elsewhere meanwhile (ADR 0064)", async () => {
    const { saves } = mount("/admin/site_settings", {
      refuse: refusal(409, "record_changed"),
    })
    await userEvent.type(await input(fields.address), "Próba utca 2.")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(hu.ra.action.save)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(await input(fields.address)).toHaveValue("Próba utca 2.")
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).toMatchObject({
      address: "Próba utca 2.",
      version: NEVER_SAVED,
      overwrite: true,
    })
  })
})
