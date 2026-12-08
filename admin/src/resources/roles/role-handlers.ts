/**
 * The data-provider handler of the roles, „szerepkörök” (parity RBAC-03): the
 * fixed list `GET /api/admin/roles`, with the reader of one role.
 *
 * The list is read-only, because the server's code defines the roles
 * (ADR 0007 §3), and asks for `edit users` (§4).
 */
import { isRole, readPermissions } from "@/auth/authz"
import type { RoleResponse } from "@/bindings/RoleResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createFixedListHandlers, isCount } from "@/data-provider/list-handlers"

/** The ra-core resource name of the roles, as the access map names it. */
export const ROLES_RESOURCE = "roles"

/** The roles' path below the admin API. */
export const ROLES_PATH = "/roles"

/**
 * Reads one role of an answer.
 *
 * @param value - one row of the list's `data`.
 * @returns the role, with exactly the binding's fields, when each has the
 *   binding's type and names only roles and permissions this build knows;
 *   otherwise `undefined`.
 */
export function parseRole(value: unknown): RoleResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, permissions, user_count } = value as Record<string, unknown>
  const granted = readPermissions(permissions)
  if (
    !isRecordId(id) ||
    !isRole(name) ||
    granted === undefined ||
    !isCount(user_count)
  ) {
    return undefined
  }
  return { id, name, permissions: granted, user_count }
}

/**
 * Builds the roles' handler.
 *
 * @returns `getList` for `roles`.
 */
export function createRoleHandlers(): ResourceHandlers {
  return createFixedListHandlers({ path: ROLES_PATH, parseRow: parseRole })
}
