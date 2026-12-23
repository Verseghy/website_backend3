/**
 * The „Felhasználók” list and an account's page (parity RBAC-02, NEW-10),
 * with the accounts' trash (NEW-05), mounted as `main.tsx` mounts the admin,
 * over one `fetch` stub that plays `/api/admin/auth/me` and the account
 * endpoints.
 *
 * The stub answers the same accounts whatever the query: sorting and
 * filtering are the server's (`tests/models/users_list.rs`). These tests check
 * what the screens show and what they ask for; the forms have their own
 * (`UserForm.test.tsx`), and so have the deactivation's buttons
 * (`AccountStateButtons.test.tsx`). The test setup fails a test on a missing
 * Hungarian key.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

/** The field labels of the accounts. */
const FIELDS = hu.resources.users.fields

/** An invented account with every account action that has a route. */
const ME: MeResponse = {
  pid: "5d1f0c33-8a64-4b7e-9d20-6c1e2f3a4b5c",
  name: "Próba Kezelő",
  email: "kezelo@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit users"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    users: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
}

/**
 * {@link ME} with the `admin` role, which is offered the permanent delete of
 * the accounts, their anonymisation (ADR 0007 §2, ADR 0011 §6).
 */
const ME_ADMIN: MeResponse = {
  ...ME,
  roles: ["admin"],
  is_admin: true,
  access: {
    users: [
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

/** The invented accounts: two live ones, and one in the trash. */
const ANNA: UserResponse = {
  id: 1,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Anna",
  email: "anna@example.test",
  roles: ["writer", "supervisor"],
  extra_permissions: ["view logs"],
  active: true,
  totp_enabled: true,
  last_login_at: "2026-10-24T12:05:00Z",
  deleted_at: null,
}
const BELA: UserResponse = {
  id: 2,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Béla",
  email: "bela@example.test",
  roles: [],
  extra_permissions: [],
  active: false,
  totp_enabled: false,
  last_login_at: null,
  deleted_at: null,
}
const TRASHED: UserResponse = {
  ...ANNA,
  id: 3,
  name: "Próba Csaba",
  deleted_at: "2026-11-15T08:00:00Z",
}

/** {@link TRASHED} as the list of the trash sends it, with its deletion. */
const TRASHED_ROW: UserResponse = {
  ...TRASHED,
  deleted: {
    at: "2026-11-15T08:00:00Z",
    by: { kind: "user", name: "Próba Törlő", active: true },
  },
}

/** The signed-in account's own, and an admin's, both invented. */
const OWN: UserResponse = {
  ...BELA,
  id: 4,
  name: "Próba Kezelő",
  email: ME.email,
}
const ADMIN: UserResponse = {
  ...BELA,
  id: 5,
  name: "Próba Admin",
  email: "admin@example.test",
  roles: ["admin"],
}

/**
 * A JSON answer.
 *
 * @param status - the HTTP status.
 * @param body - the body.
 * @returns a `Response`.
 */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  })
}

/**
 * Mounts the admin at `entry`, signed in as `me`.
 *
 * @param entry - the initial path.
 * @param users - the accounts that the list answers.
 * @param me - the signed-in account, by default {@link ME}.
 * @returns the memory router, the query client, functions that give the
 *   sorts and the filters of the list requests sent so far, the filters as
 *   query strings without paging and sort, and one that gives the writes sent
 *   so far, each as its method, its path and its body.
 */
function mountAdmin(entry: string, users = [ANNA, BELA], me = ME) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname, searchParams } = new URL(
      String(input),
      "https://backend3.example"
    )
    const method = init?.method ?? "GET"
    switch (`${method} ${pathname}`) {
      case "GET /api/admin/auth/me":
        return json(200, me)
      case "GET /api/admin/dashboard":
        return json(200, {})
      case "GET /api/admin/users": {
        const rows =
          searchParams.get("trashed") === "true" ? [TRASHED_ROW] : users
        return json(200, { data: rows, total: rows.length })
      }
      case "GET /api/admin/users/1":
        return json(200, ANNA)
      // The account's page reads its sign-in lock too (`SignInLock.tsx`).
      case "GET /api/admin/users/1/sign-in-lock":
        return json(200, { locked_until: null })
      case "DELETE /api/admin/users/1":
        return json(200, {
          ...ANNA,
          active: false,
          deleted_at: TRASHED.deleted_at,
        })
      case "GET /api/admin/users/3":
        return json(200, TRASHED)
      case "POST /api/admin/users/3/restore":
        return json(200, { ...TRASHED, deleted_at: null })
      // The anonymisation answers nothing, as every purge.
      case "POST /api/admin/users/3/purge":
        return new Response(null, { status: 204 })
      case "POST /api/admin/users/delete": {
        const { ids } = JSON.parse(String(init?.body)) as { ids: number[] }
        return json(200, {
          results: ids.map((id) => ({ resource: "users", id, refusal: null })),
        })
      }
      default:
        throw new Error(`unexpected request: ${method} ${pathname}`)
    }
  })
  const queryClient = new QueryClient()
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
  const listSearches = () =>
    fetch.mock.calls
      .map(([input]) => new URL(String(input), "https://backend3.example"))
      .filter(({ pathname }) => pathname === "/api/admin/users")
      .map(({ searchParams }) => searchParams)
  return {
    router,
    queryClient,
    writes: () =>
      fetch.mock.calls
        .filter(([, init]) => (init?.method ?? "GET") !== "GET")
        .map(([input, init]) => [
          init?.method,
          new URL(String(input), "https://backend3.example").pathname,
          init?.body,
        ]),
    listSorts: () =>
      listSearches().map((search) =>
        [search.get("sort"), search.get("order")].join(" ")
      ),
    listFilters: () =>
      listSearches().map((search) => {
        for (const name of ["page", "perPage", "sort", "order"]) {
          search.delete(name)
        }
        return search.toString()
      }),
  }
}

/**
 * Waits until a text is on the page, in one of the elements that `selector`
 * names.
 *
 * For what a route shows, and a new filter of the list is a new route too,
 * instead of `findByText` or `findByRole`. React renders a route change as a
 * transition: at most 5 ms at a time, then other work comes first, such as
 * the next poll of a wait. A failed poll of a `findBy...` writes the whole
 * page into its error, and one by role first works out the role of every
 * element. On a busy machine that takes longer than the 50 ms between two
 * polls, so the transition gets 5 ms per poll, and is done only when React
 * stops deferring it, after 5 seconds, when the wait gives up as well
 * (`src/test/setup.ts`). A poll of this wait takes a few milliseconds, and
 * its limit is longer than React's.
 *
 * @param text - the text of the element.
 * @param selector - a CSS selector of the elements to look at.
 */
const appears = (text: string, selector: string) =>
  waitFor(
    () => {
      expect(
        screen.queryByText(text, { selector }),
        `„${text}” in ${selector}`
      ).not.toBeNull()
    },
    { timeout: 15_000 }
  )

/**
 * Adds a filter from the filter button's menu, and waits for its input.
 *
 * @param label - the filter's name in the menu and at its input.
 */
async function addFilter(label: string) {
  await userEvent.click(
    screen.getByRole("button", { name: hu.ra.action.add_filter })
  )
  await userEvent.click(
    await screen.findByRole("menuitemcheckbox", { name: label })
  )
  await appears(label, "form *")
}

/**
 * Picks a choice of a filter's select.
 *
 * @param label - the select's label.
 * @param choice - the choice's text.
 */
async function choose(label: string, choice: string) {
  await userEvent.click(await screen.findByRole("combobox", { name: label }))
  await userEvent.click(await screen.findByRole("option", { name: choice }))
}

/** Searches for „anna” in the list's search box. */
const searchAnna = () =>
  userEvent.type(
    screen.getByRole("textbox", { name: hu.ra.action.search }),
    "anna"
  )

/** Removes the one filter that the filter button added. */
const removeFilter = async () =>
  userEvent.click(
    await screen.findByRole("button", { name: hu.ra.action.remove_filter })
  )

/** Presses „Lomtár”, which is there once its access check is answered. */
const openTrash = async () =>
  userEvent.click(await screen.findByRole("button", { name: hu.trash.name }))

/** Waits until ra-core's filter form, which waits 500 ms, has sent all. */
const filtersSettled = () =>
  act(() => new Promise((resolve) => setTimeout(resolve, 800)))

/**
 * The row of an account in the list.
 *
 * @param name - the account's name.
 * @returns the row's queries, once it is shown.
 */
async function rowOf(name: string) {
  await appears(name, "td *")
  const cell = screen.getByRole("cell", { name })
  return within(cell.closest("tr") as HTMLElement)
}

beforeEach(() => {
  // ra-core keeps list parameters in localStorage, which the tests share, and
  // sonner keeps its notices.
  localStorage.clear()
  toast.dismiss()
})

describe("the „Felhasználók” list", () => {
  it("shows each account's roles, extra permissions, state and last sign-in", async () => {
    const { listFilters, listSorts } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    expect(
      screen.getByRole("heading", { name: "Felhasználók" })
    ).toBeInTheDocument()
    await screen.findByRole("button", { name: "Aktiválás" })
    const rows = within(screen.getByRole("table"))
      .getAllByRole("row")
      .map((row) =>
        [...row.querySelectorAll("th, td")].map((cell) => {
          const badges = within(cell as HTMLElement).queryAllByRole("listitem")
          return badges.length > 0
            ? badges.map((badge) => badge.textContent)
            : cell.textContent
        })
      )
    // The first column has the checkboxes.
    expect(rows).toEqual([
      [
        "",
        "Név",
        "E-mail-cím",
        "Szerepkörök",
        "Egyéni jogosultságok",
        "Aktív",
        "Utolsó belépés",
        "",
      ],
      [
        "",
        "Próba Anna",
        "anna@example.test",
        ["Író", "Főszerkesztő"],
        [hu.enums.permission["view logs"]],
        "Aktív",
        "2026. 10. 24. 14:05",
        "DeaktiválásTörlés",
      ],
      [
        "",
        "Próba Béla",
        "bela@example.test",
        "",
        "",
        "Inaktív",
        "Soha nem lépett be",
        "AktiválásTörlés",
      ],
    ])
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/users/create")
    expect(new Set(listSorts())).toEqual(new Set(["name ASC"]))
    expect(new Set(listFilters())).toEqual(new Set([""]))
  })

  it("cuts a name and an e-mail address longer than 40 characters (SHR-05)", async () => {
    const name = "ő".repeat(41)
    const email = `${"a".repeat(41)}@example.test`
    mountAdmin("/admin/users", [{ ...ANNA, name, email }])
    // The name is still the link to the account's page.
    await appears(`${"ő".repeat(40)}…`, "td *")
    const link = screen.getByRole("link", { name: `${"ő".repeat(40)}…` })
    expect(link).toHaveAttribute("href", "/admin/users/1/show")
    // Each tooltip has the whole text.
    expect(within(link).getByTitle(name)).toBeInTheDocument()
    expect(screen.getByTitle(email).textContent).toBe(`${"a".repeat(40)}…`)
  })

  it("sorts by the last sign-in, but not by the roles", async () => {
    const { listSorts } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    const header = within(screen.getByRole("table"))
    await userEvent.click(
      header.getByRole("button", { name: FIELDS.last_login_at })
    )
    await waitFor(() => {
      expect(listSorts()).toContain("last_login_at ASC")
    })
    for (const name of [FIELDS.roles, FIELDS.extra_permissions]) {
      expect(header.queryByRole("button", { name })).toBeNull()
    }
  })

  it("searches, and filters by a role at the same time", async () => {
    const { listFilters } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    await searchAnna()
    await waitFor(() => {
      expect(listFilters()).toContain("q=anna")
    })
    await addFilter(FIELDS.role)
    await choose(FIELDS.role, "Titkár")
    await waitFor(() => {
      expect(listFilters()).toContain("q=anna&role=secretary")
    })
  })

  it("filters by an extra permission", async () => {
    const { listFilters } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    await addFilter(FIELDS.extra_permission)
    await choose(FIELDS.extra_permission, hu.enums.permission["edit posts"])
    await waitFor(() => {
      expect(listFilters()).toContain("extra_permission=edit+posts")
    })
  })

  it("filters by „Soha nem lépett be”, until the filter is removed", async () => {
    const { listFilters, router } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    await addFilter(FIELDS.never_signed_in)
    await waitFor(() => {
      expect(listFilters()).toContain("never_signed_in=true")
    })
    await removeFilter()
    await waitFor(() => {
      const search = new URLSearchParams(router.state.location.search)
      expect(search.get("filter")).toBe("{}")
    })
  })

  it("filters by a last sign-in before a day, sent as ISO", async () => {
    const { listFilters, router } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    await addFilter(FIELDS.last_login_before)
    const field = await screen.findByRole("textbox", {
      name: FIELDS.last_login_before,
    })
    await userEvent.type(field, "2026. 9. 15.")
    await waitFor(() => {
      expect(listFilters()).toContain("last_login_before=2026-09-15")
    })
    // A text that names no day takes the filter away, and no request
    // carries it.
    await userEvent.type(field, "x")
    await userEvent.tab()
    expect(await screen.findByText(hu.errors.invalid_filter)).toBeVisible()
    await filtersSettled()
    expect(field).toHaveValue("2026. 9. 15.x")
    expect(
      new URLSearchParams(router.state.location.search).get("filter")
    ).toBe("{}")
    for (const filter of listFilters()) {
      expect(filter).toMatch(/^(last_login_before=\d{4}-\d{2}-\d{2})?$/)
    }
  })

  it.each([
    ["left", "abc", true],
    ["half typed", "2026. 1", false],
    ["a day, removed at once", "2026. 9. 15.", false],
    ["spoilt after a day was applied", "2026. 9. 15.|x", true],
    ["spoilt and put right again", "2026. 9. 15.|x{Backspace}", true],
  ])(
    "sends nothing of the date filter once it is removed: %s",
    async (_case, typed, leaves) => {
      const { listFilters } = mountAdmin("/admin/users")
      await appears("Próba Anna", "td *")
      await addFilter(FIELDS.last_login_before)
      const field = await screen.findByRole("textbox", {
        name: FIELDS.last_login_before,
      })
      for (const part of typed.split("|")) {
        await userEvent.type(field, part)
        if (part !== typed) {
          await filtersSettled()
        }
      }
      if (leaves) {
        await userEvent.tab()
      }
      await removeFilter()
      await filtersSettled()
      await searchAnna()
      await filtersSettled()
      expect(listFilters().at(-1)).toBe("q=anna")
      for (const filter of listFilters()) {
        expect(filter).toMatch(
          /^(q=anna|last_login_before=\d{4}-\d{2}-\d{2})?$/
        )
      }
    }
  )

  it("keeps searching while the date filter holds a text that names no day", async () => {
    const { listFilters } = mountAdmin("/admin/users")
    await appears("Próba Anna", "td *")
    await addFilter(FIELDS.last_login_before)
    const field = await screen.findByRole("textbox", {
      name: FIELDS.last_login_before,
    })
    await userEvent.type(field, "2026. 1")
    await searchAnna()
    await filtersSettled()
    expect(listFilters().at(-1)).toBe("q=anna")
    expect(field).toHaveValue("2026. 1")
    expect(screen.getByText(hu.errors.invalid_filter)).toBeVisible()
    await removeFilter()
    await filtersSettled()
    expect(new Set(listFilters())).toEqual(new Set(["", "q=anna"]))
  })

  it("opens filtered by a role from an address, and shows that filter", async () => {
    const filter = encodeURIComponent('{"role":"writer"}')
    const { listFilters } = mountAdmin(`/admin/users?filter=${filter}`)
    await appears("Próba Anna", "td *")
    expect(
      screen.getByRole("combobox", { name: FIELDS.role })
    ).toHaveTextContent("Író")
    expect(new Set(listFilters())).toEqual(new Set(["role=writer"]))
  })
})

describe("an account's page", () => {
  it("opens from the account's name", async () => {
    const { router } = mountAdmin("/admin/users")
    const row = await rowOf("Próba Anna")
    await userEvent.click(row.getByRole("link", { name: "Próba Anna" }))
    await appears(FIELDS.status, "main span")
    expect(router.state.location.pathname).toBe("/admin/users/1/show")
    expect(screen.getAllByText("Próba Anna").length).toBeGreaterThan(0)
    for (const text of [
      "anna@example.test",
      "Író",
      "Főszerkesztő",
      hu.enums.permission["view logs"],
      "Aktív",
      "2026. 10. 24. 14:05",
    ]) {
      expect(screen.getByText(text)).toBeInTheDocument()
    }
    expect(
      await screen.findByRole("link", { name: hu.ra.action.edit })
    ).toHaveAttribute("href", "/admin/users/1")
    // One step back is the list: the row's click did not open it again.
    await act(() => router.navigate(-1))
    expect(router.state.location.pathname).toBe("/admin/users")
  })

  it("opens from the row too", async () => {
    const { router } = mountAdmin("/admin/users")
    const row = await rowOf("Próba Anna")
    await userEvent.click(row.getByText("anna@example.test"))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/users/1/show")
    })
  })

  it("marks an account in the trash, which cannot be edited or deleted", async () => {
    const { queryClient } = mountAdmin("/admin/users/3/show")
    await appears("Lomtárban", '[data-slot="badge"]')
    expect(screen.queryByText("Aktív")).toBeNull()
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("link", { name: hu.ra.action.edit })).toBeNull()
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("moves a live account to the trash, and leads to the list", async () => {
    const { router, writes } = mountAdmin("/admin/users/1/show")
    await appears(hu.ra.action.delete, "main button")
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.delete })
    )
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(hu.trash.delete.account_consequence)
    ).toBeInTheDocument()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/users")
    })
    expect(writes()).toEqual([["DELETE", "/api/admin/users/1", undefined]])
  })

  it("opens instead of the form of an account in the trash", async () => {
    const { router } = mountAdmin("/admin/users/3")
    await appears("Lomtárban", '[data-slot="badge"]')
    expect(router.state.location.pathname).toBe("/admin/users/3/show")
    expect(screen.queryByRole("textbox")).toBeNull()
  })
})

describe("the accounts' trash", () => {
  it("asks before „Törlés” of a row, says that the sessions end, and moves the account", async () => {
    const { writes } = mountAdmin("/admin/users")
    const row = await rowOf("Próba Anna")
    await userEvent.click(
      await row.findByRole("button", { name: hu.ra.action.delete })
    )
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(hu.trash.delete.account_consequence)
    ).toBeInTheDocument()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    expect(
      await screen.findByText("A lomtárba került: „Próba Anna”.")
    ).toBeInTheDocument()
    expect(writes()).toEqual([["DELETE", "/api/admin/users/1", undefined]])
  })

  it("deletes the selected rows together, beside their „Deaktiválás”", async () => {
    const { writes } = mountAdmin("/admin/users")
    for (const name of ["Próba Anna", "Próba Béla"]) {
      const row = await rowOf(name)
      await userEvent.click(
        await row.findByRole("checkbox", { name: hu.ra.action.select_row })
      )
    }
    const text = await screen.findByText("2 elem kijelölve")
    const bar = within(text.closest('[data-slot="card"]') as HTMLElement)
    // Only Anna is active, so the deactivation names her alone.
    expect(
      await bar.findByRole("button", { name: hu.trash.deactivate.action })
    ).toBeInTheDocument()
    await userEvent.click(
      await bar.findByRole("button", { name: hu.ra.action.delete })
    )
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(hu.trash.delete.account_consequence_many)
    ).toBeInTheDocument()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    expect(
      await screen.findByText("2 elem a lomtárba került.")
    ).toBeInTheDocument()
    expect(writes()).toEqual([
      ["POST", "/api/admin/users/delete", JSON.stringify({ ids: [1, 2] })],
    ])
  })

  it("lists the trash with when and by whom, and offers only „Visszaállítás”", async () => {
    const { listFilters, queryClient } = mountAdmin("/admin/users")
    await rowOf("Próba Anna")
    await openTrash()
    const row = await rowOf("Próba Csaba")
    expect(row.getByText("Lomtárban")).toBeInTheDocument()
    expect(row.getByText("2026. 11. 15. 09:00")).toBeInTheDocument()
    expect(row.getByText("Próba Törlő")).toBeInTheDocument()
    expect(new Set(listFilters())).toEqual(new Set(["", "trashed=true"]))
    await accessChecksAnswered(queryClient)
    expect(
      await row.findByRole("button", { name: hu.trash.restore.action })
    ).toBeInTheDocument()
    // „Végleges törlés”, the anonymisation, is the `admin` role's alone
    // (ADR 0007 §2), and the rows of the trash are not selected.
    for (const name of [
      hu.trash.purge.action,
      hu.trash.deactivate.action,
      hu.trash.activate.action,
      hu.ra.action.delete,
    ]) {
      expect(row.queryByRole("button", { name })).toBeNull()
    }
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0)
  })

  it("offers the admin role „Végleges törlés”, which says that the account stays anonymised", async () => {
    const { writes, queryClient } = mountAdmin(
      "/admin/users",
      [ANNA, BELA],
      ME_ADMIN
    )
    await rowOf("Próba Anna")
    await openTrash()
    const row = await rowOf("Próba Csaba")
    await accessChecksAnswered(queryClient)
    await userEvent.click(
      await row.findByRole("button", { name: hu.trash.purge.action })
    )
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText("Végleg törlöd ezt: „Próba Csaba”?")
    ).toBeInTheDocument()
    // The account's own consequence, with its id, never the generic one,
    // which would say that the record is deleted (ADR 0011 §6).
    expect(
      dialog.getByText(hu.trash.purge.account_consequence.replace("%{id}", "3"))
    ).toBeInTheDocument()
    expect(dialog.queryByText(hu.trash.purge.consequence)).toBeNull()
    expect(writes()).toEqual([])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.trash.purge.action })
    )
    expect(
      await screen.findByText("Véglegesen törölve: „Próba Csaba”.")
    ).toBeInTheDocument()
    expect(writes()).toEqual([["POST", "/api/admin/users/3/purge", undefined]])
  })

  it("restores an account of the trash", async () => {
    const { writes } = mountAdmin("/admin/users")
    await rowOf("Próba Anna")
    await openTrash()
    const row = await rowOf("Próba Csaba")
    await userEvent.click(
      await row.findByRole("button", { name: hu.trash.restore.action })
    )
    expect(
      await screen.findByText("Visszaállítva: „Próba Csaba”.")
    ).toBeInTheDocument()
    expect(writes()).toEqual([
      ["POST", "/api/admin/users/3/restore", undefined],
    ])
  })

  it("offers no „Törlés” of one's own account, nor of an admin's to one without the role", async () => {
    const { queryClient } = mountAdmin("/admin/users", [ANNA, OWN, ADMIN])
    const anna = await rowOf("Próba Anna")
    await accessChecksAnswered(queryClient)
    expect(
      await anna.findByRole("button", { name: hu.ra.action.delete })
    ).toBeInTheDocument()
    for (const name of ["Próba Kezelő", "Próba Admin"]) {
      const row = await rowOf(name)
      expect(
        row.queryByRole("button", { name: hu.ra.action.delete })
      ).toBeNull()
    }
  })
})
