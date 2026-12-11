/**
 * The data-provider handlers of the admin accounts, „felhasználók” (parity
 * RBAC-02, NEW-10): the generic list, write and history handlers over
 * `/api/admin/users`, with the reader of one account, the request of a save,
 * and the list's filter names; the issue of a reset link and of a temporary
 * password (ADR 0006 §5); the steps that deactivate an account and activate
 * it; the reset of its two-factor sign-in (ADR 0006 §6); the account's
 * sign-in lock and „Zárolás feloldása” (ADR 0006 §5, ADR 0023 §3); and the
 * trash (ADR 0011 §3, §8): the delete and the restore of one account and of
 * the list's selected rows, and the permanent delete, `purge`, which
 * anonymises the account on the server: its row stays, as „Törölt
 * felhasználó #<id>”, without the person's data (ADR 0011 §6). Its answer is
 * the empty `204` of every purge.
 */
import { HttpError, type Identifier } from "ra-core"

import { errorCodeKey } from "@/api/error-envelope"
import { isPermission, isRole, readPermissions, readRoles } from "@/auth/authz"
import type { ResetLinkResponse } from "@/bindings/ResetLinkResponse"
import type { Role } from "@/bindings/Role"
import type { SignInLockResponse } from "@/bindings/SignInLockResponse"
import type { TemporaryPasswordResponse } from "@/bindings/TemporaryPasswordResponse"
import type { UserEditRequest } from "@/bindings/UserEditRequest"
import type { UserRequest } from "@/bindings/UserRequest"
import type { UserResponse } from "@/bindings/UserResponse"
import type { VersionRequest } from "@/bindings/VersionRequest"
import type { AccountStateParams } from "@/data-provider/account-state-methods"
import type {
  DataProviderContext,
  ResourceHandlers,
} from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId, recordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion, noteOwnSave, ownVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
  takeBulkStep,
} from "@/data-provider/trash-handlers"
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
 *   binding's type (`version` a version, `isVersion`) and names only roles
 *   and permissions this build knows, and with `deleted`, which only the list
 *   of the trash sends, when it is a deletion; otherwise `undefined`.
 */
export function parseUser(value: unknown): UserResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const row = value as Record<string, unknown>
  const {
    id,
    name,
    email,
    active,
    totp_enabled,
    last_login_at,
    deleted_at,
    version,
    deleted,
  } = row
  const roles = readRoles(row.roles)
  const extra_permissions = readPermissions(row.extra_permissions)
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    typeof email !== "string" ||
    roles === undefined ||
    extra_permissions === undefined ||
    typeof active !== "boolean" ||
    typeof totp_enabled !== "boolean" ||
    !(last_login_at === null || isInstant(last_login_at)) ||
    !(deleted_at === null || isInstant(deleted_at)) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const user = {
    id,
    name,
    email,
    roles,
    extra_permissions,
    active,
    totp_enabled,
    last_login_at,
    deleted_at,
    version,
  }
  if (deleted === undefined) {
    return user
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...user, deleted: deletion }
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
 * Reads the answer to the read of an account's sign-in lock, or to its
 * unlock.
 *
 * @param value - the answer's body.
 * @returns the lock's end, or `null` for an account that is not locked; or
 *   `undefined` for anything else, a member besides `locked_until` included.
 */
export function parseSignInLock(
  value: unknown
): SignInLockResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const answer = value as Record<string, unknown>
  const { locked_until } = answer
  if (Object.keys(answer).length !== 1) {
    return undefined
  }
  return locked_until === null || isInstant(locked_until)
    ? { locked_until }
    : undefined
}

/**
 * Reads the answer to the issue of a temporary password.
 *
 * @param value - the answer's body.
 * @returns the password and its expiry, or `undefined` for anything else,
 *   an empty password included: nobody could sign in with it.
 */
export function parseTemporaryPassword(
  value: unknown
): TemporaryPasswordResponse | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { password, expires_at } = value as Record<string, unknown>
  return typeof password === "string" &&
    password !== "" &&
    isInstant(expires_at)
    ? { password, expires_at }
    : undefined
}

/**
 * Sends the read of an account's sign-in lock, or its unlock, and reads the
 * answer.
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param id - the account's id.
 * @param step - `sign-in-lock`, the read, which passes `signal` on, or
 *   `unlock`, which posts.
 * @param signal - ra-core's abort signal of the read, if it passed one.
 * @returns the lock as the server answered it.
 * @throws as `requestJson` and `recordPath` do, and
 *   {@link UnreadableAnswerError} for an answer that is not a lock.
 */
async function sendLockRequest(
  context: DataProviderContext,
  id: Identifier,
  step: "sign-in-lock" | "unlock",
  signal?: AbortSignal
): Promise<{ data: SignInLockResponse }> {
  const target = `${recordPath(USERS_PATH, id)}/${step}`
  // The unlock reads no body; the empty one makes it a POST. It states no
  // version, unlike `takeStateStep`, and notes no own save: it moves no
  // version of the account (ADR 0064 §4, `SignInLock.tsx`).
  const { status, body } =
    step === "unlock"
      ? await requestJson(context, target, undefined, {})
      : await requestJson(context, target, signal)
  const data = parseSignInLock(body)
  if (data === undefined) {
    throw new UnreadableAnswerError(`${context.apiBaseUrl}${target}`, status)
  }
  return { data }
}

/**
 * Issues a credential for an account: `POST /users/{id}/<path>`, which reads no
 * body.
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param id - the account's id.
 * @param path - the route's last segment, `reset-link` or
 *   `temporary-password`.
 * @param parse - the reader of its answer.
 * @returns the answer, which holds the credential.
 * @throws as `requestJson` and `recordPath` do, and
 *   {@link UnreadableAnswerError} for an answer that `parse` refuses.
 */
async function issueCredential<Answer>(
  context: DataProviderContext,
  id: Identifier,
  path: "reset-link" | "temporary-password",
  parse: (value: unknown) => Answer | undefined
): Promise<{ data: Answer }> {
  const target = `${recordPath(USERS_PATH, id)}/${path}`
  // The route reads no body; the empty one makes it a POST.
  const { status, body } = await requestJson(context, target, undefined, {})
  const data = parse(body)
  if (data === undefined) {
    throw new UnreadableAnswerError(`${context.apiBaseUrl}${target}`, status)
  }
  return { data }
}

/**
 * Deactivates one account, or activates it.
 *
 * @param context - the provider's context, whose `request` sends it.
 * @param params - the account's id, and the version of it that the screen
 *   shows.
 * @param step - the step, as the route names it.
 * @returns the account as stored afterwards.
 * @throws as `requestJson` and `recordPath` do, and
 *   {@link UnreadableAnswerError} for an answer that is not an account.
 */
async function takeStateStep(
  context: DataProviderContext,
  { id, version }: AccountStateParams,
  step: "activate" | "deactivate"
): Promise<{ data: UserResponse }> {
  const account = recordId(id)
  if (account === undefined) {
    throw new HttpError(errorCodeKey("not_found"), 404, null)
  }
  const target = `${USERS_PATH}/${account}/${step}`
  // Based on what the screen shows, or on this page's own step since
  // (`stale-save.ts`); the server refuses it over anyone else's save.
  const sent: VersionRequest = {
    version: ownVersion(USERS_PATH, account, version),
  }
  const { status, body } = await requestJson(context, target, undefined, sent)
  const data = parseUser(body)
  if (data === undefined) {
    throw new UnreadableAnswerError(`${context.apiBaseUrl}${target}`, status)
  }
  // The server compares the version on every single step, one that changes
  // nothing included (ADR 0064 §3): an answer is either this step's own save
  // or the version that it sent, which notes nothing. So another person's
  // version is never noted as this page's.
  noteOwnSave(USERS_PATH, data.id, sent.version, data.version)
  return { data }
}

/**
 * Builds the accounts' handlers.
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `restore`, `purge`, `trashMany` and `restoreMany`, the history
 *   methods, `issueResetLink`, `issueTemporaryPassword` and the steps of the
 *   accounts' state, `resetTwoFactor`, and `getSignInLock` and `unlock`, for
 *   `users`.
 */
export function createUserHandlers(): ResourceHandlers {
  const resource = { path: USERS_PATH, parseRow: parseUser }
  const trash = createTrashHandlers(resource)
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({
      ...resource,
      toRequest: userRequest,
      toUpdateRequest: userEditRequest,
    }),
    delete: trash.delete,
    restore: trash.restore,
    // The anonymisation, at `POST /users/{id}/purge`.
    purge: trash.purge,
    trashMany: trash.trashMany,
    restoreMany: trash.restoreMany,
    ...createHistoryHandlers(USERS_PATH),
    issueResetLink: ({ id }, context) =>
      issueCredential(context, id, "reset-link", parseResetLink),
    issueTemporaryPassword: ({ id }, context) =>
      issueCredential(
        context,
        id,
        "temporary-password",
        parseTemporaryPassword
      ),
    async resetTwoFactor({ id }, context) {
      const target = `${recordPath(USERS_PATH, id)}/totp-reset`
      // The route reads no body; the empty one makes it a POST. An account
      // event states no version and changes none, so nothing is noted.
      const { status, body } = await requestJson(context, target, undefined, {})
      const data = parseUser(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    activate: (params, context) => takeStateStep(context, params, "activate"),
    deactivate: (params, context) =>
      takeStateStep(context, params, "deactivate"),
    deactivateMany: ({ records }, context) =>
      takeBulkStep(context, `${USERS_PATH}/bulk-deactivate`, records, {
        ids: records.map(({ id }) => id),
      }),
    getSignInLock: ({ id, signal }, context) =>
      sendLockRequest(context, id, "sign-in-lock", signal),
    unlock: ({ id }, context) => sendLockRequest(context, id, "unlock"),
  }
}
