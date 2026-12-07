// @vitest-environment node
import { describe, expect, it } from "vitest"

import { createRoleHandlers, parseRole } from "./role-handlers"

/** A role as the server sends it. */
const SECRETARY = {
  id: 2,
  name: "secretary",
  permissions: ["edit events", "edit canteens", "edit colleagues"],
  user_count: 3,
}

describe("parseRole", () => {
  it("reads a role with exactly the binding's fields", () => {
    expect(parseRole({ ...SECRETARY, guard_name: "web" })).toEqual(SECRETARY)
    expect(parseRole({ ...SECRETARY, user_count: 0 })?.user_count).toBe(0)
  })

  it.each([
    ["no object", "secretary"],
    ["null", null],
    ["an array", [SECRETARY]],
    ["id 0", { ...SECRETARY, id: 0 }],
    ["an unknown role", { ...SECRETARY, name: "editor" }],
    ["a name of the object prototype", { ...SECRETARY, name: "toString" }],
    [
      "an unknown permission",
      { ...SECRETARY, permissions: ["edit newsletter"] },
    ],
    ["no permissions", { ...SECRETARY, permissions: undefined }],
    ["a negative count", { ...SECRETARY, user_count: -1 }],
    ["a fractional count", { ...SECRETARY, user_count: 1.5 }],
    ["a count as text", { ...SECRETARY, user_count: "3" }],
  ])("refuses %s", (_what, value) => {
    expect(parseRole(value)).toBeUndefined()
  })
})

describe("the roles' handlers", () => {
  it("only list: a role has no record page and no write", () => {
    expect(Object.keys(createRoleHandlers())).toEqual(["getList"])
  })
})
