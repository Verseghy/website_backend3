/**
 * The „Diáktoll-számok” list (parity NEW-04; SHR-02 to SHR-05) mounted as
 * `main.tsx` mounts the admin, over one `fetch` stub that plays
 * `/api/admin/auth/me` and `/api/admin/diaktoll-issues`. The stub answers
 * the same invented issues whatever the query: ordering and searching are
 * the server's (`tests/requests/admin_diaktoll_issues.rs`, and
 * `e2e/diaktoll.spec.ts` against backend3). These tests check what the
 * screen shows and what it asks for; the test setup fails a test on a
 * missing Hungarian key.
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
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { DiaktollIssueResponse } from "@/bindings/DiaktollIssueResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

import { DIAKTOLL_ISSUE_LIST_SORT } from "./DiaktollIssueList"

/** Two invented issues, in the server's default order: the latest first. */
const ISSUES: readonly DiaktollIssueResponse[] = [
  {
    id: 4,
    title: "Ballagás",
    date: "2022-06-18",
    pdf: "uploads/diaktoll/ballagas.pdf",
    pdf_src: "/storage/uploads/diaktoll/ballagas.pdf",
    cover_image: "uploads/diaktoll/borito.jpg",
    cover_image_src: "/storage/uploads/diaktoll/borito.jpg",
    published: true,
    version: "2026-12-18T08:00:00.000001Z",
  },
  {
    id: 1,
    title: "2021 ősz",
    date: "2021-11-15",
    pdf: "uploads/diaktoll/2021osz.pdf",
    pdf_src: "/storage/uploads/diaktoll/2021osz.pdf",
    cover_image: null,
    cover_image_src: null,
    published: false,
    version: "2026-12-18T08:00:00.000001Z",
  },
]

/** An invented account with `edit diaktoll`: every action but the purge. */
const ME: MeResponse = {
  pid: "3e5a7c9b-2d4f-4a6c-8e1b-5f7a9c2e4d6b",
  name: "Próba Szerkesztő",
  email: "diaktoll@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit diaktoll"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    diaktoll_issues: [
      "list",
      "show",
      "create",
      "edit",
      "delete",
      "restore",
      "history",
    ],
  },
}

/** The default first request: page 1 of 25, by day, the latest first. */
const FIRST_PAGE =
  "/api/admin/diaktoll-issues?page=1&perPage=25&sort=date&order=DESC"

/**
 * Mounts the admin at `entry`, signed in as `me`.
 *
 * @param entry - the initial path.
 * @param me - the signed-in account.
 * @param issues - the issues that the list answers.
 * @returns the memory router, the query client, and a function that gives
 *   the issue requests sent so far (path and query).
 */
function mountAdmin(entry: string, me: MeResponse = ME, issues = ISSUES) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/diaktoll-issues":
        return Response.json({ data: issues, total: issues.length })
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
        .filter((url) => url !== "/api/admin/auth/me"),
  }
}

const { fields, state } = hu.resources.diaktoll_issues

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
  toast.dismiss()
})

describe("the „Diáktoll-számok” list", () => {
  it("opens by day, the latest first, as the server orders by default", () => {
    expect(DIAKTOLL_ISSUE_LIST_SORT).toEqual({ field: "date", order: "DESC" })
  })

  it("shows each issue's title, day and state in Hungarian, in the server's order", async () => {
    const { listRequests } = mountAdmin("/admin/diaktoll_issues")
    await screen.findByText("Ballagás")
    expect(
      screen.getByRole("heading", { name: "Diáktoll-számok" })
    ).toBeInTheDocument()
    expect(new Set(listRequests())).toEqual(new Set([FIRST_PAGE]))
    const table = within(screen.getByRole("table"))
    for (const name of [fields.title, fields.date, fields.published]) {
      expect(table.getByRole("columnheader", { name })).toBeInTheDocument()
    }
    const rows = table.getAllByRole("row").slice(1)
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining(`Ballagás2022. 06. 18.${state.published}`),
      expect.stringContaining(`2021 ősz2021. 11. 15.${state.hidden}`),
    ])
    expect(within(rows[0]).getByText("2022. 06. 18.")).toHaveAttribute(
      "datetime",
      "2022-06-18"
    )
  })

  it("cuts a title longer than 40 characters (SHR-05)", async () => {
    const title = "ő".repeat(41)
    mountAdmin("/admin/diaktoll_issues", ME, [{ ...ISSUES[0], title }])
    // The tooltip has the whole title.
    expect((await screen.findByTitle(title)).textContent).toBe(
      `${"ő".repeat(40)}…`
    )
  })

  it("sorts by every column it shows (SHR-03)", async () => {
    const { listRequests } = mountAdmin("/admin/diaktoll_issues")
    await screen.findByText("Ballagás")
    const table = within(screen.getByRole("table"))
    // The day is the open sort, so its first click turns the order round.
    for (const [name, query] of [
      [fields.date, "sort=date&order=ASC"],
      [fields.title, "sort=title&order=ASC"],
      [fields.published, "sort=published&order=ASC"],
    ]) {
      await userEvent.click(table.getByRole("button", { name }))
      await waitFor(() => {
        expect(listRequests()).toContain(
          `/api/admin/diaktoll-issues?page=1&perPage=25&${query}`
        )
      })
    }
  })

  it("searches the titles on the server (SHR-04)", async () => {
    const { listRequests } = mountAdmin("/admin/diaktoll_issues")
    await screen.findByText("Ballagás")
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "ősz"
    )
    await waitFor(() => {
      expect(listRequests()).toContain(`${FIRST_PAGE}&q=%C5%91sz`)
    })
  })

  it("offers „Új” and opens a row's edit page, by a click or its link, and no export", async () => {
    const { router } = mountAdmin("/admin/diaktoll_issues")
    const cell = await screen.findByText("Ballagás")
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/diaktoll_issues/create")
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual(["/admin/diaktoll_issues/4", "/admin/diaktoll_issues/1"])
    expect(
      screen.queryByRole("button", { name: hu.ra.action.export })
    ).toBeNull()
    await userEvent.click(cell)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/diaktoll_issues/4")
    })
  })

  it("lists the trash, with „Visszaállítás” and, for an admin, „Végleges törlés”", async () => {
    const deleted: DeletionResponse = {
      at: "2026-12-18T08:00:00Z",
      by: { kind: "user", name: "Másik Szerkesztő", active: true },
    }
    const { listRequests } = mountAdmin(
      "/admin/diaktoll_issues",
      {
        ...ME,
        access: {
          diaktoll_issues: [...(ME.access.diaktoll_issues ?? []), "purge"],
        },
      },
      [{ ...ISSUES[1], deleted }]
    )
    await userEvent.click(
      await screen.findByRole("button", { name: hu.trash.name })
    )
    await waitFor(() => {
      expect(listRequests()).toContain(`${FIRST_PAGE}&trashed=true`)
    })
    const row = screen.getByRole("row", { name: /2021 ősz/ })
    expect(row).toHaveTextContent("Másik Szerkesztő")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      expect(await within(row).findByRole("button", { name })).toBeVisible()
    }
  })

  it("offers neither form to an account that may only read", async () => {
    const { router, queryClient } = mountAdmin("/admin/diaktoll_issues", {
      ...ME,
      access: { diaktoll_issues: ["list", "show"] },
    })
    const cell = await screen.findByText("Ballagás")
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("link", { name: hu.ra.action.create })).toBeNull()
    expect(screen.queryAllByRole("link", { name: hu.ra.action.edit })).toEqual(
      []
    )
    expect(screen.queryByRole("button", { name: hu.trash.name })).toBeNull()
    await userEvent.click(cell)
    expect(router.state.location.pathname).toBe("/admin/diaktoll_issues")
  })
})
