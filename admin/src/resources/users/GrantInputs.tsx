/**
 * The two checklists of an account's edit page, „Szerepkörök” and „Egyéni
 * jogosultságok” (parity RBAC-01, RBAC-02; ADR 0007 §3, §6).
 *
 * Every role and every permission is a checkbox. One that the signed-in
 * account may not give or take away is locked as it is stored: the page asks
 * `authProvider.canAccess` about each of them, as it asks about everything else
 * (ADR 0007 §7). The server decides, and its refusal is shown at the list.
 *
 * The kit has no input for several checkboxes, and its form inputs take one
 * control each, so this is one of backend3's own, like `RecordPicker`.
 */
import { useQuery } from "@tanstack/react-query"
import { FieldTitle, useAuthProvider, useInput } from "ra-core"
import { useEffect, useId } from "react"
import { useFormContext } from "react-hook-form"

import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
import { KNOWN_PERMISSIONS, KNOWN_ROLES } from "@/auth/authz"
import type { Permission } from "@/bindings/Permission"
import type { Role } from "@/bindings/Role"
import type { UserResponse } from "@/bindings/UserResponse"
import { FormError, FormField, FormLabel } from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Checkbox } from "@/components/ui/checkbox"
import { useT, type MessageKey } from "@/i18n/keys"

import { USERS_RESOURCE } from "./user-handlers"

/** The roles in the order of ADR 0007 §2. */
const ROLES = Object.keys(KNOWN_ROLES) as Role[]

/** The permissions in the order of ADR 0007 §1. */
const PERMISSIONS = Object.keys(KNOWN_PERMISSIONS) as Permission[]

/**
 * Which roles and permissions the signed-in account may give to `user`, or
 * take away where the user has them.
 *
 * Not ra-core's `useCanAccess`, which asks about one record id at a time and
 * caches the answer under it. The key starts like its own, so a change of the
 * signed-in account's access asks again (`auth/access-checks.ts`).
 *
 * @param user - the account of the page, as stored.
 * @param ownEmail - the signed-in account's address, which tells whether the
 *   account is one's own.
 * @returns the roles and permissions; `undefined` until the answer is there.
 */
function useToggleable(
  user: UserResponse,
  ownEmail: string | undefined
): ReadonlySet<string> | undefined {
  const authProvider = useAuthProvider()
  const { id, email, roles, extra_permissions } = user
  const record = { id, email, roles, extra_permissions }
  const { data } = useQuery({
    queryKey: [...CAN_ACCESS_QUERY_KEY, "toggled", ownEmail, record],
    queryFn: async () => {
      const options = [...ROLES, ...PERMISSIONS]
      const answers = await Promise.all(
        options.map((toggled) =>
          authProvider?.canAccess?.({
            resource: USERS_RESOURCE,
            action: "edit",
            record: { ...record, toggled },
          })
        )
      )
      return options.filter((_option, index) => answers[index] === true)
    },
  })
  return data === undefined ? undefined : new Set(data)
}

/** Props of {@link Checklist}. */
interface ChecklistProps<T extends string> {
  /** The form's field, whose value is the ticked options. */
  readonly source: "roles" | "extra_permissions"
  /** Every option, in the order to show and to send them. */
  readonly options: readonly T[]
  /** The `hu.ts` key of an option's name. */
  readonly nameOf: (option: T) => MessageKey
  /** The options that the account has, as stored. */
  readonly stored: readonly T[]
  /** The options that may change; `undefined` while that is not known. */
  readonly toggleable: ReadonlySet<string> | undefined
  /** The `hu.ts` key of the help text under the list. */
  readonly helperText: MessageKey
}

/**
 * One list of checkboxes in the surrounding form.
 *
 * @param props - see {@link ChecklistProps}.
 * @returns the label, the checkboxes, the help text and the error.
 */
function Checklist<T extends string>({
  source,
  options,
  nameOf,
  stored,
  toggleable,
  helperText,
}: ChecklistProps<T>) {
  const t = useT()
  const labelId = useId()
  const { setValue } = useFormContext()
  const {
    id,
    field,
    fieldState: { error },
  } = useInput({ source })
  const ticked: unknown[] = Array.isArray(field.value) ? field.value : []

  // A loaded revision (`history/LoadedRevision.tsx`) brings its own list. What
  // is locked goes back to what is stored, so that the rest of the revision can
  // be saved.
  const allowed =
    toggleable === undefined
      ? ticked
      : options.filter((option) =>
          (toggleable.has(option) ? ticked : stored).includes(option)
        )
  // Whatever the order: a revision's is the alphabet's. A list that was only
  // put into the order of `options` would no longer count as the revision's,
  // and a newly read record would replace it.
  const isAllowed =
    ticked.length === allowed.length &&
    allowed.every((option) => ticked.includes(option))
  useEffect(() => {
    if (!isAllowed) {
      setValue(source, allowed, { shouldDirty: true })
    }
  }, [isAllowed, allowed, source, setValue])

  // The ids that the kit gives its help text and its error.
  const describedBy =
    error === undefined
      ? `${id}-description`
      : `${id}-description ${id}-message`
  return (
    <FormField
      id={id}
      name={field.name}
      aria-labelledby={labelId}
      aria-describedby={describedBy}
    >
      {/* It names the whole list, and no single control that a click on it
          could reach. */}
      <FormLabel id={labelId} htmlFor={undefined}>
        <FieldTitle source={source} resource={USERS_RESOURCE} />
      </FormLabel>
      <div className="grid gap-x-4 gap-y-3 sm:grid-cols-2">
        {options.map((option, index) => {
          const isLocked = toggleable?.has(option) !== true
          const optionId = `${id}-${index}`
          return (
            <label
              key={option}
              className="flex items-center gap-2 text-sm has-data-disabled:opacity-50"
            >
              <Checkbox
                // react-hook-form focuses the first one at a refusal.
                ref={index === 0 ? field.ref : undefined}
                checked={ticked.includes(option)}
                disabled={isLocked}
                aria-labelledby={optionId}
                aria-invalid={error !== undefined}
                onBlur={field.onBlur}
                onCheckedChange={(checked) => {
                  field.onChange(
                    options.filter((one) =>
                      one === option ? checked : ticked.includes(one)
                    )
                  )
                }}
              />
              <span id={optionId}>{t(nameOf(option))}</span>
            </label>
          )
        })}
      </div>
      <InputHelperText helperText={helperText} />
      <FormError />
    </FormField>
  )
}

/** Props of {@link GrantInputs}. */
interface GrantInputsProps {
  /** The account of the page, as stored. */
  readonly user: UserResponse
  /** The signed-in account's address; `undefined` if it could not be read. */
  readonly ownEmail: string | undefined
}

/**
 * The two checklists.
 *
 * @param props - see {@link GrantInputsProps}.
 * @returns the inputs, every option of them locked on one's own account.
 */
export function GrantInputs({ user, ownEmail }: GrantInputsProps) {
  const toggleable = useToggleable(user, ownEmail)
  const isOwn = user.email === ownEmail
  return (
    <>
      <Checklist
        source="roles"
        options={ROLES}
        nameOf={(role) => `enums.role.${role}`}
        stored={user.roles}
        toggleable={toggleable}
        helperText={
          isOwn
            ? "resources.users.help.own_grants"
            : "resources.users.help.roles"
        }
      />
      <Checklist
        source="extra_permissions"
        options={PERMISSIONS}
        nameOf={(permission) => `enums.permission.${permission}`}
        stored={user.extra_permissions}
        toggleable={toggleable}
        helperText={
          isOwn
            ? "resources.users.help.own_grants"
            : "resources.users.help.extra_permissions"
        }
      />
    </>
  )
}
