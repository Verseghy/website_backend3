/**
 * The own password change („Jelszó módosítása”, `/admin/change-password`),
 * which the user menu opens (ADR 0006 §6). Its card is also the forced
 * change's (`ForcedPasswordChange.tsx`).
 *
 * The server decides everything: it checks the current password, the length
 * of the new one and, in the forced change, that it is another one, and its
 * refusal is shown at the input it names. The form itself asks only that every
 * input is filled and that the new password was typed twice alike, since
 * nobody sees what they type.
 *
 * The inputs go on taking text while the change is under way. A refusal of one
 * that has been corrected since stands above the form (`refused-input.ts`).
 * The repeated password is never refused by the server: one that alone was
 * changed meanwhile leaves the refusal at the new password, and the next press
 * says that the two differ and sends nothing.
 *
 * A wrong current password is a field error and nothing more. It answers
 * `401 invalid_credentials`, which is no ended session, so the in-place
 * sign-in does not open (`session-expiry.ts`).
 *
 * The inputs of the new password are the reset page's too
 * (`ResetPasswordPage.tsx`).
 *
 * The form is react-hook-form's own, never ra-core's `Form`: that one fills
 * its inputs from the location (`?source=` and `state.record`), so a link
 * could choose the new password, which the user would see only as dots.
 */
import { useState, type ReactNode } from "react"
import { required, useNotify, useNotifyIsFormInvalid } from "ra-core"
import {
  FormProvider,
  useForm,
  useFormContext,
  type FieldValues,
} from "react-hook-form"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import type { ChangePasswordRequest } from "@/bindings/ChangePasswordRequest"
import type { PasswordLimits } from "@/bindings/PasswordLimits"
import { TextInput } from "@/components/admin/text-input"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { useT, type MessageKey } from "@/i18n/keys"

import {
  CHANGE_PASSWORD_FAILED_KEY,
  ChangePasswordError,
} from "./auth-provider"
import { showRefusedInput } from "./refused-input"

/** The client route of the page, relative to the admin basename. */
export const CHANGE_PASSWORD_PATH = "/change-password"

/**
 * The length limits that the page shows. The generated type holds the
 * server's numbers, so any other number here fails the type check.
 */
export const PASSWORD_LIMITS: PasswordLimits = { min: 12, max: 128 }

const CURRENT_LABEL = "auth.change_password.current" satisfies MessageKey
const NEW_LABEL = "auth.change_password.new" satisfies MessageKey
const REPEAT_LABEL = "auth.change_password.repeat" satisfies MessageKey
const MISMATCH = "auth.change_password.mismatch" satisfies MessageKey
const CHANGED = "auth.change_password.changed" satisfies MessageKey

/** The labels of the inputs that the server can refuse. */
export const PASSWORD_LABELS: Readonly<
  Record<keyof ChangePasswordRequest, MessageKey>
> = {
  current_password: CURRENT_LABEL,
  new_password: NEW_LABEL,
}

/** The name of the input that only the browser compares. */
const REPEATED_PASSWORD = "repeated_password"

/** The values of a fresh form; only the user fills it. */
const EMPTY: FieldValues = {
  current_password: "",
  new_password: "",
  [REPEATED_PASSWORD]: "",
}

const REQUIRED = required()

/** The repeated password's rules; ra-core translates the returned key. */
const REPEATED = [
  REQUIRED,
  (value: unknown, values: FieldValues) =>
    value === values.new_password ? undefined : MISMATCH,
]

/** A refusal that belongs to one input. */
interface Refusal {
  /** The input's name. */
  readonly field: keyof ChangePasswordRequest
  /** Why the server refused it. */
  readonly display: UiMessage
}

/** Props of {@link ChangePasswordPage}. */
export interface ChangePasswordPageProps {
  /** Sends the change: the auth provider's `changePassword`. */
  readonly changePassword: (request: ChangePasswordRequest) => Promise<void>
}

/**
 * Renders the password page. After a change it says so and empties the form.
 *
 * @param props - see {@link ChangePasswordPageProps}.
 */
export function ChangePasswordPage({
  changePassword,
}: ChangePasswordPageProps) {
  return (
    <div
      className="flex flex-col gap-4 py-4"
      data-testid="change-password-page"
    >
      <ChangePasswordCard
        intro="auth.change_password.intro"
        changePassword={changePassword}
      />
    </div>
  )
}

/** Props of {@link ChangePasswordCard}. */
export interface ChangePasswordCardProps extends ChangePasswordPageProps {
  /** The text above the form. */
  readonly intro: MessageKey
  /**
   * Called instead of showing a message when the session had ended; left out
   * where the in-place sign-in renews it.
   */
  readonly onSessionEnded?: () => void
  /** What follows the form in the card. */
  readonly children?: ReactNode
}

/**
 * The card with the title, the form and the message of a refusal.
 *
 * @param props - see {@link ChangePasswordCardProps}.
 */
export function ChangePasswordCard({
  intro,
  changePassword,
  onSessionEnded,
  children,
}: ChangePasswordCardProps) {
  const t = useT()
  const notify = useNotify()
  const [failure, setFailure] = useState<UiMessage | null>(null)
  const [pending, setPending] = useState(false)
  // The form's key: a new one mounts an empty form.
  const [changes, setChanges] = useState(0)

  const text = (message: UiMessage) =>
    message.kind === "key" ? t(message.key, message.values) : message.text

  /** Sends the change; returns the refusal of an input, if there is one. */
  const submit = async (values: FieldValues): Promise<Refusal | undefined> => {
    setPending(true)
    setFailure(null)
    try {
      await changePassword({
        current_password: values.current_password,
        new_password: values.new_password,
      })
      notify(CHANGED, { type: "success" })
      setChanges((count) => count + 1)
    } catch (error) {
      if (!(error instanceof ChangePasswordError)) {
        setFailure(keyMessage(CHANGE_PASSWORD_FAILED_KEY))
      } else if (error.sessionEnded && onSessionEnded !== undefined) {
        onSessionEnded()
      } else if (error.field === null) {
        setFailure(error.display)
      } else {
        return { field: error.field, display: error.display }
      }
    } finally {
      setPending(false)
    }
    return undefined
  }

  return (
    <Card className="max-w-lg">
      <CardHeader>
        <CardTitle>
          <h1>{t("auth.change_password.title")}</h1>
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        <p className="text-sm text-muted-foreground">{t(intro)}</p>
        {failure !== null && (
          <Alert variant="destructive">
            <AlertDescription>{text(failure)}</AlertDescription>
          </Alert>
        )}
        <PasswordInputs
          key={changes}
          pending={pending}
          submit={submit}
          report={setFailure}
        />
        {children}
      </CardContent>
    </Card>
  )
}

/** Props of {@link PasswordInputs}. */
interface PasswordInputsProps {
  /** Whether a change is on its way, which disables the button. */
  readonly pending: boolean
  /** Sends the change; resolves to the refusal of an input, if any. */
  readonly submit: (values: FieldValues) => Promise<Refusal | undefined>
  /** Shows a message above the form. */
  readonly report: (message: UiMessage) => void
}

/**
 * The form with the three inputs and the button. It starts empty whatever
 * the location says.
 *
 * @param props - see {@link PasswordInputsProps}.
 */
function PasswordInputs({ pending, submit, report }: PasswordInputsProps) {
  const t = useT()
  const form = useForm({ defaultValues: EMPTY })
  // What ra-core's `Form` does too: a notification beside the field errors.
  useNotifyIsFormInvalid(form.control)
  const save = form.handleSubmit(async (values) => {
    const refused = await submit(values)
    if (refused !== undefined) {
      showRefusedInput({
        form,
        sent: values,
        ...refused,
        label: PASSWORD_LABELS[refused.field],
        translate: t,
        report,
      })
    }
  })
  return (
    <FormProvider {...form}>
      <form
        className="flex flex-col gap-6"
        noValidate
        onSubmit={(event) => {
          void save(event)
        }}
      >
        {/* aria-required: the marker itself is hidden from screen readers. */}
        <TextInput
          label={CURRENT_LABEL}
          source="current_password"
          type="password"
          autoComplete="current-password"
          validate={REQUIRED}
          aria-required
        />
        <NewPasswordInputs />
        <Button
          type="submit"
          className="cursor-pointer self-start"
          disabled={pending}
        >
          {t("auth.change_password.submit")}
        </Button>
      </form>
    </FormProvider>
  )
}

/**
 * The inputs `new_password`, with the length limits below it, and
 * `repeated_password`, which must be the same. They belong in a
 * react-hook-form form with both values.
 *
 * react-hook-form checks only the input that changes, so „A két új jelszó nem
 * egyezik.” would stay at the repeated password when the new one is made like
 * it. A change of the new password therefore checks the repeated one again,
 * but only while it shows an error: nobody is told that the two differ while
 * they are still typing the first of them.
 */
export function NewPasswordInputs() {
  const t = useT()
  const { getFieldState, trigger } = useFormContext()
  const checkRepeatedAgain = () => {
    if (getFieldState(REPEATED_PASSWORD).invalid) {
      void trigger(REPEATED_PASSWORD)
    }
  }
  return (
    <>
      <TextInput
        label={NEW_LABEL}
        source="new_password"
        type="password"
        autoComplete="new-password"
        helperText={t("auth.change_password.new_hint", {
          ...PASSWORD_LIMITS,
        })}
        validate={REQUIRED}
        onChange={checkRepeatedAgain}
        aria-required
      />
      <TextInput
        label={REPEAT_LABEL}
        source={REPEATED_PASSWORD}
        type="password"
        autoComplete="new-password"
        validate={REPEATED}
        aria-required
      />
    </>
  )
}
