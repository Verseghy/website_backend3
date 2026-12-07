/**
 * The „Szerepkörök” list (parity RBAC-03): the four roles, what each grants,
 * and how many accounts hold it.
 *
 * Read-only, because the roles are defined in the server's code (ADR 0007
 * §3): no create button, no selection, and a row opens nothing. The list is
 * fixed and answered whole, so it has no pagination and no sortable header
 * (`createFixedListHandlers`).
 *
 * The number of accounts links to the „Felhasználók” list filtered by the
 * role, which shows those accounts. Both lists ask for `edit users`, so the
 * link never leads to a refused page.
 */
import { LinkBase, useCreatePath } from "ra-core"

import type { RoleResponse } from "@/bindings/RoleResponse"
import { DataTable } from "@/components/admin"
import { useT } from "@/i18n/keys"
import { PermissionBadges } from "@/resources/authz-badges"
import { ResourceList } from "@/resources/ResourceList"
import {
  USERS_RESOURCE,
  usersWithRoleSearch,
} from "@/resources/users/user-handlers"

/**
 * The list screen of the `roles` resource.
 *
 * @returns the list page.
 */
export function RoleList() {
  const t = useT()
  const createPath = useCreatePath()
  const usersPath = createPath({ resource: USERS_RESOURCE, type: "list" })
  return (
    <ResourceList<RoleResponse> pagination={false}>
      <DataTable<RoleResponse> rowClick={false} bulkActionButtons={false}>
        <DataTable.Col<RoleResponse>
          source="name"
          disableSort
          render={({ name }) => t(`enums.role.${name}`)}
        />
        <DataTable.Col<RoleResponse>
          source="permissions"
          disableSort
          render={({ permissions }) => (
            <PermissionBadges permissions={permissions} />
          )}
        />
        <DataTable.Col<RoleResponse>
          source="user_count"
          disableSort
          headerClassName="text-right"
          cellClassName="text-right"
          render={({ name, user_count }) => (
            <LinkBase
              to={`${usersPath}${usersWithRoleSearch(name)}`}
              className="underline underline-offset-4"
            >
              {user_count.toLocaleString("hu-HU")}
            </LinkBase>
          )}
        />
      </DataTable>
    </ResourceList>
  )
}
