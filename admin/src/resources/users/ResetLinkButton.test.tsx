/**
 * „Jelszó-visszaállító link” (ADR 0006 §5, ADR 0007 §6, §7) in the whole admin
 * over one `fetch` stub: whom it is offered for, the question before the issue,
 * the link that is shown once and copied, and the refusals. What the issue does
 * is the server's (`tests/requests/admin_reset_link.rs`, and
 * `e2e/reset-link.spec.ts` against backend3).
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
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { MeResponse } from "@/bindings/MeResponse"
import type { ResetLinkResponse } from "@/bindings/ResetLinkResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { refusal } from "@/test/labels-admin"

/**
 * An invented account with the writer role and `edit users`: it holds every
 * permission of {@link ANNA}, so it may issue her a link (ADR 0062).
 */
const ME: MeResponse = {
  pid: "5d1f0c33-8a64-4b7e-9d20-6c1e2f3a4b5c",
  name: "Próba Kezelő",
  email: "kezelo@example.test",
  scope: "admin",
  roles: ["writer"],
  permissions: [
    "edit posts",
    "edit labels",
    "edit authors",
    "edit users",
    "manage media",
  ],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { users: ["list", "show", "create", "edit", "history"] },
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
  last_login_at: null,
  deleted_at: null,
}

/** What the server answers to an issue. */
const ISSUED: ResetLinkResponse = {
  link: "https://admin.example.test/admin/jelszo-visszaallitas#token=proba",
  expires_at: "2026-12-10T10:00:00Z",
}

const { reset_link } = hu.resources.users

/** What a test changes of the stub's answers. */
interface Stub {
  /** The account of the page; {@link ANNA} by default. */
  readonly user?: UserResponse
  /** The signed-in account; {@link ME} by default. */
  readonly me?: MeResponse
  /** The answer to an issue; {@link ISSUED} by default. */
  readonly answer?: () => Response | Promise<Response>
  /**
   * The account as a read after the first write finds it, changed by another
   * session in the meantime; {@link Stub.user} by default.
   */
  readonly later?: UserResponse
}

/**
 * Mounts the admin at `entry`, signed in, over a stub.
 *
 * @param entry - the initial path.
 * @param stub - see {@link Stub}.
 * @returns the query client, and the writes, the readings of the account and
 *   the readings of its activity received so far.
 */
function mount(
  entry: string,
  {
    user = ANNA,
    me = ME,
    answer = () => Response.json(ISSUED),
    later = user,
  }: Stub = {}
) {
  const requests = { writes: [] as string[], account: 0, activity: 0 }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      requests.writes.push(`${method} ${path}`)
      return answer()
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/users/7":
        requests.account += 1
        return Response.json(requests.writes.length === 0 ? user : later)
      case "/users/7/activity":
        requests.activity += 1
        return Response.json({ data: [], total: 0 })
      case "/users/7/revisions":
        return Response.json({ data: [], total: 0 })
      // The account's page reads its sign-in lock too (`SignInLock.tsx`).
      case "/users/7/sign-in-lock":
        return Response.json({ locked_until: null })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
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
  return { queryClient, requests }
}

/** The button that opens the dialog. */
const button = () => screen.findByRole("button", { name: reset_link.title })

/**
 * Opens the dialog.
 *
 * @returns the queries inside it.
 */
async function openDialog() {
  await userEvent.click(await button())
  return within(await screen.findByRole("dialog", { name: reset_link.title }))
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters, and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

describe("the button", () => {
  it.each(["/admin/users/7/show", "/admin/users/7"])(
    "is offered at %s",
    async (entry) => {
      mount(entry)
      expect(await button()).toBeVisible()
    }
  )

  it("is offered to an admin for an admin", async () => {
    mount("/admin/users/7/show", {
      user: { ...ANNA, roles: ["admin"] },
      me: { ...ME, roles: ["admin"], is_admin: true },
    })
    expect(await button()).toBeVisible()
  })

  it("is offered for an account whose role's permissions one holds as extra permissions", async () => {
    mount("/admin/users/7/show", {
      me: { ...ME, roles: [] },
    })
    expect(await button()).toBeVisible()
  })

  it("is offered to an admin for an account with any permission", async () => {
    mount("/admin/users/7/show", {
      user: {
        ...ANNA,
        roles: ["supervisor"],
        extra_permissions: ["view logs"],
      },
      me: { ...ME, roles: ["admin"], is_admin: true },
    })
    expect(await button()).toBeVisible()
  })

  it.each([
    ["one's own account", { ...ANNA, email: ME.email }],
    ["an admin, without the admin role", { ...ANNA, roles: ["admin"] }],
    [
      "an account with a role that gives a permission one lacks",
      { ...ANNA, roles: ["supervisor"] },
    ],
    [
      "an account with an extra permission one lacks",
      { ...ANNA, extra_permissions: ["view logs"] },
    ],
    ["an account in the trash", { ...ANNA, deleted_at: ISSUED.expires_at }],
  ] satisfies [string, UserResponse][])(
    "is not offered for %s",
    async (_case, user) => {
      const { queryClient } = mount("/admin/users/7/show", { user })
      expect(await screen.findByText(user.email)).toBeVisible()
      await accessChecksAnswered(queryClient)
      expect(
        screen.queryByRole("button", { name: reset_link.title })
      ).toBeNull()
    }
  )
})

describe("the dialog", () => {
  it("asks first, and a cancelled question issues nothing", async () => {
    const { requests } = mount("/admin/users/7/show")
    const dialog = await openDialog()
    expect(
      dialog.getByText(reset_link.ask.replace("%{name}", ANNA.name))
    ).toBeVisible()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.cancel })
    )
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(requests.writes).toEqual([])
  })

  it("shows the link once, copies it, and forgets it when it closes", async () => {
    const user = userEvent.setup()
    const { queryClient, requests } = mount("/admin/users/7")
    await user.click(
      await screen.findByRole("button", { name: hu.history.title })
    )
    await waitFor(() => {
      expect(requests.activity).toBe(1)
    })
    const dialog = await openDialog()
    await user.click(dialog.getByRole("button", { name: reset_link.issue }))

    const field = await dialog.findByRole("textbox", { name: reset_link.link })
    expect(field).toHaveValue(ISSUED.link)
    expect(field).toHaveAttribute("readonly")
    expect(
      dialog.getByText("Eddig használható: 2026. 12. 10. 11:00")
    ).toBeVisible()
    expect(requests.writes).toEqual(["POST /users/7/reset-link"])
    // The entry of the issue is in the history panel below.
    await waitFor(() => {
      expect(requests.activity).toBe(2)
    })

    await user.click(dialog.getByRole("button", { name: reset_link.copy }))
    expect(await dialog.findByText(reset_link.copied)).toBeVisible()
    expect(await navigator.clipboard.readText()).toBe(ISSUED.link)

    const [close] = dialog.getAllByRole("button", { name: hu.ra.action.close })
    await user.click(close)
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    const cached = [
      ...queryClient.getMutationCache().getAll(),
      ...queryClient.getQueryCache().getAll(),
    ].map(({ state }) => JSON.stringify(state.data))
    expect(cached.join()).not.toContain("#token=")
    // Opened again, it asks again.
    const again = await openDialog()
    expect(again.getByRole("button", { name: reset_link.issue })).toBeEnabled()
    expect(again.queryByRole("textbox")).toBeNull()
  })

  it("says so when the link cannot be copied", async () => {
    const user = userEvent.setup()
    mount("/admin/users/7/show")
    const dialog = await openDialog()
    await user.click(dialog.getByRole("button", { name: reset_link.issue }))
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error())
    await user.click(
      await dialog.findByRole("button", { name: reset_link.copy })
    )
    expect(await dialog.findByText(reset_link.copy_failed)).toBeVisible()
    expect(dialog.getByRole("textbox")).toHaveValue(ISSUED.link)
  })

  it("stays open while the link is on its way", async () => {
    let send: (response: Response) => void = () => undefined
    const answer = new Promise<Response>((resolve) => {
      send = resolve
    })
    const { requests } = mount("/admin/users/7/show", { answer: () => answer })
    const dialog = await openDialog()
    await userEvent.click(
      dialog.getByRole("button", { name: reset_link.issue })
    )
    await userEvent.keyboard("{Escape}")
    expect(
      dialog.getByRole("button", { name: reset_link.issue })
    ).toBeDisabled()
    send(Response.json(ISSUED))
    expect(await dialog.findByRole("textbox")).toHaveValue(ISSUED.link)
    expect(requests.writes).toHaveLength(1)
  })

  it.each([
    ["user.admin_account", 403],
    ["user.own_credential", 403],
    ["user.more_rights", 403],
    ["not_found", 404],
  ] as const)("closes and says why on %s", async (code, status) => {
    // ra-core logs a refused call in development.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    mount("/admin/users/7/show", { answer: refusal(status, code) })
    const dialog = await openDialog()
    await userEvent.click(
      dialog.getByRole("button", { name: reset_link.issue })
    )
    expect(await screen.findByText(hu.errors[code])).toBeVisible()
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
  })

  it.each([
    ["user.more_rights", 403, { ...ANNA, extra_permissions: ["view logs"] }],
    ["user.admin_account", 403, { ...ANNA, roles: ["admin"] }],
    ["not_found", 404, { ...ANNA, deleted_at: ISSUED.expires_at }],
  ] satisfies [ErrorCode, number, UserResponse][])(
    "reads the account again on %s, and no longer offers a link that the server refuses",
    async (code, status, later) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const { requests } = mount("/admin/users/7/show", {
        answer: refusal(status, code),
        later,
      })
      const dialog = await openDialog()
      const reads = requests.account
      await userEvent.click(
        dialog.getByRole("button", { name: reset_link.issue })
      )
      expect(await screen.findByText(hu.errors[code])).toBeVisible()
      await waitFor(() => {
        expect(requests.account).toBeGreaterThan(reads)
      })
      await waitFor(() => {
        expect(
          screen.queryByRole("button", { name: reset_link.title })
        ).toBeNull()
      })
      // Still the account's page, now as it is.
      expect(screen.getByText(ANNA.email)).toBeVisible()
    }
  )

  it.each([
    ["user.own_credential", refusal(403, "user.own_credential")],
    [
      "a network failure",
      () => {
        throw new TypeError("Failed to fetch")
      },
    ],
  ] satisfies [string, () => Response][])(
    "keeps the account as it was read after %s",
    async (_case, answer) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const { queryClient, requests } = mount("/admin/users/7/show", {
        answer,
        // What a read would find: the test fails if the page reads it.
        later: { ...ANNA, extra_permissions: ["view logs"] },
      })
      const dialog = await openDialog()
      const reads = requests.account
      await userEvent.click(
        dialog.getByRole("button", { name: reset_link.issue })
      )
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).toBeNull()
      })
      // A read again would have begun when the refusal arrived, before the
      // dialog closed, and counts as fetching until its answer is there.
      await waitFor(() => {
        expect(queryClient.isFetching()).toBe(0)
      })
      expect(requests.account).toBe(reads)
      expect(await button()).toBeVisible()
    }
  )
})
