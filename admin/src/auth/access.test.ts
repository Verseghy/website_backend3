/**
 * `decideAccess`, the answer of `authProvider.canAccess` (ADR 0007 §7): the
 * access map decides, a record-level rule may refuse a record on top of it,
 * and anything the map does not list is refused.
 */
import fc from "fast-check"
import { describe, expect, it, vi } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import type { Permission } from "@/bindings/Permission"
import type { Role } from "@/bindings/Role"

import {
  decideAccess,
  RECORD_RULES,
  type AccessSubject,
  type RecordRule,
} from "./access"
import {
  KNOWN_ACCESS_ACTIONS,
  KNOWN_PERMISSIONS,
  ROLE_PERMISSIONS,
} from "./authz"

/** Every action, in the server's order. */
const ACTIONS = Object.keys(KNOWN_ACCESS_ACTIONS) as AccessAction[]

/** An invented writer who may work on the probe resource `probes`. */
const WRITER: AccessSubject = {
  email: "iro@example.test",
  permissions: ["edit posts", "edit labels", "edit authors", "manage media"],
  is_admin: false,
  access: { probes: ["list", "show", "edit", "history"], others: ["list"] },
}

describe("decideAccess", () => {
  it("allows exactly the actions the access map lists for the resource", () => {
    for (const action of ACTIONS) {
      expect(decideAccess(WRITER, { action, resource: "probes" })).toBe(
        ["list", "show", "edit", "history"].includes(action)
      )
    }
    expect(decideAccess(WRITER, { action: "list", resource: "others" })).toBe(
      true
    )
    expect(decideAccess(WRITER, { action: "edit", resource: "others" })).toBe(
      false
    )
  })

  it.each([
    ["a resource the map leaves out", "list", "posts"],
    ["an action backend3 never offers", "export", "probes"],
    ["ra-core's clone", "clone", "probes"],
    ["another spelling of an action", "List", "probes"],
    ["another spelling of a resource", "list", "Probes"],
    ["an empty resource", "list", ""],
    ["a prototype name as the resource", "list", "constructor"],
    ["__proto__ as the resource", "list", "__proto__"],
    ["a prototype name as the action", "toString", "probes"],
  ])("refuses %s", (_case, action, resource) => {
    expect(decideAccess(WRITER, { action, resource })).toBe(false)
  })

  it("refuses everything to an account whose map is empty", () => {
    const nobody: AccessSubject = { ...WRITER, permissions: [], access: {} }
    for (const action of ACTIONS) {
      expect(decideAccess(nobody, { action, resource: "probes" })).toBe(false)
    }
  })

  it("asks the resource's record rule, with the record and the account, only for a record", () => {
    const rule = vi.fn<RecordRule>(
      (_action, record) => record.published !== true
    )
    const rules = { probes: rule }
    expect(
      decideAccess(
        WRITER,
        {
          action: "edit",
          resource: "probes",
          record: { id: 1, published: false },
        },
        rules
      )
    ).toBe(true)
    expect(
      decideAccess(
        WRITER,
        {
          action: "edit",
          resource: "probes",
          record: { id: 2, published: true },
        },
        rules
      )
    ).toBe(false)
    expect(rule).toHaveBeenCalledWith(
      "edit",
      { id: 2, published: true },
      WRITER
    )
    rule.mockClear()
    // Without a record, or with one that is no plain object, only the map
    // answers.
    for (const record of [undefined, null, 5, "x", [{ published: true }]]) {
      expect(
        decideAccess(
          WRITER,
          { action: "edit", resource: "probes", record },
          rules
        )
      ).toBe(true)
    }
    expect(rule).not.toHaveBeenCalled()
  })

  it("never asks a rule for an action the map refused", () => {
    const rule = vi.fn<RecordRule>(() => true)
    expect(
      decideAccess(
        WRITER,
        { action: "delete", resource: "probes", record: { id: 1 } },
        { probes: rule }
      )
    ).toBe(false)
    expect(rule).not.toHaveBeenCalled()
  })

  it("finds no rule on the prototype of the rules table", () => {
    const subject: AccessSubject = {
      ...WRITER,
      access: { toString: ["edit" as const] },
    }
    expect(
      decideAccess(subject, {
        action: "edit",
        resource: "toString",
        record: { id: 1 },
      })
    ).toBe(true)
  })

  it("has the record rules of the posts and the users", () => {
    expect(Object.keys(RECORD_RULES)).toEqual(["posts", "users"])
  })

  // The guards themselves are cases of `tests/fixtures/authz_cases.json`.
  it("refuses to toggle what is no role or permission, and asks on an edit only", () => {
    const toggle = (action: AccessAction, toggled: unknown) =>
      RECORD_RULES.users(
        action,
        { id: 7, email: "anna@example.test", toggled },
        { ...WRITER, is_admin: true }
      )
    for (const unknown of ["owner", "edit newsletter", "toString", null, 4]) {
      expect(toggle("edit", unknown)).toBe(false)
      expect(toggle("show", unknown)).toBe(true)
    }
    // Without its roles, an account may be an admin's: only an admin changes
    // its state.
    for (const is_admin of [true, false]) {
      const record = { id: 7, email: "anna@example.test", toggled: "active" }
      expect(RECORD_RULES.users("edit", record, { ...WRITER, is_admin })).toBe(
        is_admin
      )
    }
    // A record without its lists has nothing: only what one holds is given.
    expect(toggle("edit", "writer")).toBe(true)
    expect(toggle("edit", "view logs")).toBe(false)
  })

  it("asks the state's guards on a delete, a restore and a purge, and refuses roles it cannot read", () => {
    const step = (
      action: AccessAction,
      record: Readonly<Record<string, unknown>>,
      is_admin = false
    ) => RECORD_RULES.users(action, record, { ...WRITER, is_admin })
    // The purge, the anonymisation, asks them too, as the server does.
    for (const action of ["delete", "restore", "purge"] as const) {
      const anna = { id: 7, email: "anna@example.test" }
      expect(step(action, { ...anna, roles: ["writer"] })).toBe(true)
      expect(step(action, { ...anna, roles: ["writer", "admin"] })).toBe(false)
      expect(step(action, { ...anna, roles: ["admin"] }, true)).toBe(true)
      // Roles that cannot be read may hold the admin role.
      for (const unreadable of [undefined, null, "writer", ["owner"]]) {
        const record = { ...anna, roles: unreadable }
        expect(step(action, record)).toBe(false)
        expect(step(action, record, true)).toBe(true)
      }
      // Never one's own, also for an admin.
      const own = { id: 8, email: WRITER.email, roles: [] }
      expect(step(action, own, true)).toBe(false)
    }
    // Neither guard holds a read.
    const own = { id: 8, email: WRITER.email, roles: ["admin"] }
    for (const action of ["show", "list", "history"] as const) {
      expect(step(action, own)).toBe(true)
    }
  })

  it("asks the credential guards on an edit only, and refuses lists it cannot read", () => {
    const issue = (
      action: AccessAction,
      roles: unknown,
      extra_permissions: unknown,
      is_admin = false
    ) =>
      RECORD_RULES.users(
        action,
        {
          id: 7,
          email: "anna@example.test",
          roles,
          extra_permissions,
          credential: true,
        },
        { ...WRITER, is_admin }
      )
    for (const unreadable of [undefined, null, "writer", ["owner"]]) {
      for (const [roles, extra] of [
        [unreadable, []],
        [["writer"], unreadable],
      ]) {
        expect(issue("edit", roles, extra)).toBe(false)
        // The admin role holds whatever the lists may hold.
        expect(issue("edit", roles, extra, true)).toBe(true)
        expect(issue("show", roles, extra)).toBe(true)
      }
    }
    expect(issue("edit", ["writer"], [])).toBe(true)
    expect(issue("edit", [], ["manage media"])).toBe(true)
  })

  it("issues a credential exactly for an account with no permission beyond the subject's", () => {
    const permissionsOf = (
      roles: readonly Role[],
      extra: readonly Permission[]
    ) => new Set([...roles.flatMap((role) => ROLE_PERMISSIONS[role]), ...extra])
    const roles = fc.uniqueArray(
      fc.constantFrom<Role>("writer", "secretary", "supervisor")
    )
    const permissions = fc.uniqueArray(
      fc.constantFrom(...(Object.keys(KNOWN_PERMISSIONS) as Permission[]))
    )
    fc.assert(
      fc.property(
        roles,
        permissions,
        roles,
        permissions,
        (subjectRoles, subjectExtra, targetRoles, targetExtra) => {
          const held = permissionsOf(subjectRoles, subjectExtra)
          const subject: AccessSubject = {
            ...WRITER,
            permissions: [...held],
            is_admin: false,
          }
          const record = {
            id: 7,
            email: "anna@example.test",
            roles: targetRoles,
            extra_permissions: targetExtra,
            credential: true,
          }
          const lacksOne = [...permissionsOf(targetRoles, targetExtra)].some(
            (permission) => !held.has(permission)
          )
          expect(RECORD_RULES.users("edit", record, subject)).toBe(!lacksOne)
          // Whatever the account holds, the admin role holds it too.
          expect(
            RECORD_RULES.users("edit", record, { ...subject, is_admin: true })
          ).toBe(true)
          // ...but never for an admin without the role, nor for oneself.
          const admin = { ...record, roles: [...targetRoles, "admin"] }
          const everything = {
            ...subject,
            permissions: Object.keys(KNOWN_PERMISSIONS) as Permission[],
          }
          expect(RECORD_RULES.users("edit", admin, everything)).toBe(false)
          const own = { ...record, email: subject.email }
          expect(RECORD_RULES.users("edit", own, everything)).toBe(false)
        }
      )
    )
  })

  it("clears an admin's sign-in lock only with the role, never one's own, and refuses lists it cannot read", () => {
    const unlock = (
      action: AccessAction,
      record: Readonly<Record<string, unknown>>,
      is_admin = false
    ) =>
      RECORD_RULES.users(
        action,
        {
          id: 7,
          email: "anna@example.test",
          roles: [],
          extra_permissions: [],
          unlock: true,
          ...record,
        },
        { ...WRITER, is_admin }
      )
    expect(unlock("edit", { roles: ["writer"] })).toBe(true)
    expect(unlock("edit", { roles: [] })).toBe(true)
    expect(unlock("edit", { roles: ["writer", "admin"] })).toBe(false)
    expect(unlock("edit", { roles: ["admin"] }, true)).toBe(true)
    // Only an account none of whose permissions the subject lacks, from its
    // roles or its extra permissions (ADR 0071 §2).
    expect(unlock("edit", { roles: ["supervisor"] })).toBe(false)
    expect(unlock("edit", { extra_permissions: ["view logs"] })).toBe(false)
    expect(unlock("edit", { extra_permissions: ["edit posts"] })).toBe(true)
    expect(unlock("edit", { roles: ["supervisor"] }, true)).toBe(true)
    // Extra permissions that cannot be read may hold one the subject lacks.
    for (const unreadable of [undefined, null, "view logs", ["owner"]]) {
      expect(unlock("edit", { extra_permissions: unreadable })).toBe(false)
      expect(unlock("edit", { extra_permissions: unreadable }, true)).toBe(true)
      expect(unlock("show", { extra_permissions: unreadable })).toBe(true)
    }
    // Never one's own lock, an admin's included (`check_unlock`).
    expect(unlock("edit", { email: WRITER.email, roles: ["writer"] })).toBe(
      false
    )
    expect(
      unlock("edit", { email: WRITER.email, roles: ["admin"] }, true)
    ).toBe(false)
    // Without the member, the question is about one's own fields.
    expect(
      RECORD_RULES.users(
        "edit",
        { id: 7, email: WRITER.email, roles: ["writer"] },
        WRITER
      )
    ).toBe(true)
    // Roles that cannot be read may hold the admin role.
    for (const unreadable of [undefined, null, "writer", ["owner"]]) {
      expect(unlock("edit", { roles: unreadable })).toBe(false)
      expect(unlock("edit", { roles: unreadable }, true)).toBe(true)
      expect(unlock("show", { roles: unreadable })).toBe(true)
    }
    // Every permission is still not the role (ADR 0007 §2).
    const everything: AccessSubject = {
      ...WRITER,
      permissions: Object.keys(KNOWN_PERMISSIONS) as Permission[],
      is_admin: false,
    }
    const admin = { id: 7, email: "anna@example.test", roles: ["admin"] }
    expect(
      RECORD_RULES.users("edit", { ...admin, unlock: true }, everything)
    ).toBe(false)
    // Without the member, the question is about the account's fields.
    expect(RECORD_RULES.users("edit", admin, everything)).toBe(true)
  })

  it("clears a sign-in lock exactly where it would issue a credential", () => {
    const roles = fc.uniqueArray(
      fc.constantFrom<Role>("writer", "secretary", "supervisor", "admin")
    )
    const permissions = fc.uniqueArray(
      fc.constantFrom(...(Object.keys(KNOWN_PERMISSIONS) as Permission[]))
    )
    fc.assert(
      fc.property(
        permissions,
        fc.boolean(),
        roles,
        permissions,
        fc.constantFrom("anna@example.test", WRITER.email),
        (held, is_admin, targetRoles, targetExtra, email) => {
          const subject: AccessSubject = {
            ...WRITER,
            permissions: held,
            is_admin,
          }
          const account = {
            id: 7,
            email,
            roles: targetRoles,
            extra_permissions: targetExtra,
          }
          // The same guards in the same order (ADR 0071 §2), so the button
          // of the one shows exactly where the other's does.
          expect(
            RECORD_RULES.users("edit", { ...account, unlock: true }, subject)
          ).toBe(
            RECORD_RULES.users(
              "edit",
              { ...account, credential: true },
              subject
            )
          )
        }
      )
    )
  })

  it("asks the two-factor reset's guards on an edit only, and refuses lists it cannot read", () => {
    const resetOf = (
      action: AccessAction,
      record: Readonly<Record<string, unknown>>,
      is_admin = false
    ) =>
      RECORD_RULES.users(
        action,
        { ...record, totp_reset: true },
        { ...WRITER, is_admin }
      )
    const anna = { id: 7, email: "anna@example.test" }
    expect(resetOf("edit", { ...anna, roles: [], extra_permissions: [] })).toBe(
      true
    )
    expect(
      resetOf("edit", { ...anna, roles: ["writer"], extra_permissions: [] })
    ).toBe(true)
    // A permission that the subject lacks, from a role or an extra one.
    expect(
      resetOf("edit", { ...anna, roles: ["supervisor"], extra_permissions: [] })
    ).toBe(false)
    expect(
      resetOf("edit", { ...anna, roles: [], extra_permissions: ["view logs"] })
    ).toBe(false)
    expect(
      resetOf("edit", { ...anna, roles: ["admin"], extra_permissions: [] })
    ).toBe(false)
    expect(
      resetOf(
        "edit",
        { ...anna, roles: ["admin"], extra_permissions: [] },
        true
      )
    ).toBe(true)
    // Lists that cannot be read may hold the admin role or a permission that
    // the subject lacks.
    for (const unreadable of [undefined, null, "writer", ["owner"]]) {
      for (const [roles, extra] of [
        [unreadable, []],
        [["writer"], unreadable],
      ]) {
        const record = { ...anna, roles, extra_permissions: extra }
        expect(resetOf("edit", record)).toBe(false)
        expect(resetOf("edit", record, true)).toBe(true)
        expect(resetOf("show", record)).toBe(true)
      }
    }
    // Never one's own, also for an admin.
    const own = { id: 8, email: WRITER.email, roles: [], extra_permissions: [] }
    expect(resetOf("edit", own, true)).toBe(false)
    expect(resetOf("edit", own)).toBe(false)
  })

  it("resets the two-factor sign-in exactly for another account whose every permission the subject holds", () => {
    // ADR 0078 §1's rule for the reset, read from its words: not one's own,
    // an admin's only with the role, and otherwise only when the subject
    // lacks none of the account's permissions, from its roles or its extra
    // ones (ADR 0062's comparison).
    const roles = fc.uniqueArray(
      fc.constantFrom<Role>("writer", "secretary", "supervisor", "admin")
    )
    const permissions = fc.uniqueArray(
      fc.constantFrom(...(Object.keys(KNOWN_PERMISSIONS) as Permission[]))
    )
    fc.assert(
      fc.property(
        permissions,
        fc.boolean(),
        roles,
        permissions,
        fc.boolean(),
        (held, is_admin, targetRoles, targetExtra, own) => {
          const subject: AccessSubject = {
            ...WRITER,
            permissions: held,
            is_admin,
          }
          const record = {
            id: 7,
            email: own ? subject.email : "anna@example.test",
            roles: targetRoles,
            extra_permissions: targetExtra,
            totp_reset: true,
          }
          const holdsAll = [
            ...targetRoles.flatMap((role) => ROLE_PERMISSIONS[role]),
            ...targetExtra,
          ].every((permission) => held.includes(permission))
          expect(RECORD_RULES.users("edit", record, subject)).toBe(
            !own && (is_admin || (!targetRoles.includes("admin") && holdsAll))
          )
        }
      )
    )
  })

  it("never allows what the map does not list, whatever the rule says", () => {
    const allowAll: RecordRule = () => true
    fc.assert(
      fc.property(
        fc.dictionary(
          fc.string({ maxLength: 8 }),
          fc.uniqueArray(fc.constantFrom(...ACTIONS))
        ),
        fc.string({ maxLength: 8 }),
        fc.oneof(fc.constantFrom(...ACTIONS), fc.string({ maxLength: 8 })),
        fc.option(fc.object(), { nil: undefined }),
        (access, resource, action, record) => {
          const subject: AccessSubject = { ...WRITER, access }
          const listed =
            Object.hasOwn(access, resource) &&
            (access[resource] as string[]).includes(action)
          expect(
            decideAccess(
              subject,
              { action, resource, record },
              { [resource]: allowAll }
            )
          ).toBe(listed)
          // A refusing rule refuses a record, and only a record.
          expect(
            decideAccess(
              subject,
              { action, resource, record },
              { [resource]: () => false }
            )
          ).toBe(listed && record === undefined)
        }
      )
    )
  })
})
