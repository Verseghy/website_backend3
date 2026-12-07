/**
 * An account's page (parity RBAC-02, NEW-10): what the list shows of it, read
 * only. It also opens for an account in the trash, which the list leaves out,
 * and says so: other records keep naming the account (ADR 0006 §7).
 */
import type { UserResponse } from "@/bindings/UserResponse"
import { RecordField, Show } from "@/components/admin"
import { PermissionBadges, RoleBadges } from "@/resources/authz-badges"

import { LastLogin, UserStatusBadge } from "./user-fields"

/**
 * The show screen of the `users` resource.
 *
 * @returns the account's page.
 */
export function UserShow() {
  return (
    <Show>
      <div className="flex flex-col gap-4">
        <RecordField<UserResponse> source="name" />
        <RecordField<UserResponse> source="email" />
        <RecordField<UserResponse>
          source="roles"
          render={({ roles }) => <RoleBadges roles={roles} />}
        />
        <RecordField<UserResponse>
          source="extra_permissions"
          render={({ extra_permissions }) => (
            <PermissionBadges permissions={extra_permissions} />
          )}
        />
        <RecordField<UserResponse>
          source="status"
          render={(user) => <UserStatusBadge user={user} />}
        />
        <RecordField<UserResponse>
          source="last_login_at"
          render={(user) => <LastLogin user={user} />}
        />
      </div>
    </Show>
  )
}
