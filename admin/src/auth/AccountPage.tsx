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
 * Every save states the version of the account that the form's values are
 * based on (`/auth/me`'s `version`): the one that the form showed when the
 * user began to type, or the one that its last save answered. A save over a
 * version that another save (an admin's in „Felhasználók”, another tab's)
 * replaced meanwhile is refused (`409 record_changed`, ADR 0064): the form
 * keeps what was typed, and offers to load the account as it is now or to save
 * over it (`src/resources/stale-save/StaleSaveAlert.tsx`), as every edit form
 * does.
 *
 * A wrong current password answers `401 invalid_credentials`, which is no
 * ended session, so it is a field error and the in-place sign-in does not
 * open (`session-expiry.ts`).
 *
 * The form is react-hook-form's own, never ra-core's `Form`, which fills its
 * inputs from the location (`?source=` and `state.record`): a link must not
 * choose the address that the account signs in with (`ChangePasswordPage.tsx`).
 */
import { useEffect, useRef, useState, type BaseSyntheticEvent } from "react"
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
import { StaleSaveAlert } from "@/resources/stale-save/StaleSaveAlert"
import { hasTypedValue } from "@/resources/stale-save/typed-values"

import {
  AccountError,
  ACCOUNT_FAILED_KEY,
  CHECK_FAILED_KEY,
  type AdminIdentity,
  type SavedAccount,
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
  readonly updateAccount: (request: AccountRequest) => Promise<SavedAccount>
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
              version={(identity as Partial<AdminIdentity>).version ?? ""}
              reload={async () => {
                const { data } = await refetch()
                return data as Partial<AdminIdentity> | undefined
              }}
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
  /** The account's version that ra-core last read (ADR 0064). */
  readonly version: string
  /**
   * Reads the account again, for „Újabb változat betöltése”; resolves to it,
   * or to `undefined` when it could not be read.
   */
  readonly reload: () => Promise<Partial<AdminIdentity> | undefined>
  /** Sends the save; resolves to the account as stored, with its version. */
  readonly save: (request: AccountRequest) => Promise<SavedAccount>
}

/**
 * The form with the name, the e-mail address and, for a new address, the
 * current password.
 *
 * @param props - see {@link AccountFormProps}.
 */
function AccountForm({ name, email, version, reload, save }: AccountFormProps) {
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
  const { defaultValues, dirtyFields, isSubmitting } = useFormState({
    control: form.control,
  })
  // Not `isDirty`, which a newer answer about the account sets to `false`
  // while the typed values stay (`stale-save/typed-values.ts`).
  const typed = hasTypedValue(dirtyFields)
  // What ra-core's `Form` does too: a notification beside the field errors.
  useNotifyIsFormInvalid(form.control)
  // ra-core's inputs hold an emptied text as `null`.
  const typedEmail: string | null = useWatch({
    control: form.control,
    name: "email",
  })
  const needsPassword =
    passwordAsked || (typedEmail ?? "").trim() !== defaultValues?.email

  // The newest version that the page knows: ra-core's latest answer, or the
  // answer of the page's own save, whichever came last. The form's values are
  // based on it while nobody has typed; once somebody has, they stay based on
  // the version that the form showed then (ADR 0064).
  const known = useRef(version)
  const base = useRef(version)
  useEffect(() => {
    known.current = version
  }, [version])
  useEffect(() => {
    if (!typed) {
      base.current = known.current
    }
  }, [version, typed])
  // How many saves the server refused for a newer version since the last
  // stored one or the last load; the notice shows while it is above 0.
  const [refusals, setRefusals] = useState(0)
  const [loading, setLoading] = useState(false)

  /**
   * Sends the form's values.
   *
   * @param values - the form's values.
   * @param overwrite - whether the user chose to save over a newer version.
   */
  const send = async (values: FieldValues, overwrite: boolean) => {
    setFailure(null)
    const request: AccountRequest = {
      name: values.name,
      email: values.email,
      ...(needsPassword && { current_password: values.current_password }),
      version: base.current,
      ...(overwrite && { overwrite: true }),
    }
    try {
      const saved = await save(request)
      setPasswordAsked(false)
      setRefusals(0)
      known.current = saved.version
      base.current = saved.version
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
      } else if (error.recordChanged) {
        setRefusals((count) => count + 1)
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
  }

  // Made when they run, not while the page renders: `send` reads refs.
  const submit = (event?: BaseSyntheticEvent) =>
    form.handleSubmit((values) => send(values, false))(event)
  const overwrite = () => form.handleSubmit((values) => send(values, true))()

  /**
   * „Újabb változat betöltése”: reads the account again and shows it whole,
   * without what was typed.
   */
  const load = async () => {
    setLoading(true)
    try {
      const account = await reload()
      if (account?.version === undefined) {
        setFailure(keyMessage(CHECK_FAILED_KEY))
        return
      }
      known.current = account.version
      base.current = account.version
      setPasswordAsked(false)
      setRefusals(0)
      setFailure(null)
      form.reset(
        {
          name: account.fullName ?? "",
          email: typeof account.email === "string" ? account.email : "",
          current_password: "",
        },
        { keepDirtyValues: false }
      )
    } finally {
      setLoading(false)
    }
  }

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
        {refusals > 0 && (
          <StaleSaveAlert
            key={refusals}
            pending={loading || isSubmitting}
            onLoad={() => {
              void load()
            }}
            onOverwrite={() => {
              void overwrite()
            }}
          />
        )}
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
