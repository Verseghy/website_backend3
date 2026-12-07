/**
 * The „Szerepkörök” list (parity RBAC-03): the four roles, what each grants,
 * and how many accounts hold it.
 *
 * Read-only, because the roles are defined in the server's code (ADR 0007
 * §3): no create button, no selection, and a row opens nothing. The list is
 * fixed and answered whole, so it has no pagination and no sortable header
 * (`createFixedListHandlers`).
 */
import type { RoleResponse } from "@/bindings/RoleResponse"
import { DataTable } from "@/components/admin"
import { useT } from "@/i18n/keys"
import { PermissionBadges } from "@/resources/authz-badges"
import { ResourceList } from "@/resources/ResourceList"

/**
 * The list screen of the `roles` resource.
 *
 * @returns the list page.
 */
export function RoleList() {
  const t = useT()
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
        <DataTable.NumberCol<RoleResponse>
          source="user_count"
          disableSort
          locales="hu-HU"
        />
      </DataTable>
    </ResourceList>
  )
}
