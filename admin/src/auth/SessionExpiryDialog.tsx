/**
 * The in-place sign-in („Lejárt a munkamenet”): the dialog that opens over
 * a signed-in page when its session has ended, so that an open form survives
 * the end of the session (ADR 0006, "Follow-up work"; ADR 0021).
 *
 * The layout mounts it next to the page, never inside one, so a form, its
 * values and ra-core's pending save stay exactly as they were behind it. It
 * opens while a request waits in the retry queue (`session-expiry.ts`): a
 * data-provider request or ra-core's session check that met a
 * `401 unauthorized`. It asks only for the password of the account whose
 * session ended (the address is shown, not typed), and for the code of its
 * authenticator app when its two-factor sign-in is on (ADR 0006 §4, the
 * `totp` step), and signs it in again through the auth provider's
 * `resumeSession`, which sends the code only when the password step asks
 * for it:
 *
 * - `resumed`: the round ends with a sign-in, every waiting request is sent
 *   again, and the dialog closes over the unchanged page;
 * - `restart`: the new session belongs to another account, or is not a full
 *   session, so the waiting requests must not be sent under it; the dialog
 *   leaves as „Kilépés” does (below), which ends that session on the server;
 * - a failed sign-in keeps the dialog open with the sign-in screen's own
 *   message (`codeErrorMessage`), and the user may try again. It empties
 *   the code, which the app replaces every 30 seconds anyway, unless the next
 *   one was typed during the sign-in;
 * - `TotpStepRequired`: two-factor was turned on after the page read the
 *   account, so the dialog had not asked for the code. The code input
 *   appears, with the focus in it, and the next attempt sends both.
 *
 * „Kilépés” is a sign-out that the server confirms (`signOut`, the auth
 * provider's `logout` with `SIGN_OUT_PARAMS`): `POST /auth/logout`, whose
 * `401` (the usual answer: the session had ended) or `204` (a session was
 * still there, for example one that another tab or a `restart` left in the
 * cookie) says that no session is left. Only then are the waiting requests
 * dropped, without an answer (`session-expiry.ts`), ra-core shows the
 * sign-in page, and what was not saved is lost, as the dialog says. So the
 * sign-in page never shows while the cookie may still hold a session, which
 * on a shared computer would be left to the next person (ADR 0006 §2). A
 * sign-out that the server did not confirm keeps the dialog open with the
 * user menu's message (`signOutErrorMessage`), and the requests keep
 * waiting.
 *
 * These rules (only the account whose session ended continues; a `restart`
 * sends nothing that waits and ends that session; „Kilépés” is the
 * confirmed sign-out) are the maintainer's answer of 2026-11-15, "Confirm
 * all three as built" (research: DECISIONS R37 (D158)). ADR 0006 does not
 * say who signs in here; `admin/CLAUDE.md` (Authentication) quotes the
 * question.
 *
 * Nothing else closes the dialog: not Escape and not a click beside it,
 * because either would leave the page waiting with no way to go on. Both
 * buttons are disabled while a sign-in or a sign-out is on its way: leaving
 * during a sign-in could race a session cookie that the sign-in sets after
 * the sign-out. The sign-in gives up after the provider's
 * `RESUME_TIMEOUT_MS`, so it always hands the buttons back. A sign-out that
 * stalls leaves a reload as the way on, which costs nothing more: the user
 * has already chosen to leave the unsaved changes.
 *
 * Nor does the dialog close what is open on the page behind it: a popup, a
 * menu or a select stays open, with what was typed into it. Base UI leaves
 * them alone while the focus and the presses are inside this dialog, and three
 * things here see to the rest: how the focus gets into the dialog
 * (`focusPassword`), that a press beside the dialog is one in it
 * (`COVERS_THE_PAGE`), and that Base UI does not see a press on no element at
 * all (`hidePressesOnNoElement`). A press on a notice, which lies above the
 * dialog, still closes them, as it does without the dialog.
 *
 * The queue and the three auth calls come in as props, so tests mount the
 * dialog with stubs, and nothing here reads `window`.
 */
import {
  useEffect,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
  type FormEvent,
} from "react"

import type { UiMessage } from "@/api/error-envelope"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { useT } from "@/i18n/keys"
import { RequiredLabel } from "@/resources/RequiredLabel"

import {
  TotpStepRequired,
  type ResumeOutcome,
  type SessionAccount,
} from "./auth-provider"
import type { SessionExpiry } from "./session-expiry"
import { codeErrorMessage } from "./SignInPage"
import { signOutErrorMessage } from "./use-sign-out"

/**
 * The parts of {@link SessionExpiryDialogProps} that are fixed for the
 * admin's lifetime, so the layout binds them once at start-up
 * (`createAppLayout`); the sign-out comes from ra-core's context at render.
 */
export interface SessionExpiryOptions {
  /** The retry queue that the providers send through. */
  readonly expiry: SessionExpiry
  /**
   * The account whose session ended; the auth provider's `sessionAccount`.
   * Read when the dialog opens.
   */
  readonly account: () => SessionAccount | undefined
  /**
   * Signs that account in again; the auth provider's `resumeSession`, with
   * the code when the dialog asks for one. It rejects with a `SignInError`
   * when the sign-in failed, and with a `TotpStepRequired` when it needs a
   * code that it did not get.
   */
  readonly resume: (password: string, code?: string) => Promise<ResumeOutcome>
}

/** Props of {@link SessionExpiryDialog}. */
export interface SessionExpiryDialogProps extends SessionExpiryOptions {
  /**
   * Ends the session on the server and leaves for the sign-in page: the
   * layout passes `useConfirmedSignOut()` (`use-sign-out.ts`). It resolves
   * once the server confirmed that no session is left, and rejects (with a
   * `SignOutError` from the auth provider) when it did not.
   */
  readonly signOut: () => Promise<void>
}

/**
 * Registers with the retry queue while it is mounted, and shows the
 * in-place sign-in while a request waits.
 *
 * @param props - see {@link SessionExpiryDialogProps}.
 */
export function SessionExpiryDialog({
  expiry,
  account,
  resume,
  signOut,
}: SessionExpiryDialogProps) {
  const open = useSyncExternalStore(expiry.subscribe, expiry.isWaiting)
  // Mounted means a 401 may wait: the layout renders this only with a
  // session. Unmounting (the sign-in page replaced the layout) hands every
  // waiting request its 401.
  useEffect(() => expiry.attach(), [expiry])
  return (
    <Dialog
      open={open}
      // Controlled: the queue alone opens and closes the dialog, so Escape,
      // which asks to close, changes nothing; and a click beside it does
      // not even ask.
      onOpenChange={ignoreCloseRequest}
      disablePointerDismissal
    >
      {/* Mounted only while open, so every opening starts with an empty
          password and no message. */}
      {open && (
        <SignInAgain
          expiry={expiry}
          email={account()?.email ?? ""}
          twoFactor={account()?.totpEnabled ?? false}
          resume={resume}
          signOut={signOut}
        />
      )}
    </Dialog>
  )
}

/**
 * Ignores the dialog's own requests to close: Escape, and anything else
 * Base UI may add (`disablePointerDismissal` keeps a click beside it from
 * asking at all).
 */
function ignoreCloseRequest(): void {}

/**
 * Lays the dialog's popup, invisibly and behind its content, over the whole
 * page. Base UI takes a press for the dialog's own only inside the popup; its
 * backdrop does not count, so a press beside the dialog would close a popup,
 * a menu or a select that is open on the page. The popup is centred, so the
 * longer side of the window reaches past every edge.
 */
const COVERS_THE_PAGE = "before:absolute before:-inset-[100vmax] before:-z-10"

/** The events by which Base UI learns of a press outside a popup. */
const PRESS_EVENTS = ["pointerdown", "mousedown", "touchstart", "click"]

/**
 * Hides the presses on no element of the page from Base UI, which would close
 * a popup, a menu or a select that is open on the page. Their target is the
 * root element or the body:
 *
 * - a page that scrolls keeps an empty strip in the place of its scrollbar
 *   while a modal dialog is open (`scrollbar-gutter`), into which no element
 *   reaches, {@link COVERS_THE_PAGE} neither;
 * - a press that begins in the dialog and ends in that strip or on a notice,
 *   as when a text is selected with the mouse, clicks what holds both.
 *
 * The window sees an event before Base UI's listeners on the document do. What
 * the browser itself does with the press is left alone.
 *
 * @param popup - the dialog's popup, from its `ref`.
 * @returns what React calls when the popup leaves the page: it ends the hiding.
 */
function hidePressesOnNoElement(popup: HTMLElement | null) {
  const page = popup?.ownerDocument
  const view = page?.defaultView
  const hide = (event: Event) => {
    if (event.target === page?.documentElement || event.target === page?.body) {
      event.stopPropagation()
    }
  }
  const options = { capture: true, passive: true }
  for (const type of PRESS_EVENTS) {
    view?.addEventListener(type, hide, options)
  }
  return () => {
    for (const type of PRESS_EVENTS) {
      view?.removeEventListener(type, hide, options)
    }
  }
}

/** Props of {@link SignInAgain}. */
interface SignInAgainProps {
  /** The retry queue, whose round the form ends. */
  readonly expiry: SessionExpiry
  /** The address of the account whose session ended, shown read-only. */
  readonly email: string
  /**
   * Whether that account had two-factor on when the page last read it, so
   * the code input shows from the start.
   */
  readonly twoFactor: boolean
  /** The auth provider's `resumeSession`. */
  readonly resume: (password: string, code?: string) => Promise<ResumeOutcome>
  /** The confirmed sign-out; see {@link SessionExpiryDialogProps}. */
  readonly signOut: () => Promise<void>
}

/**
 * The dialog's content: the address, the password, the code when the
 * account signs in with two-factor, the message of a failed attempt, and the
 * two ways on.
 *
 * @param props - see {@link SignInAgainProps}.
 */
function SignInAgain({
  expiry,
  email,
  twoFactor,
  resume,
  signOut,
}: SignInAgainProps) {
  const t = useT()
  const passwordRef = useRef<HTMLInputElement>(null)
  const codeRef = useRef<HTMLInputElement>(null)
  const emailId = useId()
  const passwordId = useId()
  const requiredId = useId()
  const codeId = useId()
  const codeHintId = useId()
  const codeRequiredId = useId()
  const [password, setPassword] = useState("")
  const [missing, setMissing] = useState(false)
  const [code, setCode] = useState("")
  const [codeMissing, setCodeMissing] = useState(false)
  // Set when an attempt found two-factor on that the page did not know of.
  const [codeAsked, setCodeAsked] = useState(false)
  const askCode = twoFactor || codeAsked
  const [failure, setFailure] = useState<UiMessage | null>(null)
  const [pending, setPending] = useState(false)

  // The input appears with this render: the focus moves there afterwards.
  useEffect(() => {
    if (codeAsked) {
      codeRef.current?.focus()
    }
  }, [codeAsked])

  /**
   * Takes the focus from the page and puts it into the password, in the same
   * task in which the dialog enters the page. Both keep a popup of the page
   * open, which Base UI closes when the focus goes from its button, or by a
   * press from inside it, to an element elsewhere: the focus first goes
   * nowhere, and no press can come before it, as one could before the next
   * animation frame, for which Base UI alone waits.
   *
   * It does so in a microtask, once Base UI has looked where the focus is: a
   * focus that Base UI finds in the dialog already is put back into the
   * password in that next frame, also from the code, if the user has gone on
   * to it by then.
   *
   * @returns the password, for Base UI's own frame: asking for it calls off
   *   the frame in which a popup that has only just opened would take the
   *   focus back out of the dialog.
   */
  const focusPassword = () => {
    const password = passwordRef.current
    queueMicrotask(() => {
      const focused = password?.ownerDocument.activeElement
      if (focused instanceof HTMLElement) {
        focused.blur()
      }
      password?.focus()
    })
    return password
  }

  /**
   * Signs out with the server's confirmation, which ends the wait; on a
   * failure, shows why and keeps the requests waiting. Called with
   * `pending` already set.
   */
  const leave = async () => {
    try {
      await signOut()
    } catch (error) {
      setFailure(signOutErrorMessage(error))
      setPending(false)
      return
    }
    // The auth provider's sign-out has given the in-place sign-in up
    // already; this repeats it for a `signOut` that does not, so the
    // dialog never relies on what the provider does inside. The queue then
    // closes the dialog, which unmounts this form, so no state is set after
    // it.
    expiry.abandon()
  }

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (pending) {
      return
    }
    // The browser's own validation is off (`noValidate`): it would speak
    // the browser's language. ra-core's Hungarian message instead.
    const noPassword = password === ""
    const noCode = askCode && code.trim() === ""
    setMissing(noPassword)
    setCodeMissing(noCode)
    if (noPassword || noCode) {
      ;(noPassword ? passwordRef : codeRef).current?.focus()
      return
    }
    setFailure(null)
    setPending(true)
    let outcome: ResumeOutcome
    try {
      // Without a code argument when the dialog asks for none.
      outcome = await (askCode ? resume(password, code) : resume(password))
    } catch (error) {
      if (error instanceof TotpStepRequired) {
        setCodeAsked(true)
      } else {
        // What the input holds now; `code` is what was sent.
        const isChanged = askCode && codeRef.current?.value !== code
        setFailure(codeErrorMessage(error, isChanged, t))
        if (!isChanged) {
          setCode("")
        }
      }
      setPending(false)
      return
    }
    if (outcome === "resumed") {
      // Ends the round; the queue then closes the dialog, which unmounts
      // this form, so no state is set after it.
      expiry.resume()
      return
    }
    // `restart`: the cookie holds a session that the waiting requests are
    // not sent under; end it before the sign-in page shows. `pending` stays
    // set.
    await leave()
  }

  return (
    <DialogContent
      ref={hidePressesOnNoElement}
      className={COVERS_THE_PAGE}
      showCloseButton={false}
      initialFocus={focusPassword}
      data-testid="session-expiry-dialog"
    >
      <DialogHeader>
        <DialogTitle>{t("auth.session_expired.title")}</DialogTitle>
        <DialogDescription>{t("auth.session_expired.intro")}</DialogDescription>
      </DialogHeader>
      {failure !== null && (
        <Alert variant="destructive">
          <AlertDescription>
            {failure.kind === "key"
              ? t(failure.key, failure.values)
              : failure.text}
          </AlertDescription>
        </Alert>
      )}
      <form
        className="flex flex-col gap-4"
        noValidate
        onSubmit={(event) => {
          void submit(event)
        }}
      >
        <div className="flex flex-col gap-2">
          <Label htmlFor={emailId}>{t("auth.sign_in.email")}</Label>
          {/* Read-only: only the account whose session ended may take the
              waiting requests over. `autoComplete` lets a password manager
              match the password to it. */}
          <Input
            id={emailId}
            name="email"
            type="email"
            autoComplete="username"
            value={email}
            readOnly
          />
        </div>
        <div className="flex flex-col gap-2">
          <RequiredLabel htmlFor={passwordId}>
            {t("auth.sign_in.password")}
          </RequiredLabel>
          <Input
            ref={passwordRef}
            id={passwordId}
            name="password"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(event) => {
              setPassword(event.target.value)
            }}
            aria-required
            aria-invalid={missing}
            aria-describedby={missing ? requiredId : undefined}
          />
          {missing && (
            <p id={requiredId} className="text-sm text-destructive">
              {t("ra.validation.required")}
            </p>
          )}
        </div>
        {askCode && (
          <div className="flex flex-col gap-2">
            <RequiredLabel htmlFor={codeId}>
              {t("auth.two_factor.code")}
            </RequiredLabel>
            <Input
              ref={codeRef}
              id={codeId}
              name="code"
              autoComplete="one-time-code"
              inputMode="numeric"
              value={code}
              onChange={(event) => {
                setCode(event.target.value)
              }}
              aria-required
              aria-invalid={codeMissing}
              aria-describedby={
                codeMissing ? `${codeHintId} ${codeRequiredId}` : codeHintId
              }
            />
            <p id={codeHintId} className="text-sm text-muted-foreground">
              {t("auth.two_factor.code_hint")}
            </p>
            {codeMissing && (
              <p id={codeRequiredId} className="text-sm text-destructive">
                {t("ra.validation.required")}
              </p>
            )}
          </div>
        )}
        <p className="text-sm text-muted-foreground">
          {t("auth.session_expired.leave_notice")}
        </p>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            className="cursor-pointer"
            disabled={pending}
            onClick={() => {
              if (pending) {
                return
              }
              setFailure(null)
              setPending(true)
              void leave()
            }}
          >
            {t("auth.session_expired.leave")}
          </Button>
          <Button type="submit" className="cursor-pointer" disabled={pending}>
            {t("auth.sign_in.submit")}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  )
}
