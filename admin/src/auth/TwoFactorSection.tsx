/**
 * „Kétlépcsős azonosítás” on the own account page (parity AUTH-07, NEW-09;
 * ADR 0006 §6): the signed-in account turns two-factor sign-in on and off
 * for itself.
 *
 * - Off: „Bekapcsolás” asks the server for a new secret, which this page
 *   shows once, as a QR code for an authenticator app and as base32 text for
 *   one that takes it typed in. The password and one code of the app turn
 *   two-factor on (ADR 0069). A wrong password is shown at its input and
 *   keeps the secret on the page, so the app that has scanned it still
 *   confirms it with the right password.
 *   „Mégse” only hides the secret: a set-up that is never confirmed turns
 *   nothing on, and the next start replaces its secret.
 * - On: the password and a current code turn it off.
 *
 * Either change ends every other session of the account, so the notice says
 * so. The page learns the state from the identity (`/auth/me`'s
 * `totp_enabled`), which it asks for again after a change; until that answer
 * comes, it shows the state that the change made.
 *
 * The QR code is `QRCodeSVG` of qrcode.react: an inline `<svg>`, so the admin
 * CSP, whose `img-src` has no `data:`, needs no change. The secret is held in
 * this component's state only, never in ra-core's store or cache.
 *
 * The forms are react-hook-form's own, as on the account page: a password
 * input never goes into ra-core's `Form` (`AccountPage.tsx`).
 */
import { useId, useState, type ReactNode } from "react"
import { QRCodeSVG } from "qrcode.react"
import { required, useNotify, useNotifyIsFormInvalid } from "ra-core"
import {
  FormProvider,
  useForm,
  useFormState,
  type FieldValues,
  type UseFormReturn,
} from "react-hook-form"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import type { TotpConfirmRequest } from "@/bindings/TotpConfirmRequest"
import type { TotpDisableRequest } from "@/bindings/TotpDisableRequest"
import type { TotpStartResponse } from "@/bindings/TotpStartResponse"
import { TextInput } from "@/components/admin/text-input"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"

import { TWO_FACTOR_FAILED_KEY, TwoFactorError } from "./auth-provider"

const CODE_LABEL = "auth.two_factor.code" satisfies MessageKey
const CODE_HINT = "auth.two_factor.code_hint" satisfies MessageKey
const PASSWORD_LABEL = "auth.change_password.current" satisfies MessageKey
const ENABLED = "auth.two_factor.enabled" satisfies MessageKey
const DISABLED = "auth.two_factor.disabled" satisfies MessageKey

const REQUIRED = required()

/** The characters of one group of the shown secret. */
const GROUP_LENGTH = 4

/**
 * The secret's text in groups of four characters, as the page shows it, so
 * that it can be read and typed in parts. The page puts no space between
 * the groups: a copied key holds none.
 *
 * @param secret - the base32 text of the secret.
 * @returns the groups in order; the last may be shorter, and an empty text
 *   has none.
 */
export function secretGroups(secret: string): string[] {
  const groups: string[] = []
  for (let start = 0; start < secret.length; start += GROUP_LENGTH) {
    groups.push(secret.slice(start, start + GROUP_LENGTH))
  }
  return groups
}

/** The auth provider's methods of two-factor sign-in. */
export interface TwoFactorActions {
  /** Asks for a new secret: the auth provider's `startTotp`. */
  readonly startTotp: () => Promise<TotpStartResponse>
  /** Turns two-factor on: the auth provider's `confirmTotp`. */
  readonly confirmTotp: (request: TotpConfirmRequest) => Promise<void>
  /** Turns two-factor off: the auth provider's `disableTotp`. */
  readonly disableTotp: (request: TotpDisableRequest) => Promise<void>
}

/** Props of {@link TwoFactorSection}. */
export interface TwoFactorSectionProps {
  /** Whether two-factor is on, as the identity last said. */
  readonly enabled: boolean
  /** Sends the steps. */
  readonly actions: TwoFactorActions
  /**
   * Asks for the identity again: after a change, and after a refusal that
   * may mean that another tab changed the state.
   */
  readonly refresh: () => void
}

/**
 * Renders the section.
 *
 * @param props - see {@link TwoFactorSectionProps}.
 */
export function TwoFactorSection({
  enabled,
  actions,
  refresh,
}: TwoFactorSectionProps) {
  const t = useT()
  const headingId = useId()
  // The state that a change of this page made, and the identity's state when
  // it was made: once the identity says something else, it is newer.
  const [changed, setChanged] = useState<{
    readonly from: boolean
    readonly to: boolean
  } | null>(null)
  const on = changed !== null && changed.from === enabled ? changed.to : enabled
  // A failure of a whole request. It stays when the state that the
  // identity reads again switches the form below, which a `409` does.
  const [failure, setFailure] = useState<UiMessage | null>(null)
  const report = (message: UiMessage | null) => {
    setFailure(message)
    if (message !== null) {
      // A `409` means that another tab changed the state.
      refresh()
    }
  }
  const changedTo = (to: boolean) => {
    setChanged({ from: enabled, to })
    refresh()
  }
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-4"
      data-testid="two-factor"
    >
      <h2 id={headingId} className="text-lg font-semibold">
        {t("auth.two_factor.title")}
      </h2>
      <p className="text-sm">
        {t(on ? "auth.two_factor.on" : "auth.two_factor.off")}
      </p>
      {failure !== null && <Failure message={failure} />}
      {on ? (
        <DisableForm
          disable={actions.disableTotp}
          done={() => changedTo(false)}
          report={report}
        />
      ) : (
        <Enrolment
          start={actions.startTotp}
          confirm={actions.confirmTotp}
          done={() => changedTo(true)}
          report={report}
        />
      )}
    </section>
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

/**
 * The message of a step's rejection that belongs to no input.
 *
 * @param error - what the step rejected with.
 * @returns the envelope's message, or `auth.two_factor.failed` for anything
 *   but a {@link TwoFactorError}.
 */
function failureMessage(error: unknown): UiMessage {
  return error instanceof TwoFactorError
    ? error.display
    : keyMessage(TWO_FACTOR_FAILED_KEY)
}

/**
 * Shows a rejection of a step: at its input when it names one, otherwise
 * above the form, where it stays when the form changes
 * ({@link TwoFactorSection}).
 *
 * @param error - what the step rejected with.
 * @param form - the step's form.
 * @param report - shows a failure of the whole request.
 * @param translate - fills a message key.
 */
function showRejection(
  error: unknown,
  form: UseFormReturn<FieldValues>,
  report: (message: UiMessage) => void,
  translate: ReturnType<typeof useT>
) {
  if (!(error instanceof TwoFactorError) || error.field === null) {
    report(failureMessage(error))
    return
  }
  const { field, display } = error
  form.setError(field, {
    type: "server",
    message:
      display.kind === "key"
        ? translate(display.key, display.values)
        : display.text,
  })
}

/** Props of {@link Enrolment}. */
interface EnrolmentProps {
  /** Asks for a new secret. */
  readonly start: TwoFactorActions["startTotp"]
  /** Turns two-factor on. */
  readonly confirm: TwoFactorActions["confirmTotp"]
  /** Called once two-factor is on. */
  readonly done: () => void
  /** Shows a failure of a whole request, or none. */
  readonly report: (message: UiMessage | null) => void
}

/**
 * „Bekapcsolás”, and then the started set-up.
 *
 * @param props - see {@link EnrolmentProps}.
 */
function Enrolment({ start, confirm, done, report }: EnrolmentProps) {
  const t = useT()
  const [started, setStarted] = useState<TotpStartResponse | null>(null)
  const [starting, setStarting] = useState(false)
  if (started !== null) {
    return (
      <ConfirmForm
        started={started}
        confirm={confirm}
        cancel={() => setStarted(null)}
        done={() => {
          setStarted(null)
          done()
        }}
        report={report}
      />
    )
  }
  const begin = async () => {
    report(null)
    setStarting(true)
    try {
      setStarted(await start())
    } catch (error) {
      report(failureMessage(error))
    } finally {
      setStarting(false)
    }
  }
  return (
    <Button
      type="button"
      className="cursor-pointer self-start"
      disabled={starting}
      onClick={() => {
        void begin()
      }}
    >
      {t("auth.two_factor.start")}
    </Button>
  )
}

/** Props of {@link ConfirmForm}. */
interface ConfirmFormProps {
  /** The started set-up's secret. */
  readonly started: TotpStartResponse
  /** Turns two-factor on. */
  readonly confirm: TwoFactorActions["confirmTotp"]
  /** Hides the secret. */
  readonly cancel: () => void
  /** Called once two-factor is on. */
  readonly done: () => void
  /** Shows a failure of a whole request, or none. */
  readonly report: (message: UiMessage | null) => void
}

/**
 * The started set-up: the secret in both forms, the password and the first
 * code.
 *
 * @param props - see {@link ConfirmFormProps}.
 */
function ConfirmForm({
  started,
  confirm,
  cancel,
  done,
  report,
}: ConfirmFormProps) {
  const t = useT()
  const notify = useNotify()
  const form = useForm<FieldValues>({
    defaultValues: { current_password: "", code: "" },
  })
  const { isSubmitting } = useFormState({ control: form.control })
  useNotifyIsFormInvalid(form.control)
  const submit = form.handleSubmit(async (values) => {
    report(null)
    try {
      await confirm({
        current_password: String(values.current_password ?? ""),
        code: String(values.code ?? ""),
      })
      notify(ENABLED, { type: "success" })
      done()
    } catch (error) {
      showRejection(error, form, report, t)
    }
  })
  return (
    <FormProvider {...form}>
      <form
        className="flex flex-col gap-4"
        noValidate
        onSubmit={(event) => {
          void submit(event)
        }}
      >
        <p className="text-sm">{t("auth.two_factor.scan")}</p>
        {/* Dark on white whatever the theme, with the quiet zone that the
            QR specification asks for, so that every app reads it. */}
        <QRCodeSVG
          value={started.otpauth_uri}
          size={192}
          level="M"
          marginSize={4}
          bgColor="#FFFFFF"
          fgColor="#000000"
          title={t("auth.two_factor.qr")}
          role="img"
          aria-label={t("auth.two_factor.qr")}
          data-testid="totp-qr"
        />
        <SecretText secret={started.secret} />
        <p className="text-sm">{t("auth.two_factor.confirm_intro")}</p>
        <PasswordInput />
        <CodeInput />
        <div className="flex gap-2">
          <Button
            type="submit"
            className="cursor-pointer"
            disabled={isSubmitting}
          >
            {t("auth.two_factor.confirm")}
          </Button>
          <Button
            type="button"
            variant="outline"
            className="cursor-pointer"
            disabled={isSubmitting}
            onClick={cancel}
          >
            {t("auth.two_factor.cancel")}
          </Button>
        </div>
      </form>
    </FormProvider>
  )
}

/**
 * The secret as text, in groups of four ({@link secretGroups}).
 *
 * @param props - the base32 text of the secret.
 */
function SecretText({ secret }: { readonly secret: string }) {
  const t = useT()
  const labelId = useId()
  const groups: ReactNode[] = secretGroups(secret).map((group, index) => (
    // The groups never move, so their position is their key.
    <span key={index} className="mr-[1ch] last:mr-0">
      {group}
    </span>
  ))
  return (
    <div className="flex flex-col gap-1">
      <span id={labelId} className="text-sm font-medium">
        {t("auth.two_factor.secret")}
      </span>
      <code
        aria-labelledby={labelId}
        className="font-mono text-base break-all"
        data-testid="totp-secret"
      >
        {groups}
      </code>
    </div>
  )
}

/**
 * The input of the current password, which both changes take (ADR 0006 §6,
 * as ADR 0069 amends it for the set-up). A refusal of the password is shown
 * here.
 */
function PasswordInput() {
  return (
    <TextInput
      label={PASSWORD_LABEL}
      source="current_password"
      type="password"
      autoComplete="current-password"
      validate={REQUIRED}
      aria-required
    />
  )
}

/** The input of a six-digit code, which phones fill from the app. */
export function CodeInput() {
  return (
    <TextInput
      label={CODE_LABEL}
      source="code"
      autoComplete="one-time-code"
      inputMode="numeric"
      helperText={CODE_HINT}
      validate={REQUIRED}
      aria-required
    />
  )
}

/** Props of {@link DisableForm}. */
interface DisableFormProps {
  /** Turns two-factor off. */
  readonly disable: TwoFactorActions["disableTotp"]
  /** Called once two-factor is off. */
  readonly done: () => void
  /** Shows a failure of a whole request, or none. */
  readonly report: (message: UiMessage | null) => void
}

/**
 * The password and a current code, and „Kikapcsolás”.
 *
 * @param props - see {@link DisableFormProps}.
 */
function DisableForm({ disable, done, report }: DisableFormProps) {
  const t = useT()
  const notify = useNotify()
  const form = useForm<FieldValues>({
    defaultValues: { current_password: "", code: "" },
  })
  const { isSubmitting } = useFormState({ control: form.control })
  useNotifyIsFormInvalid(form.control)
  const submit = form.handleSubmit(async (values) => {
    report(null)
    try {
      await disable({
        current_password: String(values.current_password ?? ""),
        code: String(values.code ?? ""),
      })
      notify(DISABLED, { type: "success" })
      done()
    } catch (error) {
      showRejection(error, form, report, t)
    }
  })
  return (
    <FormProvider {...form}>
      <form
        className="flex flex-col gap-4"
        noValidate
        onSubmit={(event) => {
          void submit(event)
        }}
      >
        <p className="text-sm">{t("auth.two_factor.disable_intro")}</p>
        <PasswordInput />
        <CodeInput />
        <Button
          type="submit"
          variant="destructive"
          className="cursor-pointer self-start"
          disabled={isSubmitting}
        >
          {t("auth.two_factor.disable")}
        </Button>
      </form>
    </FormProvider>
  )
}
