/**
 * Roles and permissions as rows of badges with their Hungarian display names
 * (`enums.role` and `enums.permission` of `hu.ts`, ADR 0021 §6).
 *
 * The badges are list items, so a screen reader says how many there are, and
 * they wrap inside their table cell: the admin role has sixteen.
 */
import type { ReactNode } from "react"

import type { Permission } from "@/bindings/Permission"
import type { Role } from "@/bindings/Role"
import { Badge } from "@/components/ui/badge"
import { useT } from "@/i18n/keys"

/**
 * The list that wraps the badges.
 *
 * @param props.children - one `<li>` per badge.
 * @returns the list.
 */
function BadgeList({ children }: { readonly children: ReactNode }) {
  return <ul className="flex flex-wrap gap-1">{children}</ul>
}

/**
 * Shows roles by their Hungarian names.
 *
 * @param props.roles - the roles, each once, in the order to show them.
 * @returns one badge per role.
 */
export function RoleBadges({ roles }: { readonly roles: readonly Role[] }) {
  const t = useT()
  return (
    <BadgeList>
      {roles.map((role) => (
        <li key={role}>
          <Badge variant="secondary">{t(`enums.role.${role}`)}</Badge>
        </li>
      ))}
    </BadgeList>
  )
}

/**
 * Shows permissions by their Hungarian names.
 *
 * @param props.permissions - the permissions, each once, in the order to
 *   show them.
 * @returns one badge per permission.
 */
export function PermissionBadges({
  permissions,
}: {
  readonly permissions: readonly Permission[]
}) {
  const t = useT()
  return (
    <BadgeList>
      {permissions.map((permission) => (
        <li key={permission}>
          <Badge variant="secondary">
            {t(`enums.permission.${permission}`)}
          </Badge>
        </li>
      ))}
    </BadgeList>
  )
}
