/**
 * What `authProvider.canAccess` answers (ADR 0007 §7): whether the
 * signed-in account may take an action on an ra-core resource, and on one
 * record of it.
 *
 * Why this module exists: the server computes the account's access map from
 * its access table (`src/domain/authz.rs`, the rows of ADR 0007 §4) and sends
 * it in `/auth/me`; the admin answers every access question from that
 * answer, without a request. The admin never decides access on its own: it
 * hides what the server forbids, and the server still checks every request
 * (ADR 0007 §5).
 *
 * The record-level rules of ADR 0007 §5 (a published post, the user guards of
 * §6) are the one part the admin has to compute itself, because they read
 * the record. {@link RECORD_RULES} mirrors them, one function per resource,
 * each beside the Rust rule it mirrors. The case table that the Rust and the
 * Vitest tests both run (`tests/fixtures/authz_cases.json`; `./authz-cases.test.ts`)
 * keeps the two sides from drifting apart.
 *
 * Everything here is pure: the caller passes the `/auth/me` answer.
 */
import type { AccessAction } from "@/bindings/AccessAction"
import type { MeResponse } from "@/bindings/MeResponse"

import {
  accessActionsOf,
  isAccessAction,
  isPermission,
  isRole,
  readPermissions,
  readRoles,
  ROLE_PERMISSIONS,
} from "./authz"

/**
 * The part of a `/auth/me` answer that an access question reads: the
 * access map, and what a record-level rule may need about the account (its
 * e-mail address, which tells its own record, its effective permissions, and
 * whether it holds the `admin` role). An account's record has no `pid`, and an
 * address names one account.
 */
export type AccessSubject = Pick<
  MeResponse,
  "email" | "permissions" | "is_admin" | "access"
>

/**
 * An access question, as ra-core passes it to `authProvider.canAccess`.
 */
export interface AccessQuestion {
  /** The action, such as `list` or `edit`; any text ra-core sends. */
  readonly action: string
  /** The ra-core resource name. */
  readonly resource: string
  /** The record the question is about, if any. */
  readonly record?: unknown
}

/**
 * A record-level rule: whether `subject` may take `action` on `record`,
 * once the access map has allowed `action` on the resource.
 *
 * @param action - the action, one the access map allowed.
 * @param record - the record, a plain object as the data provider gave it.
 * @param subject - the signed-in account.
 * @returns whether the rule allows it.
 */
export type RecordRule = (
  action: AccessAction,
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
) => boolean

/**
 * The guards of ADR 0007 §6 on an account. On one role or extra permission of
 * it (`check_grant_change`): whether `subject` may give it to the account, or
 * take it away when the account has it. On its state (`check_state_change`):
 * whether `subject` may deactivate the account, or activate it.
 *
 * That the last active admin keeps the role and stays active is the server's
 * check alone: only the stored accounts can tell.
 *
 * @param record - the account as stored, with the role, the permission or, for
 *   its state, `active` in `toggled`. A question without it is about the
 *   account's other fields, which no guard holds.
 * @param subject - the signed-in account.
 * @returns whether the guards allow it.
 */
function mayToggle(
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
): boolean {
  const { toggled } = record
  if (toggled === undefined) {
    return true
  }
  if (record.email === subject.email) {
    return false
  }
  if (toggled === "active") {
    return mayChangeState(record, subject)
  }
  if (isRole(toggled)) {
    const roles = readRoles(record.roles) ?? []
    if (!subject.is_admin && [toggled, ...roles].includes("admin")) {
      return false
    }
    return (
      roles.includes(toggled) ||
      ROLE_PERMISSIONS[toggled].every((permission) =>
        subject.permissions.includes(permission)
      )
    )
  }
  return (
    isPermission(toggled) &&
    (readPermissions(record.extra_permissions)?.includes(toggled) === true ||
      subject.permissions.includes(toggled))
  )
}

/**
 * The guards of ADR 0007 §6 on an account's state (`check_state_change`):
 * whether `subject` may deactivate the account or move it to the trash, or
 * activate it or restore it again. Not one's own account, and an account
 * with the `admin` role only with that role. The guards on a credential and on
 * an unlock ask these two first, in the same order as the server
 * ({@link mayIssueCredential}, {@link mayUnlock}).
 *
 * „Végleges törlés” of an account, its anonymisation (ADR 0011 §6), asks the
 * same as the restore. Only the `admin` role is offered it, so here the rule
 * only keeps one's own account out, as the server's defence does.
 *
 * That the last active admin stays active and out of the trash is the
 * server's check alone: only the stored accounts can tell.
 *
 * @param record - the account as stored, with its `email` and its `roles`.
 * @param subject - the signed-in account.
 * @returns whether the guards allow it.
 */
function mayChangeState(
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
): boolean {
  if (record.email === subject.email) {
    return false
  }
  // Roles that cannot be read may hold the admin role.
  const roles = readRoles(record.roles)
  return subject.is_admin || roles?.includes("admin") === false
}

/**
 * Whether `subject` holds every permission of the account, from its roles and
 * its extra permissions together (ADR 0062 §2,
 * `AccountGrants::holds_every_permission_of`): the one comparison of two
 * accounts' rights, which {@link mayIssueCredential} and {@link mayUnlock}
 * share (ADR 0071 §2), and {@link mayResetTwoFactor} through
 * {@link mayIssueCredential}, as the server's three rules do.
 *
 * The `admin` role is no permission (ADR 0007 §2), so this never asks about
 * it; the rules ask about the role first, with {@link mayChangeState}.
 *
 * @param record - the account as stored, with its `roles` and its
 *   `extra_permissions`.
 * @param subject - the signed-in account.
 * @returns whether `subject` lacks none of the account's permissions.
 */
function holdsEveryPermissionOf(
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
): boolean {
  // The admin role holds every permission (ADR 0007 §2), whatever the account
  // holds.
  if (subject.is_admin) {
    return true
  }
  // Lists that cannot be read may hold a permission that the subject lacks.
  const roles = readRoles(record.roles)
  const extra = readPermissions(record.extra_permissions)
  if (roles === undefined || extra === undefined) {
    return false
  }
  return [...roles.flatMap((role) => ROLE_PERMISSIONS[role]), ...extra].every(
    (permission) => subject.permissions.includes(permission)
  )
}

/**
 * The guards on issuing a credential for an account, such as a reset link
 * (`check_credential_issue`; ADR 0006 §5, ADR 0007 §6, ADR 0062): not for
 * one's own, for an account with the `admin` role only with that role
 * ({@link mayChangeState}), and only for an account none of whose
 * permissions, from its roles and its extra permissions, `subject` lacks
 * ({@link holdsEveryPermissionOf}).
 *
 * @param record - the account as stored, with a `credential` member, its
 *   `roles` and its `extra_permissions`. A question without `credential` is
 *   about the account's fields, which these guards do not hold.
 * @param subject - the signed-in account.
 * @returns whether the guards allow it.
 */
function mayIssueCredential(
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
): boolean {
  return (
    record.credential === undefined ||
    (mayChangeState(record, subject) && holdsEveryPermissionOf(record, subject))
  )
}

/**
 * The guards on clearing an account's sign-in lock, „Zárolás feloldása”
 * (`check_unlock`; ADR 0006 §5, ADR 0007 §6, ADR 0071), the same as on issuing
 * a credential: never one's own, an account with the `admin` role only with
 * that role ({@link mayChangeState}), and only an account none of whose
 * permissions `subject` lacks ({@link holdsEveryPermissionOf}).
 *
 * @param record - the account as stored, with an `unlock` member, its `roles`
 *   and its `extra_permissions`. A question without `unlock` is about the
 *   account's fields, which these guards do not hold.
 * @param subject - the signed-in account.
 * @returns whether the guards allow it.
 */
function mayUnlock(
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
): boolean {
  return (
    record.unlock === undefined ||
    (mayChangeState(record, subject) && holdsEveryPermissionOf(record, subject))
  )
}

/**
 * The guards on resetting an account's two-factor sign-in
 * (`check_two_factor_reset`; ADR 0006 §6): an account with the `admin` role
 * only with that role (ADR 0006 §5, ADR 0007 §6), and, as readings that wait
 * for the maintainer's answer, not one's own, which is turned off on the own
 * account page with the password and a code, and only for an account none of
 * whose permissions `subject` lacks: a reset removes the second factor, so
 * that the account's password alone signs in, and is compared as a
 * credential is (ADR 0062 §2), with {@link holdsEveryPermissionOf} through
 * {@link mayIssueCredential}.
 *
 * @param record - the account as stored, with a `totp_reset` member, its
 *   `roles` and its `extra_permissions`. A question without `totp_reset` is
 *   about the account's fields, which these guards do not hold.
 * @param subject - the signed-in account.
 * @returns whether the guards allow it.
 */
function mayResetTwoFactor(
  record: Readonly<Record<string, unknown>>,
  subject: AccessSubject
): boolean {
  if (record.totp_reset === undefined) {
    return true
  }
  // The guards of a credential, in their order, which the Rust rule shares
  // but for the code of one's own account (`check_two_factor_reset`).
  return mayIssueCredential({ ...record, credential: true }, subject)
}

/**
 * The actions on a post that the writer lock covers (ADR 0018 §1.2,
 * "Removing published posts"): every change of a published post, its move to
 * the trash and its restore included. Reading it and its history are not.
 */
const POST_LOCKED_ACTIONS: ReadonlySet<string> = new Set([
  "edit",
  "delete",
  "restore",
])

/**
 * The record-level rules, by ra-core resource name: the admin's mirror of
 * the rules in `src/domain/authz.rs` (ADR 0007 §5, §7).
 *
 * - `posts`: a published post is edited, moved to the trash and restored
 *   only with `publish posts`, the writer lock (`may_edit_post`; ADR 0018
 *   §1.2), which {@link POST_LOCKED_ACTIONS} lists the actions of. A post in
 *   the trash keeps its `published`, so „Visszaállítás” asks about the
 *   post as it was.
 * - `users`: {@link mayToggle}, which the edit page asks about each role and
 *   permission of its checklists (`resources/users/GrantInputs.tsx`) and
 *   „Deaktiválás” and „Aktiválás” about the state
 *   (`resources/users/AccountStateButtons.tsx`), and
 *   {@link mayIssueCredential}, which `resources/users/CredentialButtons.tsx`
 *   asks for a reset link and a temporary password alike,
 *   {@link mayUnlock}, which „Zárolás feloldása”
 *   (`resources/users/SignInLock.tsx`) asks, and {@link mayResetTwoFactor},
 *   which `resources/users/TwoFactorReset.tsx` asks. Each lets a question
 *   through that is not its own. „Törlés”, „Visszaállítás” and „Végleges
 *   törlés”, which anonymises an account (`resources/trash/`), ask
 *   {@link mayChangeState}.
 *
 * A rule comes with the same rule in Rust and the cases with a record in
 * `tests/fixtures/authz_cases.json`; `./authz-cases.test.ts` fails for a rule
 * without such a case.
 *
 * ra-core caches each answer under the record's id only (`useCanAccess`'s
 * query key holds `recordId`, not the record), so a rule that reads a field
 * that can change, such as a post's `published`, keeps its old answer for
 * that record until the question is asked again. A screen that shows such a
 * field calls `invalidateAccessChecks` (`./access-checks.ts`) once it renders
 * the changed record, as the post form does, and tests it. In the save's
 * `onSuccess` it would be too early: the question would be asked with the
 * record of the last render.
 */
export const RECORD_RULES: Readonly<Record<string, RecordRule>> = {
  posts: (action, record, { permissions }) =>
    !POST_LOCKED_ACTIONS.has(action) ||
    record.published !== true ||
    permissions.includes("publish posts"),
  users: (action, record, subject) => {
    switch (action) {
      case "edit":
        return (
          mayIssueCredential(record, subject) &&
          mayResetTwoFactor(record, subject) &&
          mayToggle(record, subject) &&
          mayUnlock(record, subject)
        )
      case "delete":
      case "restore":
      case "purge":
        return mayChangeState(record, subject)
      default:
        return true
    }
  },
}

/**
 * Whether `value` is a record that a rule can read: a plain object, not
 * `null` and not an array.
 *
 * @param value - the `record` of an access question.
 * @returns `true` for a plain object.
 */
function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
}

/**
 * Answers an access question from the account's `/auth/me` answer.
 *
 * @param subject - the signed-in account, as `/auth/me` answered it.
 * @param question - what ra-core asks: the action, the resource and, if
 *   any, the record.
 * @param rules - the record-level rules; {@link RECORD_RULES} in the
 *   application, probe rules in the tests.
 * @returns `true` when the access map lists the action for the resource and
 *   the resource's record-level rule, if it has one and a record is given,
 *   allows the record. An action this build does not know (ra-core may ask
 *   for `export` or `clone`) and a resource the map does not list are
 *   refused: deny by default (ADR 0007 §5). A record that is not a plain
 *   object is treated as no record, so only the access map answers.
 */
export function decideAccess(
  subject: AccessSubject,
  question: AccessQuestion,
  rules: Readonly<Record<string, RecordRule>> = RECORD_RULES
): boolean {
  const { action, resource, record } = question
  if (
    !isAccessAction(action) ||
    !accessActionsOf(subject.access, resource).includes(action)
  ) {
    return false
  }
  // `Object.hasOwn`: a resource named like a prototype member has no rule.
  if (isRecord(record) && Object.hasOwn(rules, resource)) {
    return rules[resource](action, record, subject)
  }
  return true
}
