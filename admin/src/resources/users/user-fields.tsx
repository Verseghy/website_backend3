/**
 * An account's state and last sign-in as the list and the account's page show
 * them (parity RBAC-02, NEW-10), and what the questions of an account's
 * delete and permanent delete say will happen.
 */
import type { UserResponse } from "@/bindings/UserResponse"
import { Badge } from "@/components/ui/badge"
import { formatInstant } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import type { DeleteConsequence } from "@/resources/trash/TrashButtons"

/**
 * What „Törlés” of accounts does: the move to the trash, and the end of their
 * sessions, as a deactivation (ADR 0006 §7, ADR 0011 §3).
 */
export const ACCOUNT_DELETE: DeleteConsequence = {
  one: "trash.delete.account_consequence",
  many: "trash.delete.account_consequence_many",
}

/**
 * What „Végleges törlés” of an account does: its anonymisation (ADR 0011 §6).
 * The account stays as „Törölt felhasználó #<id>”, so that its work keeps
 * its author, without its address, credentials, roles, grants and earlier
 * versions. The question gives the record's `id`.
 */
export const ACCOUNT_PURGE: MessageKey = "trash.purge.account_consequence"

/**
 * Shows whether an account is active, deactivated or in the trash, in words
 * as well as in colour (ADR 0006 §7).
 *
 * @param props.user - the account.
 * @returns the badge.
 */
export function UserStatusBadge({ user }: { readonly user: UserResponse }) {
  const t = useT()
  if (user.deleted_at !== null) {
    return <Badge variant="destructive">{t("enums.user_status.trashed")}</Badge>
  }
  return user.active ? (
    <Badge variant="secondary">{t("enums.user_status.active")}</Badge>
  ) : (
    <Badge variant="destructive">{t("enums.user_status.inactive")}</Badge>
  )
}

/**
 * Shows when an account last signed in to backend3, in Budapest time.
 *
 * @param props.user - the account.
 * @returns the time, or the words for an account that never signed in.
 */
export function LastLogin({ user }: { readonly user: UserResponse }) {
  const t = useT()
  return user.last_login_at === null ? (
    <span className="text-muted-foreground">
      {t("resources.users.fields.never_signed_in")}
    </span>
  ) : (
    <time dateTime={user.last_login_at} className="whitespace-nowrap">
      {formatInstant(user.last_login_at)}
    </time>
  )
}
