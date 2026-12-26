/**
 * The page of a one-time reset link („Jelszó visszaállítása”,
 * `/admin/jelszo-visszaallitas#token=...`, ADR 0006 §5): whoever holds the
 * link sets a new password with it, and then signs in.
 *
 * It is outside the layout, so it needs no session and opens whether somebody
 * is signed in or not. The server's `RESET_PAGE` (`src/domain/credentials.rs`)
 * is this page's address.
 *
 * The token is the credential. It is read from the fragment, which the browser
 * never sends, and posted in the body only. The link to the sign-in page
 * replaces this history entry, so that a step back does not bring the token up
 * again.
 *
 * The server decides whether the link and the password are good. Its refusal
 * of the password is shown at the input, unless the password was corrected
 * while the request was under way (`refused-input.ts`), and every other one
 * above the form, which stays: a busy server or a lock passes, and the link
 * still works then.
 */
import { useState, type ReactNode } from "react"
import { useNotifyIsFormInvalid } from "ra-core"
import { FormProvider, useForm, type FieldValues } from "react-hook-form"
import { Link, useLocation } from "react-router-dom"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import type { ResetPasswordRequest } from "@/bindings/ResetPasswordRequest"
import { Notification } from "@/components/admin/notification"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button, buttonVariants } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { useT } from "@/i18n/keys"
import { SourceLink } from "@/source-link/SourceLink"

import { ChangePasswordError, RESET_PASSWORD_FAILED_KEY } from "./auth-provider"
import { NewPasswordInputs, PASSWORD_LABELS } from "./ChangePasswordPage"
import { showRefusedInput } from "./refused-input"
import { SIGN_IN_PATH } from "./sign-in-navigation"

/** The client route of the page, relative to the admin basename. */
export const RESET_PASSWORD_PATH = "/jelszo-visszaallitas"

/** The values of a fresh form; only the user fills it. */
const EMPTY: FieldValues = { new_password: "", repeated_password: "" }

/**
 * The token of a reset link.
 *
 * @param hash - the location's fragment, with its `#`, or an empty string.
 * @returns the token, or an empty string when the fragment has none.
 */
export function resetToken(hash: string): string {
  return new URLSearchParams(hash.slice(1)).get("token") ?? ""
}

/** Props of {@link ResetPasswordPage}. */
export interface ResetPasswordPageProps {
  /** The build's raw `VITE_SOURCE_COMMIT`; see `SourceLink`. */
  readonly sourceCommit: string | undefined
  /** Uses the link: the auth provider's `resetPassword`. */
  readonly resetPassword: (request: ResetPasswordRequest) => Promise<void>
}

/**
 * Renders the page: the form, or that the address holds no link.
 *
 * @param props - see {@link ResetPasswordPageProps}.
 */
export function ResetPasswordPage({
  sourceCommit,
  resetPassword,
}: ResetPasswordPageProps) {
  const t = useT()
  const token = resetToken(useLocation().hash)
  return (
    <div className="flex min-h-svh flex-col">
      <main
        className="flex flex-1 items-center justify-center p-8"
        data-testid="reset-password-page"
      >
        <Card className="w-full max-w-lg">
          <CardHeader>
            <CardTitle>
              <h1>{t("auth.reset_password.title")}</h1>
            </CardTitle>
          </CardHeader>
          <CardContent className="flex flex-col gap-6">
            {token === "" ? (
              <>
                <Failure>{t("errors.reset.invalid_or_expired")}</Failure>
                <SignInLink />
              </>
            ) : (
              // The key: another link opened in this tab changes only the
              // fragment, and starts with a fresh form.
              <ResetPasswordForm
                key={token}
                token={token}
                resetPassword={resetPassword}
              />
            )}
          </CardContent>
        </Card>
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

/** Props of {@link ResetPasswordForm}. */
interface ResetPasswordFormProps {
  /** The link's token. */
  readonly token: string
  /** Uses the link. */
  readonly resetPassword: ResetPasswordPageProps["resetPassword"]
}

/**
 * The form of one link, and once the password is set, the way to the sign-in
 * page. The form is react-hook-form's own, as `ChangePasswordPage.tsx` says.
 *
 * @param props - see {@link ResetPasswordFormProps}.
 */
function ResetPasswordForm({ token, resetPassword }: ResetPasswordFormProps) {
  const t = useT()
  const [failure, setFailure] = useState<UiMessage | null>(null)
  const [done, setDone] = useState(false)
  const form = useForm({ defaultValues: EMPTY })
  // What ra-core's `Form` does too: a notification beside the field errors.
  useNotifyIsFormInvalid(form.control)
  const text = (message: UiMessage) =>
    message.kind === "key" ? t(message.key, message.values) : message.text

  const save = form.handleSubmit(async (values) => {
    setFailure(null)
    try {
      await resetPassword({ token, new_password: values.new_password })
      setDone(true)
    } catch (error) {
      if (!(error instanceof ChangePasswordError)) {
        setFailure(keyMessage(RESET_PASSWORD_FAILED_KEY))
      } else if (error.field === null) {
        setFailure(error.display)
      } else {
        showRefusedInput({
          form,
          sent: values,
          field: error.field,
          label: PASSWORD_LABELS[error.field],
          display: error.display,
          translate: t,
          report: setFailure,
        })
      }
    }
  })

  if (done) {
    return (
      <>
        <p role="status">{t("auth.reset_password.done")}</p>
        <SignInLink />
      </>
    )
  }
  return (
    <>
      <p className="text-sm text-muted-foreground">
        {t("auth.reset_password.intro")}
      </p>
      {failure !== null && <Failure>{text(failure)}</Failure>}
      <FormProvider {...form}>
        <form
          className="flex flex-col gap-6"
          noValidate
          onSubmit={(event) => {
            void save(event)
          }}
        >
          <NewPasswordInputs />
          <Button
            type="submit"
            className="cursor-pointer self-start"
            disabled={form.formState.isSubmitting}
          >
            {t("auth.reset_password.submit")}
          </Button>
        </form>
      </FormProvider>
    </>
  )
}

/**
 * A refusal, which a screen reader announces.
 *
 * @param props - `children` is the sentence.
 */
function Failure({ children }: { readonly children: ReactNode }) {
  return (
    <Alert variant="destructive">
      <AlertDescription>{children}</AlertDescription>
    </Alert>
  )
}

/**
 * The way to the sign-in page. react-router's own link: the admin's router
 * provider takes ra-core's navigation there for a sign-out.
 */
function SignInLink() {
  const t = useT()
  return (
    <Link
      className={buttonVariants({ className: "self-start" })}
      to={SIGN_IN_PATH}
      replace
    >
      {t("auth.sign_in.submit")}
    </Link>
  )
}
