/**
 * The own account („Fiókom”, `/admin/account`), which the user menu opens
 * (parity AUTH-07; ADR 0006 §7): the name, the e-mail address, and a link to
 * the password change, and below them two-factor sign-in
 * (`TwoFactorSection.tsx`, ADR 0006 §6).
 *
 * A new address needs the current password, so its input appears as soon as
 * the address differs from the stored one. The server decides when it is
 * needed: if the address was changed elsewhere meanwhile, its refusal at
 * `current_password` shows the input too.
 *
 * A wrong current password answers `401 invalid_credentials`, which is no
 * ended session, so it is a field error and the in-place sign-in does not
 * open (`session-expiry.ts`).
 *
 * The form is react-hook-form's own, never ra-core's `Form`, which fills its
 * inputs from the location (`?source=` and `state.record`): a link must not
 * choose the address that the account signs in with (`ChangePasswordPage.tsx`).
 */
import { useState } from "react"
import {
  LinkBase,
  required,
  useBasename,
  useGetIdentity,
  useNotify,
  useNotifyIsFormInvalid,
} from "ra-core"
import {
  FormProvider,
  useForm,
  useFormState,
  useWatch,
  type FieldValues,
} from "react-hook-form"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import type { AccountRequest } from "@/bindings/AccountRequest"
import { TextInput } from "@/components/admin/text-input"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { useT, type MessageKey } from "@/i18n/keys"

import {
  AccountError,
  ACCOUNT_FAILED_KEY,
  CHECK_FAILED_KEY,
  type SessionAccount,
} from "./auth-provider"
import { CHANGE_PASSWORD_PATH } from "./ChangePasswordPage"
import { TwoFactorSection, type TwoFactorActions } from "./TwoFactorSection"

/** The client route of the page, relative to the admin basename. */
export const ACCOUNT_PATH = "/account"

const NAME_LABEL = "auth.account.name" satisfies MessageKey
const EMAIL_LABEL = "auth.account.email" satisfies MessageKey
const PASSWORD_LABEL = "auth.change_password.current" satisfies MessageKey
const PASSWORD_HINT = "auth.account.password_hint" satisfies MessageKey
const SAVED = "auth.account.saved" satisfies MessageKey

const REQUIRED = required()

/** Props of {@link AccountPage}. */
export interface AccountPageProps {
  /** Sends the save: the auth provider's `updateAccount`. */
  readonly updateAccount: (request: AccountRequest) => Promise<SessionAccount>
  /** Turns two-factor sign-in on and off: the auth provider's methods. */
  readonly twoFactor: TwoFactorActions
}

/**
 * Renders the account page. The form opens once ra-core knows the account.
 *
 * @param props - see {@link AccountPageProps}.
 */
export function AccountPage({ updateAccount, twoFactor }: AccountPageProps) {
  const t = useT()
  const basename = useBasename()
  // Asked again when the page opens: the user menu's answer may be old.
  const { identity, error, refetch } = useGetIdentity({ staleTime: 0 })
  return (
    <div className="flex flex-col gap-4 py-4" data-testid="account-page">
      <Card className="max-w-lg">
        <CardHeader>
          <CardTitle>
            <h1>{t("auth.account.title")}</h1>
          </CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-6">
          {identity !== undefined ? (
            <AccountForm
              name={identity.fullName ?? ""}
              email={typeof identity.email === "string" ? identity.email : ""}
              save={async (request) => {
                const saved = await updateAccount(request)
                // For the user menu. The form knows the answer already, so
                // a slow or failed read does not hold the save up.
                void refetch()
                return saved
              }}
            />
          ) : (
            error !== null && <Failure message={keyMessage(CHECK_FAILED_KEY)} />
          )}
          <LinkBase
            to={`${basename}${CHANGE_PASSWORD_PATH}`}
            className="self-start text-sm underline underline-offset-4"
          >
            {t("auth.change_password.title")}
          </LinkBase>
        </CardContent>
      </Card>
      {identity !== undefined && (
        <Card className="max-w-lg">
          <CardContent>
            <TwoFactorSection
              enabled={identity.totpEnabled === true}
              actions={twoFactor}
              refresh={() => {
                void refetch()
              }}
            />
          </CardContent>
        </Card>
      )}
    </div>
  )
}

/**
 * A failure that belongs to no input.
 *
 * @param props - the message to show.
 */
function Failure({ message }: { readonly message: UiMessage }) {
  const t = useT()
  return (
    <Alert variant="destructive">
      <AlertDescription>
        {message.kind === "key" ? t(message.key, message.values) : message.text}
      </AlertDescription>
    </Alert>
  )
}

/** Props of {@link AccountForm}. */
interface AccountFormProps {
  /** The stored name. */
  readonly name: string
  /** The stored e-mail address. */
  readonly email: string
  /** Sends the save; resolves to the account as stored. */
  readonly save: (request: AccountRequest) => Promise<SessionAccount>
}

/**
 * The form with the name, the e-mail address and, for a new address, the
 * current password.
 *
 * @param props - see {@link AccountFormProps}.
 */
function AccountForm({ name, email, save }: AccountFormProps) {
  const t = useT()
  const notify = useNotify()
  const [failure, setFailure] = useState<UiMessage | null>(null)
  // Whether the server asked for a password that the form did not.
  const [passwordAsked, setPasswordAsked] = useState(false)
  const stored: FieldValues = { name, email, current_password: "" }
  const form = useForm({
    // A newer answer about the account fills only what nobody has edited.
    values: stored,
    resetOptions: { keepDirtyValues: true },
  })
  // The default values are the account as the form last learned it, from
  // ra-core or from its own save: ra-core's answer is the older one until it
  // has read the account again.
  const { defaultValues, isSubmitting } = useFormState({
    control: form.control,
  })
  // What ra-core's `Form` does too: a notification beside the field errors.
  useNotifyIsFormInvalid(form.control)
  // ra-core's inputs hold an emptied text as `null`.
  const typedEmail: string | null = useWatch({
    control: form.control,
    name: "email",
  })
  const needsPassword =
    passwordAsked || (typedEmail ?? "").trim() !== defaultValues?.email

  const submit = form.handleSubmit(async (values) => {
    setFailure(null)
    const request: AccountRequest = {
      name: values.name,
      email: values.email,
      ...(needsPassword && { current_password: values.current_password }),
    }
    try {
      const saved = await save(request)
      setPasswordAsked(false)
      // As stored: the server trims both. react-hook-form applies the
      // `resetOptions` above here too, and would keep what was typed, the
      // password included.
      form.reset(
        { name: saved.name, email: saved.email, current_password: "" },
        { keepDirtyValues: false }
      )
      notify(SAVED, { type: "success" })
    } catch (error) {
      if (!(error instanceof AccountError)) {
        setFailure(keyMessage(ACCOUNT_FAILED_KEY))
      } else if (error.field === null) {
        setFailure(error.display)
      } else {
        const { field, display } = error
        if (field === "current_password" && !needsPassword) {
          setPasswordAsked(true)
        }
        form.setError(field, {
          type: "server",
          // A sentence already, as in `ChangePasswordPage.tsx`.
          message:
            display.kind === "key"
              ? t(display.key, display.values)
              : display.text,
        })
      }
    }
  })

  return (
    <FormProvider {...form}>
      <form
        className="flex flex-col gap-6"
        noValidate
        onSubmit={(event) => {
          void submit(event)
        }}
      >
        {failure !== null && <Failure message={failure} />}
        {/* aria-required: the marker itself is hidden from screen readers. */}
        <TextInput
          label={NAME_LABEL}
          source="name"
          autoComplete="name"
          validate={REQUIRED}
          aria-required
        />
        <TextInput
          label={EMAIL_LABEL}
          source="email"
          type="email"
          autoComplete="email"
          validate={REQUIRED}
          aria-required
        />
        {needsPassword && (
          <TextInput
            label={PASSWORD_LABEL}
            source="current_password"
            type="password"
            autoComplete="current-password"
            helperText={PASSWORD_HINT}
            validate={REQUIRED}
            aria-required
          />
        )}
        <Button
          type="submit"
          className="cursor-pointer self-start"
          disabled={isSubmitting}
        >
          {t("ra.action.save")}
        </Button>
      </form>
    </FormProvider>
  )
}
