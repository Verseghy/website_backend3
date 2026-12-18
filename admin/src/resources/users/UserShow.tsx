/**
 * An account's page (parity RBAC-02, NEW-10): what the list shows of it, read
 * only, with whether its two-factor sign-in is on (parity NEW-09), and
 * „Jelszó-visszaállító link”, „Ideiglenes jelszó”, „Kétlépcsős azonosítás
 * alaphelyzetbe állítása”, „Deaktiválás” or „Aktiválás”, „Törlés” and
 * „Szerkesztés” beside the title, and its sign-in lock with „Zárolás
 * feloldása” (`SignInLock.tsx`). It also opens for an account in the trash,
 * which the list shows only under „Lomtár”, and says so: other records keep
 * naming the account (ADR 0006 §7). Such an account cannot be edited and gets
 * neither a credential, nor the reset, nor a state button, nor „Törlés”; it
 * is restored from the list's trash, and shows no sign-in lock.
 */
import { useRecordContext } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { UserResponse } from "@/bindings/UserResponse"
import { RecordField, Show } from "@/components/admin"
import { PermissionBadges, RoleBadges } from "@/resources/authz-badges"
import { MoveToTrashButton } from "@/resources/trash/TrashButtons"

import { AccountStateButton } from "./AccountStateButtons"
import { ResetLinkButton, TemporaryPasswordButton } from "./CredentialButtons"
import { SignInLockField } from "./SignInLock"
import { TwoFactorResetButton, TwoFactorStatus } from "./TwoFactorReset"
import { ACCOUNT_DELETE, LastLogin, UserStatusBadge } from "./user-fields"

/**
 * „Törlés” and „Szerkesztés”, the second as the kit's `Show` has it.
 *
 * @returns the buttons, each for an account that may take its step; nothing
 *   for an account in the trash.
 */
function LiveActions() {
  const user = useRecordContext<UserResponse>()
  return user?.deleted_at === null ? (
    <>
      <MoveToTrashButton leadsToList consequence={ACCOUNT_DELETE} />
      <CanAccessEditButton />
    </>
  ) : null
}

/**
 * The show screen of the `users` resource.
 *
 * @returns the account's page.
 */
export function UserShow() {
  return (
    <Show
      actions={
        <div className="flex flex-wrap justify-end gap-2">
          <ResetLinkButton />
          <TemporaryPasswordButton />
          <TwoFactorResetButton />
          <AccountStateButton />
          <LiveActions />
        </div>
      }
    >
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
        <SignInLockField />
        <RecordField<UserResponse>
          source="totp_enabled"
          render={(user) => <TwoFactorStatus user={user} />}
        />
      </div>
    </Show>
  )
}
