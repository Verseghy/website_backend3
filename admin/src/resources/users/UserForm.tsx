/**
 * The create and edit pages of the accounts, „felhasználók” (parity RBAC-02,
 * ADR 0006 §7): the name and the e-mail address, both required, and on the
 * edit page the roles and the extra permissions (`GrantInputs.tsx`). A new
 * account starts without either. An account is deactivated in the list and on
 * its page (`AccountStateButtons.tsx`). The edit page offers the two
 * credentials for another account, „Jelszó-visszaállító link” and „Ideiglenes
 * jelszó” (`CredentialButtons.tsx`).
 *
 * - A new account has no password, so the create page says what comes next
 *   (ADR 0006 §5).
 * - One's own address changes only in „Fiókom”, with the current password, so
 *   the editor shows it read only. The server refuses the change in any case
 *   (`user.own_email`).
 * - An account in the trash has a page but no form: its edit page leads there.
 * - The edit page also issues the „Jelszó-visszaállító link”, because „Mentés és
 *   szerkesztés” of a new account leads here, and has „Törlés”, which moves the
 *   account to the trash and ends its sessions (ADR 0011, ADR 0006 §7).
 *
 * Every other rule is the server's alone, shown at its input in Hungarian
 * (SHR-18), as on the label form. The browser's own check of an address is off
 * (`noValidate`): it would speak the browser's language, and refuse a save that
 * keeps an imported address.
 */
import {
  LinkBase,
  required,
  useBasename,
  useCreatePath,
  useNavigate,
  useRecordContext,
} from "ra-core"
import { useEffect } from "react"
import { useFormContext, useWatch } from "react-hook-form"

import { ACCOUNT_PATH } from "@/auth/AccountPage"
import { useOwnIdentity } from "@/auth/use-own-identity"
import type { UserResponse } from "@/bindings/UserResponse"
import { TextInput } from "@/components/admin"
import { useT } from "@/i18n/keys"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"
import { MoveToTrashButton } from "@/resources/trash/TrashButtons"

import { GrantInputs } from "./GrantInputs"
import { ResetLinkButton, TemporaryPasswordButton } from "./CredentialButtons"
import { ACCOUNT_DELETE } from "./user-fields"
import { USERS_RESOURCE } from "./user-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The address's field. */
const EMAIL = "email"

/**
 * When the edit page reads the signed-in account: each time it opens, because
 * the user menu's answer may be old, and another editor may have changed one's
 * address since. Not when the window gets the focus or the network back, as
 * ra-core's edit page does not read the record then either: an address changed
 * in another tab would no longer match the one on screen, and the read-only
 * input would open.
 */
const READ_ON_OPENING = {
  staleTime: 0,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
}

/**
 * The name's input.
 *
 * @returns the input.
 */
function NameInput() {
  // aria-required: the marker itself is hidden from screen readers.
  // autoComplete: the person is not the one who types.
  return (
    <TextInput
      source="name"
      validate={REQUIRED}
      autoComplete="off"
      aria-required
    />
  )
}

/**
 * The input of another person's address.
 *
 * @returns the input.
 */
function EmailInput() {
  return (
    <TextInput
      source={EMAIL}
      type="email"
      validate={REQUIRED}
      autoComplete="off"
      aria-required
    />
  )
}

/**
 * The signed-in account's own address, read only, with the way to „Fiókom”.
 *
 * @param props.email - the stored address.
 * @returns the input: a refusal of the server still needs one to show at.
 */
function OwnEmailInput({ email }: { readonly email: string }) {
  const t = useT()
  const basename = useBasename()
  const { setValue } = useFormContext()
  const value: unknown = useWatch({ name: EMAIL })
  // A loaded revision (`history/LoadedRevision.tsx`) brings its own address,
  // which the server would refuse: the name comes back without it.
  useEffect(() => {
    if (value !== email) {
      setValue(EMAIL, email, { shouldDirty: true })
    }
  }, [value, email, setValue])
  return (
    <div className="flex flex-col gap-2">
      <TextInput
        source={EMAIL}
        type="email"
        readOnly
        helperText="resources.users.help.own_email"
      />
      <LinkBase
        to={`${basename}${ACCOUNT_PATH}`}
        className="self-start text-sm underline underline-offset-4"
      >
        {t("auth.account.title")}
      </LinkBase>
    </div>
  )
}

/**
 * The create page of the `users` resource.
 *
 * @returns the page.
 */
export function UserCreate() {
  const t = useT()
  return (
    <ResourceCreate>
      <ResourceForm noValidate>
        <p className="rounded-md border p-3 text-sm">
          {t("resources.users.help.pending")}
        </p>
        <NameInput />
        <EmailInput />
      </ResourceForm>
    </ResourceCreate>
  )
}

/** Props of {@link UserEditForm}. */
interface UserEditFormProps {
  /** The signed-in account's address; `undefined` if it could not be read. */
  readonly ownEmail: string | undefined
  /** Whether the signed-in account is still being read for the first time. */
  readonly isPending: boolean
}

/**
 * The form of the edit page.
 *
 * @param props - see {@link UserEditFormProps}.
 * @returns the form; nothing for an account in the trash, whose own page
 *   opens instead, and until it is known whether the account is one's own.
 */
function UserEditForm({ ownEmail, isPending }: UserEditFormProps) {
  const user = useRecordContext<UserResponse>()
  const createPath = useCreatePath()
  const navigate = useNavigate()
  const trashedId = user?.deleted_at == null ? undefined : user.id
  useEffect(() => {
    if (trashedId !== undefined) {
      const type = "show"
      // Replaced, or the Back button would lead here and on again.
      navigate(createPath({ resource: USERS_RESOURCE, type, id: trashedId }), {
        replace: true,
      })
    }
  }, [trashedId, createPath, navigate])
  if (user === undefined || trashedId !== undefined || isPending) {
    return null
  }
  return (
    <ResourceForm noValidate>
      <NameInput />
      {/* An address names one account, whatever its case, and both are the
          stored one. */}
      {ownEmail === user.email ? (
        <OwnEmailInput email={user.email} />
      ) : (
        <EmailInput />
      )}
      <GrantInputs user={user} ownEmail={ownEmail} />
    </ResourceForm>
  )
}

/**
 * The edit page of the `users` resource, with the account's history.
 *
 * @returns the page.
 */
export function UserEdit() {
  const { identity, isPending, readAgain } = useOwnIdentity(READ_ON_OPENING)
  const ownEmail: string | undefined = identity?.email
  return (
    <ResourceEdit
      actions={
        <div className="flex flex-wrap justify-end gap-2">
          <ResetLinkButton />
          <TemporaryPasswordButton />
          <MoveToTrashButton leadsToList consequence={ACCOUNT_DELETE} />
        </div>
      }
      mutationOptions={{
        // Not onSuccess, which would replace ra-core's notice and redirect,
        // and which „Mentés és szerkesztés” replaces with its own.
        onSettled: (saved?: UserResponse) => {
          if (saved !== undefined && saved.email === ownEmail) {
            // One's own new name, for the user menu. Not awaited: a slow or
            // failed read does not hold the save up.
            void readAgain()
          }
        },
      }}
    >
      <UserEditForm ownEmail={ownEmail} isPending={isPending} />
    </ResourceEdit>
  )
}
