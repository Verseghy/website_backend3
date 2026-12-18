/**
 * The readers of one account, of an issued reset link or temporary password
 * and of a sign-in lock, the request of a save, the address of a role's
 * accounts, the steps of an account's state, the reset of its two-factor
 * sign-in, the read and the unlock of its sign-in lock, and its trash, whose
 * permanent delete anonymises the account.
 */
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { UserResponse } from "@/bindings/UserResponse"
import type { VersionRequest } from "@/bindings/VersionRequest"
import { createDataProvider } from "@/data-provider/data-provider"
import { UnreadableAnswerError } from "@/data-provider/list-handlers"
import { forgetOwnSaves, ownVersion } from "@/data-provider/stale-save"

import {
  createUserHandlers,
  parseResetLink,
  parseSignInLock,
  parseTemporaryPassword,
  parseUser,
  userEditRequest,
  userRequest,
  usersWithRoleSearch,
} from "./user-handlers"

/** A version of the account that a screen shows, older than {@link USER}'s. */
const SHOWN = "2026-11-30T07:00:00.000001Z"

/** An invented account, as the server sends it. */
const USER: UserResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  roles: ["writer", "supervisor"],
  extra_permissions: ["view logs"],
  active: true,
  totp_enabled: true,
  last_login_at: "2026-10-24T12:05:00.123456Z",
  deleted_at: null,
}

describe("parseUser", () => {
  it("reads an account, with the binding's fields only", () => {
    expect(parseUser({ ...USER, password_hash: "x" })).toEqual(USER)
    const other = {
      ...USER,
      roles: [],
      extra_permissions: [],
      last_login_at: null,
      deleted_at: "2026-11-15T08:00:00Z",
    }
    expect(parseUser(other)).toEqual(other)
  })

  it("reads the deletion that the list of the trash sends with an account", () => {
    const at = "2026-11-15T08:00:00Z"
    const by = { kind: "user", name: "Próba Admin", active: true } as const
    const trashed = { ...USER, active: false, deleted_at: at }
    expect(
      parseUser({ ...trashed, deleted: { at, by: { ...by, id: 3 } } })
    ).toEqual({ ...trashed, deleted: { at, by } })
  })

  it.each([
    ["no object", null],
    ["a list", [USER]],
    ["an id that is no record's", { ...USER, id: 0 }],
    ["no name", { ...USER, name: undefined }],
    ["no address", { ...USER, email: null }],
    ["a role this build does not know", { ...USER, roles: ["owner"] }],
    ["an unknown permission", { ...USER, extra_permissions: ["edit all"] }],
    ["no permissions", { ...USER, extra_permissions: undefined }],
    ["a state that is no boolean", { ...USER, active: 1 }],
    ["a two-factor state that is no boolean", { ...USER, totp_enabled: "on" }],
    ["no two-factor member", { ...USER, totp_enabled: undefined }],
    ["a sign-in that is no instant", { ...USER, last_login_at: "soha" }],
    ["no sign-in member", { ...USER, last_login_at: undefined }],
    ["no trash member", { ...USER, deleted_at: undefined }],
    ["a deletion that is no deletion", { ...USER, deleted: { at: "tegnap" } }],
  ])("refuses %s", (_case, value) => {
    expect(parseUser(value)).toBeUndefined()
  })
})

describe("userRequest", () => {
  it("picks the two members, as typed, from the whole record (SHR-10)", () => {
    const typed = { name: " Próba ", email: " uj@example.test" }
    expect(userRequest({ ...USER, ...typed })).toEqual(typed)
  })

  it("sends an emptied input as an empty text, which the server names", () => {
    const empty = { name: "", email: "" }
    expect(userRequest({ name: null, email: null })).toEqual(empty)
    expect(userRequest({})).toEqual(empty)
  })
})

describe("userEditRequest", () => {
  it("picks the four members from the whole record (SHR-10)", () => {
    const typed = {
      name: " Próba ",
      email: null,
      roles: ["writer", "admin"],
      extra_permissions: ["view logs"],
    }
    expect(userEditRequest({ ...USER, ...typed })).toEqual({
      ...typed,
      email: "",
    })
  })

  it.each(["roles", "extra_permissions"])(
    "never sends an empty list for a missing one: %s",
    (member) => {
      expect(() => userEditRequest({ ...USER, [member]: undefined })).toThrow(
        TypeError
      )
    }
  )
})

describe("parseResetLink", () => {
  const issued = {
    link: "https://admin.example.test/admin/jelszo-visszaallitas#token=a",
    expires_at: "2026-12-10T10:00:00Z",
  }

  it("reads the link and its expiry, and nothing else", () => {
    expect(parseResetLink({ ...issued, id: 7 })).toEqual(issued)
  })

  it.each([
    ["no object", null],
    ["no link", { ...issued, link: undefined }],
    ["an expiry that is no instant", { ...issued, expires_at: "holnap" }],
  ])("refuses %s", (_case, value) => {
    expect(parseResetLink(value)).toBeUndefined()
  })
})

describe("parseTemporaryPassword", () => {
  const issued = {
    password: "ABCDEFGHJKLMNPQR",
    expires_at: "2026-12-13T10:00:00Z",
  }

  it("reads the password and its expiry, and nothing else", () => {
    expect(parseTemporaryPassword({ ...issued, id: 7 })).toEqual(issued)
  })

  it.each([
    ["no object", null],
    ["a list", [issued.password, issued.expires_at]],
    ["no password", { ...issued, password: undefined }],
    ["an empty password", { ...issued, password: "" }],
    ["a password that is no text", { ...issued, password: 42 }],
    ["no expiry", { ...issued, expires_at: undefined }],
    ["an expiry that is no instant", { ...issued, expires_at: "holnap" }],
  ])("refuses %s", (_case, value) => {
    expect(parseTemporaryPassword(value)).toBeUndefined()
  })
})

describe("the steps of an account's state", () => {
  /**
   * The accounts' provider over one canned answer.
   *
   * @param body - the answer's body.
   * @returns the provider and the `fetch` stub.
   */
  const answering = (body: unknown) => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(body)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    return { fetch, provider }
  }

  it.each(["activate", "deactivate"] as const)(
    "sends %s to its route and returns the account",
    async (step) => {
      const { fetch, provider } = answering({ ...USER, extra: 1 })
      const shown = { id: "7", version: SHOWN }
      await expect(provider[step]("users", shown)).resolves.toEqual({
        data: USER,
      })
      const [url, init] = fetch.mock.calls[0]
      // With the version that the screen shows (ADR 0064).
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        `/api/admin/users/7/${step}`,
        JSON.stringify({ version: SHOWN }),
      ])
      // Neither an id that names no record nor an answer that is no account.
      await expect(
        provider[step]("users", { id: "x", version: SHOWN })
      ).rejects.toMatchObject({ status: 404 })
      expect(fetch).toHaveBeenCalledOnce()
      const unreadable = answering({ results: [] }).provider
      await expect(
        unreadable[step]("users", { id: 7, version: SHOWN })
      ).rejects.toThrow(UnreadableAnswerError)
    }
  )

  it("bases a step on the version that this tab's own step saved", async () => {
    const { fetch, provider } = answering(USER)
    // The screen still shows the version before the first step.
    await provider.deactivate("users", { id: 7, version: SHOWN })
    await provider.activate("users", { id: 7, version: SHOWN })
    const bodies = fetch.mock.calls.map(([, init]) => init?.body)
    expect(bodies).toEqual([
      JSON.stringify({ version: SHOWN }),
      JSON.stringify({ version: USER.version }),
    ])
    // Another tab's screen, after a sign-in, knows nothing of it.
    forgetOwnSaves()
    await provider.activate("users", { id: 7, version: SHOWN })
    expect(fetch.mock.calls[2][1]?.body).toBe(
      JSON.stringify({ version: SHOWN })
    )
  })

  it("rejects a step over a newer version with the record_changed refusal", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(
        { error: "record_changed", description: "", field: null, params: {} },
        { status: 409 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.activate("users", { id: 7, version: SHOWN })
    ).rejects.toMatchObject({ status: 409, body: { error: "record_changed" } })
    // A refused step saved nothing, so the next one states the same version.
    await provider.activate("users", { id: 7, version: SHOWN }).catch(() => {})
    expect(fetch.mock.calls[1][1]?.body).toBe(
      JSON.stringify({ version: SHOWN })
    )
  })

  it("notes nothing for a step that found the account as it asked", async () => {
    // Based on the stored version, such a step writes nothing and answers the
    // version that it sent (ADR 0064 §3): no save of this page to note.
    const { fetch, provider } = answering({ ...USER, version: SHOWN })
    await provider.activate("users", { id: 7, version: SHOWN })
    expect(ownVersion("/users", 7, SHOWN)).toBe(SHOWN)
    await provider.activate("users", { id: 7, version: SHOWN })
    expect(fetch.mock.calls[1][1]?.body).toBe(
      JSON.stringify({ version: SHOWN })
    )
  })

  it("never takes another person's newer version for its own, also when the step would change nothing", async () => {
    // Another editor changed the roles and then deactivated the account; this
    // screen still shows it active, at the version before both. The server
    // compares every single step (ADR 0064 §3), so the stale „Deaktiválás”
    // is refused, and the form of this page stays based on what it showed:
    // its next save is refused too, instead of replacing the roles unseen.
    const stored = { ...USER, active: false }
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) => {
      const { version } = JSON.parse(String(init?.body)) as VersionRequest
      return version === stored.version
        ? Response.json(stored)
        : Response.json(
            {
              error: "record_changed",
              description: "",
              field: null,
              params: {},
            },
            { status: 409 }
          )
    })
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.deactivate("users", { id: 7, version: SHOWN })
    ).rejects.toMatchObject({ status: 409, body: { error: "record_changed" } })
    expect(ownVersion("/users", 7, SHOWN)).toBe(SHOWN)
    // Read again, the screen shows the stored version, and the step based on
    // it changes nothing and notes nothing.
    await expect(
      provider.deactivate("users", { id: 7, version: stored.version })
    ).resolves.toEqual({ data: stored })
    expect(ownVersion("/users", 7, SHOWN)).toBe(SHOWN)
    expect(ownVersion("/users", 7, stored.version)).toBe(stored.version)
  })

  it("deactivates several with their ids, and returns what became of each", async () => {
    const records = [7, 3].map((id) => ({ resource: "users", id }))
    const results = records.map((record) => ({ ...record, refusal: null }))
    const { fetch, provider } = answering({ results })
    await expect(
      provider.deactivateMany("users", { records })
    ).resolves.toEqual({ data: results })
    const [url, init] = fetch.mock.calls[0]
    expect([init?.method, url, init?.body]).toEqual([
      "POST",
      "/api/admin/users/bulk-deactivate",
      JSON.stringify({ ids: [7, 3] }),
    ])
  })
})

describe("parseSignInLock", () => {
  it("reads a lock's end, and no lock", () => {
    const locked = { locked_until: "2026-12-10T08:01:00Z" }
    expect(parseSignInLock(locked)).toEqual(locked)
    expect(parseSignInLock({ locked_until: null })).toEqual({
      locked_until: null,
    })
  })

  it.each([
    ["no object", null],
    ["an array", [null]],
    ["no member", {}],
    ["an end that is no instant", { locked_until: "holnap" }],
    ["another member", { locked_until: null, failures: 5 }],
  ])("refuses %s", (_case, value) => {
    expect(parseSignInLock(value)).toBeUndefined()
  })
})

describe("an account's sign-in lock", () => {
  /**
   * The accounts' provider over one canned answer.
   *
   * @param body - the answer's body.
   * @returns the provider and the `fetch` stub.
   */
  const answering = (body: unknown) => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(body)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    return { fetch, provider }
  }

  it("reads the lock with a GET that passes the signal on", async () => {
    const locked = { locked_until: "2026-12-10T08:01:00Z" }
    const { fetch, provider } = answering(locked)
    const { signal } = new AbortController()
    await expect(
      provider.getSignInLock("users", { id: 7, signal })
    ).resolves.toEqual({ data: locked })
    const [url, init] = fetch.mock.calls[0]
    expect([init?.method, url, init?.body]).toEqual([
      "GET",
      "/api/admin/users/7/sign-in-lock",
      undefined,
    ])
    expect(init?.signal).toBe(signal)
  })

  it("unlocks with a POST without a body that the server reads", async () => {
    const { fetch, provider } = answering({ locked_until: null })
    await expect(provider.unlock("users", { id: "7" })).resolves.toEqual({
      data: { locked_until: null },
    })
    const [url, init] = fetch.mock.calls[0]
    expect([init?.method, url, init?.body]).toEqual([
      "POST",
      "/api/admin/users/7/unlock",
      "{}",
    ])
  })

  it.each(["getSignInLock", "unlock"] as const)(
    "%s sends nothing for an id that names no account, and refuses an answer that is no lock",
    async (method) => {
      const { fetch, provider } = answering({ locked_until: null })
      await expect(
        provider[method]("users", { id: "x" })
      ).rejects.toMatchObject({ status: 404 })
      expect(fetch).not.toHaveBeenCalled()
      const unreadable = answering({ ...USER }).provider
      await expect(unreadable[method]("users", { id: 7 })).rejects.toThrow(
        UnreadableAnswerError
      )
    }
  )
})

describe("the reset of an account's two-factor sign-in", () => {
  /**
   * The accounts' provider over one canned answer.
   *
   * @param body - the answer's body.
   * @returns the provider and the `fetch` stub.
   */
  const answering = (body: unknown) => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(body)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    return { fetch, provider }
  }

  it("posts to its route without a version and returns the account", async () => {
    const reset = { ...USER, totp_enabled: false }
    const { fetch, provider } = answering({ ...reset, extra: 1 })
    await expect(
      provider.resetTwoFactor("users", { id: "7" })
    ).resolves.toEqual({ data: reset })
    const [url, init] = fetch.mock.calls[0]
    // An account event states no version (ADR 0064).
    expect([init?.method, url, init?.body]).toEqual([
      "POST",
      "/api/admin/users/7/totp-reset",
      "{}",
    ])
    // It is no save of the form, so it notes no version of its own.
    expect(ownVersion("/users", 7, SHOWN)).toBe(SHOWN)
  })

  it("refuses an answer that is no account", async () => {
    const { provider } = answering({ link: "x" })
    await expect(provider.resetTwoFactor("users", { id: 7 })).rejects.toThrow(
      UnreadableAnswerError
    )
  })

  it("rejects the server's refusal with its code", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(
        {
          error: "user.own_totp_reset",
          description: "",
          field: null,
          params: {},
        },
        { status: 403 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.resetTwoFactor("users", { id: 7 })
    ).rejects.toMatchObject({
      status: 403,
      body: { error: "user.own_totp_reset" },
    })
  })
})

describe("the trash of the accounts", () => {
  /**
   * The accounts' provider whose every answer is `body`.
   *
   * @param body - the answer's body.
   * @returns the provider and the `fetch` stub.
   */
  const answering = (body: unknown) => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(body)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    return { fetch, provider }
  }

  it("deletes and restores one account at its routes, and returns it", async () => {
    const { fetch, provider } = answering({ ...USER, extra: 1 })
    await expect(
      provider.delete("users", { id: 7, previousData: USER })
    ).resolves.toEqual({ data: USER })
    await expect(provider.restore("users", { id: 7 })).resolves.toEqual({
      data: USER,
    })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", "/api/admin/users/7"],
      ["POST", "/api/admin/users/7/restore"],
    ])
  })

  it.each([
    ["trashMany", "/api/admin/users/delete"],
    ["restoreMany", "/api/admin/users/restore"],
  ] as const)(
    "sends %s with the ids, and returns what became of each",
    async (method, path) => {
      const records = [7, 3].map((id) => ({ resource: "users", id }))
      const results = records.map((record) => ({ ...record, refusal: null }))
      const { fetch, provider } = answering({ results })
      await expect(provider[method]("users", { records })).resolves.toEqual({
        data: results,
      })
      const [url, init] = fetch.mock.calls[0]
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 3] }),
      ])
    }
  )

  it("anonymises one account at its purge route, and returns its id", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(
      async () => new Response(null, { status: 204 })
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { users: createUserHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    // The empty 204 of every purge (ADR 0011 §6): the id is the request's.
    await expect(provider.purge("users", { id: 7 })).resolves.toEqual({
      data: { id: 7 },
    })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["POST", "/api/admin/users/7/purge"],
    ])
  })
})

describe("usersWithRoleSearch", () => {
  it("writes the filter as ra-core reads it from the address", () => {
    const search = new URLSearchParams(usersWithRoleSearch("writer"))
    expect(JSON.parse(search.get("filter") ?? "")).toEqual({ role: "writer" })
  })
})
