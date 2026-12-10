/**
 * „Fiókom” through the whole admin: from the user menu to the page, over the
 * real auth provider, retry queue and sign-in dialog, with a `fetch` stub for
 * the admin API. Above all, a wrong current password shows at its input and
 * never opens the sign-in dialog, and no link fills the form.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  RouterProvider,
  createMemoryRouter,
  type Location,
} from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"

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

// ra-core marks a required input with an asterisk after its label.
const NAME = "Név *"
const EMAIL = "E-mail-cím *"
const PASSWORD = "Jelenlegi jelszó *"
const SAVED = "A fiókod adatait elmentettük."
// The buttons of the notice of a save over a newer version (ADR 0064).
const { load: LOAD, overwrite: OVERWRITE } = hu.app.form.stale_save

/** A navigation renders as a transition, which a loaded machine holds back. */
const AFTER_NAVIGATION = { timeout: 15_000 }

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
 *   through, in order; every later one is stored and answered.
 * @returns the bodies of the saves, a setter of the stored account, a switch
 *   after which every read fails, and the router.
 */
function mountAdmin(
  entry: string | Partial<Location>,
  ...refusals: Response[]
) {
  const saves: unknown[] = []
  let stored = ME
  let versions = 0
  let readsFail = false
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    if (String(input) === "/api/admin/account" && init?.method === "PUT") {
      const body = JSON.parse(String(init.body)) as Record<string, string> & {
        overwrite?: boolean
      }
      saves.push(body)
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
    } else if (readsFail) {
      return new Response(null, { status: 500 })
    }
    return Response.json(stored)
  })
  const sessionExpiry = createSessionExpiry()
  const options = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({ ...options, resources: {} })}
        authProvider={createAuthProvider(options)}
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
  const store = (account: Partial<MeResponse>) => {
    versions += 1
    stored = { ...stored, ...account, version: versionAfter(versions) }
  }
  const failReads = () => {
    readsFail = true
  }
  return { saves, store, failReads, router }
}

/** Replaces what an input holds, once the page shows it. */
async function type(label: string, value: string) {
  const user = userEvent.setup()
  const input = await screen.findByLabelText(label, {}, AFTER_NAVIGATION)
  await user.clear(input)
  await user.type(input, value)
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
    const name = await screen.findByLabelText(NAME, {}, AFTER_NAVIGATION)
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
    const name = await screen.findByLabelText(NAME, {}, AFTER_NAVIGATION)
    await waitFor(() => expect(name).toHaveValue("Minta Olga"))
    expect(screen.getByLabelText(EMAIL)).toHaveValue(NEW_EMAIL)
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
  })

  it("keeps what was typed when a newer answer about the account arrives", async () => {
    const { saves, store } = mountAdmin("/admin/account")
    await type(NAME, "Minta Olga")
    store({ name: "Másik Név", email: NEW_EMAIL })
    // The user returns to the tab, and react-query reads the account again.
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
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
    await screen.findByLabelText(NAME, {}, AFTER_NAVIGATION)
    store({ name: "Másik Név" })
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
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
      .click(
        await screen.findByRole(
          "link",
          { name: "Jelszó módosítása" },
          AFTER_NAVIGATION
        )
      )
    expect(
      await screen.findByTestId("change-password-page", {}, AFTER_NAVIGATION)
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
    await screen.findByLabelText(NAME, {}, AFTER_NAVIGATION)
    await save()
    expect(await screen.findByText(SAVED)).toBeInTheDocument()
    expect(saves).toEqual([
      { name: ME.name, email: ME.email, version: ME.version },
    ])
    expect(screen.getByLabelText(EMAIL)).toHaveValue(ME.email)
  })
})
