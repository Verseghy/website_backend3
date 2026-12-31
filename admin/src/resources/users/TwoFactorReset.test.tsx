/**
 * Two-factor sign-in on an account's page (ADR 0006 §6, ADR 0007 §6, §7) in
 * the whole admin over one `fetch` stub: whether it is on, whom
 * „Kétlépcsős azonosítás alaphelyzetbe állítása” is offered for, the question
 * before the reset, and the refusals. What the reset does is the server's
 * (`tests/requests/admin_totp_reset.rs`, and `e2e/totp-reset.spec.ts` against
 * backend3).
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
import { refusal } from "@/test/labels-admin"
import { overtakenRead } from "@/test/overtaken-read"

/** An invented account manager, with `edit users` alone. */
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
  access: { users: ["list", "show", "create", "edit", "history"] },
}

/**
 * Another person's account with two-factor on, and no permission that the
 * manager lacks: its `edit users` covers it (ADR 0062 §2's comparison).
 */
const ANNA: UserResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Anna",
  email: "anna@example.test",
  roles: [],
  extra_permissions: ["edit users"],
  active: true,
  totp_enabled: true,
  last_login_at: null,
  deleted_at: null,
}

const { two_factor } = hu.resources.users

/** The question of the reset of {@link ANNA}'s. */
const QUESTION = two_factor.question.replace("%{name}", ANNA.name)

/** What a test changes of the stub's answers. */
interface Stub {
  /** The account of the page; {@link ANNA} by default. */
  readonly user?: UserResponse
  /** The signed-in account; {@link ME} by default. */
  readonly me?: MeResponse
  /** The answer to a reset; the account with two-factor off by default. */
  readonly answer?: () => Response | Promise<Response>
  /**
   * The account as a read after the first write finds it; with two-factor
   * off by default, as the reset leaves it.
   */
  readonly later?: UserResponse
}

/**
 * Mounts the admin at `entry`, signed in, over a stub.
 *
 * @param entry - the initial path.
 * @param stub - see {@link Stub}.
 * @returns the query client, and the writes with their bodies, and the
 *   readings of the account and of its activity received so far.
 */
function mount(
  entry: string,
  {
    user = ANNA,
    me = ME,
    answer = () => Response.json({ ...user, totp_enabled: false }),
    later = { ...user, totp_enabled: false },
  }: Stub = {}
) {
  const requests = {
    writes: [] as string[],
    bodies: [] as (string | undefined)[],
    account: 0,
    activity: 0,
  }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      requests.writes.push(`${method} ${path}`)
      requests.bodies.push(init?.body?.toString())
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
  const queryClient = createAdminQueryClient()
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

/** The button that asks the question. */
const button = () => screen.findByRole("button", { name: two_factor.reset })

/**
 * Asks the question and answers it.
 *
 * @param choice - the button to click: the reset's own, or „Mégse”.
 */
async function resetWith(choice: string) {
  await userEvent.click(await button())
  const dialog = within(await screen.findByRole("dialog"))
  expect(dialog.getByRole("heading", { name: QUESTION })).toBeInTheDocument()
  expect(dialog.getByText(two_factor.consequence)).toBeInTheDocument()
  await userEvent.click(dialog.getByRole("button", { name: choice }))
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters, and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

describe("the account's page", () => {
  it.each([
    [true, two_factor.on],
    [false, two_factor.off],
  ])("says whether two-factor sign-in is on (%s)", async (on, text) => {
    mount("/admin/users/7/show", { user: { ...ANNA, totp_enabled: on } })
    expect(await screen.findByText(text)).toBeVisible()
    expect(
      screen.getByText(hu.resources.users.fields.totp_enabled)
    ).toBeVisible()
  })
})

describe("the button", () => {
  it("is offered for another account with two-factor on and no permission beyond the manager's", async () => {
    mount("/admin/users/7/show")
    expect(await button()).toBeVisible()
  })

  it("is offered to an admin for an admin", async () => {
    mount("/admin/users/7/show", {
      user: { ...ANNA, roles: ["admin"] },
      me: { ...ME, roles: ["admin"], is_admin: true },
    })
    expect(await button()).toBeVisible()
  })

  it.each([
    ["one's own account", { ...ANNA, email: ME.email }],
    ["an admin, without the admin role", { ...ANNA, roles: ["admin"] }],
    [
      "an account whose role gives a permission that the manager lacks",
      { ...ANNA, roles: ["supervisor"] },
    ],
    [
      "an account with an extra permission that the manager lacks",
      { ...ANNA, extra_permissions: ["edit users", "view logs"] },
    ],
    ["an account with two-factor off", { ...ANNA, totp_enabled: false }],
    [
      "an account in the trash",
      { ...ANNA, deleted_at: "2026-12-01T08:00:00Z" },
    ],
  ] satisfies [string, UserResponse][])(
    "is not offered for %s",
    async (_case, user) => {
      const { queryClient } = mount("/admin/users/7/show", { user })
      expect(await screen.findByText(user.email)).toBeVisible()
      await accessChecksAnswered(queryClient)
      expect(
        screen.queryByRole("button", { name: two_factor.reset })
      ).toBeNull()
    }
  )

  it("is not on the edit page, which a new account leads to", async () => {
    const { queryClient } = mount("/admin/users/7")
    expect(await screen.findByDisplayValue(ANNA.email)).toBeVisible()
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: two_factor.reset })).toBeNull()
  })
})

describe("the reset", () => {
  it("asks first, and a cancelled question resets nothing", async () => {
    const { requests } = mount("/admin/users/7/show")
    await resetWith(hu.ra.action.cancel)
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(requests.writes).toEqual([])
    expect(await button()).toBeVisible()
  })

  it("resets after the question, says so, and shows two-factor off", async () => {
    const { requests } = mount("/admin/users/7/show")
    await resetWith(two_factor.reset)
    expect(
      await screen.findByText(two_factor.done.replace("%{name}", ANNA.name))
    ).toBeVisible()
    expect(requests.writes).toEqual(["POST /users/7/totp-reset"])
    // No body to speak of: no version, no field.
    expect(requests.bodies).toEqual(["{}"])
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    // Read again, the account has two-factor off, so nothing is offered.
    expect(await screen.findByText(two_factor.off)).toBeVisible()
    expect(screen.queryByRole("button", { name: two_factor.reset })).toBeNull()
  })

  it("reads the account and its activity again when they are on their way", async () => {
    const { queryClient } = mount("/admin/users/7/show")
    await button()
    const pages = [
      overtakenRead(queryClient, ["users", "getOne", { id: "7", meta: {} }]),
      overtakenRead(queryClient, ["users", "history", "7", "getActivity"]),
    ]
    await resetWith(two_factor.reset)
    await screen.findByText(two_factor.done.replace("%{name}", ANNA.name))
    for (const page of pages) {
      await page.expectNewAnswer()
    }
  })

  it.each([
    ["user.own_totp_reset", 403],
    ["user.admin_account", 403],
    ["user.more_rights", 403],
    ["totp.not_enabled", 409],
    ["not_found", 404],
  ] as const)("says why on %s", async (code, status) => {
    // ra-core logs a refused call in development.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    mount("/admin/users/7/show", { answer: refusal(status, code) })
    await resetWith(two_factor.reset)
    expect(await screen.findByText(hu.errors[code])).toBeVisible()
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
  })

  it.each([
    ["user.admin_account", 403, { ...ANNA, roles: ["admin"] }],
    ["user.more_rights", 403, { ...ANNA, extra_permissions: ["view logs"] }],
    ["totp.not_enabled", 409, { ...ANNA, totp_enabled: false }],
    ["not_found", 404, { ...ANNA, deleted_at: "2026-12-01T08:00:00Z" }],
  ] satisfies [ErrorCode, number, UserResponse][])(
    "reads the account again on %s, and no longer offers a reset that the server refuses",
    async (code, status, later) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const { requests } = mount("/admin/users/7/show", {
        answer: refusal(status, code),
        later,
      })
      await userEvent.click(await button())
      const reads = requests.account
      const dialog = within(await screen.findByRole("dialog"))
      await userEvent.click(
        dialog.getByRole("button", { name: two_factor.reset })
      )
      expect(await screen.findByText(hu.errors[code])).toBeVisible()
      await waitFor(() => {
        expect(requests.account).toBeGreaterThan(reads)
      })
      await waitFor(() => {
        expect(
          screen.queryByRole("button", { name: two_factor.reset })
        ).toBeNull()
      })
      // Still the account's page, now as it is.
      expect(screen.getByText(ANNA.email)).toBeVisible()
    }
  )

  it.each([
    ["user.own_totp_reset", refusal(403, "user.own_totp_reset")],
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
        later: { ...ANNA, totp_enabled: false },
      })
      await userEvent.click(await button())
      const reads = requests.account
      const dialog = within(await screen.findByRole("dialog"))
      await userEvent.click(
        dialog.getByRole("button", { name: two_factor.reset })
      )
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).toBeNull()
      })
      await waitFor(() => {
        expect(queryClient.isFetching()).toBe(0)
      })
      expect(requests.account).toBe(reads)
      expect(await button()).toBeVisible()
    }
  )

  it("reports nothing as done, and reads nothing again, when the reset ends in a sign-out", async () => {
    // ra-core answers a call that ended in a sign-out with `{ data: {} }`
    // (`useDataProvider`). A `401` whose code is not `unauthorized` is handed
    // back at once, without the in-place sign-in, and `checkError` signs out
    // on it.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const success = vi.spyOn(toast, "success")
    const { requests } = mount("/admin/users/7/show", {
      answer: refusal(401, "invalid_credentials"),
    })
    await userEvent.click(await button())
    const reads = { account: requests.account, activity: requests.activity }
    const dialog = within(await screen.findByRole("dialog"))
    await userEvent.click(
      dialog.getByRole("button", { name: two_factor.reset })
    )
    expect(
      await screen.findByRole("button", { name: hu.auth.sign_in.submit })
    ).toBeVisible()
    expect(requests.writes).toEqual(["POST /users/7/totp-reset"])
    expect(success).not.toHaveBeenCalled()
    expect({
      account: requests.account,
      activity: requests.activity,
    }).toEqual(reads)
  })
})
