/**
 * The „Események” list (parity EVT-01, EVT-03, EVT-04) mounted as `main.tsx` mounts
 * the admin, over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/events`. The stub answers the same invented events whatever
 * the query: ordering and searching are the server's
 * (`tests/requests/admin_events.rs`, and `e2e/events.spec.ts` against
 * backend3, and `e2e/event-trash.spec.ts` for the trash). These tests check
 * what the screen shows and what it asks for; the test setup fails a test on
 * a missing Hungarian key.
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
import type { EventResponse } from "@/bindings/EventResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

/**
 * Three invented events, the latest start first, as the server orders them:
 * a whole-day one without a description (EVT-03), one in the repeated
 * autumn hour, whose end reads earlier than its start, and one in summer.
 */
const EVENTS: readonly EventResponse[] = [
  {
    id: 4,
    title: "Cukrászati próbanap",
    description: null,
    color: "#43A047",
    starts_at: "2026-12-01 00:00:00",
    ends_at: "2026-12-01 23:59:00",
    version: "2026-12-11T08:00:00.000001Z",
  },
  {
    id: 9,
    title: "<b>Óra</b>átállítás",
    description: "Éjszakai próba",
    color: "#1E88E5",
    starts_at: "2026-10-25 02:45:00",
    ends_at: "2026-10-25 02:15:00",
    version: "2026-12-11T08:00:00.000002Z",
  },
  {
    id: 5,
    title: "Ábra-próbaverseny",
    description: "Rajzverseny az aulában",
    color: "#8E24AA",
    starts_at: "2026-07-01 08:00:59",
    ends_at: "2026-07-01 12:00:00",
    version: "2026-12-11T08:00:00.000003Z",
  },
]

/**
 * An invented account with `edit events`, as the secretary has it: every
 * event action but the permanent delete, which needs the `admin` role.
 */
const ME: MeResponse = {
  pid: "5d2f8b61-90c3-4e7a-b1d4-6c8e0f2a3b4c",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit events", "edit canteens", "edit colleagues"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    events: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
}

/** An invented admin, who may also delete an event for good. */
const ADMIN: MeResponse = {
  ...ME,
  roles: ["admin"],
  is_admin: true,
  access: {
    events: [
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

/** When and by whom the trash's event was deleted, as the server sends it. */
const DELETED: DeletionResponse = {
  at: "2026-12-01T08:00:00Z",
  by: { kind: "user", name: "Másik Titkár", active: true },
}

/** The default first request: page 1 of 25, the latest start first. */
const FIRST_PAGE =
  "/api/admin/events?page=1&perPage=25&sort=starts_at&order=DESC"

/**
 * Mounts the admin at the event list, signed in as {@link ME}, and waits for
 * its rows.
 *
 * @param events - the events that the list answers, „Ábra-próbaverseny”
 *   among them.
 * @param me - the signed-in account.
 * @returns a function that gives the event requests sent so far (path and
 *   query), and the memory router.
 */
async function mountEvents(events = EVENTS, me: MeResponse = ME) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/events":
        return Response.json({ data: events, total: events.length })
      default: {
        // The edit page of a row's event, and its history.
        const event = events.find(
          ({ id }) => pathname === `/api/admin/events/${String(id)}`
        )
        if (event !== undefined) {
          return Response.json(event)
        }
        if (
          /^\/api\/admin\/events\/\d+\/(revisions|activity)$/.test(pathname)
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
    { initialEntries: ["/admin/events"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Ábra-próbaverseny")
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url !== "/api/admin/auth/me")
  return { requests, router }
}

const { fields } = hu.resources.events

/**
 * The text of each cell of the table's rows that shows an event's fields,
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

/** The columns of the list, which it sorts by. */
const COLUMNS = {
  title: fields.title,
  description: fields.description,
  starts_at: fields.starts_at,
  ends_at: fields.ends_at,
}

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Események” list", () => {
  it("shows the title, the description, the start and the end, the latest start first (EVT-01)", async () => {
    const { requests } = await mountEvents()
    expect(
      screen.getByRole("heading", { name: "Események" })
    ).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))
    expect(shownFields()).toEqual([
      ["Cím", "Leírás", "Kezdete", "Vége"],
      // A whole-day event reads 00:00 to 23:59 (EVT-03).
      ["Cukrászati próbanap", "", "2026. 12. 01. 00:00", "2026. 12. 01. 23:59"],
      // Markup in a title is shown as text. The times are shown as the
      // server sends them, unconverted: in the repeated autumn hour the end
      // reads earlier than the start.
      [
        "<b>Óra</b>átállítás",
        "Éjszakai próba",
        "2026. 10. 25. 02:45",
        "2026. 10. 25. 02:15",
      ],
      [
        "Ábra-próbaverseny",
        "Rajzverseny az aulában",
        "2026. 07. 01. 08:00",
        "2026. 07. 01. 12:00",
      ],
    ])
  })

  it("keeps the whole wall time, seconds included, in each time element", async () => {
    await mountEvents()
    const start = screen.getByText("2026. 07. 01. 08:00")
    expect(start.tagName).toBe("TIME")
    expect(start).toHaveAttribute("dateTime", "2026-07-01 08:00:59")
  })

  it("cuts a title and a description longer than 40 characters (SHR-05)", async () => {
    const [title, description] = ["é".repeat(41), "ű".repeat(41)]
    await mountEvents([{ ...EVENTS[0], title, description }, EVENTS[2]])
    // Each tooltip has the whole text.
    expect(screen.getByTitle(title).textContent).toBe(`${"é".repeat(40)}…`)
    expect(screen.getByTitle(description).textContent).toBe(
      `${"ű".repeat(40)}…`
    )
  })

  it("sorts by every column it shows (SHR-03)", async () => {
    const { requests } = await mountEvents()
    const table = within(screen.getByRole("table"))
    for (const [field, label] of Object.entries(COLUMNS)) {
      await userEvent.click(table.getByRole("button", { name: label }))
      await waitFor(() => {
        expect(requests()).toContain(
          `/api/admin/events?page=1&perPage=25&sort=${field}&order=ASC`
        )
      })
    }
  })

  it("searches the title and the description on the server (SHR-04)", async () => {
    const { requests } = await mountEvents()
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "aulá"
    )
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&q=aul%C3%A1`)
    })
  })

  it("opens an event's edit form from its row or its link, and offers „Új” (EVT-01)", async () => {
    const { router } = await mountEvents()
    expect(
      screen.getByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/events/create")
    for (const row of screen.getAllByRole("row").slice(1)) {
      expect(row).toHaveClass("cursor-pointer")
    }
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual(["/admin/events/4", "/admin/events/9", "/admin/events/5"])
    await userEvent.click(screen.getByText("Ábra-próbaverseny"))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/events/5")
    })
  })

  it("offers „Törlés” in each row and for the selected rows of an account that may delete (EVT-04)", async () => {
    await mountEvents()
    const table = within(screen.getByRole("table"))
    // One tick box per row, and one for the whole page.
    expect(await table.findAllByRole("checkbox")).toHaveLength(
      EVENTS.length + 1
    )
    for (const row of table.getAllByRole("row").slice(1)) {
      expect(
        await within(row).findByRole("button", { name: hu.ra.action.delete })
      ).toBeVisible()
    }
    await userEvent.click(table.getAllByRole("checkbox")[0])
    expect(await screen.findByText("3 elem kijelölve")).toBeInTheDocument()
  })

  it("offers no „Törlés” and selects no row for an account that may not delete", async () => {
    await mountEvents(EVENTS, {
      ...ME,
      access: { events: ["list", "show", "create", "edit", "history"] },
    })
    await screen.findAllByRole("link", { name: hu.ra.action.edit })
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
    expect(
      within(screen.getByRole("table")).queryAllByRole("checkbox")
    ).toEqual([])
  })

  it("lists the trash in the same order, with „Visszaállítás” and, for an admin, „Végleges törlés” (EVT-04)", async () => {
    const trashed = [{ ...EVENTS[2], deleted: DELETED }]
    const { requests } = await mountEvents(trashed, ADMIN)
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await waitFor(() => {
      expect(requests()).toContain(`${FIRST_PAGE}&trashed=true`)
    })
    const row = await screen.findByRole("row", { name: /Ábra-próbaverseny/ })
    expect(row).toHaveTextContent("Másik Titkár")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      expect(await within(row).findByRole("button", { name })).toBeVisible()
    }
    // The global trash restores and purges several at once.
    expect(screen.queryAllByRole("checkbox")).toEqual([])
  })

  it("offers no „Végleges törlés” in the trash without the `admin` role", async () => {
    await mountEvents([{ ...EVENTS[2], deleted: DELETED }])
    const row = await screen.findByRole("row", { name: /Ábra-próbaverseny/ })
    expect(
      await within(row).findByRole("button", { name: hu.trash.restore.action })
    ).toBeVisible()
    expect(
      within(row).queryByRole("button", { name: hu.trash.purge.action })
    ).toBeNull()
  })

  it("is linked from the sidebar for an account with `edit events`", async () => {
    await mountEvents()
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    expect(
      within(sidebar as HTMLElement).getByRole("link", { name: "Események" })
    ).toHaveAttribute("href", "/admin/events")
  })
})
