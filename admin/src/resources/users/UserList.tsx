/**
 * The „Felhasználók” list (parity RBAC-02, NEW-10; SHR-02, SHR-03, SHR-04,
 * SHR-05; NEW-05): the live accounts with their roles, extra permissions,
 * state and last sign-in, and, with „Lomtár”, the accounts in the trash, with
 * when and by whom each was deleted. An anonymised account is in neither
 * (ADR 0006 §7).
 *
 * The search box covers the name and the e-mail address. The filter button
 * adds the others (`domain::users::LIST` says what each matches): a role, an
 * extra permission („Egyéni jogosultság”, not one that comes with a role),
 * „Soha nem lépett be”, and a last sign-in before a day. The „Szerepkörök”
 * list links here with its role.
 *
 * A row opens the account's page; so does its name, a link that the keyboard
 * reaches. A name or e-mail address longer than 40 characters is cut
 * (SHR-05); the account's page shows it whole, and leads to its form. „Új”
 * opens the form of a new account.
 *
 * Each live row has „Deaktiválás” or „Aktiválás” (`AccountStateButtons.tsx`)
 * and „Törlés”, and the selected rows can be deactivated or deleted together;
 * a row of the trash has „Visszaállítás”, which brings the account back as
 * active or deactivated as it was, and, for the `admin` role, „Végleges
 * törlés”, which anonymises it (ADR 0011 §6): its question says what stays
 * and what goes (`ACCOUNT_PURGE`), and the account leaves both lists for
 * good. The table is the trash's (`TrashDataTable`), whose selection is of
 * the page on screen and of this tab.
 */
import { LinkBase, useCreatePath, type SortPayload } from "ra-core"
import type { MouseEvent } from "react"

import { KNOWN_PERMISSIONS, KNOWN_ROLES } from "@/auth/authz"
import type { Permission } from "@/bindings/Permission"
import type { Role } from "@/bindings/Role"
import type { UserResponse } from "@/bindings/UserResponse"
import { DataTable, SearchInput, SelectInput } from "@/components/admin"
import { Badge } from "@/components/ui/badge"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { useT, type MessageKey } from "@/i18n/keys"
import { PermissionBadges, RoleBadges } from "@/resources/authz-badges"
import { DateInput } from "@/resources/DateInput"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import {
  AccountStateButton,
  DeactivateSelectedButton,
} from "./AccountStateButtons"
import {
  ACCOUNT_DELETE,
  ACCOUNT_PURGE,
  LastLogin,
  UserStatusBadge,
} from "./user-fields"
import { USERS_RESOURCE, USER_FILTERS } from "./user-handlers"

/**
 * The accounts' default order: by name, A to Zs, as the server orders them
 * when a request names no sort (`domain::users::LIST`).
 */
export const USER_LIST_SORT: SortPayload = { field: "name", order: "ASC" }

/** The choices of the role filter; ra-core translates the names. */
const ROLE_CHOICES = (Object.keys(KNOWN_ROLES) as Role[]).map((role) => ({
  id: role,
  name: `enums.role.${role}` satisfies MessageKey,
}))

/** The choices of the extra-permission filter. */
const PERMISSION_CHOICES = (Object.keys(KNOWN_PERMISSIONS) as Permission[]).map(
  (permission) => ({
    id: permission,
    name: `enums.permission.${permission}` satisfies MessageKey,
  })
)

/**
 * The „Soha nem lépett be” filter: a badge that says the filter is on.
 *
 * Not a switch, whose „off” would ask for `never_signed_in=false`, which the
 * server refuses: the filter menu adds it with its `defaultValue`, and the
 * remove button beside it takes it away.
 *
 * @param props.source - the filter's name, whose field label the badge shows.
 * @param props.defaultValue - read by ra-core's filter menu, from the element.
 * @returns the badge.
 */
function NeverSignedInFilter({
  source,
}: {
  readonly source: typeof USER_FILTERS.neverSignedIn
  readonly defaultValue: true
}) {
  const t = useT()
  return (
    <Badge variant="secondary" className="mt-auto h-9">
      {t(`resources.users.fields.${source}`)}
    </Badge>
  )
}

/**
 * The accounts' filters: the search box and „Lomtár”, and those the button
 * adds, which the server applies to the trash too.
 */
const USER_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
  <SelectInput
    key={USER_FILTERS.role}
    source={USER_FILTERS.role}
    choices={ROLE_CHOICES}
  />,
  <SelectInput
    key={USER_FILTERS.extraPermission}
    source={USER_FILTERS.extraPermission}
    choices={PERMISSION_CHOICES}
  />,
  <NeverSignedInFilter
    key={USER_FILTERS.neverSignedIn}
    source={USER_FILTERS.neverSignedIn}
    defaultValue
  />,
  <DateInput
    key={USER_FILTERS.lastLoginBefore}
    source={USER_FILTERS.lastLoginBefore}
    invalidMessage="errors.invalid_filter"
    filter
  />,
]

/**
 * An account's name, linking to its page.
 *
 * @param props.user - the account.
 * @returns the link.
 */
function UserNameLink({ user }: { readonly user: UserResponse }) {
  const createPath = useCreatePath()
  return (
    <LinkBase
      to={createPath({ resource: USERS_RESOURCE, type: "show", id: user.id })}
      className="underline-offset-4 hover:underline"
      // The row's own click would open the page a second time.
      onClick={(event: MouseEvent) => {
        event.stopPropagation()
      }}
    >
      <TruncatedTextField source="name" />
    </LinkBase>
  )
}

/**
 * „Deaktiválás” of the selected rows, for the trash's table.
 *
 * @param selected - the selected accounts.
 * @returns the button.
 */
function deactivateSelected(selected: readonly UserResponse[]) {
  return <DeactivateSelectedButton users={selected} />
}

/**
 * The list screen of the `users` resource.
 *
 * @returns the list page.
 */
export function UserList() {
  return (
    <ResourceList<UserResponse>
      sort={USER_LIST_SORT}
      filters={USER_LIST_FILTERS}
    >
      <TrashDataTable<UserResponse>
        rowButtons={<AccountStateButton />}
        bulkButtons={deactivateSelected}
        deleteConsequence={ACCOUNT_DELETE}
        purgeConsequence={ACCOUNT_PURGE}
      >
        <DataTable.Col<UserResponse>
          source="name"
          render={(user) => <UserNameLink user={user} />}
        />
        <DataTable.Col<UserResponse>
          source="email"
          field={TruncatedTextField}
        />
        <DataTable.Col<UserResponse>
          source="roles"
          disableSort
          render={({ roles }) => <RoleBadges roles={roles} />}
        />
        <DataTable.Col<UserResponse>
          source="extra_permissions"
          disableSort
          render={({ extra_permissions }) => (
            <PermissionBadges permissions={extra_permissions} />
          )}
        />
        <DataTable.Col<UserResponse>
          source="active"
          render={(user) => <UserStatusBadge user={user} />}
        />
        <DataTable.Col<UserResponse>
          source="last_login_at"
          render={(user) => <LastLogin user={user} />}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
