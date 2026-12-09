/**
 * The readers of one account and of an issued reset link, the request of a
 * save, and the address of a role's accounts.
 */
import { describe, expect, it } from "vitest"

import type { UserResponse } from "@/bindings/UserResponse"

import {
  parseResetLink,
  parseUser,
  userEditRequest,
  userRequest,
  usersWithRoleSearch,
} from "./user-handlers"

/** An invented account, as the server sends it. */
const USER: UserResponse = {
  id: 7,
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  roles: ["writer", "supervisor"],
  extra_permissions: ["view logs"],
  active: true,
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
    ["a sign-in that is no instant", { ...USER, last_login_at: "soha" }],
    ["no sign-in member", { ...USER, last_login_at: undefined }],
    ["no trash member", { ...USER, deleted_at: undefined }],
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

describe("usersWithRoleSearch", () => {
  it("writes the filter as ra-core reads it from the address", () => {
    const search = new URLSearchParams(usersWithRoleSearch("writer"))
    expect(JSON.parse(search.get("filter") ?? "")).toEqual({ role: "writer" })
  })
})
