/**
 * „Deaktiválás” and „Aktiválás” of the accounts (parity NEW-10; ADR 0006 §7,
 * ADR 0007 §6, §7), mounted as `main.tsx` mounts the admin, over one `fetch`
 * stub that plays `/api/admin/auth/me` and the accounts, and keeps their state:
 * the button of a row and of the account's page, the one for the selected rows,
 * the notices, and whose accounts have none.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { MeResponse } from "@/bindings/MeResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { overtakenRead } from "@/test/overtaken-read"

const DEACTIVATE = "Deaktiválás"
const ACTIVATE = "Aktiválás"

/** An invented account with `edit users` alone. */
const EDITOR: MeResponse = {
  pid: "5d1f0c33-8a64-4b7e-9d20-6c1e2f3a4b5c",
  name: "Próba Kezelő",
  email: "kezelo@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit users"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { users: ["list", "show", "create", "edit", "history"] },
}

/** The same account with the `admin` role. */
const ADMIN: MeResponse = { ...EDITOR, roles: ["admin"], is_admin: true }

/**
 * An invented account.
 *
 * @param id - its id.
 * @param name - its name.
 * @param changes - what differs from an active account without a role.
 * @returns the account, as the server sends it.
 */
function account(
  id: number,
  name: string,
  changes: Partial<UserResponse> = {}
): UserResponse {
  return {
    id,
    version: "2026-11-30T08:00:00.000001Z",
    name,
    email: `${id}@example.test`,
    roles: [],
    extra_permissions: [],
    active: true,
    totp_enabled: false,
    last_login_at: null,
    deleted_at: null,
    ...changes,
  }
}

const ANNA = account(1, "Próba Anna", { roles: ["writer"] })
const BELA = account(2, "Próba Béla", { active: false })
const CSABA = account(3, "Próba Csaba")
const DORA = account(4, "Próba Dóra", { roles: ["admin"] })
const OWN = account(5, "Próba Kezelő", { email: EDITOR.email })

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
 * The server's envelope of a refusal.
 *
 * @param error - the code.
 * @returns the envelope.
 */
const envelope = (error: ErrorCode) => ({
  error,
  description: "English text",
  field: null,
  params: {},
})

/**
 * Mounts the admin at `entry`.
 *
 * @param entry - the initial path.
 * @param users - the stored accounts.
 * @param me - the signed-in account, as `/auth/me` first answers it.
 * Like backend3, it refuses a single step whose version is not the stored one
 * (`409 record_changed`, ADR 0064), and every stored step makes a new version.
 *
 * @returns the memory router, the query client, the steps that were sent, each
 *   with its ids, the body of each single step, the stored accounts, which a
 *   test may change as another editor would, and, for the test to fill: the refusals by account id, the
 *   answers held back by method and path (a step's after the stored state has
 *   changed), and the session, whose `me` the next `/auth/me` answers.
 */
function mountAdmin(entry: string, users: UserResponse[], me = EDITOR) {
  const stored = new Map(users.map((user) => [user.id, user]))
  const steps: string[] = []
  const bodies: unknown[] = []
  let versions = 1
  const refusals = new Map<number, ErrorCode>()
  const held = new Map<string, Promise<void>>()
  const session = { me }
  const setActive = (id: number, active: boolean) => {
    const refusal = refusals.get(id)
    const user = stored.get(id)
    if (refusal === undefined && user !== undefined) {
      versions += 1
      stored.set(id, {
        ...user,
        active,
        version: `2026-11-30T08:00:00.${String(versions).padStart(6, "0")}Z`,
      })
    }
    return refusal === undefined ? null : envelope(refusal)
  }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace("/api/admin", "")
    const method = init?.method ?? "GET"
    if (path === "/auth/me") {
      return json(200, session.me)
    }
    if (path === "/users") {
      return json(200, { data: [...stored.values()], total: stored.size })
    }
    if (path === "/users/bulk-deactivate") {
      const { ids } = JSON.parse(String(init?.body)) as { ids: number[] }
      steps.push(`bulk-deactivate ${ids.join(" ")}`)
      const results = ids.map((id) => ({
        resource: "users",
        id,
        refusal: setActive(id, false),
      }))
      return json(200, { results })
    }
    // The account's page reads its sign-in lock too (`SignInLock.tsx`); it
    // is no step.
    if (method === "GET" && path.endsWith("/sign-in-lock")) {
      return json(200, { locked_until: null })
    }
    const [, , id, step] = path.split("/")
    if (step !== undefined) {
      steps.push(`${method} ${step} ${id}`)
      const body = JSON.parse(String(init?.body)) as { version?: string }
      bodies.push(body)
      if (body.version !== stored.get(Number(id))?.version) {
        return json(409, envelope("record_changed"))
      }
      const refusal = setActive(Number(id), step === "activate")
      await held.get(`${method} ${path}`)
      if (refusal !== null) {
        return json(403, refusal)
      }
    } else {
      await held.get(`${method} ${path}`)
    }
    return json(200, stored.get(Number(id)))
  })
  const queryClient = createAdminQueryClient()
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
  return { router, queryClient, steps, bodies, stored, refusals, held, session }
}

/**
 * An answer that waits until the test lets it go.
 *
 * @returns the promise to hold an answer on, and the function that ends it.
 */
function gate(): { held: Promise<void>; release: () => void } {
  let release: () => void = () => undefined
  const held = new Promise<void>((resolve) => {
    release = resolve
  })
  return { held, release }
}

/**
 * An account's row of the list.
 *
 * @param user - the account.
 * @returns the row's queries, once it is shown.
 */
async function rowOf({ name }: UserResponse) {
  const link = await screen.findByRole("link", { name })
  return within(link.closest("tr") as HTMLElement)
}

/**
 * Selects rows.
 *
 * @param users - the accounts.
 */
async function select(...users: UserResponse[]) {
  for (const user of users) {
    const row = await rowOf(user)
    await userEvent.click(
      row.getByRole("checkbox", { name: hu.ra.action.select_row })
    )
  }
}

/**
 * The toolbar of the selected rows.
 *
 * @param count - how many rows it must say are selected.
 * @returns its queries.
 */
async function toolbar(count: number) {
  const text = await screen.findByText(`${count} elem kijelölve`)
  return within(text.closest('[data-slot="card"]') as HTMLElement)
}

/**
 * Answers the open question.
 *
 * @param title - the question.
 * @param answer - the button to click.
 */
async function answer(title: string, answer: string) {
  const dialog = within(await screen.findByRole("dialog"))
  expect(dialog.getByRole("heading", { name: title })).toBeInTheDocument()
  await userEvent.click(dialog.getByRole("button", { name: answer }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
}

beforeEach(() => {
  // Both outlive a test: ra-core's store and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

describe("the button of one account", () => {
  it("deactivates a row's account after a question, and stays in the list", async () => {
    const { router, steps } = mountAdmin("/admin/users", [ANNA])
    const question = "Deaktiválod ezt a fiókot: „Próba Anna”?"
    const ask = async () => {
      const row = await rowOf(ANNA)
      await userEvent.click(
        await row.findByRole("button", { name: DEACTIVATE })
      )
    }
    await ask()
    await answer(question, hu.ra.action.cancel)
    expect(steps).toEqual([])

    await ask()
    await answer(question, DEACTIVATE)
    expect(
      await screen.findByText("Deaktiválva: „Próba Anna”.")
    ).toBeInTheDocument()
    const row = await rowOf(ANNA)
    expect(
      await row.findByRole("button", { name: ACTIVATE })
    ).toBeInTheDocument()
    expect(row.getByText(hu.enums.user_status.inactive)).toBeInTheDocument()
    expect(steps).toEqual(["POST deactivate 1"])
    expect(router.state.location.pathname).toBe("/admin/users")
  })

  it("names the step that was asked for, also when the list shows the new state first", async () => {
    // The list is read again while the answer is on its way, and the server
    // has made the change already, as after another editor's.
    const { held, queryClient, steps } = mountAdmin("/admin/users", [ANNA])
    const { held: answered, release } = gate()
    held.set("POST /users/1/deactivate", answered)
    await userEvent.click(
      await (await rowOf(ANNA)).findByRole("button", { name: DEACTIVATE })
    )
    const dialog = within(await screen.findByRole("dialog"))
    await userEvent.click(dialog.getByRole("button", { name: DEACTIVATE }))
    await waitFor(() => expect(steps).toEqual(["POST deactivate 1"]))
    await queryClient.invalidateQueries({ queryKey: ["users", "getList"] })
    await (await rowOf(ANNA)).findByRole("button", { name: ACTIVATE })
    release()
    expect(
      await screen.findByText("Deaktiválva: „Próba Anna”.")
    ).toBeInTheDocument()
    expect(screen.queryByText("Aktiválva: „Próba Anna”.")).toBeNull()
  })

  it("opens the account's page in its new state after a step in the list", async () => {
    const { held, router } = mountAdmin("/admin/users", [ANNA])
    await userEvent.click(
      await (await rowOf(ANNA)).findByRole("button", { name: DEACTIVATE })
    )
    await answer("Deaktiválod ezt a fiókot: „Próba Anna”?", DEACTIVATE)
    await (await rowOf(ANNA)).findByRole("button", { name: ACTIVATE })
    // The page's own read waits, so the page first shows the cached copy.
    const { held: read, release } = gate()
    held.set("GET /users/1", read)
    await userEvent.click(screen.getByRole("link", { name: ANNA.name }))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/users/1/show")
      expect(
        screen.queryByRole("checkbox", { name: hu.ra.action.select_row })
      ).toBeNull()
    })
    expect(
      await screen.findByRole("button", { name: ACTIVATE })
    ).toBeInTheDocument()
    expect(screen.getByText(hu.enums.user_status.inactive)).toBeInTheDocument()
    expect(screen.queryByText(hu.enums.user_status.active)).toBeNull()
    release()
  })

  it("reads what is on its way again after a step", async () => {
    const { queryClient } = mountAdmin("/admin/users/2/show", [BELA])
    const activate = await screen.findByRole("button", { name: ACTIVATE })
    const pages = [
      overtakenRead(queryClient, ["users", "getList", { filter: {} }]),
      overtakenRead(queryClient, ["users", "getOne", { id: "2", meta: {} }]),
      overtakenRead(queryClient, ["trash", "getList", { filter: {} }]),
    ]
    await userEvent.click(activate)
    await screen.findByText("Aktiválva: „Próba Béla”.")
    for (const page of pages) {
      await page.expectNewAnswer()
    }
  })

  it("activates an account from its page without a question", async () => {
    const { steps } = mountAdmin("/admin/users/2/show", [BELA])
    await userEvent.click(await screen.findByRole("button", { name: ACTIVATE }))
    expect(
      await screen.findByText("Aktiválva: „Próba Béla”.")
    ).toBeInTheDocument()
    expect(
      await screen.findByRole("button", { name: DEACTIVATE })
    ).toBeInTheDocument()
    expect(screen.getByText(hu.enums.user_status.active)).toBeInTheDocument()
    expect(steps).toEqual(["POST activate 2"])
  })

  it("says why the server refused", async () => {
    // ra-core logs a rejected data-provider call.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { refusals } = mountAdmin("/admin/users/4/show", [DORA], ADMIN)
    refusals.set(DORA.id, "user.last_admin")
    await userEvent.click(
      await screen.findByRole("button", { name: DEACTIVATE })
    )
    await answer("Deaktiválod ezt a fiókot: „Próba Dóra”?", DEACTIVATE)
    expect(
      await screen.findByText(hu.errors["user.last_admin"])
    ).toBeInTheDocument()
    expect(screen.getByText(hu.enums.user_status.active)).toBeInTheDocument()
  })

  it("is refused over a newer version of the account, which the page then shows, and the next click is based on it", async () => {
    // ra-core logs a rejected data-provider call.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { stored, steps, bodies } = mountAdmin("/admin/users/2/show", [BELA])
    const activate = await screen.findByRole("button", { name: ACTIVATE })
    // Another editor renamed the account since the page read it.
    const newer = "2026-11-30T08:00:00.000099Z"
    stored.set(BELA.id, { ...BELA, name: "Próba Bella", version: newer })
    await userEvent.click(activate)
    expect(
      await screen.findByText(hu.errors.record_changed)
    ).toBeInTheDocument()
    expect((await screen.findAllByText("Próba Bella")).length).toBeGreaterThan(
      0
    )
    expect(screen.getByText(hu.enums.user_status.inactive)).toBeInTheDocument()

    await userEvent.click(screen.getByRole("button", { name: ACTIVATE }))
    expect(
      await screen.findByText("Aktiválva: „Próba Bella”.")
    ).toBeInTheDocument()
    expect(steps).toEqual(["POST activate 2", "POST activate 2"])
    expect(bodies).toEqual([{ version: BELA.version }, { version: newer }])
  })

  it.each([
    ["an editor", EDITOR, [ANNA.name]],
    ["an admin", ADMIN, [ANNA.name, DORA.name]],
  ])(
    "is not on one's own account, and on an admin's for an admin only: %s",
    async (_case, me, expected) => {
      const users = [ANNA, DORA, OWN]
      const { queryClient } = mountAdmin("/admin/users", users, me)
      await rowOf(ANNA)
      await screen.findAllByRole("button", { name: DEACTIVATE })
      await accessChecksAnswered(queryClient)
      const names: string[] = []
      for (const user of users) {
        const row = await rowOf(user)
        if (row.queryByRole("button", { name: DEACTIVATE }) !== null) {
          names.push(user.name)
        }
      }
      expect(names).toEqual(expected)
    }
  )

  it("is not on an account in the trash", async () => {
    const trashed = { ...ANNA, deleted_at: "2026-11-15T08:00:00Z" }
    const { queryClient } = mountAdmin("/admin/users/1/show", [trashed])
    await screen.findByText(hu.enums.user_status.trashed)
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: DEACTIVATE })).toBeNull()
  })
})

describe("„Deaktiválás” of the selected rows", () => {
  it("deactivates the active ones with one request, and empties the selection", async () => {
    const { steps } = mountAdmin("/admin/users", [ANNA, BELA, CSABA])
    await select(CSABA, BELA, ANNA)
    const bar = await toolbar(3)
    await userEvent.click(await bar.findByRole("button", { name: DEACTIVATE }))
    await answer("Deaktiválod a kijelölt aktív fiókokat (2)?", DEACTIVATE)
    expect(await screen.findByText("2 fiók deaktiválva.")).toBeInTheDocument()
    await waitFor(() => {
      expect(screen.getAllByRole("button", { name: ACTIVATE })).toHaveLength(3)
    })
    expect(screen.queryByText(/ elem kijelölve$/)).toBeNull()
    expect(steps).toEqual(["bulk-deactivate 1 3"])
  })

  it("names the refused accounts, and then asks about those alone", async () => {
    const { refusals, steps } = mountAdmin("/admin/users", [ANNA, CSABA])
    refusals.set(CSABA.id, "user.admin_account")
    await select(ANNA, CSABA)
    const bar = await toolbar(2)
    await userEvent.click(await bar.findByRole("button", { name: DEACTIVATE }))
    await answer("Deaktiválod a kijelölt aktív fiókokat (2)?", DEACTIVATE)
    expect(
      await screen.findByText("Deaktiválva: „Próba Anna”.")
    ).toBeInTheDocument()
    expect(
      await screen.findByText(
        `Felhasználó: Próba Csaba – ${hu.errors["user.admin_account"]}`
      )
    ).toBeInTheDocument()
    const row = await rowOf(ANNA)
    await row.findByRole("button", { name: ACTIVATE })
    await userEvent.click(
      await (await toolbar(2)).findByRole("button", { name: DEACTIVATE })
    )
    await answer(
      "Deaktiválod ezt a fiókot: „Próba Csaba”?",
      hu.ra.action.cancel
    )
    expect(steps).toEqual(["bulk-deactivate 1 3"])
  })

  it("reads the access again after an account was refused as an admin's", async () => {
    // Another session took the admin role away; `edit users` stays as an
    // extra grant.
    const { refusals, session } = mountAdmin(
      "/admin/users",
      [ANNA, DORA],
      ADMIN
    )
    await select(ANNA, DORA)
    await userEvent.click(
      await (await toolbar(2)).findByRole("button", { name: DEACTIVATE })
    )
    session.me = EDITOR
    refusals.set(DORA.id, "user.admin_account")
    await answer("Deaktiválod a kijelölt aktív fiókokat (2)?", DEACTIVATE)
    expect(
      await screen.findByText(
        `Felhasználó: Próba Dóra – ${hu.errors["user.admin_account"]}`
      )
    ).toBeInTheDocument()
    // Neither Dóra's row nor the selection, which still holds her, offers it.
    await waitFor(() => {
      expect(screen.queryAllByRole("button", { name: DEACTIVATE })).toEqual([])
    })
    await (await rowOf(ANNA)).findByRole("button", { name: ACTIVATE })
  })

  it("is offered only when every active one may be deactivated", async () => {
    const users = [ANNA, BELA, DORA, OWN]
    const { queryClient } = mountAdmin("/admin/users", users)
    const offered = async (count: number) => {
      const bar = await toolbar(count)
      await accessChecksAnswered(queryClient)
      return bar.queryByRole("button", { name: DEACTIVATE }) !== null
    }
    await select(BELA)
    expect(await offered(1)).toBe(false)
    await select(ANNA)
    await (await toolbar(2)).findByRole("button", { name: DEACTIVATE })
    for (const refused of [DORA, OWN]) {
      await select(refused)
      expect(await offered(3), refused.name).toBe(false)
      // A second click takes the row out of the selection.
      await select(refused)
    }
  })
})
