/**
 * „Fiókom” in the header's user menu, the way to the own account's page
 * (parity AUTH-07; ADR 0006 §7).
 */
import { UserRound } from "lucide-react"
import { LinkBase, useBasename } from "ra-core"

import { ACCOUNT_PATH } from "@/auth/AccountPage"
import { DropdownMenuItem } from "@/components/ui/dropdown-menu"
import { useT } from "@/i18n/keys"

/**
 * The menu item, a link to the account page, built as
 * `ChangePasswordMenuItem` is.
 */
export function AccountMenuItem() {
  const t = useT()
  const basename = useBasename()
  return (
    <DropdownMenuItem
      className="cursor-pointer"
      render={<LinkBase to={`${basename}${ACCOUNT_PATH}`} />}
    >
      <UserRound />
      {t("auth.account.title")}
    </DropdownMenuItem>
  )
}
