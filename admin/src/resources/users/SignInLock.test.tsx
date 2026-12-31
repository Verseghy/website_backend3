/**
 * „Bejelentkezési zárolás” and „Zárolás feloldása” (parity AUTH-03; ADR 0006
 * §5, ADR 0007 §6, §7, ADR 0023 §3) on an account's page, in the whole admin
 * over one `fetch` stub: the lock's end in Budapest time and what the unlock
 * leaves, whom the button is offered to (never for one's own account, an
 * admin's only to an admin, and only for an account with no more rights,
 * ADR 0071), the unlock, the refusals, and the read again while a lock runs
 * and after a temporary password issued on the page, which ends it (ADR 0070
 * §3).
 * What the unlock does is the server's
 * (`tests/requests/admin_users_unlock.rs`, and `e2e/sign-in-lock.spec.ts`
 * against backend3).
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { MeResponse } from "@/bindings/MeResponse"
import type { SignInLockResponse } from "@/bindings/SignInLockResponse"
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
import { held, settled } from "@/test/saved-form"

import { LOCK_REFRESH_MS, signInLockKey } from "./SignInLock"

/**
 * An invented account manager without the admin role, who holds a writer's
 * permissions as extra permissions too, so a writer's lock is theirs to clear
 * (ADR 0071 §2). Only the users are in the access map the stub sends.
 */
const ME: MeResponse = {
  pid: "5d1f0c33-8a64-4b7e-9d20-6c1e2f3a4b5c",
  name: "Próba Kezelő",
  email: "kezelo@example.test",
  scope: "admin",
  roles: [],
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

/** The same account manager with the admin role. */
const ADMIN: MeResponse = { ...ME, roles: ["admin"], is_admin: true }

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

/** When the lock below ends: 09:01 in Budapest. */
const END = "2026-12-10T08:01:00Z"

/** A lock that runs. */
const LOCKED: SignInLockResponse = { locked_until: END }

/** No lock. */
const UNLOCKED: SignInLockResponse = { locked_until: null }

const { sign_in_lock } = hu.resources.users

/** What the page shows of {@link LOCKED}, in Budapest time. */
const LOCKED_TEXT = "Zárolva eddig: 2026. 12. 10. 09:01"

/** What a test changes of the stub's answers. */
interface Stub {
  /** The account of the page; {@link ANNA} by default. */
  readonly user?: UserResponse
  /** The signed-in account; {@link ME} by default. */
  readonly me?: MeResponse
  /** The answers to the reads of the lock, in turn; the last one repeats. */
  readonly locks?: readonly (() => Response | Promise<Response>)[]
  /** The answer to the unlock; {@link UNLOCKED} by default. */
  readonly answer?: () => Response
  /**
   * The account as a read after the unlock finds it, changed by another
   * session in the meantime; {@link Stub.user} by default.
   */
  readonly later?: UserResponse
}

/**
 * Mounts the admin at `entry`, signed in, over a stub.
 *
 * @param entry - the initial path.
 * @param stub - see {@link Stub}.
 * @returns the query client, and the writes with their bodies, the readings
 *   of the account and the readings of its lock received so far.
 */
function mount(
  entry: string,
  {
    user = ANNA,
    me = ME,
    locks = [() => Response.json(LOCKED)],
    answer = () => Response.json(UNLOCKED),
    later = user,
  }: Stub = {}
) {
  const requests = {
    writes: [] as string[],
    bodies: [] as unknown[],
    account: 0,
    lock: 0,
  }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      requests.writes.push(`${method} ${path}`)
      requests.bodies.push(init?.body)
      return answer()
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/users/7":
        requests.account += 1
        return Response.json(requests.writes.length === 0 ? user : later)
      case "/users/7/sign-in-lock": {
        const lock = locks[Math.min(requests.lock, locks.length - 1)]
        requests.lock += 1
        return lock()
      }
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

/** The unlock button. */
const button = () => screen.findByRole("button", { name: sign_in_lock.unlock })

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters, and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

afterEach(() => {
  vi.useRealTimers()
})

describe("the field", () => {
  it("says that an account without a lock has none, and offers nothing", async () => {
    const { queryClient } = mount("/admin/users/7/show", {
      locks: [() => Response.json(UNLOCKED)],
    })
    expect(
      await screen.findByText(hu.resources.users.fields.sign_in_lock)
    ).toBeVisible()
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: sign_in_lock.unlock })
    ).toBeNull()
    expect(screen.queryByText(sign_in_lock.help)).toBeNull()
  })

  it("shows a running lock's end in Budapest time, and that a client's lock stays", async () => {
    mount("/admin/users/7/show")
    expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
    expect(screen.getByText(sign_in_lock.help)).toBeVisible()
    expect(await button()).toBeVisible()
  })

  it("is not shown for an account in the trash, whose lock is not read", async () => {
    const trashed = { ...ANNA, active: false, deleted_at: END }
    const { queryClient, requests } = mount("/admin/users/7/show", {
      user: trashed,
    })
    expect(await screen.findByText(ANNA.email)).toBeVisible()
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByText(hu.resources.users.fields.sign_in_lock)
    ).toBeNull()
    expect(requests.lock).toBe(0)
  })

  it("says so when the lock cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    mount("/admin/users/7/show", {
      locks: [refusal(500, "internal_server_error")],
    })
    expect(await screen.findByText(sign_in_lock.load_failed)).toBeVisible()
  })

  it("reads a running lock again every minute, and stops once it has ended", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    const { requests } = mount("/admin/users/7/show", {
      locks: [
        () => Response.json(LOCKED),
        () => Response.json(LOCKED),
        () => Response.json(UNLOCKED),
      ],
    })
    expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
    expect(requests.lock).toBe(1)
    await vi.advanceTimersByTimeAsync(LOCK_REFRESH_MS)
    await waitFor(() => {
      expect(requests.lock).toBe(2)
    })
    await vi.advanceTimersByTimeAsync(LOCK_REFRESH_MS)
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    expect(requests.lock).toBe(3)
    await vi.advanceTimersByTimeAsync(3 * LOCK_REFRESH_MS)
    expect(requests.lock).toBe(3)
  })
})

describe("the button", () => {
  it.each([
    ["an account manager, for a writer", ME, ANNA],
    [
      "an account manager, for an account with fewer rights",
      ME,
      { ...ANNA, roles: [] },
    ],
    ["an admin, for an admin", ADMIN, { ...ANNA, roles: ["admin"] }],
  ] satisfies [string, MeResponse, UserResponse][])(
    "is offered to %s",
    async (_case, me, user) => {
      mount("/admin/users/7/show", { me, user })
      expect(await button()).toBeVisible()
    }
  )

  it.each([
    ["an account manager", ME, { ...ANNA, email: ME.email }],
    ["an admin", ADMIN, { ...ANNA, email: ME.email, roles: ["admin"] }],
  ] satisfies [string, MeResponse, UserResponse][])(
    "is not offered to %s for their own account, whose lock is shown",
    async (_case, me, user) => {
      const { queryClient } = mount("/admin/users/7/show", { me, user })
      expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
      expect(screen.getByText(sign_in_lock.help)).toBeVisible()
      await accessChecksAnswered(queryClient)
      expect(
        screen.queryByRole("button", { name: sign_in_lock.unlock })
      ).toBeNull()
    }
  )

  it("is not offered for an admin to an account manager without the role, who sees the lock", async () => {
    const { queryClient } = mount("/admin/users/7/show", {
      user: { ...ANNA, roles: ["writer", "admin"] },
    })
    expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: sign_in_lock.unlock })
    ).toBeNull()
  })

  it.each([
    ["a role", { ...ANNA, roles: ["supervisor"] }],
    ["an extra permission", { ...ANNA, extra_permissions: ["view logs"] }],
  ] satisfies [string, UserResponse][])(
    "is not offered for an account with more rights through %s, whose lock is shown",
    async (_case, user) => {
      const { queryClient } = mount("/admin/users/7/show", { user })
      expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
      await accessChecksAnswered(queryClient)
      expect(
        screen.queryByRole("button", { name: sign_in_lock.unlock })
      ).toBeNull()
    }
  )

  it("ends the lock at once and says so", async () => {
    const { requests } = mount("/admin/users/7/show")
    await userEvent.click(await button())
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    expect(
      await screen.findByText(
        sign_in_lock.unlocked.replace("%{name}", ANNA.name)
      )
    ).toBeVisible()
    expect(requests.writes).toEqual(["POST /users/7/unlock"])
    // It states no version (ADR 0064 §4): it writes no column of the
    // account, so the version that the page read stays the stored one.
    expect(requests.bodies).toEqual(["{}"])
    // The answer is the lock: it is not read again, and the button is gone.
    expect(requests.lock).toBe(1)
    expect(
      screen.queryByRole("button", { name: sign_in_lock.unlock })
    ).toBeNull()
  })

  it("keeps the lock's end when a reading that was asked before it is answered after it", async () => {
    // ra-core logs the reading that the unlock cuts off, as no browser does
    // (`src/data-provider/abort-signal.test.tsx`).
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const reading = held<Response>()
    const { queryClient, requests } = mount("/admin/users/7/show", {
      locks: [() => Response.json(LOCKED), () => reading.promise],
    })
    const unlock = await button()
    // As the timer of a running lock does.
    void queryClient.refetchQueries({ queryKey: signInLockKey(7) })
    await waitFor(() => expect(requests.lock).toBe(2))
    await userEvent.click(unlock)
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    reading.letGo(Response.json(LOCKED))
    await waitFor(() => expect(queryClient.isFetching()).toBe(0))
    await settled()
    expect(screen.getByText(sign_in_lock.none)).toBeVisible()
  })

  it("reads the account's activity again when it is on its way", async () => {
    const { queryClient } = mount("/admin/users/7/show")
    const unlock = await button()
    const activity = overtakenRead(queryClient, [
      "users",
      "history",
      "7",
      "getActivity",
    ])
    await userEvent.click(unlock)
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    await activity.expectNewAnswer()
  })

  it("reads the account again on user.admin_unlock, and no longer offers the unlock", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { requests } = mount("/admin/users/7/show", {
      answer: refusal(403, "user.admin_unlock" satisfies ErrorCode),
      later: { ...ANNA, roles: ["admin"] },
    })
    const unlock = await button()
    const reads = requests.account
    await userEvent.click(unlock)
    expect(
      await screen.findByText(hu.errors["user.admin_unlock"])
    ).toBeVisible()
    await waitFor(() => {
      expect(requests.account).toBeGreaterThan(reads)
    })
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: sign_in_lock.unlock })
      ).toBeNull()
    })
    // The lock is read again too, and still shown.
    expect(requests.lock).toBeGreaterThan(1)
    expect(screen.getByText(LOCKED_TEXT)).toBeVisible()
  })

  it("reads the account again on user.more_rights_unlock, and no longer offers the unlock", async () => {
    // As when the account got a permission in another session after the page
    // read it (ADR 0071 §2).
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { requests } = mount("/admin/users/7/show", {
      answer: refusal(403, "user.more_rights_unlock" satisfies ErrorCode),
      later: { ...ANNA, extra_permissions: ["view logs"] },
    })
    const unlock = await button()
    const reads = requests.account
    await userEvent.click(unlock)
    expect(
      await screen.findByText(hu.errors["user.more_rights_unlock"])
    ).toBeVisible()
    await waitFor(() => {
      expect(requests.account).toBeGreaterThan(reads)
    })
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: sign_in_lock.unlock })
      ).toBeNull()
    })
    expect(requests.writes).toEqual(["POST /users/7/unlock"])
    expect(screen.getByText(LOCKED_TEXT)).toBeVisible()
    expect(
      screen.queryByText(sign_in_lock.unlocked.replace("%{name}", ANNA.name))
    ).toBeNull()
  })

  it("says so on user.own_unlock, and keeps the lock as it is", async () => {
    // As when the own address changed in another tab after the page read it.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { requests } = mount("/admin/users/7/show", {
      answer: refusal(403, "user.own_unlock" satisfies ErrorCode),
    })
    await userEvent.click(await button())
    expect(await screen.findByText(hu.errors["user.own_unlock"])).toBeVisible()
    expect(requests.writes).toEqual(["POST /users/7/unlock"])
    expect(screen.getByText(LOCKED_TEXT)).toBeVisible()
    expect(
      screen.queryByText(sign_in_lock.unlocked.replace("%{name}", ANNA.name))
    ).toBeNull()
  })

  it("keeps the account as it was read after a network failure, and reads the lock again", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { queryClient, requests } = mount("/admin/users/7/show", {
      answer: () => {
        throw new TypeError("Failed to fetch")
      },
      locks: [() => Response.json(LOCKED), () => Response.json(UNLOCKED)],
    })
    const unlock = await button()
    const reads = requests.account
    await userEvent.click(unlock)
    // Meanwhile the lock ended by itself.
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    await waitFor(() => {
      expect(queryClient.isFetching()).toBe(0)
    })
    expect(requests.account).toBe(reads)
  })
})

describe("a credential issued on the page", () => {
  /** The server's answer to the issue of a temporary password. */
  const temporaryPassword = () =>
    Response.json({
      password: "ABCDEFGHJKLMNPQR",
      expires_at: "2026-12-13T10:00:00Z",
    })

  /** The server's answer to the issue of a reset link. */
  const resetLink = () =>
    Response.json({
      link: "https://admin.example.test/admin/jelszo-visszaallitas#token=proba",
      expires_at: "2026-12-10T10:00:00Z",
    })

  /**
   * Issues a credential with its button and dialog, waits until it is shown,
   * and closes the dialog, which hides the rest of the page while it is open.
   *
   * @param texts - the credential's texts in `hu.ts`: its button's and dialog's
   *   title, and its issue button.
   */
  async function issue(texts: {
    readonly title: string
    readonly issue: string
  }) {
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: texts.title }))
    const dialog = within(
      await screen.findByRole("dialog", { name: texts.title })
    )
    await user.click(dialog.getByRole("button", { name: texts.issue }))
    expect(await dialog.findByRole("textbox")).toBeVisible()
    const [close] = dialog.getAllByRole("button", {
      name: hu.ra.action.close,
    })
    await user.click(close)
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
  }

  it("reads the lock again after a temporary password, which ended it", async () => {
    // ADR 0070 §3: the issue ends the lock on the account's address.
    const { requests } = mount("/admin/users/7/show", {
      locks: [() => Response.json(LOCKED), () => Response.json(UNLOCKED)],
      answer: temporaryPassword,
    })
    expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
    await issue(hu.resources.users.temporary_password)
    expect(requests.writes).toEqual(["POST /users/7/temporary-password"])
    expect(await screen.findByText(sign_in_lock.none)).toBeVisible()
    expect(requests.lock).toBe(2)
    expect(
      screen.queryByRole("button", { name: sign_in_lock.unlock })
    ).toBeNull()
  })

  it("keeps the lock after a reset link, which ends it only when it is used", async () => {
    const { requests } = mount("/admin/users/7/show", {
      locks: [() => Response.json(LOCKED), () => Response.json(UNLOCKED)],
      answer: resetLink,
    })
    expect(await screen.findByText(LOCKED_TEXT)).toBeVisible()
    await issue(hu.resources.users.reset_link)
    expect(requests.writes).toEqual(["POST /users/7/reset-link"])
    expect(requests.lock).toBe(1)
    expect(screen.getByText(LOCKED_TEXT)).toBeVisible()
    expect(await button()).toBeVisible()
  })
})
