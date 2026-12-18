/**
 * The „Értesítések” list (parity NEW-01, NEW-05) mounted as `main.tsx`
 * mounts the admin, over one `fetch` stub that plays `/api/admin/auth/me`
 * and `/api/admin/notices`. The stub answers the same invented notices
 * whatever the query: ordering and searching are the server's
 * (`tests/requests/admin_notices.rs`, and `e2e/notices.spec.ts` against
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
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { NoticeResponse } from "@/bindings/NoticeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

/**
 * Three invented notices, the newest first, as the server orders them: one
 * that never ends, one that ends in winter time and one in summer time, with
 * a second that the list does not show. Their ends are the Budapest wall
 * times that the server sends, as an event's.
 */
const NOTICES: readonly NoticeResponse[] = [
  {
    id: 9,
    message: "<b>Holnap</b> zárva",
    link: null,
    priority: "high",
    visible_until: null,
    version: "2026-12-18T08:00:00.000001Z",
  },
  {
    id: 5,
    message: "Téli szünet",
    link: "/pages/szunet",
    priority: "medium",
    visible_until: "2026-12-24 12:00:00",
    version: "2026-12-18T08:00:00.000002Z",
  },
  {
    id: 4,
    message: "Ábra-pályázat",
    link: "https://example.org/palyazat",
    priority: "low",
    visible_until: "2026-07-01 08:00:30",
    version: "2026-12-18T08:00:00.000003Z",
  },
]

/**
 * An invented account with `edit notices` as an extra grant: every notice
 * action but the permanent delete, which needs the `admin` role.
 */
const ME: MeResponse = {
  pid: "7c3e9a51-24b8-4d6f-8e1a-0b2c4d6e8f10",
  name: "Próba Szerkesztő",
  email: "ertesitesek@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit notices"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    notices: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
}

/** An invented admin, who may also delete a notice for good. */
const ADMIN: MeResponse = {
  ...ME,
  roles: ["admin"],
  is_admin: true,
  access: {
    notices: [
      "list",
      "show",
      "create",
      "edit",
      "delete",
      "restore",
      "purge",
      "history",
    ],
  },
}

/** When and by whom the trash's notice was deleted, as the server sends it. */
const DELETED: DeletionResponse = {
  at: "2026-12-01T08:00:00Z",
  by: { kind: "user", name: "Másik Szerkesztő", active: true },
}

/** The default first request: page 1 of 25, the newest first. */
const FIRST_PAGE = "/api/admin/notices?page=1&perPage=25&sort=id&order=DESC"

/**
 * Mounts the admin at the notice list, signed in as `me`, and waits for its
 * rows.
 *
 * @param notices - the notices that the list answers, „Ábra-pályázat”
 *   among them.
 * @param me - the signed-in account.
 * @returns a function that gives the notice requests sent so far (path and
 *   query), and the memory router.
 */
async function mountNotices(notices = NOTICES, me: MeResponse = ME) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/notices":
        return Response.json({ data: notices, total: notices.length })
      default: {
        // The edit page of a row's notice, and its history.
        const notice = notices.find(
          ({ id }) => pathname === `/api/admin/notices/${String(id)}`
        )
        if (notice !== undefined) {
          return Response.json(notice)
        }
        if (
          /^\/api\/admin\/notices\/\d+\/(revisions|activity)$/.test(pathname)
        ) {
          return Response.json({ data: [], total: 0 })
        }
        throw new Error(`unexpected request: ${pathname}`)
      }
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
    { initialEntries: ["/admin/notices"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Ábra-pályázat")
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url !== "/api/admin/auth/me")
  return { requests, router }
}

const { fields } = hu.resources.notices

/**
 * The text of each cell of the table's rows that shows a notice's fields,
 * the header included: the row's tick box and buttons left out.
 *
 * @returns the cells' texts, row by row.
 */
function shownFields(): string[][] {
  const rows = within(screen.getByRole("table")).getAllByRole("row")
  return rows.map((row) =>
    [...row.querySelectorAll("th, td")]
      .map((cell) => cell.textContent)
      .slice(1, -1)
  )
}

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Értesítések” list", () => {
  it("shows the message, the link, the priority and the end as the wall time that the server sends, the newest first", async () => {
    const { requests } = await mountNotices()
    expect(
      screen.getByRole("heading", { name: "Értesítések" })
    ).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))
    expect(shownFields()).toEqual([
      ["Üzenet", "Link", "Fontosság", "Látható eddig"],
      // Markup in a message is shown as text.
      ["<b>Holnap</b> zárva", "", "Magas", "Nem jár le"],
      // As sent, never converted: the browser's own time zone moves nothing.
      ["Téli szünet", "/pages/szunet", "Közepes", "2026. 12. 24. 12:00"],
      [
        "Ábra-pályázat",
        "https://example.org/palyazat",
        "Alacsony",
        "2026. 07. 01. 08:00",
      ],
    ])
  })

  it("keeps the whole wall time, seconds included, in each time element", async () => {
    await mountNotices()
    const end = screen.getByText("2026. 07. 01. 08:00")
    expect(end.tagName).toBe("TIME")
    expect(end).toHaveAttribute("dateTime", "2026-07-01 08:00:30")
  })

  it("cuts a message and a link longer than 40 characters (SHR-05)", async () => {
    const [message, link] = ["é".repeat(41), `/${"ű".repeat(40)}`]
    await mountNotices([{ ...NOTICES[0], message, link }, NOTICES[2]])
    // Each tooltip has the whole text.
    expect(screen.getByTitle(message).textContent).toBe(`${"é".repeat(40)}…`)
    expect(screen.getByTitle(link).textContent).toBe(`/${"ű".repeat(39)}…`)
  })

  it("sorts by the message, the link and the end, never by the priority, which the server refuses (SHR-03)", async () => {
    const { requests } = await mountNotices()
    const table = within(screen.getByRole("table"))
    for (const [field, label] of Object.entries({
      message: fields.message,
      link: fields.link,
      visible_until: fields.visible_until,
    })) {
      await userEvent.click(table.getByRole("button", { name: label }))
      await waitFor(() => {
        expect(requests()).toContain(
          `/api/admin/notices?page=1&perPage=25&sort=${field}&order=ASC`
        )
      })
    }
    expect(table.queryByRole("button", { name: fields.priority })).toBeNull()
  })

  it("searches the message and the link on the server (SHR-04)", async () => {
    const { requests } = await mountNotices()
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "szün"
    )
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&q=sz%C3%BCn`)
    })
  })

  it("opens a notice's edit form from its row or its link, and offers „Új”", async () => {
    const { router } = await mountNotices()
    expect(
      screen.getByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/notices/create")
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual(["/admin/notices/9", "/admin/notices/5", "/admin/notices/4"])
    await userEvent.click(screen.getByText("Ábra-pályázat"))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/notices/4")
    })
  })

  it("offers „Törlés” in each row and for the selected rows of an account that may delete (NEW-05)", async () => {
    await mountNotices()
    const table = within(screen.getByRole("table"))
    // One tick box per row, and one for the whole page.
    expect(await table.findAllByRole("checkbox")).toHaveLength(
      NOTICES.length + 1
    )
    for (const row of table.getAllByRole("row").slice(1)) {
      expect(
        await within(row).findByRole("button", { name: hu.ra.action.delete })
      ).toBeVisible()
    }
  })

  it("lists the trash in the same order, with „Visszaállítás” and, for an admin, „Végleges törlés”", async () => {
    const trashed = [{ ...NOTICES[2], deleted: DELETED }]
    const { requests } = await mountNotices(trashed, ADMIN)
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await waitFor(() => {
      expect(requests()).toContain(`${FIRST_PAGE}&trashed=true`)
    })
    const row = await screen.findByRole("row", { name: /Ábra-pályázat/ })
    expect(row).toHaveTextContent("Másik Szerkesztő")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      expect(await within(row).findByRole("button", { name })).toBeVisible()
    }
  })

  it("offers no „Végleges törlés” in the trash without the `admin` role", async () => {
    await mountNotices([{ ...NOTICES[2], deleted: DELETED }])
    const row = await screen.findByRole("row", { name: /Ábra-pályázat/ })
    expect(
      await within(row).findByRole("button", { name: hu.trash.restore.action })
    ).toBeVisible()
    expect(
      within(row).queryByRole("button", { name: hu.trash.purge.action })
    ).toBeNull()
  })

  it("is linked from the sidebar for an account with `edit notices`", async () => {
    await mountNotices()
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    expect(
      within(sidebar as HTMLElement).getByRole("link", { name: "Értesítések" })
    ).toHaveAttribute("href", "/admin/notices")
  })
})
