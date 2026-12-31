/**
 * „Fiókom” through the whole admin: from the user menu to the page, over the
 * real auth provider, retry queue and sign-in dialog, with a `fetch` stub for
 * the admin API. Above all, a wrong current password shows at its input and
 * never opens the sign-in dialog, and no link fills the form.
 *
 * The page stays open after its save, so what is typed during the save stays
 * too. Those tests hold the answer back until the text is typed, so none of
 * them depends on how fast anything is.
 */
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  RouterProvider,
  createMemoryRouter,
  type Location,
} from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import type { MeResponse } from "@/bindings/MeResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"
import { held, settled } from "@/test/saved-form"

import { createAuthProvider } from "./auth-provider"
import { createSessionExpiry } from "./session-expiry"

const ME: MeResponse = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: [],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {},
}
const NEW_EMAIL = "uj@example.test"
const THIRD_EMAIL = "harmadik@example.test"

// ra-core marks a required input with an asterisk after its label.
const NAME = "Név *"
const EMAIL = "E-mail-cím *"
const PASSWORD = "Jelenlegi jelszó *"
const SAVED = "A fiókod adatait elmentettük."
// The buttons of the notice of a save over a newer version (ADR 0064).
const { load: LOAD, overwrite: OVERWRITE } = hu.app.form.stale_save

/** A refusal with the error envelope of ADR 0021 §4. */
function refusal(
  status: number,
  error: string,
  field: string | null = null,
  params: Record<string, string> = {}
): Response {
  return Response.json(
    { error, description: "English text", field, params },
    { status }
  )
}

/**
 * The version of the account after its `n`th save since {@link ME}.
 *
 * @param n - how many saves came after the one that {@link ME} shows.
 * @returns the version, as backend3 sends one (ADR 0064).
 */
function versionAfter(n: number): string {
  return `2026-12-09T08:00:00.${String(n + 1).padStart(6, "0")}Z`
}

/**
 * Mounts the admin, signed in as {@link ME}, at `entry`.
 *
 * Like backend3, the fake refuses a save that is based on a version other
 * than the stored one unless it says to overwrite (`409 record_changed`,
 * ADR 0064), before it reads anything else of it, and every stored save,
 * the page's own or another browser's (`store`), makes a new version.
 *
 * @param entry - the initial path, or a location with a query or a state.
 * @param refusals - the answers to the first saves that the version lets
 *   through, in order, an `Error` for one that no answer comes to; every later
 *   one is stored and answered.
 * @returns the bodies of the saves, a setter of the stored account, a switch
 *   after which every read fails, what holds the answers to the saves, and
 *   what holds those to the reads, back until its own answer is called, and
 *   the router. A held answer says what was stored when it was asked for.
 */
function mountAdmin(
  entry: string | Partial<Location>,
  ...refusals: (Response | Error)[]
) {
  const saves: unknown[] = []
  let stored = ME
  let versions = 0
  let readsFail = false
  let released = Promise.resolve()
  let readsReleased = Promise.resolve()
  /** The server's part of a save: it is stored, or refused, at once. */
  const answerSave = (
    body: Record<string, string> & { overwrite?: boolean }
  ): Response | Error => {
    if (body.version !== stored.version && body.overwrite !== true) {
      return refusal(409, "record_changed")
    }
    const refused = refusals.shift()
    if (refused !== undefined) {
      return refused
    }
    versions += 1
    stored = {
      ...stored,
      name: body.name.trim(),
      email: body.email.trim(),
      version: versionAfter(versions),
    }
    return Response.json(stored)
  }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    if (String(input) === "/api/admin/account" && init?.method === "PUT") {
      const body = JSON.parse(String(init.body)) as Record<string, string>
      saves.push(body)
      const answer = answerSave(body)
      await released
      if (answer instanceof Error) {
        throw answer
      }
      return answer
    }
    const answer = readsFail
      ? new Response(null, { status: 500 })
      : Response.json(stored)
    await readsReleased
    return answer
  })
  const sessionExpiry = createSessionExpiry()
  const options = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({ ...options, resources: {} })}
        authProvider={createAuthProvider(options)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={createAdminQueryClient()}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  const store = (account: Partial<MeResponse>) => {
    versions += 1
    stored = { ...stored, ...account, version: versionAfter(versions) }
  }
  const failReads = () => {
    readsFail = true
  }
  const holdAnswers = () => {
    const { promise, letGo } = held<void>()
    released = promise
    return async () => {
      letGo()
      await settled()
    }
  }
  const holdReads = () => {
    const { promise, letGo } = held<void>()
    readsReleased = promise
    return async () => {
      letGo()
      await settled()
    }
  }
  return { saves, store, failReads, holdAnswers, holdReads, router }
}

/** Replaces what an input holds, once the page shows it. */
async function type(label: string, value: string) {
  const user = userEvent.setup()
  const input = await screen.findByLabelText(label)
  await user.clear(input)
  await user.type(input, value)
}

/** Reads the account again, as a user does who returns to the tab. */
function returnToTheTab() {
  act(() => {
    window.dispatchEvent(new Event("visibilitychange"))
  })
}

/**
 * Waits until ra-core knows an account with this name: the user menu shows its
 * initials, whatever the form does with the answer.
 *
 * @param initials - the initials of the name.
 */
async function untilRead(initials: string) {
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Profil" })).toHaveTextContent(
      new RegExp(`^${initials}$`)
    )
  )
  await settled()
}

/** Clicks „Mentés”. */
async function save() {
  await userEvent.setup().click(screen.getByRole("button", { name: "Mentés" }))
}

describe("AccountPage", () => {
  it("opens from the user menu and saves a new name without a password", async () => {
    const { saves, router } = mountAdmin("/admin/about")
    const user = userEvent.setup()
    const menu = await screen.findByRole("button", { name: "Profil" })
    await user.click(menu)
    await user.click(await screen.findByRole("menuitem", { name: "Fiókom" }))
    const name = await screen.findByLabelText(NAME)
    expect(router.state.location.pathname).toBe("/admin/account")
    expect(name).toHaveValue(ME.name)
    expect(screen.getByLabelText(EMAIL)).toHaveValue(ME.email)
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()

    await type(NAME, " Minta Olga ")
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves).toEqual([
      { name: " Minta Olga ", email: ME.email, version: ME.version },
    ])
    // As stored, in the form and in the user menu.
    await waitFor(() => expect(name).toHaveValue("Minta Olga"))
    await waitFor(() => expect(menu).toHaveTextContent(/^MO$/))
  })

  it("reads the account again when it opens", async () => {
    const { store } = mountAdmin("/admin/about")
    const user = userEvent.setup()
    const menu = await screen.findByRole("button", { name: "Profil" })
    await waitFor(() => expect(menu).toHaveTextContent(/^PS$/))
    // Another browser has changed the account since the menu read it.
    store({ name: "Minta Olga", email: NEW_EMAIL })
    await user.click(menu)
    await user.click(await screen.findByRole("menuitem", { name: "Fiókom" }))
    const name = await screen.findByLabelText(NAME)
    await waitFor(() => expect(name).toHaveValue("Minta Olga"))
    expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
  })

  it("keeps what was typed when a newer answer about the account arrives", async () => {
    const { saves, store } = mountAdmin("/admin/account")
    await type(NAME, "Minta Olga")
    store({ name: "Másik Név", email: NEW_EMAIL })
    // The user returns to the tab, and react-query reads the account again.
    returnToTheTab()
    await waitFor(() =>
      expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    )
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
    // Nobody typed the new address, so it needs no password.
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    // The typed name is based on the version that the form showed, which
    // another browser has replaced since (ADR 0064).
    await save()
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(notice).toHaveFocus()
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
    expect(screen.queryByText(SAVED)).not.toBeInTheDocument()

    // Saved over it on purpose.
    await userEvent
      .setup()
      .click(within(notice).getByRole("button", { name: OVERWRITE }))
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves).toEqual([
      { name: "Minta Olga", email: NEW_EMAIL, version: ME.version },
      {
        name: "Minta Olga",
        email: NEW_EMAIL,
        version: ME.version,
        overwrite: true,
      },
    ])
    expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
    // The next save is based on what that one stored.
    await type(NAME, "Minta Olga Anna")
    await save()
    await waitFor(() => expect(saves).toHaveLength(3))
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga Anna",
      email: NEW_EMAIL,
      version: versionAfter(2),
    })
    expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
  })

  it("bases a save on a newer answer that came while nothing was typed", async () => {
    const { saves, store } = mountAdmin("/admin/account")
    await screen.findByLabelText(NAME)
    store({ name: "Másik Név" })
    returnToTheTab()
    await waitFor(() =>
      expect(screen.getByLabelText(NAME)).toHaveValue("Másik Név")
    )
    await type(NAME, "Minta Olga")
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves).toEqual([
      { name: "Minta Olga", email: ME.email, version: versionAfter(1) },
    ])
  })

  it("loads the account as it is now in the place of what was typed", async () => {
    const { saves, store } = mountAdmin("/admin/account")
    await type(NAME, "Minta Olga")
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    store({ name: "Másik Név" })
    await save()
    const notice = await screen.findByTestId("stale-save")
    await userEvent
      .setup()
      .click(within(notice).getByRole("button", { name: LOAD }))
    await waitFor(() =>
      expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
    )
    expect(screen.getByLabelText(NAME)).toHaveValue("Másik Név")
    expect(screen.getByLabelText(EMAIL)).toHaveValue(ME.email)
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()

    await type(NAME, "Minta Olga")
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: ME.email,
      version: versionAfter(1),
    })
  })

  it("loads the account as it was at the refusal, also when an older read is still on its way", async () => {
    const { store, holdReads, router } = mountAdmin("/admin/about")
    await untilRead("PS")
    const answerReads = holdReads()
    // The page's own read: the form shows what the user menu knows meanwhile.
    await act(() => router.navigate("/admin/account"))
    await type(NAME, "Minta Olga")
    store({ name: "Másik Név" })
    await save()
    const notice = await screen.findByTestId("stale-save")
    await userEvent
      .setup()
      .click(within(notice).getByRole("button", { name: LOAD }))
    await answerReads()
    await waitFor(() =>
      expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
    )
    expect(screen.getByLabelText(NAME)).toHaveValue("Másik Név")
  })

  it("knows the saved address when the read after the save fails", async () => {
    const { saves, failReads } = mountAdmin("/admin/account")
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    failReads()
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    )
    expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)

    await type(NAME, "Minta Olga")
    await save()
    await waitFor(() => expect(saves).toHaveLength(2))
    // Based on the version that the first save answered.
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: NEW_EMAIL,
      version: versionAfter(1),
    })
  })

  it("links to the password change", async () => {
    const { router } = mountAdmin("/admin/account")
    await userEvent
      .setup()
      .click(await screen.findByRole("link", { name: "Jelszó módosítása" }))
    expect(
      await screen.findByTestId("change-password-page")
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/change-password")
  })

  it("asks for the password of a new address, and shows a wrong one at its input without the sign-in dialog", async () => {
    const { saves } = mountAdmin(
      "/admin/account",
      refusal(401, "invalid_credentials", "current_password")
    )
    await type(EMAIL, NEW_EMAIL)
    await save()
    // Nothing is sent without the password.
    expect(await screen.findByText("Kötelező")).toBeInTheDocument()
    expect(saves).toEqual([])
    for (const label of [NAME, EMAIL, PASSWORD]) {
      expect(screen.getByLabelText(label)).toBeRequired()
    }

    await type(PASSWORD, "rossz jelszó")
    await save()
    await waitFor(() =>
      expect(screen.getByLabelText(PASSWORD)).toHaveAccessibleDescription(
        /A jelenlegi jelszó hibás\./
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)

    await type(PASSWORD, "jó jelszó")
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves).toEqual(
      ["rossz jelszó", "jó jelszó"].map((current_password) => ({
        name: ME.name,
        email: NEW_EMAIL,
        current_password,
        version: ME.version,
      }))
    )
    // The new address is the stored one now, and the password is gone.
    await waitFor(() =>
      expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    )
    await type(EMAIL, ME.email)
    expect(await screen.findByLabelText(PASSWORD)).toHaveValue("")
  })

  it("shows a taken address at its input, and saves the name once the address is back", async () => {
    const { saves } = mountAdmin(
      "/admin/account",
      refusal(401, "invalid_credentials", "current_password"),
      refusal(409, "user.email_taken", "email", { email: NEW_EMAIL })
    )
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "rossz jelszó")
    await save()
    expect(
      await screen.findByText("A jelenlegi jelszó hibás.")
    ).toBeInTheDocument()
    await type(PASSWORD, "jó jelszó")
    await save()
    expect(
      await screen.findByText(
        `A(z) „${NEW_EMAIL}” címmel már van másik fiók. Adj meg másik e-mail-címet!`
      )
    ).toBeInTheDocument()
    expect(screen.getByLabelText(EMAIL)).toBeInvalid()

    await type(EMAIL, ME.email)
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves.at(-1)).toEqual({
      name: ME.name,
      email: ME.email,
      version: ME.version,
    })
  })

  it("asks for the password when only the server knows that the address is new", async () => {
    const { store, saves } = mountAdmin(
      "/admin/account",
      refusal(422, "field_required", "current_password")
    )
    await type(NAME, "Minta Olga")
    // Another browser has changed the address since the page opened, so the
    // save is refused first for its version (ADR 0064), and the server
    // learns that the address is new only when it is saved over on purpose.
    store({ email: NEW_EMAIL })
    await save()
    const overwrite = async () => {
      await userEvent.setup().click(
        within(await screen.findByTestId("stale-save")).getByRole("button", {
          name: OVERWRITE,
        })
      )
    }
    await overwrite()
    await waitFor(() =>
      expect(screen.getByLabelText(PASSWORD)).toHaveAccessibleDescription(
        /Ezt a mezőt ki kell tölteni\./
      )
    )
    await type(PASSWORD, "jó jelszó")
    await overwrite()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: ME.email,
      current_password: "jó jelszó",
      version: ME.version,
      overwrite: true,
    })
  })

  it("shows any other refusal above the form", async () => {
    mountAdmin("/admin/account", refusal(429, "too_many_attempts"))
    await type(NAME, "Minta Olga")
    await save()
    expect(await screen.findByRole("alert")).toHaveTextContent(/Túl sok/)
  })

  // ra-core's own `Form` fills its inputs from both places.
  const FILLED = { name: "Idegen", email: "idegen@example.test" }
  it.each([
    [
      "query",
      { search: `?source=${encodeURIComponent(JSON.stringify(FILLED))}` },
    ],
    ["state", { state: { record: FILLED } }],
  ])("takes nothing from the location's %s", async (_, location) => {
    const { saves } = mountAdmin({ pathname: "/admin/account", ...location })
    await screen.findByLabelText(NAME)
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves).toEqual([
      { name: ME.name, email: ME.email, version: ME.version },
    ])
    expect(screen.getByLabelText(EMAIL)).toHaveValue(ME.email)
  })
})

describe("AccountPage during a save", () => {
  /** „Mentés”, which a save closes until its answer. */
  const saveButton = () => screen.getByRole("button", { name: "Mentés" })

  /** Presses „Mentés” and waits until the save is on its way. */
  async function press(saves: readonly unknown[]) {
    const before = saves.length
    await save()
    await waitFor(() => expect(saves).toHaveLength(before + 1))
  }

  it("keeps a name that was typed meanwhile, unsaved, for the next save, and shows the saved one in the user menu", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga ")
    const name = screen.getByLabelText<HTMLInputElement>(NAME)
    await press(saves)
    await userEvent.type(name, "Bea")
    // The cursor stands in the middle of the text.
    name.setSelectionRange(3, 3)

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Profil" })).toHaveTextContent(
        /^MO$/
      )
    )
    expect(screen.getByLabelText(NAME)).toBe(name)
    expect(name).toHaveValue("Minta Olga Bea")
    expect(name).toHaveFocus()
    expect(name.selectionStart).toBe(3)

    await press(saves)
    await waitFor(() => expect(saveButton()).toBeEnabled())
    expect(saves).toEqual([
      { name: "Minta Olga ", email: ME.email, version: ME.version },
      { name: "Minta Olga Bea", email: ME.email, version: versionAfter(1) },
    ])
    expect(name).toHaveValue("Minta Olga Bea")
    expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
  })

  it("keeps an address that was typed meanwhile, whose password is typed anew, and shows the name as stored", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, " Minta Olga ")
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    await type(EMAIL, THIRD_EMAIL)
    await userEvent.type(screen.getByLabelText(PASSWORD), "!")

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(screen.getByLabelText(EMAIL)).toHaveValue(THIRD_EMAIL)
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
    // Never kept beyond the save, not even when it was typed meanwhile.
    expect(screen.getByLabelText(PASSWORD)).toHaveValue("")

    // Nothing is sent without the password.
    await save()
    expect(await screen.findByText("Kötelező")).toBeInTheDocument()
    expect(saves).toHaveLength(1)
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    await waitFor(() =>
      expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    )
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: THIRD_EMAIL,
      current_password: "jó jelszó",
      version: versionAfter(1),
    })
  })

  it("takes the password input away with a stored address when only the name was typed meanwhile", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    await type(NAME, "Minta Olga")

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
    await press(saves)
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: NEW_EMAIL,
      version: versionAfter(1),
    })
  })

  it("keeps the old name that was typed back meanwhile, also when the account is read again", async () => {
    const { saves, store, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga")
    await press(saves)
    await type(NAME, ME.name)

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(screen.getByLabelText(NAME)).toHaveValue(ME.name)
    // Another browser saves, and this one reads the account: the typed name
    // is based on the version that this page saved, not on that one.
    store({ name: "Másik Név", email: NEW_EMAIL })
    returnToTheTab()
    await waitFor(() =>
      expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    )
    expect(screen.getByLabelText(NAME)).toHaveValue(ME.name)
    await press(saves)
    expect(await screen.findByTestId("stale-save")).toHaveTextContent(
      hu.errors.record_changed
    )
    expect(saves.at(-1)).toEqual({
      name: ME.name,
      email: NEW_EMAIL,
      version: versionAfter(1),
    })
    expect(screen.getByLabelText(NAME)).toHaveValue(ME.name)
  })

  it("keeps the old name that was typed back meanwhile when the account is read before the answer", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga")
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    await type(NAME, ME.name)
    // The account as this save stored it.
    returnToTheTab()
    await untilRead("MO")
    expect(screen.getByLabelText(NAME)).toHaveValue(ME.name)

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(screen.getByLabelText(NAME)).toHaveValue(ME.name)
    expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    await press(saves)
    expect(saves.at(-1)).toEqual({
      name: ME.name,
      email: NEW_EMAIL,
      version: versionAfter(1),
    })
  })

  it("keeps the old address that was typed back meanwhile when the account is read before the answer", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga")
    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    await type(EMAIL, ME.email)
    returnToTheTab()
    await untilRead("MO")
    expect(screen.getByLabelText(EMAIL)).toHaveValue(ME.email)

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(screen.getByLabelText(EMAIL)).toHaveValue(ME.email)
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
    // The old address is a new one now, which takes the password again.
    expect(screen.getByLabelText(PASSWORD)).toHaveValue("")
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: ME.email,
      current_password: "jó jelszó",
      version: versionAfter(1),
    })
  })

  it("shows a change made elsewhere that was read before the answer as stored, not as typed", async () => {
    const { saves, store, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga")
    await press(saves)
    store({ name: "Kis Pál", email: NEW_EMAIL })
    returnToTheTab()
    await untilRead("KP")

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    )
    // Nobody typed the address, so it needs no password.
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    expect(screen.getByLabelText(NAME)).toHaveValue("Kis Pál")
    await type(NAME, "Minta Olga")
    await press(saves)
    await waitFor(() => expect(saveButton()).toBeEnabled())
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga",
      email: NEW_EMAIL,
      version: versionAfter(2),
    })
    expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
  })

  it("never goes back to the save before, whose reading came while this one was under way", async () => {
    const { saves, failReads, holdAnswers, holdReads } =
      mountAdmin("/admin/account")
    await type(NAME, "Minta Olga")
    const letReadsGo = holdReads()
    await press(saves)
    expect(await screen.findByText(SAVED)).toBeInTheDocument()

    const letGo = holdAnswers()
    await type(NAME, "Kis Pál")
    await press(saves)
    await letReadsGo()
    await untilRead("MO")
    // No reading comes after this save, which would put it right.
    failReads()
    await letGo()
    await waitFor(() => expect(saveButton()).toBeEnabled())
    await settled()
    expect(screen.getByLabelText(NAME)).toHaveValue("Kis Pál")

    await type(EMAIL, NEW_EMAIL)
    await type(PASSWORD, "jó jelszó")
    await press(saves)
    expect(saves.at(-1)).toEqual({
      name: "Kis Pál",
      email: NEW_EMAIL,
      current_password: "jó jelszó",
      version: versionAfter(2),
    })
    expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
  })

  it("takes what was stored for a text that is again as it was sent", async () => {
    const { saves, store, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga ")
    await press(saves)
    await userEvent.type(screen.getByLabelText(NAME), "B{Backspace}")

    await letGo()
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
    // It counts as saved: a newer answer about the account replaces it.
    store({ name: "Másik Név" })
    returnToTheTab()
    await waitFor(() =>
      expect(screen.getByLabelText(NAME)).toHaveValue("Másik Név")
    )
  })

  it("keeps what was typed while „Mentés így is” was under way", async () => {
    const { saves, store, holdAnswers } = mountAdmin("/admin/account")
    await type(NAME, "Minta Olga")
    store({ name: "Másik Név" })
    await save()
    const notice = await screen.findByTestId("stale-save")
    const letGo = holdAnswers()
    await userEvent.click(
      within(notice).getByRole("button", { name: OVERWRITE })
    )
    await waitFor(() => expect(saves).toHaveLength(2))
    await userEvent.type(screen.getByLabelText(NAME), " Bea")

    await letGo()
    expect(screen.queryByTestId("stale-save")).not.toBeInTheDocument()
    expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga Bea")
    await press(saves)
    expect(saves.at(-1)).toEqual({
      name: "Minta Olga Bea",
      email: ME.email,
      version: versionAfter(2),
    })
  })

  it("sends one request, however often it is pressed, also after a newer answer about the account", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    const letGo = holdAnswers()
    await type(NAME, "Minta Olga ")
    const name = screen.getByLabelText(NAME)
    await press(saves)
    expect(saveButton()).toBeDisabled()
    const pressAgain = async () => {
      await userEvent.dblClick(saveButton())
      await userEvent.type(name, "{Enter}")
      // What a browser sends for Enter while the submit button works.
      fireEvent.submit(name)
      await settled()
    }
    await pressAgain()
    // The account is stored, and this answer about it comes before the save's.
    returnToTheTab()
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Profil" })).toHaveTextContent(
        /^MO$/
      )
    )
    await settled()
    expect(saveButton()).toBeDisabled()
    await pressAgain()
    expect(saves).toHaveLength(1)

    await letGo()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(name).toHaveValue("Minta Olga")
    expect(saveButton()).toBeEnabled()
    expect(saves).toHaveLength(1)
  })

  it("sends one request for two presses before React has rendered", async () => {
    const { saves, holdAnswers } = mountAdmin("/admin/account")
    holdAnswers()
    await type(NAME, "Minta Olga")
    act(() => {
      saveButton().click()
      saveButton().click()
    })
    await settled()
    expect(saves).toHaveLength(1)
    expect(saveButton()).toBeDisabled()
  })

  describe("that is refused", () => {
    it.each([
      [
        "for a taken address",
        () => refusal(409, "user.email_taken", "email", { email: NEW_EMAIL }),
        EMAIL,
        `A(z) „${NEW_EMAIL}” címmel már van másik fiók.`,
      ],
      [
        "for an invalid address",
        () => refusal(422, "field_invalid_email", "email"),
        EMAIL,
        hu.errors.field_invalid_email,
      ],
      [
        "for a wrong password",
        () => refusal(401, "invalid_credentials", "current_password"),
        PASSWORD,
        "A jelenlegi jelszó hibás.",
      ],
    ])(
      "%s keeps everything typed and says so at the input",
      async (_why, answer, label, message) => {
        const { saves, holdAnswers } = mountAdmin("/admin/account", answer())
        const letGo = holdAnswers()
        await type(EMAIL, NEW_EMAIL)
        await type(PASSWORD, "jelszó")
        await press(saves)
        await type(NAME, "Minta Olga")

        await letGo()
        await waitFor(() =>
          expect(screen.getByLabelText(label)).toHaveAccessibleDescription(
            expect.stringContaining(message)
          )
        )
        expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")
        expect(screen.getByLabelText(NAME)).toHaveFocus()
        expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
        expect(screen.getByLabelText(PASSWORD)).toHaveValue("jelszó")
        expect(screen.queryByRole("alert")).not.toBeInTheDocument()

        await press(saves)
        expect(await screen.findByText(SAVED)).toBeInTheDocument()
        expect(saves.at(-1)).toEqual({
          name: "Minta Olga",
          email: NEW_EMAIL,
          current_password: "jelszó",
          version: ME.version,
        })
      }
    )

    /** What stands above the form about an input that was changed since. */
    const above = (field: string, message: string) =>
      `A mentés nem sikerült. ${field}: ${message} Ha közben már javítottad, mentsd el újra!`

    it.each([
      ["address", EMAIL, "E-mail-cím", "email", THIRD_EMAIL],
      [
        "password",
        PASSWORD,
        "Jelenlegi jelszó",
        "current_password",
        "jó jelszó",
      ],
      ["name", NAME, "Név", "name", "Minta Olga"],
    ])(
      "says so above the form when the refused %s was corrected meanwhile, whose input shows no error",
      async (_which, label, field, member, corrected) => {
        const { saves, holdAnswers } = mountAdmin(
          "/admin/account",
          refusal(422, "field_required", member)
        )
        const letGo = holdAnswers()
        await type(NAME, "Minta")
        await type(EMAIL, NEW_EMAIL)
        await type(PASSWORD, "jelszó")
        await press(saves)
        await type(label, corrected)

        await letGo()
        expect(await screen.findByRole("alert")).toHaveTextContent(
          above(field, hu.errors.field_required)
        )
        const input = screen.getByLabelText(label)
        expect(input).toHaveValue(corrected)
        expect(input).toBeValid()
        expect(input).toHaveFocus()

        await press(saves)
        expect(await screen.findByText(SAVED)).toBeInTheDocument()
        expect(screen.queryByRole("alert")).not.toBeInTheDocument()
        expect(saves.at(-1)).toEqual({
          ...(saves[0] as object),
          [member]: corrected,
        })
      }
    )

    it("says so at the input also when a change made elsewhere was read before the refusal, which shows after it", async () => {
      const { saves, store, holdAnswers } = mountAdmin(
        "/admin/account",
        refusal(409, "user.email_taken", "email", { email: NEW_EMAIL })
      )
      await type(EMAIL, NEW_EMAIL)
      await type(PASSWORD, "jó jelszó")
      store({ name: "Kis Pál" })
      await save()
      const notice = await screen.findByTestId("stale-save")
      const letGo = holdAnswers()
      await userEvent.click(
        within(notice).getByRole("button", { name: OVERWRITE })
      )
      await waitFor(() => expect(saves).toHaveLength(2))
      store({ name: "Nagy Éva" })
      returnToTheTab()
      await untilRead("NÉ")

      await letGo()
      await waitFor(() =>
        expect(screen.getByLabelText(NAME)).toHaveValue("Nagy Éva")
      )
      expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
      expect(screen.getByLabelText(EMAIL)).toHaveAccessibleDescription(
        expect.stringContaining("címmel már van másik fiók")
      )
      expect(screen.getByLabelText(PASSWORD)).toHaveValue("jó jelszó")
    })

    it("says above the form that the password was wrong when its input has gone with the new address", async () => {
      const { saves, holdAnswers } = mountAdmin(
        "/admin/account",
        refusal(401, "invalid_credentials", "current_password")
      )
      const letGo = holdAnswers()
      await type(NAME, "Minta Olga")
      await type(EMAIL, NEW_EMAIL)
      await type(PASSWORD, "rossz jelszó")
      await press(saves)
      await type(EMAIL, ME.email)
      expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()

      await letGo()
      expect(await screen.findByRole("alert")).toHaveTextContent(
        above("Jelenlegi jelszó", "A jelenlegi jelszó hibás.")
      )
      expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
      await press(saves)
      expect(await screen.findByText(SAVED)).toBeInTheDocument()
      expect(saves.at(-1)).toEqual({
        name: "Minta Olga",
        email: ME.email,
        version: ME.version,
      })
    })

    it("keeps everything typed when the account was saved elsewhere, and when no answer comes", async () => {
      const { saves, store, holdAnswers } = mountAdmin(
        "/admin/account",
        new TypeError("Failed to fetch")
      )
      let letGo = holdAnswers()
      await type(NAME, "Minta")
      await press(saves)
      await userEvent.type(screen.getByLabelText(NAME), " Olga")
      await letGo()
      expect(await screen.findByRole("alert")).toHaveTextContent(
        hu.auth.account.failed
      )
      expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga")

      store({ email: NEW_EMAIL })
      letGo = holdAnswers()
      await press(saves)
      await userEvent.type(screen.getByLabelText(NAME), " Bea")
      // The notice takes the focus while React renders. user-event answers the
      // blur of a typed input with an event of its own, which React does not
      // expect there, so the input is left first.
      await userEvent.tab()
      await letGo()
      const notice = await screen.findByTestId("stale-save")
      expect(screen.getByLabelText(NAME)).toHaveValue("Minta Olga Bea")
      await userEvent.click(
        within(notice).getByRole("button", { name: OVERWRITE })
      )
      expect(await screen.findByText(SAVED)).toBeInTheDocument()
      // All three are based on the version that the form showed.
      expect(saves).toEqual([
        { name: "Minta", email: ME.email, version: ME.version },
        { name: "Minta Olga", email: ME.email, version: ME.version },
        {
          name: "Minta Olga Bea",
          email: ME.email,
          version: ME.version,
          overwrite: true,
        },
      ])
    })
  })
})
