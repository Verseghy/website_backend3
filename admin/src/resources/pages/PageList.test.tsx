/**
 * The „Oldalak” list (parity PAGE-01) mounted as `main.tsx` mounts the admin,
 * over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/pages`. The stub answers the same invented pages whatever the
 * query: ordering, searching and filtering are the server's
 * (`tests/requests/admin_pages.rs`, and `e2e/pages.spec.ts` against
 * backend3). These tests check what the screen shows and what it asks for;
 * the test setup fails a test on a missing Hungarian key.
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
import type { AccessAction } from "@/bindings/AccessAction"
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { refusal } from "@/test/labels-admin"

/**
 * Two invented pages: a hidden one that no live menu item links, and a
 * published one that one does.
 */
const PAGES: readonly PageResponse[] = [
  {
    id: 2,
    title: "<b>Őszi</b> terv",
    slug: "b-oszi-b-terv",
    internal_note: null,
    seo_description: null,
    published: false,
    public_url: "http://localhost:5150/information/b-oszi-b-terv",
    version: "2026-12-01T08:00:00.250Z",
    updated_at: "2026-12-01T08:00:00.250Z",
    has_menu_item: false,
  },
  {
    id: 1,
    title: "Menza",
    slug: "menza-1",
    internal_note: "Régi név",
    seo_description: null,
    published: true,
    public_url: "http://localhost:5150/information/menza-1",
    version: "2026-10-24T12:05:00Z",
    updated_at: "2026-10-24T12:05:00Z",
    has_menu_item: true,
  },
]

/** An invented account that may list and read pages, as `edit menu` may. */
const ME: MeResponse = {
  pid: "5d2f8b61-90c3-4e7a-b1d4-6c8e0f2a3b4c",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit pages"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { pages: ["list", "show"] },
}

/** The default first request: page 1 of 25, the newest first. */
const FIRST_PAGE = "/api/admin/pages?page=1&perPage=25&sort=id&order=DESC"

/**
 * Mounts the admin at the page list, signed in as {@link ME}, and waits for
 * its rows.
 *
 * @param pages - the pages that the list answers, „Menza” among them.
 * @param access - the account's actions on pages, those of `edit menu` by
 *   default.
 * @param refuse - the answer to a delete of „Menza”, which the stub
 *   otherwise answers with the page.
 * @returns a function that gives the page requests sent so far (path and
 *   query), the memory router, and the query client that ra-core caches its
 *   answers in.
 */
async function mountPages(
  pages = PAGES,
  access: readonly AccessAction[] = ["list", "show"],
  refuse?: () => Response
) {
  const me: MeResponse = { ...ME, access: { pages: [...access] } }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    if (
      init?.method === "DELETE" &&
      pathname === "/api/admin/pages/1" &&
      refuse !== undefined
    ) {
      return refuse()
    }
    const page = pages.find(
      ({ id }) => pathname === `/api/admin/pages/${String(id)}`
    )
    if (page !== undefined) {
      return Response.json(page)
    }
    if (/^\/api\/admin\/pages\/\d+\/(revisions|activity)$/.test(pathname)) {
      return Response.json({ data: [], total: 0 })
    }
    // The body that the edit form's „Tartalom” tab reads (PAGE-02).
    if (/^\/api\/admin\/pages\/\d+\/content$/.test(pathname)) {
      return Response.json({ content: "<p>Szöveg</p>" })
    }
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/pages":
        return Response.json({ data: pages, total: pages.length })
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
    { initialEntries: ["/admin/pages"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Menza")
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url !== "/api/admin/auth/me")
  return { requests, router, queryClient }
}

const { fields, menu_item, open_on_site, open_on_site_hidden } =
  hu.resources.pages

/** The columns of the list, which it sorts by. */
const COLUMNS = {
  title: fields.title,
  slug: fields.slug,
  published: fields.published,
  updated_at: fields.updated_at,
}

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Oldalak” list", () => {
  it("shows the title, the slug, the state, the menu item and the last change, the newest first", async () => {
    const { requests } = await mountPages()
    expect(screen.getByRole("heading", { name: "Oldalak" })).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))
    const rows = within(screen.getByRole("table")).getAllByRole("row")
    expect(
      rows.map((row) =>
        [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
      )
    ).toEqual([
      ["Cím", "URL-név", "Állapot", "Menüpont", "Utolsó módosítás", ""],
      // Markup in a title is shown as text; the times are Budapest's.
      [
        "<b>Őszi</b> terv",
        "b-oszi-b-terv",
        "Rejtett",
        menu_item.none,
        "2026. 12. 01. 09:00",
        open_on_site,
      ],
      [
        "Menza",
        "menza-1",
        "Közzétéve",
        menu_item.linked,
        "2026. 10. 24. 14:05",
        open_on_site,
      ],
    ])
  })

  it("opens a published page on the public site from its row, and disables it for a hidden one (PAGE-01)", async () => {
    const { router } = await mountPages(PAGES, [
      "list",
      "show",
      "create",
      "edit",
    ])
    const [hidden, published] = within(screen.getByRole("table"))
      .getAllByRole("row")
      .slice(1)
    const link = within(published ?? document.body).getByRole("link", {
      name: open_on_site,
    })
    expect(link).toHaveAttribute("href", PAGES[1]?.public_url)
    expect(link).toHaveAttribute("target", "_blank")
    expect(link).toHaveAttribute("rel", "noopener noreferrer")
    const button = within(hidden ?? document.body).getByRole("button", {
      name: open_on_site,
    })
    expect(button).toBeDisabled()
    expect(button).toHaveAccessibleDescription(open_on_site_hidden)
    expect(
      within(hidden ?? document.body).queryByRole("link", {
        name: open_on_site,
      })
    ).toBeNull()
    // The link opens the public page only: the row's own click, which opens
    // the edit form, does not follow it. jsdom does not navigate a link.
    await userEvent.click(link)
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(router.state.location.pathname).toBe("/admin/pages")
  })

  it("cuts a title and a slug longer than 40 characters (SHR-05)", async () => {
    const [title, slug] = ["ő".repeat(41), "o".repeat(41)]
    await mountPages([{ ...PAGES[0], title, slug }, PAGES[1]])
    // Each tooltip has the whole text.
    expect(screen.getByTitle(title).textContent).toBe(`${"ő".repeat(40)}…`)
    expect(screen.getByTitle(slug).textContent).toBe(`${"o".repeat(40)}…`)
  })

  it("sorts by every column it shows (SHR-03)", async () => {
    const { requests } = await mountPages()
    const table = within(screen.getByRole("table"))
    for (const [field, label] of Object.entries(COLUMNS)) {
      await userEvent.click(table.getByRole("button", { name: label }))
      await waitFor(() => {
        expect(requests()).toContain(
          `/api/admin/pages?page=1&perPage=25&sort=${field}&order=ASC`
        )
      })
    }
  })

  it("searches, and filters by the state that the filter button adds", async () => {
    const { requests } = await mountPages()
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "ősz"
    )
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&q=%C5%91sz`)
    })
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.add_filter })
    )
    await userEvent.click(
      await screen.findByRole("menuitemcheckbox", { name: fields.published })
    )
    for (const [choice, value] of [
      ["Rejtett", "false"],
      ["Közzétéve", "true"],
    ]) {
      await userEvent.click(
        await screen.findByRole("combobox", { name: fields.published })
      )
      await userEvent.click(await screen.findByRole("option", { name: choice }))
      await waitFor(() => {
        const search = new URL(
          requests().at(-1) ?? "",
          "https://backend3.example"
        ).searchParams
        expect([search.get("q"), search.get("published")]).toEqual([
          "ősz",
          value,
        ])
      })
    }
  })

  it("opens a page's edit form and offers „Új” to an account that may edit pages", async () => {
    const { router } = await mountPages(PAGES, [
      "list",
      "show",
      "create",
      "edit",
    ])
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toBeInTheDocument()
    await userEvent.click(screen.getByText("Menza"))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/pages/1")
    })
    expect(
      await screen.findByRole("heading", { name: "Oldal szerkesztése: Menza" })
    ).toBeInTheDocument()
  })

  it("opens nothing for the menu picker's `edit menu`, which only reads pages", async () => {
    const { router } = await mountPages()
    await userEvent.click(screen.getByText("Menza"))
    // ra-core asks the access map before it leaves the list.
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(router.state.location.pathname).toBe("/admin/pages")
    expect(screen.queryByRole("link", { name: hu.ra.action.create })).toBeNull()
  })

  it("keeps the pages that no live menu item links while „Nincs menüpontja” is pressed (ADR 0018 §2.5)", async () => {
    const { requests } = await mountPages()
    const button = screen.getByRole("button", { name: menu_item.without })
    expect(button).toHaveAttribute("aria-pressed", "false")
    await userEvent.click(button)
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&without_menu_item=true`)
    })
    expect(button).toHaveAttribute("aria-pressed", "true")
    await userEvent.click(button)
    await waitFor(() => {
      expect(requests().at(-1)).toBe(FIRST_PAGE)
    })
  })

  it("offers `edit menu`, which reads the list as a page picker, neither „Lomtár” nor tick boxes nor „Törlés”", async () => {
    const { queryClient } = await mountPages()
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: hu.trash.name })).toBeNull()
    expect(screen.queryAllByRole("checkbox")).toEqual([])
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("lists the trash, with „Visszaállítás” and, for an admin, „Végleges törlés”", async () => {
    const deleted: DeletionResponse = {
      at: "2026-12-01T08:00:00Z",
      by: { kind: "user", name: "Másik Szerkesztő", active: true },
    }
    const { requests } = await mountPages(
      [
        { ...PAGES[0], deleted },
        { ...PAGES[1], deleted },
      ],
      ["list", "show", "create", "edit", "delete", "restore", "purge"]
    )
    await userEvent.click(
      await screen.findByRole("button", { name: hu.trash.name })
    )
    await waitFor(() => {
      expect(requests()).toContain(`${FIRST_PAGE}&trashed=true`)
    })
    const row = screen.getByRole("row", { name: /Menza/ })
    expect(row).toHaveTextContent("Másik Szerkesztő")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      expect(await within(row).findByRole("button", { name })).toBeVisible()
    }
    // A page in the trash is neither copied nor opened on the site.
    expect(within(row).queryByText(open_on_site)).toBeNull()
    expect(screen.queryAllByRole("checkbox")).toEqual([])
  })

  it("names the menu items in the way of a delete, in a notice that stays (ADR 0018 §2.5)", async () => {
    // ra-core logs the rejection.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const items = "„Ebéd”, „Menza”"
    await mountPages(
      PAGES,
      ["list", "show", "create", "edit", "delete", "restore"],
      refusal(409, "page.has_live_menu_items", null, { count: 2, items })
    )
    const row = screen.getByRole("row", { name: /Menza/ })
    const button = { name: hu.ra.action.delete }
    await userEvent.click(await within(row).findByRole("button", button))
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", button)
    )
    const text = hu.errors["page.has_live_menu_items"]
      .replace("%{count}", "2")
      .replace("%{items}", items)
    expect(await screen.findByText(text)).toBeInTheDocument()
    expect(toast.getToasts()).toContainEqual(
      expect.objectContaining({ duration: Infinity, position: "top-center" })
    )
    // Live rows can be selected by this account.
    expect(screen.getAllByRole("checkbox").length).toBeGreaterThan(0)
  })
})
