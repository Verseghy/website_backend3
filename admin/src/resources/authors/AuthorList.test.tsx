/**
 * The „Szerzők” list (parity AUT-01) mounted as `main.tsx` mounts the admin,
 * over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/authors`. The stub answers the same invented authors whatever
 * the query: ordering and searching are the server's
 * (`tests/requests/admin_authors.rs`, and `e2e/authors.spec.ts` against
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
import type { AuthorResponse } from "@/bindings/AuthorResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

/** Two invented authors: one with every field, one with a name only. */
const AUTHORS: readonly AuthorResponse[] = [
  {
    id: 2,
    name: "Alma szakkör",
    description: "<b>Kitalált</b> diákok",
    image: "/storage/authors_images/0f1e.png",
  },
  { id: 1, name: "Barack szakkör", description: null, image: null },
]

/** An invented account that may list, read, create and edit authors. */
const ME: MeResponse = {
  pid: "5d2f8b61-90c3-4e7a-b1d4-6c8e0f2a3b4c",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit authors"],
  is_admin: false,
  access: { authors: ["list", "show", "create", "edit"] },
}

/** The default first request: page 1 of 25, by name, A to Zs. */
const FIRST_PAGE = "/api/admin/authors?page=1&perPage=25&sort=name&order=ASC"

/**
 * Mounts the admin at `entry`, signed in as `me`.
 *
 * @param entry - the initial path.
 * @param me - the signed-in account.
 * @param authors - the authors that the list answers.
 * @returns the memory router, the query client, and a function that gives
 *   the author requests sent so far (path and query).
 */
function mountAdmin(entry: string, me: MeResponse = ME, authors = AUTHORS) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/authors":
        return Response.json({ data: authors, total: authors.length })
      case "/api/admin/authors/2":
        return Response.json(authors[0])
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

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Szerzők” list", () => {
  it("opens from the sidebar by name, with each description as text and each image as a thumbnail", async () => {
    const { listRequests } = mountAdmin("/admin")
    await screen.findByTestId("dashboard")
    await userEvent.click(
      await within(sidebar()).findByRole("link", { name: "Szerzők" })
    )
    expect(await screen.findByText("Alma szakkör")).toBeInTheDocument()
    expect(screen.getByRole("heading", { name: "Szerzők" })).toBeInTheDocument()
    expect(new Set(listRequests())).toEqual(new Set([FIRST_PAGE]))

    const [header, full, bare] = within(screen.getByRole("table"))
      .getAllByRole("row")
      .map((row) => [...row.querySelectorAll<HTMLElement>("th, td")])
    const { fields } = hu.resources.authors
    expect(header.map((cell) => cell.textContent)).toEqual([
      fields.name,
      fields.description,
      fields.image,
      "",
    ])
    // Markup in a description is shown as text.
    expect(full.map((cell) => cell.textContent)).toEqual([
      "Alma szakkör",
      "<b>Kitalált</b> diákok",
      "",
      hu.ra.action.edit,
    ])
    expect(
      within(full[2]).getByRole("img", { name: "Alma szakkör képe" })
    ).toHaveAttribute("src", "/storage/authors_images/0f1e.png")
    // No description and no image: two empty cells, no broken picture.
    expect(bare.map((cell) => cell.textContent)).toEqual([
      "Barack szakkör",
      "",
      "",
      hu.ra.action.edit,
    ])
    expect(within(bare[2]).queryByRole("img")).toBeNull()
  })

  it("cuts a name and a description longer than 40 characters (SHR-05)", async () => {
    const [name, description] = ["á".repeat(41), "é".repeat(41)]
    mountAdmin("/admin/authors", ME, [{ ...AUTHORS[1], name, description }])
    // Each tooltip has the whole text.
    expect((await screen.findByTitle(name)).textContent).toBe(
      `${"á".repeat(40)}…`
    )
    expect(screen.getByTitle(description).textContent).toBe(
      `${"é".repeat(40)}…`
    )
  })

  it("sorts by every column it shows (SHR-03)", async () => {
    const { listRequests } = mountAdmin("/admin/authors")
    await screen.findByText("Alma szakkör")
    const table = within(screen.getByRole("table"))
    const { fields } = hu.resources.authors
    expect(
      table.getAllByRole("button").map((button) => button.textContent)
    ).toEqual([fields.name, fields.description, fields.image])

    for (const field of ["description", "image"] as const) {
      for (const order of ["ASC", "DESC"]) {
        await userEvent.click(
          table.getByRole("button", { name: fields[field] })
        )
        await waitFor(() => {
          expect(listRequests()).toContain(
            `/api/admin/authors?page=1&perPage=25&sort=${field}&order=${order}`
          )
        })
      }
    }
  })

  it("sends the search box's term", async () => {
    const { listRequests } = mountAdmin("/admin/authors")
    await screen.findByText("Alma szakkör")
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "diák"
    )
    await waitFor(() => {
      expect(listRequests()).toContain(`${FIRST_PAGE}&q=di%C3%A1k`)
    })
  })

  it("offers „Új” and opens a row's edit page, by a click or its link, and no export or row selection", async () => {
    const { router } = mountAdmin("/admin/authors")
    const cell = await screen.findByText("Alma szakkör")
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/authors/create")
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual(["/admin/authors/2", "/admin/authors/1"])
    expect(
      screen.queryByRole("button", { name: hu.ra.action.export })
    ).toBeNull()
    expect(screen.queryAllByRole("checkbox")).toEqual([])
    await userEvent.click(cell)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/authors/2")
    })
  })

  it("offers neither form to an account that may only read", async () => {
    const { router, queryClient } = mountAdmin("/admin/authors", {
      ...ME,
      access: { authors: ["list", "show"] },
    })
    const cell = await screen.findByText("Alma szakkör")
    await accessChecksAnswered(queryClient)
    for (const name of [hu.ra.action.create, hu.ra.action.edit]) {
      expect(screen.queryByRole("link", { name })).toBeNull()
    }
    await userEvent.click(cell)
    expect(router.state.location.pathname).toBe("/admin/authors")
  })

  it("is not in the sidebar of an account that only picks authors in a post form", async () => {
    const { queryClient, listRequests } = mountAdmin("/admin", {
      ...ME,
      permissions: ["edit posts"],
      access: {},
    })
    await screen.findByTestId("dashboard")
    // A missing entry proves nothing until the sidebar's question about the
    // authors has its answer.
    await accessChecksAnswered(queryClient)
    expect(
      within(sidebar()).queryByRole("link", { name: "Szerzők" })
    ).toBeNull()
    expect(listRequests()).toEqual([])
  })
})
