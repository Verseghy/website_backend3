/**
 * The „Jogosultságok” list (parity RBAC-04): the sixteen permissions, the
 * roles that grant each, and how many accounts hold it as an extra grant
 * („egyéni jogosultság”, ADR 0007 §3).
 *
 * Read-only, because the permissions are defined in the server's code: no
 * create button, no selection, and a row opens nothing. The list is fixed
 * and answered whole, so it has no pagination and no sortable header
 * (`createFixedListHandlers`).
 */
import type { PermissionResponse } from "@/bindings/PermissionResponse"
import { DataTable } from "@/components/admin"
import { useT } from "@/i18n/keys"
import { RoleBadges } from "@/resources/authz-badges"
import { ResourceList } from "@/resources/ResourceList"

/**
 * The list screen of the `permissions` resource.
 *
 * @returns the list page.
 */
export function PermissionList() {
  const t = useT()
  return (
    <ResourceList<PermissionResponse> pagination={false}>
      <DataTable<PermissionResponse> rowClick={false} bulkActionButtons={false}>
        <DataTable.Col<PermissionResponse>
          source="id"
          disableSort
          render={({ id }) => t(`enums.permission.${id}`)}
        />
        <DataTable.Col<PermissionResponse>
          source="roles"
          disableSort
          render={({ roles }) => <RoleBadges roles={roles} />}
        />
        <DataTable.NumberCol<PermissionResponse>
          source="extra_user_count"
          disableSort
          locales="hu-HU"
        />
      </DataTable>
    </ResourceList>
  )
}
