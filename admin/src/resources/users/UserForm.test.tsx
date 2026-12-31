/**
 * The account forms (parity RBAC-02; ADR 0006 §5, §7; SHR-07, SHR-18, NEW-06)
 * in the whole admin over one `fetch` stub: the fields, what each save sends,
 * the refusals at their inputs, the roles and permissions that the editor may
 * not give, which are locked (ADR 0007 §6), one's own account, whose address,
 * roles and permissions are read only, and the history with a revert. What
 * every resource form shares is tested with the labels
 * (`labels/LabelForm.test.tsx`, `history/`). The rules are the server's
 * (`tests/requests/admin_users_write.rs` and
 * `tests/requests/admin_users_grants.rs`, and `e2e/user-forms.spec.ts` against
 * backend3).
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { invalidateAccessChecks } from "@/auth/access-checks"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import { KNOWN_PERMISSIONS } from "@/auth/authz"
import type { MeResponse } from "@/bindings/MeResponse"
import type { Permission } from "@/bindings/Permission"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import type { Role } from "@/bindings/Role"
import type { UserResponse } from "@/bindings/UserResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { refusal } from "@/test/labels-admin"
import { held, settled } from "@/test/saved-form"

/** An invented account with every account action that has a route. */
const ME: MeResponse = {
  pid: "5d1f0c33-8a64-4b7e-9d20-6c1e2f3a4b5c",
  name: "Próba Kezelő",
  email: "Kezelo@example.test",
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

/** The same account with the admin role, and so with every permission. */
const ADMIN: MeResponse = {
  ...ME,
  roles: ["admin"],
  permissions: Object.keys(KNOWN_PERMISSIONS) as Permission[],
  is_admin: true,
}

/** Another person's account. */
const ANNA: UserResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Anna",
  email: "anna@example.test",
  roles: ["writer"],
  extra_permissions: [],
  active: true,
  totp_enabled: false,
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
 * @param firstRoles - the roles of revision 1.
 * @returns the server's answer.
 */
function revision(revision_no: number, firstRoles: readonly Role[]) {
  const isFirst = revision_no === 1
  const values = {
    name: "Régi Név",
    email: "regi@example.test",
    active: !isFirst,
    roles: isFirst ? firstRoles : ["writer"],
    extra_permissions: isFirst ? [] : ["view logs"],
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
 *   `me` a test replaces when the signed-in account changes on the server,
 *   `anna` for another state of her account, `firstRoles` for other roles
 *   in revision 1, and `meReleased` for what the answers to the reads of
 *   `me` that are asked from then on wait for. Such an answer says what `me`
 *   was when it was asked.
 */
function mount(entry: string, refuse?: () => Response, me = ME) {
  const saves: [string, unknown][] = []
  const session = {
    me,
    anna: ANNA,
    firstRoles: [] as readonly Role[],
    meReleased: Promise.resolve(),
  }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    const user = path.startsWith("/users/8") ? OWN : session.anna
    if (method !== "GET") {
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      return saves.length === 1 && refuse !== undefined
        ? refuse()
        : Response.json(user, { status: method === "POST" ? 201 : 200 })
    }
    switch (path.replace(/^\/users\/[78]/, "/users/{id}")) {
      case "/auth/me": {
        const answer = Response.json(session.me)
        await session.meReleased
        return answer
      }
      case "/users":
        return Response.json({ data: [ANNA, OWN], total: 2 })
      case "/users/{id}":
        return Response.json(user)
      case "/users/{id}/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/users/{id}/revisions/1":
      case "/users/{id}/revisions/2":
        return Response.json(revision(Number(path.at(-1)), session.firstRoles))
      case "/users/{id}/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = createAdminQueryClient()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider({
          ...providers,
          // As main.tsx has it.
          onAccessChange: () => {
            void invalidateAccessChecks(queryClient)
          },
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
  return { router, queryClient, saves, session }
}

/** The name input, once the form is on screen. */
const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

/** The e-mail address's input. */
const emailInput = () => screen.getByRole("textbox", { name: /^E-mail-cím/ })

/** The checkboxes that are not locked, by name, once the page knows. */
async function unlocked(): Promise<string[]> {
  await waitFor(() => {
    expect(screen.getAllByRole("checkbox")).toHaveLength(20)
  })
  return screen
    .getAllByRole("checkbox")
    .filter((box) => box.getAttribute("aria-disabled") !== "true")
    .map((box) => box.closest("label")?.textContent ?? "")
}

/**
 * The checkbox of a role or a permission.
 *
 * @param name - its Hungarian name.
 * @returns the checkbox.
 */
const checkbox = (name: string) => screen.getByRole("checkbox", { name })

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
    })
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
  it("sends the four fields, and not the rest of the record", async () => {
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
        [
          "PUT /users/7",
          {
            name: ANNA.name,
            email: "uj@example.test",
            roles: ["writer"],
            extra_permissions: [],
            version: ANNA.version,
          },
        ],
      ])
    })
    // „Törlés” of the account stands beside the title (`users.test.tsx`).
    await accessChecksAnswered(queryClient)
    expect(
      await screen.findByRole("button", { name: hu.ra.action.delete })
    ).toBeInTheDocument()
  })

  it("unlocks what the editor may give or take away, and sends what they ticked", async () => {
    const { role, permission } = hu.enums
    const { queryClient, saves } = mount("/admin/users/7")
    await nameInput()
    // The writer's role may be taken away, although the editor could not give
    // it.
    await accessChecksAnswered(queryClient)
    expect(await unlocked()).toEqual([role.writer, permission["edit users"]])
    expect(checkbox(role.writer)).toBeChecked()
    expect(
      screen.getByRole("group", { name: /^Szerepkörök/ })
    ).toHaveTextContent(help.roles)
    await userEvent.click(checkbox(role.admin))
    expect(checkbox(role.admin)).not.toBeChecked()
    // By its text too.
    await userEvent.click(screen.getByText(role.writer))
    await userEvent.click(checkbox(permission["edit users"]))
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /users/7",
          {
            name: ANNA.name,
            email: ANNA.email,
            roles: [],
            extra_permissions: ["edit users"],
            version: ANNA.version,
          },
        ],
      ])
    })
  })

  it("unlocks everything to an admin, and sends the server's order", async () => {
    const { role } = hu.enums
    const { queryClient, saves } = mount("/admin/users/7", undefined, ADMIN)
    await nameInput()
    await accessChecksAnswered(queryClient)
    expect(await unlocked()).toHaveLength(20)
    await userEvent.click(checkbox(role.admin))
    await userEvent.click(checkbox(role.secretary))
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toMatchObject([
        ["PUT /users/7", { roles: ["writer", "secretary", "admin"] }],
      ])
    })
  })

  it("shows the server's refusal at its checklist", async () => {
    const text = hu.errors["user.last_admin"]
    const { queryClient } = mount(
      "/admin/users/7",
      refusal(403, "user.last_admin", "roles"),
      ADMIN
    )
    await nameInput()
    await accessChecksAnswered(queryClient)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(
        screen.getByRole("group", { name: /^Szerepkörök/ })
      ).toHaveAccessibleDescription(`${help.roles} ${text}`)
    })
    expect(checkbox(hu.enums.role.writer)).toBeInvalid()
    expect(checkbox(hu.enums.permission["edit posts"])).toBeValid()
  })

  it("locks what the editor may no longer give after a refusal", async () => {
    const { queryClient, session } = mount(
      "/admin/users/7",
      refusal(403, "user.admin_role", "roles"),
      ADMIN
    )
    const { role, permission } = hu.enums
    await nameInput()
    await accessChecksAnswered(queryClient)
    expect(await unlocked()).toHaveLength(20)
    await userEvent.click(checkbox(role.admin))
    // Another admin takes the editor's role away before the save.
    session.me = ME
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(async () => {
      expect(await unlocked()).toEqual([role.writer, permission["edit users"]])
    })
    expect(checkbox(role.admin)).not.toBeChecked()
  })

  it("keeps a loaded revision's roles when the record is read again", async () => {
    const { queryClient, saves, session } = mount(
      "/admin/users/7",
      undefined,
      ADMIN
    )
    const { role } = hu.enums
    // The same roles: the server answers an account's in the order of ADR
    // 0007 §2, and a revision's in the alphabet's.
    session.anna = { ...ANNA, roles: ["writer", "admin"] }
    session.firstRoles = ["admin", "writer"]
    await nameInput()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Régi Név")
    })
    await accessChecksAnswered(queryClient)
    // Another admin takes a role away and gives a permission.
    session.anna = { ...ANNA, extra_permissions: ["view logs"] }
    await act(() => queryClient.invalidateQueries())
    await accessChecksAnswered(queryClient)
    expect(checkbox(role.writer)).toBeChecked()
    expect(checkbox(role.admin)).toBeChecked()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    const body = saves[0]?.[1] as { readonly roles: readonly Role[] }
    expect(body).toMatchObject({ extra_permissions: [], revert_of: 1 })
    expect(new Set(body.roles)).toEqual(new Set(["writer", "admin"]))
  })

  it("keeps what the editor may not take away when a revision without it is loaded", async () => {
    const { saves, session } = mount("/admin/users/7")
    session.anna = {
      ...ANNA,
      roles: ["writer", "admin"],
      extra_permissions: ["view logs"],
    }
    await nameInput()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Régi Név")
    })
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toMatchObject([
        [
          "PUT /users/7",
          // An admin's roles are locked, not their extra permissions.
          { roles: ["writer", "admin"], extra_permissions: [], revert_of: 1 },
        ],
      ])
    })
  })

  it("compares revisions with the Hungarian names of roles and permissions, and reverts the four fields", async () => {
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
          {
            name: "Régi Név",
            email: "regi@example.test",
            roles: [],
            extra_permissions: [],
            revert_of: 1,
            version: ANNA.version,
          },
        ],
      ])
    })
  })
})

describe("editing one's own account", () => {
  it("shows the address read only, with the way to „Fiókom”, locks the checklists, and saves the name", async () => {
    // The admin role is no exception (ADR 0007 §6).
    const { queryClient, saves } = mount("/admin/users/8", undefined, ADMIN)
    const name = await nameInput()
    await accessChecksAnswered(queryClient)
    expect(await unlocked()).toEqual([])
    expect(checkbox(hu.enums.role.writer)).toBeChecked()
    expect(screen.getAllByText(help.own_grants)).toHaveLength(2)
    expect(emailInput()).toHaveValue(OWN.email)
    expect(emailInput()).toHaveAttribute("readonly")
    expect(emailInput()).toHaveAccessibleDescription(help.own_email)
    // Nobody deletes their own account (ADR 0007 §6).
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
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
        [
          "PUT /users/8",
          {
            name: "Új Név",
            email: OWN.email,
            roles: ["writer"],
            extra_permissions: [],
            version: OWN.version,
          },
        ],
      ])
    })
  })

  it("keeps the address and the roles when a revision with others is loaded", async () => {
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
        [
          "PUT /users/8",
          {
            name: "Régi Név",
            email: OWN.email,
            roles: ["writer"],
            extra_permissions: [],
            revert_of: 1,
            version: OWN.version,
          },
        ],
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
      })
      expect(saves).toHaveLength(1)
    }
  )

  it.each([save_and_back, save_and_edit])(
    "shows one's new name after „%s” when the page's own read is answered last",
    async (button) => {
      const { router, saves, session } = mount("/admin/users")
      await waitFor(() => {
        expect(userMenu()).toHaveTextContent("PK")
      })
      const opening = held<void>()
      session.meReleased = opening.promise
      await act(() => router.navigate("/admin/users/8"))
      const name = await nameInput()
      await userEvent.clear(name)
      await userEvent.type(name, "Új Név")
      session.me = { ...ME, name: "Új Név" }
      session.meReleased = Promise.resolve()
      await click(button)
      await waitFor(() => {
        expect(saves).toHaveLength(1)
      })
      await settled()
      opening.letGo()
      await settled()
      await waitFor(() => {
        expect(userMenu()).toHaveTextContent("ÚN")
      })
    }
  )

  it("shows the name of the last of two saves when the read after the first is answered last", async () => {
    const { saves, session } = mount("/admin/users/8")
    const name = await nameInput()
    const saveAs = async (value: string) => {
      const count = saves.length
      await userEvent.clear(name)
      await userEvent.type(name, value)
      session.me = { ...ME, name: value }
      await click(save_and_edit)
      await waitFor(() => {
        expect(saves).toHaveLength(count + 1)
      })
      await settled()
    }
    const afterFirst = held<void>()
    session.meReleased = afterFirst.promise
    await saveAs("Egy Név")
    session.meReleased = Promise.resolve()
    await saveAs("Két Név")
    afterFirst.letGo()
    await settled()
    await waitFor(() => {
      expect(userMenu()).toHaveTextContent("KN")
    })
  })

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

describe("an account saved elsewhere meanwhile (ADR 0064)", () => {
  it("refuses the save, and loads the account as it is now in the place of what was typed", async () => {
    const { saves, session } = mount(
      "/admin/users/7",
      refusal(409, "record_changed")
    )
    await userEvent.type(await nameInput(), " Mária")
    // Another editor's save, which the form has not read.
    const newer = "2026-11-30T08:00:00.000002Z"
    session.anna = { ...ANNA, name: "Más Anna", version: newer }
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(await nameInput()).toHaveValue(`${ANNA.name} Mária`)

    await userEvent.click(
      within(notice).getByRole("button", { name: hu.app.form.stale_save.load })
    )
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Más Anna")
    })
    expect(screen.queryByTestId("stale-save")).toBeNull()
    await userEvent.type(await nameInput(), "!")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[0]).toEqual([
      "PUT /users/7",
      expect.objectContaining({
        name: `${ANNA.name} Mária`,
        version: ANNA.version,
      }),
    ])
    // Based on the version that was loaded, without an overwrite.
    expect(saves[1]).toEqual([
      "PUT /users/7",
      {
        name: "Más Anna!",
        email: ANNA.email,
        roles: ["writer"],
        extra_permissions: [],
        version: newer,
      },
    ])
  })
})
