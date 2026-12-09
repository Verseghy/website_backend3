/**
 * The data-provider handlers of the admin accounts, „felhasználók” (parity
 * RBAC-02, NEW-10): the generic list, write and history handlers over
 * `/api/admin/users`, with the reader of one account, the request of a save,
 * and the list's filter names; and the issue of a reset link (ADR 0006 §5).
 */
import { isPermission, isRole, readPermissions, readRoles } from "@/auth/authz"
import type { ResetLinkResponse } from "@/bindings/ResetLinkResponse"
import type { Role } from "@/bindings/Role"
import type { UserEditRequest } from "@/bindings/UserEditRequest"
import type { UserRequest } from "@/bindings/UserRequest"
import type { UserResponse } from "@/bindings/UserResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"
import { isInstant } from "@/i18n/dates"
import { filterSearch } from "@/resources/list-link"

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
  return filterSearch({ [USER_FILTERS.role]: role })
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
 * The request that creates an account, from the account form's values.
 *
 * @param data - ra-core's form values. The server would refuse any other
 *   member of them (SHR-10).
 * @returns the DTO's two members and nothing else, as typed: the server trims
 *   and checks them. An emptied one (`null`) is sent as `""`, which the server
 *   refuses at that field.
 */
export function userRequest(
  data: Readonly<Record<string, unknown>>
): UserRequest {
  const { name, email } = data
  return {
    name: typeof name === "string" ? name : "",
    email: typeof email === "string" ? email : "",
  }
}

/**
 * The request that updates an account, from the account form's values.
 *
 * @param data - ra-core's form values: the four fields and the rest of the
 *   record, which the server would refuse (SHR-10).
 * @returns the DTO's four members and nothing else. The server replaces both
 *   lists, so the form always holds them whole.
 * @throws {TypeError} for values without one of the lists: an empty one in its
 *   place would take everything from the account.
 */
export function userEditRequest(
  data: Readonly<Record<string, unknown>>
): UserEditRequest {
  const { roles, extra_permissions } = data
  if (!Array.isArray(roles) || !Array.isArray(extra_permissions)) {
    throw new TypeError(
      "an account is saved with its roles and extra_permissions; read the record first"
    )
  }
  return {
    ...userRequest(data),
    roles: roles.filter(isRole),
    extra_permissions: extra_permissions.filter(isPermission),
  }
}

/**
 * Reads the answer to the issue of a reset link.
 *
 * @param value - the answer's body.
 * @returns the link and its expiry, or `undefined` for anything else.
 */
export function parseResetLink(value: unknown): ResetLinkResponse | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { link, expires_at } = value as Record<string, unknown>
  return typeof link === "string" && isInstant(expires_at)
    ? { link, expires_at }
    : undefined
}

/**
 * Builds the accounts' handlers.
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the history
 *   methods and `issueResetLink` for `users`.
 */
export function createUserHandlers(): ResourceHandlers {
  const resource = { path: USERS_PATH, parseRow: parseUser }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({
      ...resource,
      toRequest: userRequest,
      toUpdateRequest: userEditRequest,
    }),
    ...createHistoryHandlers(USERS_PATH),
    async issueResetLink({ id }, context) {
      const target = `${recordPath(USERS_PATH, id)}/reset-link`
      // The route reads no body; the empty one makes it a POST.
      const { status, body } = await requestJson(context, target, undefined, {})
      const data = parseResetLink(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
  }
}
