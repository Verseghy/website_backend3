/**
 * The admin root mounted the way `main.tsx` mounts it, but on a memory router
 * built from the same route table (`adminRoutes`), with the real auth
 * provider over a `fetch` stub that plays the admin API's `/auth` routes.
 */
import type { ReactNode } from "react"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { QueryClient } from "@tanstack/react-query"
import { Route, RouterProvider, createMemoryRouter } from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import {
  DASHBOARD,
  createDashboardHandlers,
} from "@/dashboard/dashboard-handlers"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"

const SHA = "fedcba9876543210fedcba9876543210fedcba98"

/**
 * How long a test waits for the page that follows a sign-out or the end of a
 * session. ra-core navigates after `logout` in a `setTimeout`, and React swaps
 * the whole layout for the sign-in page in one render; on a loaded machine
 * that takes more than a second. A wait that runs out is more likely a
 * sign-out that loops than a slow machine:
 * `src/auth/sign-out-flows.test.tsx` counts the navigations of every way
 * out.
 */
const AFTER_SIGN_OUT = { timeout: 5000 }

const ME: MeResponse = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: ["writer"],
  permissions: ["edit posts", "edit labels", "edit authors", "manage media"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {},
}

/**
 * A JSON answer.
 *
 * @param status - the HTTP status.
 * @param body - the body.
 * @returns a `Response`.
 */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  })
}

/**
 * A stand-in for the admin API's `/auth` routes and its `/dashboard`:
 * `/auth/me` answers `account` while `signedIn` is true and `401
 * unauthorized` otherwise, `/dashboard` an account without a section alike,
 * `/auth/login` signs `loginAs` in with `password`, `/auth/logout` ends the
 * session (`204`), or answers `401` when there is none, and `/auth/refresh`
 * renews it (`204`), or answers `401` when there is none.
 */
class FakeAuthApi {
  /** Whether the browser holds a session cookie. */
  signedIn: boolean
  /** The account whose session the cookie holds. */
  account: MeResponse = ME
  /**
   * The account that the next sign-in yields: `ME`, unless a test plays a
   * sign-in in another tab that overwrites the cookie in the meantime.
   */
  loginAs: MeResponse = ME
  /** The `fetch` stub to hand to the auth provider. */
  readonly fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = String(input)
    if (url === "/api/admin/auth/me" || url === "/api/admin/dashboard") {
      // The dashboard is that of an account without a section to see.
      return this.signedIn
        ? json(200, url.endsWith("/me") ? this.account : {})
        : json(401, {
            error: "unauthorized",
            description: "d",
            field: null,
            params: {},
          })
    }
    if (url === "/api/admin/auth/login" && init?.method === "POST") {
      const { password } = JSON.parse(String(init.body)) as {
        password: string
      }
      if (password !== "helyes jelszó") {
        return json(401, {
          error: "invalid_credentials",
          description: "d",
          field: null,
          params: {},
        })
      }
      this.signedIn = true
      this.account = this.loginAs
      return json(200, { step: "done" })
    }
    if (url === "/api/admin/auth/refresh" && init?.method === "POST") {
      return this.signedIn
        ? new Response(null, { status: 204 })
        : json(401, {
            error: "unauthorized",
            description: "d",
            field: null,
            params: {},
          })
    }
    if (url === "/api/admin/auth/logout" && init?.method === "POST") {
      if (!this.signedIn) {
        return json(401, {
          error: "unauthorized",
          description: "d",
          field: null,
          params: {},
        })
      }
      this.signedIn = false
      return new Response(null, { status: 204 })
    }
    return json(404, {
      error: "not_found",
      description: "d",
      field: null,
      params: {},
    })
  })

  /**
   * @param signedIn - whether the browser starts with a session.
   */
  constructor(signedIn: boolean) {
    this.signedIn = signedIn
  }
}

/**
 * Mounts the admin at `entry`.
 *
 * @param entry - the initial URL, path plus query.
 * @param developmentRoutes - routes a development build adds, as `main.tsx`
 *   passes them.
 * @param api - the fake `/auth` routes; signed in unless the test says
 *   otherwise.
 * @param activity - where the session's activity tracker listens and its
 *   clock, which the date inputs' calendar reads too; by default a target
 *   that no test dispatches on, so the tracker stays quiet.
 * @returns the memory router, to inspect its location.
 */
function mountAdmin(
  entry: string,
  developmentRoutes?: ReactNode,
  api: FakeAuthApi = new FakeAuthApi(true),
  activity: { target: EventTarget; now: () => number } = {
    target: new EventTarget(),
    now: () => 0,
  }
) {
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: { [DASHBOARD]: createDashboardHandlers() },
          fetch: api.fetch,
          sessionExpiry,
        })}
        authProvider={createAuthProvider({
          apiBaseUrl: "/api/admin",
          fetch: api.fetch,
          sessionExpiry,
        })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={new QueryClient()}
        sourceCommit={SHA}
        developmentRoutes={developmentRoutes}
        activityTarget={activity.target}
        now={activity.now}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return router
}

describe("AdminApp", () => {
  it("renders the Hungarian dashboard at /admin", async () => {
    mountAdmin("/admin")
    expect(await screen.findByTestId("dashboard")).toHaveTextContent(
      "Üdv a Verseghy-adminban!"
    )
    expect(screen.getAllByText("Verseghy-admin").length).toBeGreaterThan(0)
  })

  it("prefixes ra-core's links with /admin exactly once (basename on the admin root only)", async () => {
    mountAdmin("/admin")
    await screen.findByTestId("dashboard")
    const footer = screen.getByRole("contentinfo")
    expect(
      within(footer).getByRole("link", { name: "Névjegy" })
    ).toHaveAttribute("href", "/admin/about")
  })

  it("keeps the kit sidebar's logo and dashboard links under /admin", async () => {
    mountAdmin("/admin/about")
    await screen.findByTestId("about-page")
    expect(screen.getByRole("link", { name: "Irányítópult" })).toHaveAttribute(
      "href",
      "/admin/"
    )
    expect(
      screen.getByRole("link", { name: "Verseghy-admin" })
    ).toHaveAttribute("href", "/admin/")
  })

  it.each([
    ["/admin/access-denied", "access-denied-page", "Hozzáférés megtagadva"],
    [
      "/admin/authentication-error",
      "authentication-error-page",
      "Hitelesítési hiba",
    ],
  ])(
    "shows backend3's Hungarian page at %s, inside the layout",
    async (entry, testId, heading) => {
      // ra-core sends a refused resource page here (useRequireAccess);
      // without backend3's page it would render nothing at all.
      mountAdmin(entry)
      const page = await screen.findByTestId(testId)
      expect(within(page).getByRole("heading", { level: 1 })).toHaveTextContent(
        heading
      )
      // The sidebar stays, so the user can go on to what they may open.
      const sidebar = document.querySelector('[data-sidebar="content"]')
      expect(sidebar).not.toBeNull()
      expect(
        within(sidebar as HTMLElement).getByRole("link", {
          name: "Irányítópult",
        })
      ).toHaveAttribute("href", "/admin/")
    }
  )

  it("marks the dashboard menu item active on the dashboard only", async () => {
    mountAdmin("/admin")
    await screen.findByTestId("dashboard")
    expect(screen.getByRole("link", { name: "Irányítópult" })).toHaveAttribute(
      "data-active"
    )
  })

  it("does not mark the dashboard menu item active elsewhere", async () => {
    mountAdmin("/admin/about")
    await screen.findByTestId("about-page")
    expect(
      screen.getByRole("link", { name: "Irányítópult" })
    ).not.toHaveAttribute("data-active")
  })

  it("renders the footer as the page's contentinfo landmark, outside <main>", async () => {
    mountAdmin("/admin")
    const footer = await screen.findByRole("contentinfo")
    // jsdom's role lookup (aria-query) reports every <footer> as contentinfo.
    // Browsers follow HTML-AAM instead: a footer inside main, article, aside,
    // nav or section is a generic element, which is not a landmark, and the
    // E2E suite's getByRole("contentinfo") would not find it.
    expect(footer.tagName).toBe("FOOTER")
    expect(footer.closest("main, article, aside, nav, section")).toBeNull()
  })

  it("renders the footer source link to the running commit", async () => {
    mountAdmin("/admin")
    const footer = await screen.findByRole("contentinfo")
    expect(
      within(footer).getByRole("link", { name: "Forráskód" })
    ).toHaveAttribute(
      "href",
      `https://github.com/Verseghy/website_backend3/tree/${SHA}`
    )
  })

  it("opens a deep client route directly, with browser-style (not hash) locations", async () => {
    const router = mountAdmin("/admin/about")
    expect(await screen.findByTestId("about-page")).toHaveTextContent(
      `Verzió (commit): ${SHA}`
    )
    expect(router.state.location.pathname).toBe("/admin/about")
    expect(router.state.location.hash).toBe("")
  })

  it("renders the Hungarian not-found screen for an unknown record route", async () => {
    mountAdmin("/admin/nincs-ilyen/12/show")
    expect(await screen.findByText("Nem található")).toBeInTheDocument()
  })

  it("renders a development route inside the layout when main.tsx passes one", async () => {
    mountAdmin(
      "/admin/clipboard-recorder",
      <Route
        path="/clipboard-recorder"
        element={<div data-testid="development-route" />}
      />
    )
    expect(await screen.findByTestId("development-route")).toBeInTheDocument()
    expect(screen.getByRole("contentinfo")).toBeInTheDocument()
  })
})

describe("AdminApp without a session", () => {
  it("sends a visitor at /admin to the Hungarian sign-in page", async () => {
    const router = mountAdmin("/admin", undefined, new FakeAuthApi(false))
    expect(
      await screen.findByRole("heading", { level: 1, name: "Bejelentkezés" })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/login")
    expect(screen.queryByTestId("dashboard")).not.toBeInTheDocument()
  })

  it.each([
    "/admin/about",
    "/admin/nincs-ilyen/12/show",
    "/admin/media?path=uploads/posts",
  ])("renders no layout page at %s before the sign-in", async (entry) => {
    const router = mountAdmin(entry, undefined, new FakeAuthApi(false))
    await screen.findByTestId("sign-in-page")
    expect(router.state.location.pathname).toBe("/admin/login")
    expect(screen.queryByTestId("about-page")).not.toBeInTheDocument()
    expect(screen.queryByText("Nem található")).not.toBeInTheDocument()
    // The only footer is the sign-in page's own, with the source link only.
    expect(
      within(screen.getByRole("contentinfo")).queryByRole("link", {
        name: "Névjegy",
      })
    ).not.toBeInTheDocument()
  })

  it("keeps a development route behind the sign-in too", async () => {
    const router = mountAdmin(
      "/admin/clipboard-recorder",
      <Route
        path="/clipboard-recorder"
        element={<div data-testid="development-route" />}
      />,
      new FakeAuthApi(false)
    )
    await screen.findByTestId("sign-in-page")
    expect(router.state.location.pathname).toBe("/admin/login")
    expect(screen.queryByTestId("development-route")).not.toBeInTheDocument()
  })

  it("returns to the page the visitor asked for after the sign-in", async () => {
    const api = new FakeAuthApi(false)
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("sign-in-page")

    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/E-mail-cím/), ME.email)
    await user.type(screen.getByLabelText(/Jelszó/), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    expect(await screen.findByTestId("about-page")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/about")
    expect(api.signedIn).toBe(true)
  })

  it("lands on the dashboard after a sign-in from /admin", async () => {
    const router = mountAdmin("/admin", undefined, new FakeAuthApi(false))
    await screen.findByTestId("sign-in-page")

    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/E-mail-cím/), ME.email)
    await user.type(screen.getByLabelText(/Jelszó/), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    expect(await screen.findByTestId("dashboard")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin")
  })

  it("stays on the sign-in page with the generic message after a wrong password", async () => {
    const router = mountAdmin("/admin", undefined, new FakeAuthApi(false))
    await screen.findByTestId("sign-in-page")

    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/E-mail-cím/), ME.email)
    await user.type(screen.getByLabelText(/Jelszó/), "rossz jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Hibás e-mail-cím vagy jelszó."
    )
    expect(router.state.location.pathname).toBe("/admin/login")
  })
})

describe("AdminApp with a session", () => {
  it("refreshes the session on typing or clicking, at most every 10 minutes (ADR 0006 §1)", async () => {
    const api = new FakeAuthApi(true)
    let time = 1_800_000_000_000
    // The window, as main.tsx passes it: Testing Library's clicks and key
    // presses reach it.
    mountAdmin("/admin", undefined, api, { target: window, now: () => time })
    const dashboard = await screen.findByTestId("dashboard")
    const refreshes = () =>
      api.fetch.mock.calls.filter(
        ([url, init]) =>
          url === "/api/admin/auth/refresh" && init?.method === "POST"
      ).length
    expect(refreshes()).toBe(0)

    const user = userEvent.setup()
    // The first activity refreshes at once.
    await user.click(dashboard)
    await waitFor(() => expect(refreshes()).toBe(1))
    // Nine minutes later, more clicks and keys: no call.
    time += 9 * 60 * 1000
    await user.click(dashboard)
    await user.keyboard("a")
    expect(refreshes()).toBe(1)
    // Ten minutes after the call, a key press refreshes again.
    time += 60 * 1000
    await user.keyboard("b")
    await waitFor(() => expect(refreshes()).toBe(2))
    // Nothing but the refresh was posted, and the page stays.
    expect(screen.getByTestId("dashboard")).toBeInTheDocument()
  })

  it("opens the calendar of an empty date input on the clock's day in Budapest", async () => {
    const api = new FakeAuthApi(true)
    api.account = { ...ME, access: { diaktoll_issues: ["list", "create"] } }
    mountAdmin("/admin/diaktoll_issues/create", undefined, api, {
      target: new EventTarget(),
      // Half past midnight on 1 April in Budapest, still 31 March in UTC;
      // neither the calendar's day without a clock nor the computer's own.
      now: () => Date.parse("2027-03-31T22:30:00Z"),
    })
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: /^Dátum/ }))
    const calendar = await screen.findByRole("dialog", {
      name: "Dátum kiválasztása",
    })
    expect(within(calendar).getByRole("grid")).toHaveAccessibleName(
      "2027. április"
    )
    await waitFor(() => {
      expect(
        within(calendar).getByRole("button", {
          name: "2027. április 1., csütörtök",
        })
      ).toHaveFocus()
    })
    // The clock only chooses the view: the field stays empty.
    expect(screen.getByRole("textbox", { name: /^Dátum/ })).toHaveValue("")
  })

  it("asks /auth/me before it renders a page", async () => {
    const api = new FakeAuthApi(true)
    mountAdmin("/admin", undefined, api)
    await screen.findByTestId("dashboard")
    expect(api.fetch).toHaveBeenCalledWith(
      "/api/admin/auth/me",
      expect.objectContaining({ method: "GET" })
    )
  })

  it("shows backend3's user menu in the header", async () => {
    mountAdmin("/admin")
    await screen.findByTestId("dashboard")
    const trigger = screen.getByRole("button", { name: "Profil" })
    expect(trigger.closest("header")).not.toBeNull()
    await userEvent.setup().click(trigger)
    expect(await screen.findByText(ME.name)).toBeInTheDocument()
    expect(
      screen.getByRole("menuitem", { name: "Kijelentkezés" })
    ).toBeInTheDocument()
  })

  it("signs out through the user menu: the server ends the session, and every page then asks for a sign-in", async () => {
    const api = new FakeAuthApi(true)
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("about-page")

    const user = userEvent.setup()
    await user.click(screen.getByRole("button", { name: "Profil" }))
    await user.click(
      await screen.findByRole("menuitem", { name: "Kijelentkezés" })
    )

    expect(
      await screen.findByTestId("sign-in-page", {}, AFTER_SIGN_OUT)
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/login")
    expect(api.signedIn).toBe(false)
    expect(
      api.fetch.mock.calls.filter(
        ([url, init]) =>
          url === "/api/admin/auth/logout" && init?.method === "POST"
      )
    ).toHaveLength(1)

    // The session is gone on the server, so the dashboard asks again.
    await router.navigate("/admin/")
    await waitFor(
      () => expect(router.state.location.pathname).toBe("/admin/login"),
      AFTER_SIGN_OUT
    )
    expect(screen.queryByTestId("dashboard")).not.toBeInTheDocument()
  })

  it("lands on the dashboard after the next sign-in, not on the page signed out from", async () => {
    const api = new FakeAuthApi(true)
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("about-page")
    const user = userEvent.setup()
    await user.click(screen.getByRole("button", { name: "Profil" }))
    await user.click(
      await screen.findByRole("menuitem", { name: "Kijelentkezés" })
    )
    await screen.findByTestId("sign-in-page", {}, AFTER_SIGN_OUT)

    await user.type(screen.getByLabelText(/E-mail-cím/), ME.email)
    await user.type(screen.getByLabelText(/Jelszó/), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    expect(
      await screen.findByTestId("dashboard", {}, AFTER_SIGN_OUT)
    ).toBeInTheDocument()
    // ra-core's default `afterLoginUrl` ("/") under the basename.
    expect(router.state.location.pathname).toBe("/admin/")
  })
})

/**
 * Signs in again in the session-expiry dialog with the fake API's password.
 *
 * @returns the dialog that was answered.
 */
async function signInAgain(): Promise<HTMLElement> {
  const dialog = await screen.findByRole("dialog", {
    name: "Lejárt a munkamenet",
  })
  const user = userEvent.setup()
  await user.type(within(dialog).getByLabelText("Jelszó"), "helyes jelszó")
  await user.click(
    within(dialog).getByRole("button", { name: "Bejelentkezés" })
  )
  return dialog
}

describe("AdminApp when the session ends under a signed-in page (ADR 0006)", () => {
  it("asks for the password in place when the tab comes back, and keeps the page mounted", async () => {
    const api = new FakeAuthApi(true)
    const router = mountAdmin("/admin/about", undefined, api)
    const page = await screen.findByTestId("about-page")

    // The session ends (expiry, revocation); the user returns to the tab,
    // and react-query asks ra-core's session check again.
    api.signedIn = false
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    const dialog = await signInAgain()

    await waitFor(() => expect(dialog).not.toBeInTheDocument())
    expect(api.signedIn).toBe(true)
    // The very same page, never unmounted, and never the sign-in page.
    expect(screen.getByTestId("about-page")).toBe(page)
    expect(router.state.location.pathname).toBe("/admin/about")
    expect(screen.queryByTestId("sign-in-page")).not.toBeInTheDocument()
    expect(
      api.fetch.mock.calls.filter(
        ([url, init]) =>
          url === "/api/admin/auth/login" &&
          JSON.parse(String(init?.body)).email === ME.email
      )
    ).toHaveLength(1)
  })

  it("asks in place on the next page too, and opens it after the sign-in", async () => {
    const api = new FakeAuthApi(true)
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("about-page")

    api.signedIn = false
    await act(() => router.navigate("/admin/"))
    const dialog = await signInAgain()

    await waitFor(() => expect(dialog).not.toBeInTheDocument())
    expect(await screen.findByTestId("dashboard")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/")
  })

  it("signs out with the server's word and shows the sign-in page when the user leaves the dialog", async () => {
    const api = new FakeAuthApi(true)
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("about-page")

    api.signedIn = false
    await act(() => router.navigate("/admin/"))
    const dialog = await screen.findByRole("dialog", {
      name: "Lejárt a munkamenet",
    })
    await userEvent
      .setup()
      .click(within(dialog).getByRole("button", { name: "Kilépés" }))

    await waitFor(
      () => expect(router.state.location.pathname).toBe("/admin/login"),
      AFTER_SIGN_OUT
    )
    expect(
      await screen.findByTestId("sign-in-page", {}, AFTER_SIGN_OUT)
    ).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    // One sign-out, which the server answered 401: the session had ended
    // already, so no session is left.
    expect(logoutPosts(api)).toBe(1)
  })

  it("ends a session that another tab started while the dialog was open, before the sign-in page shows", async () => {
    const api = new FakeAuthApi(true)
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("about-page")

    api.signedIn = false
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    const dialog = await screen.findByRole("dialog", {
      name: "Lejárt a munkamenet",
    })
    // Someone signs in in another tab: the shared cookie holds a session.
    api.signedIn = true
    await userEvent
      .setup()
      .click(within(dialog).getByRole("button", { name: "Kilépés" }))

    await screen.findByTestId("sign-in-page", {}, AFTER_SIGN_OUT)
    expect(router.state.location.pathname).toBe("/admin/login")
    expect(logoutPosts(api)).toBe(1)
    expect(api.signedIn).toBe(false)
  })

  it("never leaves another account's session behind a signed-out page after a restart", async () => {
    // A sign-in in another tab overwrites the cookie between the dialog's
    // sign-in and its check of who holds the session.
    const other: MeResponse = {
      ...ME,
      pid: "1c8d5b63-8f4e-4d66-8b80-5c4d3e2f1a0b",
      name: "Másik Fiók",
      email: "masik@example.test",
    }
    const api = new FakeAuthApi(true)
    api.loginAs = other
    const router = mountAdmin("/admin/about", undefined, api)
    await screen.findByTestId("about-page")

    api.signedIn = false
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    const dialog = await signInAgain()

    await screen.findByTestId("sign-in-page", {}, AFTER_SIGN_OUT)
    expect(router.state.location.pathname).toBe("/admin/login")
    expect(dialog).not.toBeInTheDocument()
    // The dialog's sign-out ended the other account's session on the
    // server: nothing waits behind the sign-in page for the next person.
    expect(logoutPosts(api)).toBe(1)
    expect(api.signedIn).toBe(false)
    await router.navigate("/admin/")
    await waitFor(
      () => expect(router.state.location.pathname).toBe("/admin/login"),
      AFTER_SIGN_OUT
    )
    expect(screen.queryByTestId("dashboard")).not.toBeInTheDocument()
  })
})

/**
 * Counts the sign-outs that reached the fake API.
 *
 * @param api - the fake `/auth` routes.
 * @returns how many `POST /auth/logout` requests it received.
 */
function logoutPosts(api: FakeAuthApi): number {
  return api.fetch.mock.calls.filter(
    ([url, init]) => url === "/api/admin/auth/logout" && init?.method === "POST"
  ).length
}
