/**
 * The forced password change through the whole admin (ADR 0006 §4): the
 * sign-in, the guard over every address and the page after the change, over
 * the real auth provider with a `fetch` stub for the admin API. The ways out
 * are in `sign-out-flows.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import type { ChangePasswordRequest } from "@/bindings/ChangePasswordRequest"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"

import { createAuthProvider } from "./auth-provider"
import { createSessionExpiry } from "./session-expiry"

const FULL: MeResponse = {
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
const DUE: MeResponse = { ...FULL, scope: "password_change" }

const TEMPORARY = "ideiglenes jelszó"
const { change_password: TEXT, sign_in: SIGN_IN } = hu.auth

/** A navigation renders as a transition, which a loaded machine holds back. */
const AFTER_NAVIGATION = { timeout: 15_000 }

/** A refusal with the error envelope of ADR 0021 §4. */
function refusal(
  status: number,
  error: string,
  field: string | null = null
): Response {
  return Response.json(
    { error, description: "English text", field, params: {} },
    { status }
  )
}

/**
 * Mounts the admin over an API whose account must change its password.
 *
 * @param entry - the initial path.
 * @param session - the session that the browser starts with, if any.
 * @returns the router, every request as `METHOD path`, and the function that
 *   puts another session into the cookie.
 */
function mountAdmin(entry: string, session?: MeResponse) {
  let me = session
  const requests: string[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const path = String(input).replace("/api/admin", "")
    requests.push(`${init?.method ?? "GET"} ${path}`)
    if (path === "/auth/login") {
      me = DUE
      return Response.json({ step: "change_password" })
    }
    if (me === undefined) {
      return refusal(401, "unauthorized")
    }
    if (path === "/auth/change-password") {
      const request = JSON.parse(String(init?.body)) as ChangePasswordRequest
      if (request.current_password !== TEMPORARY) {
        return refusal(401, "invalid_credentials", "current_password")
      }
      if (request.new_password === TEMPORARY) {
        return refusal(422, "password.unchanged", "new_password")
      }
      me = FULL
      return new Response(null, { status: 204 })
    }
    return Response.json(me)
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
  const setSession = (next: MeResponse) => {
    me = next
  }
  return { router, requests, setSession }
}

/** The forced screen, once it is shown. */
function forcedScreen(): Promise<HTMLElement> {
  return screen.findByTestId("forced-password-change", {}, AFTER_NAVIGATION)
}

/** Changes the password from `current` to `next`. */
async function change(current: string, next = "új jelszó 2027"): Promise<void> {
  for (const [label, value] of [
    [TEXT.current, current],
    [TEXT.new, next],
    [TEXT.repeat, next],
  ]) {
    const input = screen.getByLabelText(`${label} *`)
    await userEvent.clear(input)
    await userEvent.type(input, value)
  }
  await userEvent.click(screen.getByRole("button", { name: TEXT.submit }))
}

describe("the forced password change", () => {
  it("follows the sign-in and then opens the page that was asked for", async () => {
    const { router, requests } = mountAdmin("/admin/about")
    const email = await screen.findByLabelText(/E-mail-cím/)
    await userEvent.type(email, FULL.email)
    await userEvent.type(screen.getByLabelText(/Jelszó/), TEMPORARY)
    await userEvent.click(screen.getByRole("button", { name: SIGN_IN.submit }))

    expect(await forcedScreen()).toHaveTextContent(TEXT.forced_intro)
    expect(screen.queryByTestId("about-page")).toBeNull()
    expect(screen.queryByRole("button", { name: "Profil" })).toBeNull()
    // AGPL-3.0 §13: every page offers the source.
    expect(
      screen.getByRole("link", { name: hu.app.footer.source_code })
    ).toBeVisible()

    await change("rossz jelszó")
    await waitFor(() =>
      expect(
        screen.getByLabelText(`${TEXT.current} *`)
      ).toHaveAccessibleDescription(TEXT.current_wrong)
    )
    // The same password again: refused at the new one, and the screen stays.
    await change(TEMPORARY, TEMPORARY)
    const next = screen.getByLabelText(`${TEXT.new} *`)
    await waitFor(() =>
      expect(next).toHaveAccessibleDescription(
        expect.stringContaining(hu.errors["password.unchanged"])
      )
    )
    expect(next).toBeInvalid()
    expect(screen.getByLabelText(`${TEXT.current} *`)).toBeValid()
    expect(await forcedScreen()).toBeVisible()
    expect(screen.queryByTestId("sign-in-page")).toBeNull()

    await change(TEMPORARY)
    expect(await screen.findByTestId("about-page")).toBeInTheDocument()
    expect(await screen.findByText(TEXT.changed)).toBeInTheDocument()
    expect(screen.queryByTestId("forced-password-change")).toBeNull()
    expect(router.state.location.pathname).toBe("/admin/about")
    expect(
      requests.filter((request) => /logout|refresh/.test(request))
    ).toEqual([])
  })

  it("stands in for every page while the change is due", async () => {
    const { router, requests } = mountAdmin("/admin/", DUE)
    await forcedScreen()
    for (const path of [
      "/admin/account",
      "/admin/change-password",
      "/admin/labels",
      "/admin/posts/create",
      "/admin/nincs-ilyen-oldal",
    ]) {
      await act(() => router.navigate(path))
      expect(await forcedScreen()).toBeInTheDocument()
      expect(screen.queryByRole("navigation")).toBeNull()
      expect(screen.queryByTestId("change-password-page")).toBeNull()
    }
    expect(new Set(requests)).toEqual(new Set(["GET /auth/me"]))
  })

  it("replaces an open page when another tab's sign-in left such a session", async () => {
    const { setSession } = mountAdmin("/admin/about", FULL)
    await screen.findByTestId("about-page")
    setSession(DUE)
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    expect(await forcedScreen()).toBeInTheDocument()
    expect(screen.queryByTestId("about-page")).toBeNull()
  })
})
