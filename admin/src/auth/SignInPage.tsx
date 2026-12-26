/**
 * The Hungarian sign-in screen („Bejelentkezés”, `/admin/login`), which
 * replaces the kit's login page (ADR 0006 §4, ADR 0021).
 *
 * ra-core shows it whenever `checkAuth` finds no session, and after a
 * successful sign-in returns to the page that sent the user here (`useLogin`),
 * which it keeps in the state of this page's history entry. So a link opened
 * while signed out leads to its page, also after a reload of this one.
 *
 * Once a session was open, though, the next sign-in starts at the dashboard:
 * "Start at the dashboard here too", the maintainer's answer of 2026-12-08
 * about a sign-in after the browser's Back button (research: DECISIONS R43
 * (D193)). Nobody lands on a page that somebody else asked for. So this page
 * takes the asked page out of its history entry, where a reload or a later
 * visit to the entry would find it again:
 *
 * - when a sign-in here succeeds, which uses it up;
 * - when the page is shown after this page load had a session
 *   (`hadSession`). A step back to the old account's page after a sign-out,
 *   say, makes ra-core come here again and remember that page.
 *
 * One case stays open: an entry of this page from an earlier page load, at
 * which nobody signed in, still leads to its page, even if a session was
 * opened from another link in the tab since (`admin/CLAUDE.md`, One
 * sign-out).
 *
 * The form posts through the auth provider (`auth-provider.ts`), which sets
 * the session cookie; this screen never sees a token.
 *
 * An account with two-factor on signs in in two steps (ADR 0006 §4). A
 * right password opens no session: `login` rejects with
 * `TotpStepRequired`, and the screen swaps the form for the code step
 * („Kétlépcsős azonosítás”), which asks for the code of the authenticator
 * app and sends it with `login` again; that opens the session, and ra-core
 * goes on as after a password alone. A wrong or used code keeps the code
 * step, with `auth.two_factor.code_wrong`, and empties the input.
 * „Helyreállító kódot használok” swaps the code's input for a recovery
 * code's, which stands in for the code once (ADR 0006 §4, §6), and back; a
 * wrong or used recovery code keeps the code step with
 * `auth.two_factor.recovery_code_wrong` and what was typed, since a recovery
 * code is copied from paper and may only need a fix. The input goes on taking
 * text while a code is checked, and the app shows the next one every 30
 * seconds: a code that was typed meanwhile stays, and the message then names
 * the input whose code was refused ({@link codeErrorMessage}). A code step
 * whose five minutes are over (`SignInError.restart`) goes back to the
 * password, with the address kept and `auth.sign_in.totp_expired` shown; so
 * does „Vissza”, without a message. Everything that a successful sign-in does
 * here happens when the session opens, after the code.
 *
 * What it shows when the sign-in fails, inline above the form so that a
 * screen reader announces it (`role="alert"`): `errors.invalid_credentials`
 * for every wrong address or password, the envelope's own code for an answer
 * that carries an error envelope (a refused body, for example), and
 * `auth.sign_in.failed` when the server could not be reached or its answer
 * carries no readable envelope. The provider decides which; this screen
 * renders {@link SignInError.display}.
 *
 * Every sign-in here starts with an empty query cache and an empty ra-core
 * store (list sorts, filters, selected rows). After a sign-out they are
 * empty already; but the user can also come here with the browser's Back
 * button, which is no sign-out, and the next account would see the old one's
 * name, menu and records until its own arrived. It also closes every open
 * notice: the layout closes those of the page that was left, but one that
 * ra-core had not shown yet appears here. The in-place sign-in of
 * `SessionExpiryDialog.tsx`, for the same account, keeps all of them.
 *
 * The form validates only that both fields are filled, with ra-core's
 * Hungarian message. The browser's own validation is off (`noValidate`): it
 * would show the browser's language, not Hungarian, and the server, not the
 * browser, decides which addresses can sign in.
 *
 * The form is react-hook-form's own. No form with a password is ra-core's
 * `Form`, which fills its inputs from the location
 * (`ChangePasswordPage.tsx`).
 *
 * The footer carries the source link, so the AGPL-3.0 §13 offer reaches
 * visitors who are not signed in too (ADR 0012 §4). The one other page
 * without a session, `ResetPasswordPage.tsx`, carries it as well.
 */
import { useCallback, useEffect, useState, type ComponentType } from "react"
import { useQueryClient } from "@tanstack/react-query"
import {
  required,
  useLogin,
  useNotifyIsFormInvalid,
  useResetStore,
} from "ra-core"
import { FormProvider, useForm, type FieldValues } from "react-hook-form"
import { useLocation, useNavigate } from "react-router-dom"
import { toast } from "sonner"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import { Notification } from "@/components/admin/notification"
import { TextInput } from "@/components/admin/text-input"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { forgetOwnSaves } from "@/data-provider/stale-save"
import { useT, type MessageKey, type TypedTranslate } from "@/i18n/keys"
import { forgetSavedBodies } from "@/data-provider/saved-bodies"
import {
  placeNow,
  requestRefusedBeforeChange,
} from "@/resources/refused-values"
import { SourceLink } from "@/source-link/SourceLink"

import {
  SIGN_IN_FAILED_KEY,
  SignInError,
  TotpStepRequired,
  type CodeSignInParams,
  type SignInParams,
} from "./auth-provider"
import { SIGN_IN_PATH } from "./sign-in-navigation"
import {
  CodeInput,
  RecoveryCodeInput,
  TWO_FACTOR_LABELS,
} from "./TwoFactorSection"

/** The label keys of the two inputs; ra-core's `FieldTitle` translates them. */
const EMAIL_LABEL = "auth.sign_in.email" satisfies MessageKey
const PASSWORD_LABEL = "auth.sign_in.password" satisfies MessageKey

/** The values of a fresh form; only the user, or their browser, fills it. */
const EMPTY: FieldValues = { email: "", password: "" }

/** The values of a fresh code step. */
const EMPTY_CODE: FieldValues = { code: "", recovery_code: "" }

/** Which form the screen shows: the password, or the code that follows it. */
type Step = "password" | "code"

/** Both fields are required; the message is ra-core's `ra.validation.required`. */
const REQUIRED = required()

/**
 * The message for whatever `login` rejected with.
 *
 * @param error - the rejection.
 * @returns the provider's message for a {@link SignInError}, and the generic
 *   `auth.sign_in.failed` for anything else (a programming error, which the
 *   user can do nothing about).
 */
export function signInErrorMessage(error: unknown): UiMessage {
  return error instanceof SignInError
    ? error.display
    : keyMessage(SIGN_IN_FAILED_KEY)
}

/**
 * The message for whatever a sign-in with a code rejected with, here and in the
 * in-place sign-in (`SessionExpiryDialog.tsx`). It stands above the form, over
 * whatever the input holds by then, so a refusal of a code that is no longer
 * there says which one it is about (`src/resources/refused-values.ts`).
 *
 * @param error - the rejection.
 * @param isChanged - whether the input holds another code than the one that
 *   was sent.
 * @param translate - fills a message key.
 * @returns the message of {@link signInErrorMessage}; for a refused code that
 *   was changed since, one that names its input and has that message as the
 *   reason. No code is in it.
 */
export function codeErrorMessage(
  error: unknown,
  isChanged: boolean,
  translate: TypedTranslate
): UiMessage {
  const message = signInErrorMessage(error)
  if (!isChanged || !(error instanceof SignInError) || error.field === null) {
    return message
  }
  return requestRefusedBeforeChange(
    translate(TWO_FACTOR_LABELS[error.field]),
    message.kind === "key"
      ? translate(message.key, message.values)
      : message.text
  )
}

/**
 * Builds the sign-in page.
 *
 * ra-core expects a component type for `loginPage`, so the arguments are
 * bound here once at start-up, as `createAppLayout` binds the layout's.
 *
 * @param sourceCommit - the build's raw `VITE_SOURCE_COMMIT`; see
 *   `SourceLink`.
 * @param hadSession - whether a session was open before in this page load;
 *   the auth provider's `hadSession`.
 * @returns the page component for `<Admin loginPage>`.
 */
export function createSignInPage(
  sourceCommit: string | undefined,
  hadSession: () => boolean
): ComponentType {
  function SignInPage() {
    const t = useT()
    const login = useLogin()
    const queryClient = useQueryClient()
    const resetStore = useResetStore()
    const [step, setStep] = useState<Step>("password")
    // Whether a recovery code stands in for the app's code at the code step.
    const [recovery, setRecovery] = useState(false)
    const [failure, setFailure] = useState<UiMessage | null>(null)
    const [pending, setPending] = useState(false)
    const form = useForm({ defaultValues: EMPTY })
    const codeForm = useForm({ defaultValues: EMPTY_CODE })
    // What ra-core's `Form` does too: a notification beside the field errors.
    useNotifyIsFormInvalid(form.control)
    useNotifyIsFormInvalid(codeForm.control)

    // react-router's own `navigate`: the admin's router provider takes every
    // navigation to this page for a sign-out.
    const navigate = useNavigate()
    // Only ra-core's sign-out gives this page a state: the asked page.
    const pageAsked = useLocation().state !== null
    const forgetAskedPage = useCallback(() => {
      void navigate(SIGN_IN_PATH, { replace: true, state: null })
    }, [navigate])
    useEffect(() => {
      if (pageAsked && hadSession()) {
        forgetAskedPage()
      }
    }, [pageAsked, forgetAskedPage])

    // Not after `login`, which has opened the next page by then.
    const onSignedIn = () => {
      resetStore()
      queryClient.clear()
      toast.dismiss()
      // This page's own saves, which the next account's forms are never
      // based on (`data-provider/stale-save.ts`), and the body of a post or
      // a page that the last of them stored (`data-provider/saved-bodies.ts`).
      forgetOwnSaves()
      forgetSavedBodies()
      // `login` read the asked page before, and still opens it.
      if (pageAsked) {
        forgetAskedPage()
      }
    }

    /** Back to the password, with the address kept. */
    const toPassword = (message: UiMessage | null) => {
      form.resetField("password")
      setFailure(message)
      setStep("password")
    }

    const submit = form.handleSubmit(async (values) => {
      setPending(true)
      setFailure(null)
      try {
        await login({
          email: values.email,
          password: values.password,
          onSignedIn,
        } satisfies SignInParams)
      } catch (error) {
        if (error instanceof TotpStepRequired) {
          codeForm.reset(EMPTY_CODE)
          setRecovery(false)
          setStep("code")
        } else {
          setFailure(signInErrorMessage(error))
        }
      } finally {
        setPending(false)
      }
    })

    const submitCode = codeForm.handleSubmit(async (values) => {
      setPending(true)
      setFailure(null)
      try {
        // Only the member of the input on screen: the server takes exactly
        // one of the two.
        await login(
          (recovery
            ? {
                recovery_code: String(values.recovery_code ?? ""),
                onSignedIn,
              }
            : {
                code: String(values.code ?? ""),
                onSignedIn,
              }) satisfies CodeSignInParams
        )
      } catch (error) {
        if (error instanceof SignInError && error.restart) {
          toPassword(error.display)
        } else {
          const field = recovery ? "recovery_code" : "code"
          const isChanged =
            placeNow(field, values, codeForm.getValues()) === undefined
          // A wrong code is retyped from the app, never corrected; a
          // recovery code stays for a fix, and so does the next code, which
          // was typed during the request.
          if (!recovery && !isChanged) {
            codeForm.resetField("code")
          }
          setFailure(codeErrorMessage(error, isChanged, t))
        }
      } finally {
        setPending(false)
      }
    })

    return (
      <div className="flex min-h-svh flex-col">
        <main className="flex flex-1 items-center justify-center p-8">
          <div
            className="flex w-full flex-col gap-6 sm:w-[350px]"
            data-testid="sign-in-page"
          >
            <div className="flex flex-col gap-2 text-center">
              <p className="text-sm text-muted-foreground">{t("app.title")}</p>
              <h1 className="text-2xl font-semibold tracking-tight">
                {t(
                  step === "password"
                    ? "auth.sign_in.title"
                    : "auth.sign_in.totp_title"
                )}
              </h1>
              <p className="text-sm text-muted-foreground">
                {t(
                  step === "password"
                    ? "auth.sign_in.intro"
                    : recovery
                      ? "auth.sign_in.recovery_intro"
                      : "auth.sign_in.totp_intro"
                )}
              </p>
            </div>
            {failure !== null && (
              <Alert variant="destructive">
                <AlertDescription>
                  {failure.kind === "key"
                    ? t(failure.key, failure.values)
                    : failure.text}
                </AlertDescription>
              </Alert>
            )}
            {step === "code" && (
              <FormProvider {...codeForm}>
                <form
                  className="flex flex-col gap-6"
                  noValidate
                  onSubmit={(event) => {
                    void submitCode(event)
                  }}
                  data-testid="sign-in-code-step"
                >
                  {/* Unmounted when hidden, so react-hook-form validates
                      only the input on screen. */}
                  {recovery ? <RecoveryCodeInput /> : <CodeInput />}
                  <Button
                    type="button"
                    variant="link"
                    className="cursor-pointer self-start px-0"
                    disabled={pending}
                    onClick={() => {
                      codeForm.clearErrors(recovery ? "recovery_code" : "code")
                      setFailure(null)
                      setRecovery(!recovery)
                    }}
                  >
                    {t(
                      recovery
                        ? "auth.two_factor.use_app_code"
                        : "auth.two_factor.use_recovery_code"
                    )}
                  </Button>
                  <Button
                    type="submit"
                    className="cursor-pointer"
                    disabled={pending}
                  >
                    {t("auth.sign_in.submit")}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    className="cursor-pointer"
                    disabled={pending}
                    onClick={() => {
                      toPassword(null)
                    }}
                  >
                    {t("auth.sign_in.totp_back")}
                  </Button>
                </form>
              </FormProvider>
            )}
            {/* Unmounted at the code step; react-hook-form keeps the
                address for the way back. */}
            {step === "password" && (
              <FormProvider {...form}>
                <form
                  className="flex flex-col gap-6"
                  noValidate
                  onSubmit={(event) => {
                    void submit(event)
                  }}
                >
                  {/* aria-required: the marker itself is hidden from screen
                    readers. */}
                  <TextInput
                    label={EMAIL_LABEL}
                    source="email"
                    type="email"
                    autoComplete="username"
                    validate={REQUIRED}
                    aria-required
                  />
                  <TextInput
                    label={PASSWORD_LABEL}
                    source="password"
                    type="password"
                    autoComplete="current-password"
                    validate={REQUIRED}
                    aria-required
                  />
                  <Button
                    type="submit"
                    className="cursor-pointer"
                    disabled={pending}
                  >
                    {t("auth.sign_in.submit")}
                  </Button>
                </form>
              </FormProvider>
            )}
          </div>
        </main>
        <footer className="flex justify-center py-4 text-xs text-muted-foreground">
          <SourceLink
            className="underline-offset-4 hover:underline"
            sourceCommit={sourceCommit}
          >
            {t("app.footer.source_code")}
          </SourceLink>
        </footer>
        <Notification />
      </div>
    )
  }
  return SignInPage
}
