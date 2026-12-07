/**
 * The data-provider handler of the permissions, „jogosultságok” (parity
 * RBAC-04): the fixed list `GET /api/admin/permissions`, with the reader of
 * one permission.
 *
 * The list is read-only, because the server's code defines the permissions
 * (ADR 0007 §3), and asks for `edit users` (§4). A permission's record id is
 * its identifier, such as `edit posts`.
 */
import { isPermission, readRoles } from "@/auth/authz"
import type { PermissionResponse } from "@/bindings/PermissionResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createFixedListHandlers, isCount } from "@/data-provider/list-handlers"

/** The ra-core resource name of the permissions, as the access map names it. */
export const PERMISSIONS_RESOURCE = "permissions"

/** The permissions' path below the admin API. */
export const PERMISSIONS_PATH = "/permissions"

/**
 * Reads one permission of an answer.
 *
 * @param value - one row of the list's `data`.
 * @returns the permission, with exactly the binding's fields, when each has
 *   the binding's type and names only roles and permissions this build
 *   knows; otherwise `undefined`.
 */
export function parsePermission(
  value: unknown
): PermissionResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, roles, extra_user_count } = value as Record<string, unknown>
  const granting = readRoles(roles)
  if (
    !isPermission(id) ||
    granting === undefined ||
    !isCount(extra_user_count)
  ) {
    return undefined
  }
  return { id, roles: granting, extra_user_count }
}

/**
 * Builds the permissions' handler.
 *
 * @returns `getList` for `permissions`.
 */
export function createPermissionHandlers(): ResourceHandlers {
  return createFixedListHandlers({
    path: PERMISSIONS_PATH,
    parseRow: parsePermission,
  })
}
