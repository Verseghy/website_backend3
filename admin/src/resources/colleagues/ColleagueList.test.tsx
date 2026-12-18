/**
 * The „Munkatársak” list (parity COL-01) mounted as `main.tsx` mounts the
 * admin, over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/colleagues`. The stub answers the same invented colleagues
 * whatever the query: ordering, the „Dr. ” rule included, and searching are
 * the server's (`tests/requests/admin_colleagues.rs`,
 * `tests/models/colleagues.rs`, and `e2e/colleagues.spec.ts` against
 * backend3). These tests check what the screen shows and what it asks for;
 * the test setup fails a test on a missing Hungarian key.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { ColleagueCategory } from "@/bindings/ColleagueCategory"
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

/** Two invented colleagues: one with every field, one with a name only. */
const COLLEAGUES: readonly ColleagueResponse[] = [
  {
    id: 2,
    name: "Dr. Csiga Próba",
    jobs: "<b>Igazgató</b>",
    subjects: "Matematika",
    roles: null,
    awards: null,
    image: "/storage/colleagues_images/0f1e.png",
    category: "management",
    version: "2026-12-10T08:00:00.000001Z",
  },
  {
    id: 1,
    name: "Zúgó Próba",
    jobs: null,
    subjects: null,
    roles: null,
    awards: null,
    image: null,
    category: "maintenance",
    version: "2026-12-10T09:00:00.000001Z",
  },
]

/** An invented account that may list, read, create and edit colleagues. */
const ME: MeResponse = {
  pid: "5d2f8b61-90c3-4e7a-b1d4-6c8e0f2a3b4c",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit colleagues"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { colleagues: ["list", "show", "create", "edit"] },
}

/** The default first request: page 1 of 25, by name, A to Zs. */
const FIRST_PAGE = "/api/admin/colleagues?page=1&perPage=25&sort=name&order=ASC"

/**
 * Mounts the admin at `entry`, signed in as `me`.
 *
 * @param entry - the initial path.
 * @param me - the signed-in account.
 * @param colleagues - the colleagues that the list answers.
 * @returns the memory router, the query client, and a function that gives
 *   the colleague requests sent so far (path and query).
 */
function mountAdmin(
  entry: string,
  me: MeResponse = ME,
  colleagues = COLLEAGUES
) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/colleagues":
        return Response.json({ data: colleagues, total: colleagues.length })
      // The edit form that a row opens.
      case "/api/admin/colleagues/2":
        return Response.json(colleagues[0])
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

/**
 * The sidebar's content.
 *
 * @returns its element.
 */
function sidebar(): HTMLElement {
  const content = document.querySelector<HTMLElement>(
    '[data-sidebar="content"]'
  )
  expect(content).not.toBeNull()
  return content as HTMLElement
}

/**
 * The cells of the table's rows, header first.
 *
 * @returns each row's cells.
 */
function tableCells(): HTMLElement[][] {
  return within(screen.getByRole("table"))
    .getAllByRole("row")
    .map((row) => [...row.querySelectorAll<HTMLElement>("th, td")])
}

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Munkatársak” list", () => {
  it("opens from the sidebar by name, with the jobs as text, each image as a thumbnail and each category by its heading", async () => {
    const { listRequests } = mountAdmin("/admin")
    await screen.findByTestId("dashboard")
    await userEvent.click(
      await within(sidebar()).findByRole("link", { name: "Munkatársak" })
    )
    expect(await screen.findByText("Dr. Csiga Próba")).toBeInTheDocument()
    expect(
      screen.getByRole("heading", { name: "Munkatársak" })
    ).toBeInTheDocument()
    expect(new Set(listRequests())).toEqual(new Set([FIRST_PAGE]))

    const [header, full, bare] = tableCells()
    const { fields } = hu.resources.colleagues
    expect(header.map((cell) => cell.textContent)).toEqual([
      fields.name,
      fields.jobs,
      fields.image,
      fields.category,
      "",
    ])
    // Markup in the jobs is shown as text.
    expect(full.map((cell) => cell.textContent)).toEqual([
      "Dr. Csiga Próba",
      "<b>Igazgató</b>",
      "",
      "Vezetőség",
      hu.ra.action.edit,
    ])
    expect(
      within(full[2]).getByRole("img", { name: "Dr. Csiga Próba képe" })
    ).toHaveAttribute("src", "/storage/colleagues_images/0f1e.png")
    // No jobs and no image: two empty cells, no broken picture.
    expect(bare.map((cell) => cell.textContent)).toEqual([
      "Zúgó Próba",
      "",
      "",
      "Karbantartók, portások, takarítók",
      hu.ra.action.edit,
    ])
    expect(within(bare[2]).queryByRole("img")).toBeNull()
  })

  it.each<[ColleagueCategory, string]>([
    ["management", "Vezetőség"],
    ["teachers", "Tanárok"],
    ["lecturers", "Óraadók"],
    ["administration", "Nevelő, oktató munkát közvetlenül segítők"],
    ["maintenance", "Karbantartók, portások, takarítók"],
  ])(
    "shows the category %s by the public page's heading (COL-02)",
    async (category, heading) => {
      mountAdmin("/admin/colleagues", ME, [{ ...COLLEAGUES[1], category }])
      await screen.findByText("Zúgó Próba")
      expect(tableCells()[1][3].textContent).toBe(heading)
    }
  )

  it("cuts a name and jobs longer than 40 characters (SHR-05)", async () => {
    const [name, jobs] = ["á".repeat(41), "é".repeat(41)]
    mountAdmin("/admin/colleagues", ME, [{ ...COLLEAGUES[1], name, jobs }])
    // Each tooltip has the whole text.
    expect((await screen.findByTitle(name)).textContent).toBe(
      `${"á".repeat(40)}…`
    )
    expect(screen.getByTitle(jobs).textContent).toBe(`${"é".repeat(40)}…`)
  })

  it("sorts by every column it shows (SHR-03)", async () => {
    const { listRequests } = mountAdmin("/admin/colleagues")
    await screen.findByText("Dr. Csiga Próba")
    const table = within(screen.getByRole("table"))
    const { fields } = hu.resources.colleagues
    expect(
      within(table.getAllByRole("row")[0])
        .getAllByRole("button")
        .map((button) => button.textContent)
    ).toEqual([fields.name, fields.jobs, fields.image, fields.category])

    for (const field of ["jobs", "image", "category"] as const) {
      for (const order of ["ASC", "DESC"]) {
        await userEvent.click(
          table.getByRole("button", { name: fields[field] })
        )
        await waitFor(() => {
          expect(listRequests()).toContain(
            `/api/admin/colleagues?page=1&perPage=25&sort=${field}&order=${order}`
          )
        })
      }
    }
  })

  it("sends the search box's term", async () => {
    const { listRequests } = mountAdmin("/admin/colleagues")
    await screen.findByText("Dr. Csiga Próba")
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "igazgató"
    )
    await waitFor(() => {
      expect(listRequests()).toContain(`${FIRST_PAGE}&q=igazgat%C3%B3`)
    })
  })

  it("offers „Új” and opens a row's edit page, by a click or its link, and no export or row selection", async () => {
    const { router } = mountAdmin("/admin/colleagues")
    const cell = await screen.findByText("Dr. Csiga Próba")
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/colleagues/create")
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual(["/admin/colleagues/2", "/admin/colleagues/1"])
    expect(
      screen.queryByRole("button", { name: hu.ra.action.export })
    ).toBeNull()
    expect(screen.queryAllByRole("checkbox")).toEqual([])
    await userEvent.click(cell)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/colleagues/2")
    })
  })

  it("offers neither form to an account that may only read", async () => {
    const { router, queryClient } = mountAdmin("/admin/colleagues", {
      ...ME,
      access: { colleagues: ["list", "show"] },
    })
    const cell = await screen.findByText("Dr. Csiga Próba")
    await accessChecksAnswered(queryClient)
    for (const name of [hu.ra.action.create, hu.ra.action.edit]) {
      expect(screen.queryByRole("link", { name })).toBeNull()
    }
    await userEvent.click(cell)
    expect(router.state.location.pathname).toBe("/admin/colleagues")
  })

  it("is not in the sidebar of an account without edit colleagues", async () => {
    const { queryClient, listRequests } = mountAdmin("/admin", {
      ...ME,
      permissions: ["edit authors"],
      access: { authors: ["list", "show"] },
    })
    await screen.findByTestId("dashboard")
    // A missing entry proves nothing until the sidebar's question about the
    // colleagues has its answer.
    await accessChecksAnswered(queryClient)
    expect(
      within(sidebar()).queryByRole("link", { name: "Munkatársak" })
    ).toBeNull()
    expect(listRequests()).toEqual([])
  })
})
