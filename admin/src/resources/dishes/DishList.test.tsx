/**
 * The „Ételek” list (parity DSH-01, DSH-03) mounted as `main.tsx` mounts the
 * admin, over one `fetch` stub that plays `/api/admin/auth/me` and
 * `/api/admin/dishes`. The stub answers the same invented dishes whatever
 * the query: ordering and searching are the server's
 * (`tests/requests/admin_dishes.rs`, and `e2e/dishes.spec.ts` against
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
import type { DishResponse } from "@/bindings/DishResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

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

/** An invented account with `edit canteens`, as the secretary role has it. */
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
  access: { dishes: ["list", "show", "create", "edit", "history"] },
}

/** The default first request: page 1 of 25, by name from A to Zs. */
const FIRST_PAGE = "/api/admin/dishes?page=1&perPage=25&sort=name&order=ASC"

/**
 * Mounts the admin at the dish list, signed in as {@link ME}, and waits for
 * its rows.
 *
 * @param dishes - the dishes that the list answers, „Csirkepaprikás” among
 *   them.
 * @returns a function that gives the dish requests sent so far (path and
 *   query), and the memory router.
 */
async function mountDishes(dishes = DISHES) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const dish = dishes.find(
      ({ id }) => pathname === `/api/admin/dishes/${String(id)}`
    )
    if (dish !== undefined) {
      return Response.json(dish)
    }
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(ME)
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
    expect(
      rows.map((row) =>
        [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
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

  it("opens a dish's edit form, and offers „Új”", async () => {
    const { router } = await mountDishes()
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toBeInTheDocument()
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
})
