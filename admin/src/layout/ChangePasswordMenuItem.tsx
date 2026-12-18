/**
 * „Jelszó módosítása” in the header's user menu. The own account's page links
 * to the same password change (ADR 0006 §6).
 */
import { KeyRound } from "lucide-react"
import { LinkBase, useBasename } from "ra-core"

import { CHANGE_PASSWORD_PATH } from "@/auth/ChangePasswordPage"
import { DropdownMenuItem } from "@/components/ui/dropdown-menu"
import { useT } from "@/i18n/keys"

/**
 * The menu item, a link to the password page. The menu closes on the click by
 * itself. `LinkBase` does not add the admin basename (see `AppFooter.tsx`).
 */
export function ChangePasswordMenuItem() {
  const t = useT()
  const basename = useBasename()
  return (
    <DropdownMenuItem
      className="cursor-pointer"
      render={<LinkBase to={`${basename}${CHANGE_PASSWORD_PATH}`} />}
    >
      <KeyRound />
      {t("auth.change_password.title")}
    </DropdownMenuItem>
  )
}
