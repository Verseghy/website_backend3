/**
 * The „Menzanapok” list (parity CAN-01, CAN-04, NEW-05; ADR 0018 §4.6)
 * mounted as `main.tsx` mounts the admin, over one `fetch` stub that plays
 * `/api/admin/auth/me` and `/api/admin/canteen-days`. The stub answers the
 * same invented days whatever the query: ordering and the trash are the
 * server's (`tests/requests/admin_canteen_days.rs`,
 * `tests/requests/admin_canteen_days_trash.rs`, and
 * `e2e/canteen-days.spec.ts` and `e2e/canteen-day-trash.spec.ts` against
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
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"

/**
 * Three invented days, the latest first, as the server orders them, each
 * with its dishes by course: a winter Monday with two main dishes in their
 * slot order, a Saturday with two dishes, and a summer Tuesday.
 */
const DAYS: readonly CanteenDayResponse[] = [
  {
    id: 4,
    date: "2026-12-14",
    weekday: "monday",
    dishes: [
      { id: 11, name: "Zöldborsóleves", course: "soup" },
      { id: 10, name: "Rakott krumpli", course: "main_dish" },
      { id: 12, name: "Lencsefőzelék", course: "main_dish" },
    ],
    dish_ids: [10, 11, 12],
    version: "2026-12-11T08:00:00Z",
  },
  {
    id: 9,
    date: "2026-10-24",
    weekday: "saturday",
    dishes: [
      { id: 14, name: "<b>Hús</b>leves", course: "soup" },
      { id: 15, name: "Túrós csusza", course: "main_dish" },
    ],
    dish_ids: [14, 15],
    version: "2026-12-11T08:00:01Z",
  },
  {
    id: 5,
    date: "2026-09-01",
    weekday: "tuesday",
    dishes: [
      { id: 3, name: "Gulyásleves", course: "soup" },
      { id: 8, name: "Rántott sajt", course: "main_dish" },
      { id: 13, name: "Palacsinta", course: "dessert" },
    ],
    dish_ids: [13, 3, 8],
    version: "2026-12-11T08:00:02Z",
  },
]

/** The dishes of {@link DAYS}, as the dishes' routes answer them. */
const DISHES = DAYS.flatMap(({ dishes }) => dishes).map((dish) => ({
  ...dish,
  version: "2026-12-11T08:00:00Z",
}))

/**
 * An invented account with `edit canteens`, as the secretary has it: every
 * canteen day action but the permanent delete, which needs the `admin` role.
 */
const ME: MeResponse = {
  pid: "7a3e9c52-81b4-4d6f-a2c5-5b7d9e1f3a6c",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit events", "edit canteens", "edit colleagues"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-11T08:00:00.000001Z",
  access: {
    canteen_days: [
      "list",
      "show",
      "create",
      "edit",
      "delete",
      "restore",
      "history",
    ],
    dishes: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
}

/** An invented admin, who may also delete a day for good. */
const ADMIN: MeResponse = {
  ...ME,
  roles: ["admin"],
  is_admin: true,
  access: {
    canteen_days: [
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

/** When and by whom the trash's day was deleted, as the server sends it. */
const DELETED: DeletionResponse = {
  at: "2026-12-01T08:00:00Z",
  by: { kind: "user", name: "Másik Titkár", active: true },
}

/** The default first request: page 1 of 25, the latest date first. */
const FIRST_PAGE =
  "/api/admin/canteen-days?page=1&perPage=25&sort=date&order=DESC"

/**
 * Mounts the admin at the canteen day list, signed in as {@link ME}, and
 * waits for its rows.
 *
 * @param days - the days that the list answers, one of them on
 *   2026-09-01.
 * @param me - the signed-in account, {@link ME} by default.
 * @param answers - the answers to other requests, by method and path, such
 *   as a refused restore.
 * @returns a function that gives the canteen day requests sent so far
 *   (path and query), and the memory router.
 */
async function mountDays(
  days = DAYS,
  me: MeResponse = ME,
  answers: Readonly<Record<string, () => Response>> = {}
) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const answer = answers[`${init?.method ?? "GET"} ${pathname}`]
    if (answer !== undefined) {
      return answer()
    }
    const day = days.find(
      ({ id }) => pathname === `/api/admin/canteen-days/${String(id)}`
    )
    if (day !== undefined) {
      return Response.json(day)
    }
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/canteen-days":
        return Response.json({ data: days, total: days.length })
      // The edit form's slots read the names of their dishes.
      case "/api/admin/dishes":
        return Response.json({ data: DISHES, total: DISHES.length })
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
    { initialEntries: ["/admin/canteen_days"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("2026. 09. 01.")
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url !== "/api/admin/auth/me")
  return { requests, router }
}

const { fields } = hu.resources.canteen_days

/**
 * The texts of each row's cells of the fields, the header first, each list
 * of dishes as its items: the row's tick box and buttons left out.
 *
 * @returns one array per row.
 */
function cells() {
  return within(screen.getByRole("table"))
    .getAllByRole("row")
    .map((row) =>
      [...row.querySelectorAll("th, td")]
        .map((cell) => {
          const items = [...cell.querySelectorAll("li")]
          return items.length > 0
            ? items.map((item) => item.textContent)
            : cell.textContent
        })
        .slice(1, -1)
    )
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, which
  // every test of this file shares, and sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("the „Menzanapok” list", () => {
  it("shows the date, the weekday and the dishes by course, the latest date first (CAN-01)", async () => {
    const { requests } = await mountDays()
    expect(
      screen.getByRole("heading", { name: "Menzanapok" })
    ).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))
    expect(cells()).toEqual([
      ["Dátum", "Nap", "Ételek"],
      // Two dishes of one course keep the server's order, the order of
      // the day's slots.
      [
        "2026. 12. 14.",
        "Hétfő",
        [
          "Leves: Zöldborsóleves",
          "Főétel: Rakott krumpli",
          "Főétel: Lencsefőzelék",
        ],
      ],
      // Markup in a dish's name is shown as text.
      [
        "2026. 10. 24.",
        "Szombat",
        ["Leves: <b>Hús</b>leves", "Főétel: Túrós csusza"],
      ],
      [
        "2026. 09. 01.",
        "Kedd",
        ["Leves: Gulyásleves", "Főétel: Rántott sajt", "Desszert: Palacsinta"],
      ],
    ])
  })

  it("writes the date as it comes, in any time zone, and keeps the API's form in the time element", async () => {
    // The test process runs in whatever zone the machine has; the date is
    // never a `Date`, so no zone moves it.
    await mountDays()
    const date = screen.getByText("2026. 09. 01.")
    expect(date.tagName).toBe("TIME")
    expect(date).toHaveAttribute("dateTime", "2026-09-01")
  })

  it("names every day of the week in Hungarian", async () => {
    const weekdays = [
      ["monday", "Hétfő"],
      ["tuesday", "Kedd"],
      ["wednesday", "Szerda"],
      ["thursday", "Csütörtök"],
      ["friday", "Péntek"],
      ["saturday", "Szombat"],
      ["sunday", "Vasárnap"],
    ] as const
    // 2026-08-31 is a Monday.
    await mountDays(
      weekdays.map(([weekday], index) => ({
        ...DAYS[2],
        id: 20 + index,
        date: index === 0 ? "2026-08-31" : `2026-09-0${String(index)}`,
        weekday,
      }))
    )
    expect(
      cells()
        .slice(1)
        .map((row) => row[1])
    ).toEqual(weekdays.map(([, name]) => name))
  })

  it("cuts a dish name longer than 40 characters (SHR-05)", async () => {
    const name = "ő".repeat(41)
    await mountDays([
      {
        ...DAYS[2],
        dishes: [{ id: 3, name, course: "soup" }, ...DAYS[2].dishes.slice(1)],
      },
    ])
    // The tooltip has the whole name.
    expect(screen.getByTitle(name).textContent).toBe(
      `Leves: ${"ő".repeat(40)}…`
    )
  })

  it("sorts by the date only: the weekday and the dishes are no stored column of a day", async () => {
    const { requests } = await mountDays()
    const table = within(screen.getByRole("table"))
    await userEvent.click(table.getByRole("button", { name: fields.date }))
    await waitFor(() => {
      expect(requests()).toContain(
        "/api/admin/canteen-days?page=1&perPage=25&sort=date&order=ASC"
      )
    })
    expect(table.queryByRole("button", { name: fields.weekday })).toBeNull()
    expect(table.queryByRole("button", { name: fields.dishes })).toBeNull()
  })

  it("has no search box: a day has no text to search", async () => {
    await mountDays()
    expect(
      screen.queryByRole("textbox", { name: hu.ra.action.search })
    ).toBeNull()
  })

  it("opens a day's single-day form from its row or its link, named by its day, and offers „Új”", async () => {
    const { router } = await mountDays()
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/canteen_days/create")
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual([
      "/admin/canteen_days/4",
      "/admin/canteen_days/9",
      "/admin/canteen_days/5",
    ])
    await userEvent.click(screen.getByText("2026. 09. 01."))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/canteen_days/5")
    })
    expect(
      await screen.findByRole("heading", {
        name: "Menzanap szerkesztése: 2026. 09. 01.",
      })
    ).toBeInTheDocument()
  })

  it("offers „Törlés” in each row and for the selected rows of an account that may delete (CAN-01)", async () => {
    await mountDays()
    const table = within(screen.getByRole("table"))
    // One tick box per row, and one for the whole page.
    expect(await table.findAllByRole("checkbox")).toHaveLength(DAYS.length + 1)
    for (const row of table.getAllByRole("row").slice(1)) {
      expect(
        await within(row).findByRole("button", { name: hu.ra.action.delete })
      ).toBeVisible()
    }
    await userEvent.click(table.getAllByRole("checkbox")[0])
    expect(await screen.findByText("3 elem kijelölve")).toBeInTheDocument()
  })

  it("asks before „Törlés” with the day's date, and sends the delete (CAN-01)", async () => {
    const { requests } = await mountDays(DAYS, ME, {
      "DELETE /api/admin/canteen-days/5": () => Response.json(DAYS[2]),
    })
    const row = screen.getByRole("row", { name: /2026\. 09\. 01\./ })
    const button = { name: hu.ra.action.delete }
    await userEvent.click(await within(row).findByRole("button", button))
    const dialog = within(await screen.findByRole("dialog"))
    expect(dialog.getByText(/2026\. 09\. 01\./)).toBeInTheDocument()
    await userEvent.click(dialog.getByRole("button", button))
    await waitFor(() => {
      expect(requests()).toContain("/api/admin/canteen-days/5")
    })
  })

  it("offers no „Törlés” and selects no row for an account that may not delete", async () => {
    await mountDays(DAYS, {
      ...ME,
      access: { canteen_days: ["list", "show", "create", "edit", "history"] },
    })
    await screen.findAllByRole("link", { name: hu.ra.action.edit })
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
    expect(
      within(screen.getByRole("table")).queryAllByRole("checkbox")
    ).toEqual([])
  })

  it("lists the trash in the same order, with „Visszaállítás” and, for an admin, „Végleges törlés” (NEW-05)", async () => {
    const trashed = [{ ...DAYS[2], deleted: DELETED }]
    const { requests } = await mountDays(trashed, ADMIN)
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await waitFor(() => {
      expect(requests()).toContain(`${FIRST_PAGE}&trashed=true`)
    })
    const row = await screen.findByRole("row", { name: /2026\. 09\. 01\./ })
    expect(row).toHaveTextContent("Másik Titkár")
    // The trash shows the dishes that a restore would bring back.
    expect(row).toHaveTextContent("Leves: Gulyásleves")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      expect(await within(row).findByRole("button", { name })).toBeVisible()
    }
    // The global trash restores and purges several at once.
    expect(screen.queryAllByRole("checkbox")).toEqual([])
  })

  it("offers no „Végleges törlés” in the trash without the `admin` role", async () => {
    await mountDays([{ ...DAYS[2], deleted: DELETED }])
    const row = await screen.findByRole("row", { name: /2026\. 09\. 01\./ })
    expect(
      await within(row).findByRole("button", { name: hu.trash.restore.action })
    ).toBeVisible()
    expect(
      within(row).queryByRole("button", { name: hu.trash.purge.action })
    ).toBeNull()
  })

  // A live day on its date, or its dishes in the trash; the number of its
  // dishes refuses no restore (research: DECISIONS R66 (D305)).
  it.each([
    ["canteen.restore_date_taken", { date: "2026. 09. 01." }],
    ["canteen.restore_dish_trashed", { dishes: "„Gulyásleves”, „Palacsinta”" }],
  ] as const)(
    "names what refuses a restore, %s, in a notice that stays (CAN-04)",
    async (code, params) => {
      // ra-core logs the rejection.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await mountDays([{ ...DAYS[2], deleted: DELETED }], ME, {
        "POST /api/admin/canteen-days/5/restore": refusal(
          409,
          code,
          null,
          params
        ),
      })
      const row = await screen.findByRole("row", { name: /2026\. 09\. 01\./ })
      await userEvent.click(
        await within(row).findByRole("button", {
          name: hu.trash.restore.action,
        })
      )
      const text = Object.entries(params).reduce<string>(
        (message, [name, value]) =>
          message.replace(`%{${name}}`, String(value)),
        hu.errors[code]
      )
      expect(text).not.toContain("%{")
      expect(await screen.findByText(text)).toBeInTheDocument()
      expect(toast.getToasts()).toContainEqual(
        expect.objectContaining({ duration: Infinity, position: "top-center" })
      )
      // The day stays in the trash.
      expect(
        screen.getByRole("row", { name: /2026\. 09\. 01\./ })
      ).toBeVisible()
    }
  )

  it("is linked from the sidebar for an account with `edit canteens`", async () => {
    await mountDays()
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    expect(
      within(sidebar as HTMLElement).getByRole("link", { name: "Menzanapok" })
    ).toHaveAttribute("href", "/admin/canteen_days")
  })
})
