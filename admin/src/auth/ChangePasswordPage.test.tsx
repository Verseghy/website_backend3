/**
 * The own password change through the whole admin: from the user menu to the
 * page, over the real auth provider, retry queue and sign-in dialog, with a
 * `fetch` stub for the admin API. Above all, a wrong current password shows
 * at its input and never opens the sign-in dialog.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor } from "@testing-library/react"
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

// ra-core marks a required input with an asterisk after its label.
const CURRENT = "Jelenlegi jelszó *"
const NEW = "Új jelszó *"
const REPEAT = "Új jelszó még egyszer *"

/** A navigation renders as a transition, which a loaded machine holds back. */
const AFTER_NAVIGATION = { timeout: 15_000 }

/** A refusal with the error envelope of ADR 0021 §4. */
function refusal(
  status: number,
  error: string,
  field: string | null = null,
  params: Record<string, number> = {}
): Response {
  return Response.json(
    { error, description: "English text", field, params },
    { status }
  )
}

/**
 * Mounts the admin, signed in, and opens the password page.
 *
 * @param entry - the initial path, or a location with a query or a state.
 * @param answers - the answers to the password changes, in order.
 * @returns the bodies of the changes that the API received.
 */
function mountAdmin(entry: string | Partial<Location>, ...answers: Response[]) {
  const changes: unknown[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    if (String(input) === "/api/admin/auth/me") {
      return Response.json(ME)
    }
    changes.push(JSON.parse(String(init?.body)))
    return answers.shift() ?? refusal(404, "not_found")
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
  return { changes, router }
}

/** Fills the three inputs and submits. */
async function submit(current: string, next: string, repeated = next) {
  const user = userEvent.setup()
  for (const [label, value] of [
    [CURRENT, current],
    [NEW, next],
    [REPEAT, repeated],
  ]) {
    const input = await screen.findByLabelText(label, {}, AFTER_NAVIGATION)
    await user.clear(input)
    await user.type(input, value)
  }
  await user.click(screen.getByRole("button", { name: "Jelszó módosítása" }))
}

describe("ChangePasswordPage", () => {
  it("opens from the user menu, changes the password and empties the form", async () => {
    const { changes, router } = mountAdmin(
      "/admin/about",
      new Response(null, { status: 204 })
    )
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: "Profil" }))
    await user.click(
      await screen.findByRole("menuitem", { name: "Jelszó módosítása" })
    )
    expect(
      await screen.findByText(
        "12–128 karakter; szóköz és ékezetes betű is lehet benne.",
        {},
        AFTER_NAVIGATION
      )
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/change-password")
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toBeRequired()
    }

    await submit("régi jelszó", "új jelszó 2027")
    expect(
      await screen.findByText("A jelszavad megváltozott.")
    ).toBeInTheDocument()
    expect(changes).toEqual([
      { current_password: "régi jelszó", new_password: "új jelszó 2027" },
    ])
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toHaveValue("")
    }
  })

  it("shows a wrong current password at its input, without the sign-in dialog", async () => {
    mountAdmin(
      "/admin/change-password",
      refusal(401, "invalid_credentials", "current_password"),
      new Response(null, { status: 204 })
    )
    await submit("rossz jelszó", "új jelszó 2027")
    await waitFor(() =>
      expect(screen.getByLabelText(CURRENT)).toHaveAccessibleDescription(
        "A jelenlegi jelszó hibás."
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByLabelText(NEW)).toHaveValue("új jelszó 2027")

    // The field error does not hold the next try back.
    await submit("régi jelszó", "új jelszó 2027")
    expect(
      await screen.findByText("A jelszavad megváltozott.")
    ).toBeInTheDocument()
  })

  it("shows the password rule's refusal, with its limit, at the new password", async () => {
    mountAdmin(
      "/admin/change-password",
      refusal(422, "password.too_short", "new_password", { min: 12 })
    )
    await submit("régi jelszó", "rövid")
    expect(
      await screen.findByText(
        "A jelszó túl rövid: legalább 12 karakter legyen."
      )
    ).toBeInTheDocument()
    expect(screen.getByLabelText(NEW)).toBeInvalid()
    expect(screen.getByLabelText(CURRENT)).toBeValid()
  })

  it("shows any other refusal above the form", async () => {
    mountAdmin("/admin/change-password", refusal(429, "too_many_attempts"))
    await submit("régi jelszó", "új jelszó 2027")
    expect(await screen.findByRole("alert")).toHaveTextContent(/Túl sok/)
  })

  // ra-core's own `Form` fills its inputs from both places, so a link could
  // choose the new password, which the user would see only as dots.
  const FILLED = {
    current_password: "idegen jelszó 1",
    new_password: "idegen jelszó 2",
    repeated_password: "idegen jelszó 2",
  }
  it.each([
    [
      "query",
      { search: `?source=${encodeURIComponent(JSON.stringify(FILLED))}` },
    ],
    ["state", { state: { record: FILLED } }],
  ])("takes no password from the location's %s", async (_, location) => {
    const { changes } = mountAdmin(
      { pathname: "/admin/change-password", ...location },
      new Response(null, { status: 204 })
    )
    const user = userEvent.setup()
    const current = await screen.findByLabelText(CURRENT, {}, AFTER_NAVIGATION)
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toHaveValue("")
    }
    await user.type(current, "régi jelszó")
    await user.click(screen.getByRole("button", { name: "Jelszó módosítása" }))
    expect(await screen.findAllByText("Kötelező")).toHaveLength(2)
    expect(changes).toEqual([])

    // The emptied form after a change is not filled either.
    await submit("régi jelszó", "új jelszó 2027")
    expect(
      await screen.findByText("A jelszavad megváltozott.")
    ).toBeInTheDocument()
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toHaveValue("")
    }
    expect(changes).toEqual([
      { current_password: "régi jelszó", new_password: "új jelszó 2027" },
    ])
  })

  it("sends nothing until every input is filled and the new password is repeated alike", async () => {
    const { changes } = mountAdmin("/admin/change-password")
    await userEvent
      .setup()
      .click(
        await screen.findByRole(
          "button",
          { name: "Jelszó módosítása" },
          AFTER_NAVIGATION
        )
      )
    expect(await screen.findAllByText("Kötelező")).toHaveLength(3)
    await submit("régi jelszó", "új jelszó 2027", "új jelszó 2028")
    expect(
      await screen.findByText("A két új jelszó nem egyezik.")
    ).toBeInTheDocument()
    expect(changes).toEqual([])
  })
})
