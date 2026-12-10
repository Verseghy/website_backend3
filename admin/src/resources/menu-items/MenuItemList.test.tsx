/**
 * The „Információk menü” list (parity MENU-01) mounted as `main.tsx` mounts
 * the admin, over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/menu-items`. The stub answers the same invented items whatever
 * the query: ordering, searching and filtering are the server's
 * (`tests/requests/admin_menu_items.rs`, and `e2e/menu-items.spec.ts`
 * against backend3). These tests check what the screen shows and what it
 * asks for; the test setup fails a test on a missing Hungarian key.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

/** An invented menücsoport, an external link in it, and a page link. */
const ITEMS: readonly MenuItemResponse[] = [
  {
    id: 3,
    name: "Beiskolázás",
    kind: "page_link",
    page_id: 5,
    page_title: "Felvételi tájékoztató",
    page_hidden: true,
    link: null,
    parent_id: 1,
    parent_name: "Rólunk",
    position: 1,
    version: "2026-12-03T08:00:00Z",
    updated_at: "2026-12-03T08:00:00Z",
  },
  {
    id: 2,
    name: "Partner",
    kind: "external_link",
    page_id: null,
    page_title: null,
    page_hidden: false,
    link: "https://example.org/<b>partner</b>",
    parent_id: 1,
    parent_name: "Rólunk",
    position: 0,
    version: "2026-12-02T08:00:00Z",
    updated_at: "2026-12-02T08:00:00Z",
  },
  {
    id: 1,
    name: "Rólunk",
    kind: "internal_link",
    page_id: null,
    page_title: null,
    page_hidden: false,
    link: "/rolunk",
    parent_id: null,
    parent_name: null,
    position: 0,
    version: "2026-10-24T12:05:00Z",
    updated_at: "2026-10-24T12:05:00Z",
  },
]

/** An invented account with `edit menu`. */
const ME: MeResponse = {
  pid: "3e7a9c51-2b4d-4f86-a0c1-9d5e7f1b3a26",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit menu"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    menu_items: ["list", "show", "create", "edit", "history"],
    pages: ["list", "show"],
  },
}

/** The default first request: page 1 of 25, the newest first. */
const FIRST_PAGE = "/api/admin/menu-items?page=1&perPage=25&sort=id&order=DESC"

/**
 * Mounts the admin at the menu item list, signed in as {@link ME}, and waits
 * for its rows.
 *
 * @param items - the items that the list answers, „Partner” among them.
 * @returns a function that gives the menu item requests sent so far (path
 *   and query), and the memory router.
 */
async function mountMenu(items = ITEMS) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const item = items.find(
      ({ id }) => pathname === `/api/admin/menu-items/${String(id)}`
    )
    if (item !== undefined) {
      return Response.json(item)
    }
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(ME)
      case "/api/admin/menu-items":
        return Response.json({ data: items, total: items.length })
      default:
        throw new Error(`unexpected request: ${pathname}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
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
        queryClient={new QueryClient()}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: ["/admin/menu_items"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Partner")
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url !== "/api/admin/auth/me")
  return { requests, router }
}

const { fields, top_level, page_hidden, page_hidden_help } =
  hu.resources.menu_items

/** The columns that the list sorts by, by the server's sort key. */
const SORTED_COLUMNS = {
  name: fields.name,
  kind: fields.kind,
  parent_name: fields.parent_name,
  position: fields.position,
  updated_at: fields.updated_at,
}

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Információk menü” list", () => {
  it("shows each item's name, kind, target, menücsoport and place, the newest first", async () => {
    const { requests } = await mountMenu()
    expect(
      screen.getByRole("heading", { name: "Információk menü" })
    ).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))
    const rows = within(screen.getByRole("table")).getAllByRole("row")
    expect(
      rows.map((row) =>
        [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
      )
    ).toEqual([
      [
        "Név",
        "Típus",
        "Hová mutat",
        "Menücsoport",
        "Sorrend",
        "Utolsó módosítás",
      ],
      // A hidden page is flagged; the place counts from 1; markup in a link
      // is shown as text; the times are Budapest's.
      [
        "Beiskolázás",
        "Oldal",
        `Felvételi tájékoztató${page_hidden}`,
        "Rólunk",
        "2",
        "2026. 12. 03. 09:00",
      ],
      [
        "Partner",
        "Külső link",
        "https://example.org/<b>partner</b>",
        "Rólunk",
        "1",
        "2026. 12. 02. 09:00",
      ],
      [
        "Rólunk",
        "Belső link",
        "/rolunk",
        top_level,
        "1",
        "2026. 10. 24. 14:05",
      ],
    ])
    expect(screen.getByText(page_hidden)).toHaveAttribute(
      "title",
      page_hidden_help
    )
  })

  it("cuts a name, a link and a page title longer than 40 characters (SHR-05)", async () => {
    const [name, link, title] = [
      "ő".repeat(41),
      `/${"a".repeat(40)}`,
      "Ő".repeat(41),
    ]
    // „Partner” stays, which mountMenu waits for; the internal link gets the
    // long name and path.
    await mountMenu([
      { ...ITEMS[0], page_title: title },
      ITEMS[1],
      { ...ITEMS[2], name, link },
    ])
    // Each tooltip has the whole text.
    expect(screen.getByTitle(name).textContent).toBe(`${"ő".repeat(40)}…`)
    expect(screen.getByTitle(link).textContent).toBe(`/${"a".repeat(39)}…`)
    expect(screen.getByTitle(title).textContent).toBe(`${"Ő".repeat(40)}…`)
  })

  it("names a page link's page by its id when the server sends no title", async () => {
    await mountMenu([
      { ...ITEMS[0], page_title: null, page_hidden: false },
      ITEMS[1],
    ])
    expect(screen.getByText("#5")).toBeInTheDocument()
    expect(screen.queryByText(page_hidden)).toBeNull()
  })

  it("sorts by every column the server sorts on, and not by the target (SHR-03)", async () => {
    const { requests } = await mountMenu()
    const table = within(screen.getByRole("table"))
    for (const [field, label] of Object.entries(SORTED_COLUMNS)) {
      await userEvent.click(table.getByRole("button", { name: label }))
      await waitFor(() => {
        expect(requests()).toContain(
          `/api/admin/menu-items?page=1&perPage=25&sort=${field}&order=ASC`
        )
      })
    }
    expect(table.queryByRole("button", { name: fields.target })).toBeNull()
  })

  it("searches, and shows the top level only while „Felső szint” is pressed", async () => {
    const { requests } = await mountMenu()
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "rólunk"
    )
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&q=r%C3%B3lunk`)
    })
    const toggle = screen.getByRole("button", { name: top_level })
    expect(toggle).toHaveAttribute("aria-pressed", "false")
    await userEvent.click(toggle)
    await waitFor(() => {
      expect(requests().at(-1)).toBe(
        `${FIRST_PAGE}&q=r%C3%B3lunk&top_level=true`
      )
    })
    expect(toggle).toHaveAttribute("aria-pressed", "true")
    await userEvent.click(toggle)
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&q=r%C3%B3lunk`)
    })
  })

  it("opens an item's edit form, and offers „Új”", async () => {
    const { router } = await mountMenu()
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toBeInTheDocument()
    await userEvent.click(screen.getByText("Partner"))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items/2")
    })
    expect(
      await screen.findByRole("heading", {
        name: "Menüpont szerkesztése: Partner",
      })
    ).toBeInTheDocument()
  })
})
