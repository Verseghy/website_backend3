// @vitest-environment node
import { describe, expect, it } from "vitest"

import {
  createPermissionHandlers,
  parsePermission,
} from "./permission-handlers"

/** A permission as the server sends it. */
const PUBLISH = {
  id: "publish posts",
  roles: ["supervisor", "admin"],
  extra_user_count: 1,
}

describe("parsePermission", () => {
  it("reads a permission with exactly the binding's fields", () => {
    expect(parsePermission({ ...PUBLISH, guard_name: "web" })).toEqual(PUBLISH)
  })

  it.each([
    ["no object", "publish posts"],
    ["null", null],
    ["an array", [PUBLISH]],
    ["a numeric id", { ...PUBLISH, id: 2 }],
    ["a retired permission", { ...PUBLISH, id: "edit newsletter" }],
    ["a name of the object prototype", { ...PUBLISH, id: "constructor" }],
    ["an unknown role", { ...PUBLISH, roles: ["editor"] }],
    ["roles that are not a list", { ...PUBLISH, roles: "admin" }],
    ["a negative count", { ...PUBLISH, extra_user_count: -1 }],
    ["no count", { ...PUBLISH, extra_user_count: undefined }],
  ])("refuses %s", (_what, value) => {
    expect(parsePermission(value)).toBeUndefined()
  })
})

describe("the permissions' handlers", () => {
  it("only list: a permission has no record page and no write", () => {
    expect(Object.keys(createPermissionHandlers())).toEqual(["getList"])
  })
})
