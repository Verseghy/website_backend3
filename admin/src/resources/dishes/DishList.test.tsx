/**
 * The „Ételek” list (parity DSH-01, DSH-03, DSH-04) mounted as `main.tsx`
 * mounts the admin, over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/dishes`. The stub answers the same invented dishes whatever
 * the query: ordering, searching and the trash are the server's
 * (`tests/requests/admin_dishes.rs` and `tests/requests/admin_dishes_trash.rs`,
 * and `e2e/dishes.spec.ts` and `e2e/dish-trash.spec.ts` against backend3).
 * These tests check what the screen shows and what it asks for; the test
 * setup fails a test on a missing Hungarian key.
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
import type { DishResponse } from "@/bindings/DishResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"

import { DISH_LIST_SORT } from "./DishList"

/**
 * Invented dishes, in the server's default order: by name, and the newer of
 * two dishes of one name first.
 */
const DISHES: readonly DishResponse[] = [
  {
    id: 3,
    name: "Csirkepaprikás",
    course: "main_dish",
    version: "2026-12-03T08:00:00Z",
  },
  {
    id: 5,
    name: "Gulyásleves",
    course: "soup",
    version: "2026-12-05T08:00:00Z",
  },
  {
    id: 1,
    name: "Gulyásleves",
    course: "soup",
    version: "2026-12-01T08:00:00Z",
  },
  {
    id: 4,
    name: "Somlói galuska",
    course: "dessert",
    version: "2026-12-04T08:00:00Z",
  },
]

/**
 * An invented account with `edit canteens`, as the secretary role has it:
 * every dish action but the permanent delete, which needs the `admin` role.
 */
const ME: MeResponse = {
  pid: "9a2c4e6f-1b3d-4f5a-8c7e-0d2f4a6b8c1e",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit canteens"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    dishes: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
}

/** An invented admin, who may also delete a dish for good. */
const ADMIN: MeResponse = {
  ...ME,
  roles: ["admin"],
  is_admin: true,
  access: {
    dishes: [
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

/** When and by whom the trash's dish was deleted, as the server sends it. */
const DELETED: DeletionResponse = {
  at: "2026-12-01T08:00:00Z",
  by: { kind: "user", name: "Másik Titkár", active: true },
}

/** The default first request: page 1 of 25, by name from A to Zs. */
const FIRST_PAGE = "/api/admin/dishes?page=1&perPage=25&sort=name&order=ASC"

/**
 * Mounts the admin at the dish list, signed in as `me`, and waits for its
 * rows.
 *
 * @param dishes - the dishes that the list answers, „Csirkepaprikás” among
 *   them.
 * @param me - the signed-in account, {@link ME} by default.
 * @param refuse - the answer to the delete of dish 3, „Csirkepaprikás”, if
 *   the server refuses it.
 * @returns a function that gives the dish requests sent so far (path and
 *   query), and the memory router.
 */
async function mountDishes(
  dishes = DISHES,
  me: MeResponse = ME,
  refuse?: () => Response
) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    if (
      init?.method === "DELETE" &&
      pathname === "/api/admin/dishes/3" &&
      refuse !== undefined
    ) {
      return refuse()
    }
    const dish = dishes.find(
      ({ id }) => pathname === `/api/admin/dishes/${String(id)}`
    )
    if (dish !== undefined) {
      return Response.json(dish)
    }
    if (/^\/api\/admin\/dishes\/\d+\/(revisions|activity)$/.test(pathname)) {
      return Response.json({ data: [], total: 0 })
    }
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/dishes":
        return Response.json({ data: dishes, total: dishes.length })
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
    { initialEntries: ["/admin/dishes"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Csirkepaprikás")
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url !== "/api/admin/auth/me")
  return { requests, router }
}

const { fields } = hu.resources.dishes

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Ételek” list", () => {
  it("opens sorted by name, as the server sorts by default", () => {
    expect(DISH_LIST_SORT).toEqual({ field: "name", order: "ASC" })
  })

  it("shows each dish's name and course in Hungarian, in the server's order, dishes of one name included", async () => {
    const { requests } = await mountDishes()
    expect(screen.getByRole("heading", { name: "Ételek" })).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))
    const rows = within(screen.getByRole("table")).getAllByRole("row")
    // The cells of the fields: the row's tick box and buttons left out.
    expect(
      rows.map((row) =>
        [...row.querySelectorAll("th, td")]
          .map((cell) => cell.textContent)
          .slice(1, -1)
      )
    ).toEqual([
      [fields.name, fields.course],
      ["Csirkepaprikás", "Főétel"],
      ["Gulyásleves", "Leves"],
      ["Gulyásleves", "Leves"],
      ["Somlói galuska", "Desszert"],
    ])
  })

  it("cuts a name longer than 40 characters (SHR-05)", async () => {
    const name = "ő".repeat(41)
    await mountDishes([DISHES[0], { ...DISHES[1], name }])
    // The tooltip has the whole name.
    expect(screen.getByTitle(name).textContent).toBe(`${"ő".repeat(40)}…`)
  })

  it("sorts by the name and by the course (SHR-03)", async () => {
    const { requests } = await mountDishes()
    const table = within(screen.getByRole("table"))
    // The name is the open sort, so its first click turns the order round.
    await userEvent.click(table.getByRole("button", { name: fields.name }))
    await waitFor(() => {
      expect(requests()).toContain(
        "/api/admin/dishes?page=1&perPage=25&sort=name&order=DESC"
      )
    })
    await userEvent.click(table.getByRole("button", { name: fields.course }))
    await waitFor(() => {
      expect(requests()).toContain(
        "/api/admin/dishes?page=1&perPage=25&sort=course&order=ASC"
      )
    })
  })

  it("searches the names on the server (SHR-04)", async () => {
    const { requests } = await mountDishes()
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "gulyás"
    )
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`${FIRST_PAGE}&q=guly%C3%A1s`)
    })
  })

  it("opens a dish's edit form from its row or its link, and offers „Új”", async () => {
    const { router } = await mountDishes()
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/dishes/create")
    expect(
      (await screen.findAllByRole("link", { name: hu.ra.action.edit })).map(
        (link) => link.getAttribute("href")
      )
    ).toEqual([
      "/admin/dishes/3",
      "/admin/dishes/5",
      "/admin/dishes/1",
      "/admin/dishes/4",
    ])
    await userEvent.click(screen.getByText("Csirkepaprikás"))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/dishes/3")
    })
    expect(
      await screen.findByRole("heading", {
        name: "Étel szerkesztése: Csirkepaprikás",
      })
    ).toBeInTheDocument()
  })

  it("offers „Törlés” in each row and for the selected rows of an account that may delete (DSH-01)", async () => {
    await mountDishes()
    const table = within(screen.getByRole("table"))
    // One tick box per row, and one for the whole page.
    expect(await table.findAllByRole("checkbox")).toHaveLength(
      DISHES.length + 1
    )
    for (const row of table.getAllByRole("row").slice(1)) {
      expect(
        await within(row).findByRole("button", { name: hu.ra.action.delete })
      ).toBeVisible()
    }
    await userEvent.click(table.getAllByRole("checkbox")[0])
    expect(await screen.findByText("4 elem kijelölve")).toBeInTheDocument()
  })

  it("offers no „Törlés” and selects no row for an account that may not delete", async () => {
    await mountDishes(DISHES, {
      ...ME,
      access: { dishes: ["list", "show", "create", "edit", "history"] },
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
    const trashed = [{ ...DISHES[0], deleted: DELETED }]
    const { requests } = await mountDishes(trashed, ADMIN)
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await waitFor(() => {
      expect(requests()).toContain(`${FIRST_PAGE}&trashed=true`)
    })
    const row = await screen.findByRole("row", { name: /Csirkepaprikás/ })
    expect(row).toHaveTextContent("Másik Titkár")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      expect(await within(row).findByRole("button", { name })).toBeVisible()
    }
    // The global trash restores and purges several at once.
    expect(screen.queryAllByRole("checkbox")).toEqual([])
  })

  it("offers no „Végleges törlés” in the trash without the `admin` role", async () => {
    await mountDishes([{ ...DISHES[0], deleted: DELETED }])
    const row = await screen.findByRole("row", { name: /Csirkepaprikás/ })
    expect(
      await within(row).findByRole("button", { name: hu.trash.restore.action })
    ).toBeVisible()
    expect(
      within(row).queryByRole("button", { name: hu.trash.purge.action })
    ).toBeNull()
  })

  it("names the canteen days in the way of a delete, in a notice that stays (DSH-04)", async () => {
    // ra-core logs the rejection.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const days = "2027. 01. 04., 2026. 09. 01."
    await mountDishes(
      DISHES,
      ME,
      refusal(409, "dish.has_live_days", null, { count: 2, days })
    )
    const row = screen.getByRole("row", { name: /Csirkepaprikás/ })
    const button = { name: hu.ra.action.delete }
    await userEvent.click(await within(row).findByRole("button", button))
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", button)
    )
    const text = hu.errors["dish.has_live_days"]
      .replace("%{count}", "2")
      .replace("%{days}", days)
    expect(await screen.findByText(text)).toBeInTheDocument()
    expect(toast.getToasts()).toContainEqual(
      expect.objectContaining({ duration: Infinity, position: "top-center" })
    )
    // The dish stays in the list.
    expect(screen.getByRole("row", { name: /Csirkepaprikás/ })).toBeVisible()
  })

  it("is linked from the sidebar for an account with `edit canteens`", async () => {
    await mountDishes()
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    expect(
      within(sidebar as HTMLElement).getByRole("link", { name: "Ételek" })
    ).toHaveAttribute("href", "/admin/dishes")
  })
})
