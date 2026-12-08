/**
 * The data-provider handlers of the admin accounts, „felhasználók” (parity
 * RBAC-02, NEW-10): the generic list handlers of the shared admin list
 * contract over `GET /api/admin/users`, with the reader of one account, and
 * the list's filter names.
 */
import { readPermissions, readRoles } from "@/auth/authz"
import type { Role } from "@/bindings/Role"
import type { UserResponse } from "@/bindings/UserResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { isInstant } from "@/i18n/dates"

/** The ra-core resource name of the accounts, as the access map names it. */
export const USERS_RESOURCE = "users"

/** The accounts' path below the admin API. */
export const USERS_PATH = "/users"

/** The filters beside the search box, as `domain::users::LIST` names them. */
export const USER_FILTERS = {
  /** The accounts that hold a role. */
  role: "role",
  /** The accounts that were given a permission beside their roles. */
  extraPermission: "extra_permission",
  /** `true`: the accounts that never signed in. */
  neverSignedIn: "never_signed_in",
  /** The accounts whose last sign-in was before a day. */
  lastLoginBefore: "last_login_before",
} as const

/**
 * The query string that opens the account list filtered by a role, as ra-core
 * reads a list's filters from the address.
 *
 * @param role - the role.
 * @returns the query string, with its `?`.
 */
export function usersWithRoleSearch(role: Role): string {
  const filter = JSON.stringify({ [USER_FILTERS.role]: role })
  return `?${new URLSearchParams({ filter }).toString()}`
}

/**
 * Reads one account of an answer.
 *
 * @param value - one row of a list's `data`, or a record answer's body.
 * @returns the account, with exactly the binding's fields, when each has the
 *   binding's type and names only roles and permissions this build knows;
 *   otherwise `undefined`.
 */
export function parseUser(value: unknown): UserResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const row = value as Record<string, unknown>
  const { id, name, email, active, last_login_at, deleted_at } = row
  const roles = readRoles(row.roles)
  const extra_permissions = readPermissions(row.extra_permissions)
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    typeof email !== "string" ||
    roles === undefined ||
    extra_permissions === undefined ||
    typeof active !== "boolean" ||
    !(last_login_at === null || isInstant(last_login_at)) ||
    !(deleted_at === null || isInstant(deleted_at))
  ) {
    return undefined
  }
  return {
    id,
    name,
    email,
    roles,
    extra_permissions,
    active,
    last_login_at,
    deleted_at,
  }
}

/**
 * Builds the accounts' handlers.
 *
 * @returns the read methods for `users`.
 */
export function createUserHandlers(): ResourceHandlers {
  return createListHandlers({ path: USERS_PATH, parseRow: parseUser })
}
