/**
 * The „Szerepkörök” and „Jogosultságok” lists (parity RBAC-03, RBAC-04)
 * mounted as `main.tsx` mounts the admin, over one `fetch` stub that plays
 * `/api/admin/auth/me` and the two list endpoints. The test setup fails a
 * test on a missing Hungarian key.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PermissionResponse } from "@/bindings/PermissionResponse"
import type { RoleResponse } from "@/bindings/RoleResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

/** What is not the lists': the session, and the figures of the landing page. */
const SHELL_REQUESTS = new Set(["/api/admin/auth/me", "/api/admin/dashboard"])

/** An invented account that may list the roles and the permissions. */
const ME: MeResponse = {
  pid: "3c9e7a10-52b4-4d0e-8f61-7a2b9c4d5e6f",
  name: "Próba Kezelő",
  email: "kezelo@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit users"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { permissions: ["list"], roles: ["list"] },
}

const ROLES: readonly RoleResponse[] = [
  {
    id: 1,
    name: "writer",
    permissions: ["edit posts", "manage media"],
    user_count: 12345,
  },
  { id: 4, name: "admin", permissions: ["edit users"], user_count: 0 },
]

const PERMISSIONS: readonly PermissionResponse[] = [
  { id: "edit posts", roles: ["writer", "supervisor"], extra_user_count: 0 },
  { id: "edit menu", roles: ["admin"], extra_user_count: 2 },
]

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
 * Mounts the admin at `entry`, signed in as `me`.
 *
 * @param entry - the initial path.
 * @param me - the signed-in account.
 * @returns the memory router, the query client, and a function that gives
 *   the list requests sent so far (path and query).
 */
function mountAdmin(entry: string, me: MeResponse = ME) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return json(200, me)
      case "/api/admin/dashboard":
        return json(200, {})
      case "/api/admin/roles":
        return json(200, { data: ROLES, total: ROLES.length })
      case "/api/admin/permissions":
        return json(200, { data: PERMISSIONS, total: PERMISSIONS.length })
      case "/api/admin/users":
        return json(200, { data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${pathname}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = new QueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: createResourceHandlers(),
          fetch,
          sessionExpiry,
        })}
        authProvider={createAuthProvider({
          apiBaseUrl: "/api/admin",
          fetch,
          sessionExpiry,
        })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return {
    router,
    queryClient,
    listRequests: () =>
      fetch.mock.calls
        .map(([input]) => String(input))
        .filter((url) => !SHELL_REQUESTS.has(url)),
  }
}

/**
 * The table's text, row by row: the header, then each record. A cell with
 * badges is the list of their texts.
 *
 * @returns the cells of every row.
 */
function tableText(): (string | string[])[][] {
  return within(screen.getByRole("table"))
    .getAllByRole("row")
    .map((row) =>
      [...row.querySelectorAll("th, td")].map((cell) => {
        const badges = within(cell as HTMLElement).queryAllByRole("listitem")
        return badges.length > 0
          ? badges.map((badge) => badge.textContent)
          : cell.textContent
      })
    )
}

/**
 * The page has nothing to change or page with: no sort button in the
 * header, no checkbox, no „Új”, no pagination.
 */
function expectReadOnly() {
  const table = screen.getByRole("table")
  expect(within(table).queryAllByRole("button")).toEqual([])
  expect(within(table).queryAllByRole("checkbox")).toEqual([])
  expect(screen.queryByRole("link", { name: "Új" })).toBeNull()
  expect(screen.queryByRole("combobox")).toBeNull()
}

beforeEach(() => {
  // ra-core keeps list parameters in localStorage, which the tests share.
  localStorage.clear()
})

describe("the „Szerepkörök” list", () => {
  it("shows each role's Hungarian name, permissions and user count, read-only", async () => {
    const { listRequests, router } = mountAdmin("/admin/roles")
    const writer = await screen.findByRole("cell", { name: "Író" })
    expect(
      screen.getByRole("heading", { name: "Szerepkörök" })
    ).toBeInTheDocument()
    expect(tableText()).toEqual([
      ["Szerepkör", "Jogosultságok", "Felhasználók"],
      [
        "Író",
        ["Bejegyzések szerkesztése", "Médiatár kezelése"],
        // ADR 0021 §5: a no-break space between the thousands.
        "12 345",
      ],
      ["Adminisztrátor", ["Felhasználók kezelése"], "0"],
    ])
    expectReadOnly()
    await userEvent.click(writer)
    expect(router.state.location.pathname).toBe("/admin/roles")
    // The server refuses a query on a fixed list.
    expect(new Set(listRequests())).toEqual(new Set(["/api/admin/roles"]))
  })

  it("links a role's user count to the users who hold it", async () => {
    const { listRequests, router } = mountAdmin("/admin/roles", {
      ...ME,
      access: { ...ME.access, users: ["list", "show"] },
    })
    await userEvent.click(
      await screen.findByRole("link", { name: /^12\s345$/ })
    )
    expect(
      await screen.findByRole("heading", { name: "Felhasználók" })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/users")
    expect(listRequests()).toContain(
      "/api/admin/users?page=1&perPage=25&sort=name&order=ASC&role=writer"
    )
  })
})

describe("the „Jogosultságok” list", () => {
  it("shows each permission's Hungarian name, roles and extra grants, read-only", async () => {
    // Paging and sorting in a hand-edited address change nothing.
    const { listRequests } = mountAdmin(
      "/admin/permissions?page=1&perPage=10&sort=roles&order=DESC"
    )
    await screen.findByRole("cell", { name: "Bejegyzések szerkesztése" })
    expect(
      screen.getByRole("heading", { name: "Jogosultságok" })
    ).toBeInTheDocument()
    expect(tableText()).toEqual([
      ["Jogosultság", "Szerepkörök", "Felhasználók egyéni jogosultsággal"],
      ["Bejegyzések szerkesztése", ["Író", "Főszerkesztő"], "0"],
      ["Információk menü szerkesztése", ["Adminisztrátor"], "2"],
    ])
    expectReadOnly()
    expect(new Set(listRequests())).toEqual(new Set(["/api/admin/permissions"]))
  })
})

describe("the sidebar", () => {
  /**
   * The targets of the sidebar's links, once its access questions have
   * their answers.
   *
   * @param queryClient - the client that holds the answers.
   * @returns the `href`s, in order.
   */
  async function sidebarLinks(queryClient: QueryClient) {
    await screen.findByTestId("dashboard")
    await accessChecksAnswered(queryClient)
    return [
      ...document.querySelectorAll('[data-sidebar="content"] a[href]'),
    ].map((link) => link.getAttribute("href"))
  }

  it("links both lists for an account that may list them", async () => {
    const { queryClient } = mountAdmin("/admin")
    expect(await sidebarLinks(queryClient)).toEqual([
      "/admin/",
      "/admin/roles",
      "/admin/permissions",
    ])
  })

  it("links neither for an account that may not", async () => {
    const { queryClient } = mountAdmin("/admin", {
      ...ME,
      permissions: [],
      access: {},
    })
    expect(await sidebarLinks(queryClient)).toEqual(["/admin/"])
  })
})
