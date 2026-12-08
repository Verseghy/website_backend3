/**
 * The account forms (parity RBAC-02; ADR 0006 §5, §7; SHR-07, SHR-18, NEW-06)
 * in the whole admin over one `fetch` stub: the two fields, what each save
 * sends, the refusals at their inputs, one's own address, which is read only,
 * and the history with a revert. What every resource form shares is tested
 * with the labels (`labels/LabelForm.test.tsx`, `history/`). The rules are the
 * server's (`tests/requests/admin_users_write.rs`, and
 * `e2e/user-forms.spec.ts` against backend3).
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
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

/** An invented account with every account action that has a route. */
const ME: MeResponse = {
  pid: "5d1f0c33-8a64-4b7e-9d20-6c1e2f3a4b5c",
  name: "Próba Kezelő",
  email: "Kezelo@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit users"],
  is_admin: false,
  access: { users: ["list", "show", "create", "edit", "history"] },
}

/** Another person's account. */
const ANNA: UserResponse = {
  id: 7,
  name: "Próba Anna",
  email: "anna@example.test",
  roles: ["writer"],
  extra_permissions: [],
  active: true,
  last_login_at: null,
  deleted_at: null,
}

/** The signed-in account's own record. */
const OWN: UserResponse = { ...ANNA, id: 8, name: ME.name, email: ME.email }

/** An account's two revisions, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-11-30T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of a revision.
 *
 * @param revision_no - 1, the account as it was created, or 2, with a role
 *   and an extra permission.
 * @returns the server's answer.
 */
function revision(revision_no: number) {
  const isFirst = revision_no === 1
  const values = {
    name: "Régi Név",
    email: "regi@example.test",
    active: !isFirst,
    roles: isFirst ? [] : ["writer"],
    grants: isFirst ? [] : ["view logs"],
  }
  return {
    revision_no,
    fields: Object.entries(values).map(([name, value]) => ({
      name,
      value,
      purged_ids: [],
    })),
  }
}

const { save_and_back, save_and_edit } = hu.app.form
const { help } = hu.resources.users

/**
 * Mounts the admin at `entry`, signed in, over a stub that
 * answers {@link ANNA} and {@link OWN}.
 *
 * @param entry - the initial path.
 * @param refuse - the answer to the first save, if it is refused.
 * @param me - the signed-in account as it is at first.
 * @returns the memory router, the query client, the saves received so far,
 *   each as its method and path and its parsed body, and the session, whose
 *   `me` a test replaces when the signed-in account changes on the server.
 */
function mount(entry: string, refuse?: () => Response, me = ME) {
  const saves: [string, unknown][] = []
  const session = { me }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    const user = path.startsWith("/users/8") ? OWN : ANNA
    if (method !== "GET") {
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      return saves.length === 1 && refuse !== undefined
        ? refuse()
        : Response.json(user, { status: method === "POST" ? 201 : 200 })
    }
    switch (path.replace(/^\/users\/[78]/, "/users/{id}")) {
      case "/auth/me":
        return Response.json(session.me)
      case "/users":
        return Response.json({ data: [ANNA, OWN], total: 2 })
      case "/users/{id}":
        return Response.json(user)
      case "/users/{id}/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/users/{id}/revisions/1":
      case "/users/{id}/revisions/2":
        return Response.json(revision(Number(path.at(-1))))
      case "/users/{id}/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = new QueryClient()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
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
  return { router, queryClient, saves, session }
}

/** The name input, once the form is on screen. */
const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

/** The e-mail address's input. */
const emailInput = () => screen.getByRole("textbox", { name: /^E-mail-cím/ })

/** The user menu's button, which shows the initials of one's name. */
const userMenu = () =>
  screen.getByRole("button", { name: hu.ra.auth.user_menu })

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("creating an account", () => {
  it("says that a credential comes next, and requires both fields", async () => {
    const { saves } = mount("/admin/users/create")
    expect(
      await screen.findByRole("heading", { name: "Felhasználó létrehozása" })
    ).toBeInTheDocument()
    expect(await nameInput()).toBeRequired()
    expect(emailInput()).toBeRequired()
    expect(screen.getByText(help.pending)).toBeVisible()
    expect(screen.queryByText(help.own_email)).toBeNull()
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      2
    )
    expect(saves).toEqual([])
  })

  it("saves the two fields and goes back to the list", async () => {
    const { router, saves } = mount("/admin/users/create")
    await userEvent.type(await nameInput(), ANNA.name)
    await userEvent.type(emailInput(), ANNA.email)
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/users")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      ["POST /users", { name: ANNA.name, email: ANNA.email }],
    ])
  })

  it.each([
    [
      "a taken address",
      refusal(409, "user.email_taken", "email", { email: "anna" }),
      "A(z) „anna” címmel már van másik fiók. Adj meg másik e-mail-címet!",
    ],
    [
      // Not the browser's own message, in the browser's language.
      "a text that is no address",
      refusal(422, "field_invalid_email", "email"),
      hu.errors.field_invalid_email,
    ],
  ])(
    "shows the server's refusal of %s at the input",
    async (_case, refuse, text) => {
      const { router, saves } = mount("/admin/users/create", refuse)
      await userEvent.type(await nameInput(), ANNA.name)
      await userEvent.type(emailInput(), "anna")
      // ra-core logs the rejected save, which the test setup would fail for.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(save_and_back)
      await waitFor(() => {
        expect(emailInput()).toHaveAccessibleDescription(text)
      })
      expect(emailInput()).toBeInvalid()
      expect(router.state.location.pathname).toBe("/admin/users/create")
      expect(saves).toHaveLength(1)
    }
  )
})

describe("editing an account", () => {
  it("sends the two fields, and not the rest of the record", async () => {
    const { queryClient, saves } = mount("/admin/users/7")
    expect(await nameInput()).toHaveValue(ANNA.name)
    expect(emailInput()).toHaveValue(ANNA.email)
    expect(emailInput()).not.toHaveAttribute("readonly")
    expect(screen.queryByText(help.own_email)).toBeNull()
    expect(screen.queryByText(help.pending)).toBeNull()
    await userEvent.clear(emailInput())
    await userEvent.type(emailInput(), "uj@example.test")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /users/7", { name: ANNA.name, email: "uj@example.test" }],
      ])
    })
    // The trash comes with its own slice.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("compares revisions with the Hungarian names of roles and permissions, and reverts the two fields", async () => {
    const { saves } = mount("/admin/users/7")
    await nameInput()
    await click(hu.history.title)
    const table = await screen.findByRole("table", {
      name: hu.history.compare.title,
    })
    for (const text of ["Író", hu.enums.permission["view logs"]]) {
      expect(await within(table).findByText(text)).toBeInTheDocument()
    }
    expect(within(table).queryByText("writer")).toBeNull()

    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Régi Név")
    })
    expect(emailInput()).toHaveValue("regi@example.test")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /users/7",
          { name: "Régi Név", email: "regi@example.test", revert_of: 1 },
        ],
      ])
    })
  })
})

describe("editing one's own account", () => {
  it("shows the address read only, with the way to „Fiókom”, and saves the name", async () => {
    const { saves } = mount("/admin/users/8")
    const name = await nameInput()
    expect(emailInput()).toHaveValue(OWN.email)
    expect(emailInput()).toHaveAttribute("readonly")
    expect(emailInput()).toHaveAccessibleDescription(help.own_email)
    const main = within(screen.getByRole("main"))
    expect(
      main.getByRole("link", { name: hu.auth.account.title })
    ).toHaveAttribute("href", "/admin/account")
    await userEvent.type(emailInput(), "x")
    await userEvent.clear(name)
    await userEvent.type(name, "Új Név")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /users/8", { name: "Új Név", email: OWN.email }],
      ])
    })
  })

  it("keeps the address when a revision with another one is loaded", async () => {
    const { saves } = mount("/admin/users/8")
    await nameInput()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Régi Név")
    })
    expect(emailInput()).toHaveValue(OWN.email)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /users/8", { name: "Régi Név", email: OWN.email, revert_of: 1 }],
      ])
    })
  })

  it("knows one's own account after another editor changed its address", async () => {
    const before = { ...ME, email: "regi@example.test" }
    const { router, session } = mount("/admin/users", undefined, before)
    // The user menu has read the account before the change.
    await waitFor(() => {
      expect(userMenu()).toHaveTextContent("PK")
    })
    session.me = ME
    await act(() => router.navigate("/admin/users/8"))
    await nameInput()
    await waitFor(() => {
      expect(emailInput()).toHaveAttribute("readonly")
    })
    expect(emailInput()).toHaveValue(OWN.email)
  })

  it("keeps the address read only after a change in another tab", async () => {
    const { queryClient, session } = mount("/admin/users/8")
    await nameInput()
    expect(emailInput()).toHaveAttribute("readonly")
    session.me = { ...ME, email: "uj@example.test" }
    // react-query's sign that the window has the focus again.
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    await waitFor(() => {
      expect(queryClient.isFetching()).toBe(0)
    })
    await accessChecksAnswered(queryClient)
    expect(emailInput()).toHaveAttribute("readonly")
  })

  it.each([save_and_back, save_and_edit])(
    "shows one's new name in the user menu after „%s”",
    async (button) => {
      const { saves, session } = mount("/admin/users/8")
      const name = await nameInput()
      expect(userMenu()).toHaveTextContent("PK")
      await userEvent.clear(name)
      await userEvent.type(name, "Új Név")
      session.me = { ...ME, name: "Új Név" }
      await click(button)
      await waitFor(() => {
        expect(userMenu()).toHaveTextContent("ÚN")
      }, AFTER_NAVIGATION)
      expect(saves).toHaveLength(1)
    }
  )

  it("shows the server's refusal at the address", async () => {
    // The address was changed in another tab since the form opened.
    mount("/admin/users/8", refusal(403, "user.own_email", "email"))
    await nameInput()
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    expect(
      await screen.findByText(hu.errors["user.own_email"])
    ).toBeInTheDocument()
    expect(emailInput()).toBeInvalid()
  })
})
