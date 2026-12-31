/**
 * backend3's ra-core auth provider: the admin's only client of
 * `/api/admin/auth` (ADR 0006).
 *
 * Why hand-written: the session lives in the `__Host-admin_session` cookie,
 * which page scripts cannot read (`HttpOnly`, ADR 0006 §1), so the admin can
 * never inspect a token. It asks the server instead: `login` posts the
 * e-mail address and password to `/auth/login`, which sets the cookie, and
 * `checkAuth` and `getIdentity` read `/auth/me`, which answers the signed-in
 * account or `401`. The browser sends the cookie by itself, because the admin
 * and its API share one origin (ADR 0004 §3).
 *
 * The rules this module carries:
 *
 * - `checkError` signs the user out on `401` only, never on `403` (ADR 0006,
 *   "Follow-up work"): a `403` is a permission refusal that the screen shows
 *   in Hungarian (ADR 0007), and the session is still good.
 * - An account with two-factor on signs in in two steps (ADR 0006 §4): the
 *   password step answers `totp` and opens no session, so `login` rejects
 *   with {@link TotpStepRequired} and the sign-in page asks for the code of
 *   the authenticator app; `login` with that code posts `/auth/totp`, which
 *   opens the session. One of the account's recovery codes may stand in for
 *   the code, once (`{recovery_code}`, ADR 0006 §6). The code step names its
 *   refusals ({@link totpStepError}): a wrong or used code or recovery code,
 *   and a step whose five minutes are over, which starts again from the
 *   password.
 * - A failed sign-in shows the generic `errors.invalid_credentials` for every
 *   `401` of the password step, whatever the body says, so the screen tells
 *   nothing about which part was wrong (ADR 0006 §4, "Same answer for every
 *   failure"). Any other
 *   answer that carries an error envelope shows the envelope's own code
 *   (ADR 0021 §4): a refused body (`422 invalid_body`, `413 body_too_large`),
 *   and a `5xx` whose body is an envelope too. A network failure, and any
 *   answer without a readable envelope (Loco's own `500` body, a proxy's
 *   page, an empty answer, a `200` with a step this build does not know),
 *   shows `auth.sign_in.failed`.
 * - `logout` ends the session on the server only when the user asked to sign
 *   out: the user menu's „Kijelentkezés” passes {@link SIGN_OUT_PARAMS}
 *   (`use-sign-out.ts`), and `logout` then posts `/auth/logout`, which
 *   revokes every session of the account and deletes the cookie (ADR 0006
 *   §2). ra-core also calls `logout`, with `{}`, after `checkAuth` or
 *   `checkError` found no session, and on a route a visitor without one may
 *   not see; the server then has nothing to end, so `logout` only lets
 *   ra-core clear its caches and show the sign-in page. Posting there too
 *   would send a request, and log a `401`, before every sign-in page.
 * - A sign-out ends only on the server's word: `204`, or `401`, which says
 *   that the session had ended already (expired, or revoked from another
 *   tab or device). Any other answer, and a network failure, rejects with a
 *   {@link SignOutError}, so ra-core keeps the user on the page, signed in,
 *   and the user menu shows why: the cookie still holds a valid session, and
 *   a sign-out that only looked done would leave it to the next person at a
 *   shared computer.
 * - `refreshSession`, which ra-core never calls, posts `/auth/refresh`, the
 *   explicit sliding refresh (ADR 0006 §1): the server renews the session
 *   cookie for two hours, up to the session's absolute limit. The activity
 *   tracker (`activity-refresh.ts`) calls it on typing or clicking, at most
 *   every 10 minutes, so a long edit without saves stays signed in. It never
 *   rejects and never signs out: it reports a {@link RefreshOutcome}, and a
 *   session that has ended meets its `401` on the next real request, where
 *   `checkError` handles it. It gives up on an answer that has not come
 *   after {@link REFRESH_TIMEOUT_MS}, so the tracker can call again.
 * - `canAccess` answers from the last `/auth/me` answer, without a request
 *   of its own (ADR 0007 §7): `checkAuth` reads `/auth/me` before ra-core
 *   renders a page, and the provider keeps that answer. Only when it holds
 *   none yet does `canAccess` read it, once for all the questions that wait.
 *   The answer is `decideAccess` (`./access.ts`): the access map the server
 *   computed, and the record-level rules that the admin mirrors.
 * - A `403` refetches `/auth/me` (ADR 0007 §7): the server refused although
 *   the access map allowed the call, which happens when the account's roles
 *   or grants changed since the last answer, for example from another
 *   session. The refetch is a read sent after the refusal, never one that
 *   was already in flight and may carry the old access (`refetchMe`).
 *   `checkError` then keeps the user signed in, and when the new
 *   answer differs, {@link AuthProviderOptions.onAccessChange} lets ra-core
 *   ask its cached access questions again, so the sidebar and the screens
 *   follow at once. The refused call's own notification shows the Hungarian
 *   message (`refusalError`, `src/api/error-envelope.ts`). Only a `401`,
 *   from the call or from that refetch, signs the user out, and the
 *   refetch's `401 unauthorized` first waits for the in-place sign-in, as
 *   `checkAuth`'s does (below).
 * - A session that ends under an open page is renewed in place, not by the
 *   sign-in page (ADR 0006, "Follow-up work"). When the `/auth/me` read of
 *   `checkAuth`, or the refetch of a `403`, answers `401 unauthorized`, the
 *   check waits on the retry queue of `session-expiry.ts` while the layout's
 *   dialog is mounted, instead of rejecting, so ra-core's session check,
 *   which react-query repeats whenever the tab comes back into view, cannot
 *   swap the layout and its open form for the sign-in page; after the
 *   sign-in it reads `/auth/me` again. Without a mounted dialog (the first
 *   check of a page load) the `401` rejects at once, as before. The read
 *   itself never waits, so `getIdentity` and `canAccess`, which share it,
 *   never wait: `getIdentity`'s `401` leaves ra-core's identity as it was,
 *   and nothing signs out on it. The dialog signs in again with
 *   `resumeSession`, for the account whose session ended, which
 *   `sessionAccount` names: the account of the last `/auth/me` answer that
 *   the provider kept, with the code too when its two-factor is on. The
 *   waiting requests are sent again only when that
 *   same account holds a full `admin` session again (`resumed`); otherwise
 *   (`restart`) the dialog ends the new session with the confirmed
 *   sign-out. Both rules, with „Kilépés” as the same confirmed sign-out, are
 *   the maintainer's answer of 2026-11-15, "Confirm all three as built"
 *   (research: DECISIONS R37 (D158)). `resumeSession` gives up after
 *   {@link RESUME_TIMEOUT_MS}, so a stalled request never leaves the dialog
 *   without a way on. Every `logout` gives the in-place sign-in up, so no
 *   `401` opens the dialog while ra-core leaves the signed-in pages.
 * - One sign-out is enough. ra-core calls `logout({})`, which navigates to
 *   the sign-in page and may notify, for every check that rejects, so a
 *   check must not reject because the user has just signed out. A
 *   `checkAuth` or `checkError` that began before a `logout` therefore never
 *   settles after it, as the data provider's calls do not
 *   (`answerUnlessLeft`, `session-expiry.ts`). A request that the page sent
 *   even later, on its way out, meets a `401` too, and `checkError` does not
 *   answer that one either, until somebody signs in or `/auth/me` names an
 *   account again. A `checkAuth` that begins after the sign-out always asks
 *   the server: the user may go back, and another tab may have signed in.
 * - Only a `401` says that the session has ended. A `checkAuth` that fails
 *   in any other way (a `5xx` while backend3 restarts, no network, an answer
 *   this build cannot read) resolves while the provider keeps an answer of
 *   this session: rejecting would make ra-core swap the open page, with any
 *   unsaved form, for the sign-in page, while the cookie still holds a valid
 *   session. The server checks every request itself, and the next check asks
 *   again. Without a kept answer (the first check of a page load or after a
 *   sign-in) there is no page to keep, and the check rejects.
 * - A sign-in on the sign-in page starts afresh, also when nobody signed
 *   out before it: going Back to that page is no sign-out, so the session,
 *   the caches and the requests of the old page are still there. `login`
 *   therefore leaves the old session as a sign-out does (nothing that began
 *   before gets an answer any more), and calls
 *   {@link SignInParams.onSignedIn}, where the page empties ra-core's
 *   caches, before ra-core opens a page. A refused sign-in changes nothing.
 *   `resumeSession` does none of this: the same account goes on.
 *   `hadSession` tells that page whether a session was open before, which
 *   decides where the sign-in starts (`SignInPage.tsx`).
 * - The kept answer belongs to one session: a sign-in, a sign-out and a
 *   `401` that `checkAuth` or `checkError` rejects with drop it, so the next
 *   account never sees the previous one's access. A `401` that waits for the
 *   in-place sign-in keeps it, so `canAccess` goes on answering the open
 *   page's questions while the dialog is open (a rejection there would send
 *   the page to the authentication-error page), and a resumed session
 *   replaces it with the answer that `resumeSession` read.
 *
 * - `changePassword` posts the own password change (ADR 0006 §6). Its answer
 *   sets the new session cookie, so the user stays signed in. A wrong current
 *   password answers `401 invalid_credentials`, which is no ended session:
 *   only a `401 unauthorized` waits for the in-place sign-in.
 * - An account that must change its password first gets a session that can do
 *   nothing else (ADR 0006 §4, the `change_password` step). `login` accepts
 *   it like any other, and `passwordChangeDue` tells the layout's guard
 *   (`ForcedPasswordChange.tsx`) from the scope of the last kept `/auth/me`
 *   answer, so a reload and another tab's sign-in show the same screen. After
 *   the change the same cookie holds a full session, and `changePassword`
 *   reads `/auth/me` again. The in-place sign-in does not go on with such a
 *   session: it is a `restart`. While the change is due, `checkError` does
 *   not answer a `401`: it belongs to a page that the forced screen replaced.
 * - `updateAccount` saves the own name and e-mail address (ADR 0006 §7), with
 *   the same rule for a wrong current password. It keeps the saved account,
 *   so that the in-place sign-in signs in with the new address, and a read
 *   of `/auth/me` that was on its way meanwhile never brings the old one back.
 * - `dropAccountReads` does the same for a change of the own account that the
 *   provider does not send itself, such as a save in „Felhasználók”: the
 *   read that follows it is a request of its own (`use-own-identity.ts`).
 * - `startTotp`, `confirmTotp` and `disableTotp` turn two-factor sign-in on
 *   and off on the same page (ADR 0006 §6). A start answers the new secret
 *   once, and the provider keeps none of it. Turning it on or off ends every
 *   other session and sets this one's new cookie, as a password change does,
 *   and then reads `/auth/me` again, whose `totp_enabled` the page shows. A
 *   wrong password of either (ADR 0069 for turning it on), or a wrong code
 *   or recovery code of a turn-off, answers `401 invalid_credentials`, which
 *   is no ended session either. Turning it on answers the first recovery
 *   codes, and `regenerateRecoveryCodes` a new set in place of the old one,
 *   which ends no session; the provider keeps none of them, as no later
 *   answer shows them again.
 * - `resetPassword` posts the use of a one-time reset link (ADR 0006 §5). It
 *   needs no session and opens none, so it changes nothing that the provider
 *   keeps. The token goes in the body, never in a URL.
 *
 * Configuration arrives as explicit options ({@link AuthProviderOptions}),
 * the `fetch` function included, so tests drive the provider against a stub
 * and nothing here reads `window`.
 */
import type { AuthProvider, UserIdentity } from "ra-core"

import { basePathProblem } from "@/api/base-path"
import {
  envelopeMessage,
  keyMessage,
  parseErrorEnvelope,
  type UiMessage,
} from "@/api/error-envelope"
import type { AccountRequest } from "@/bindings/AccountRequest"
import type { ChangePasswordRequest } from "@/bindings/ChangePasswordRequest"
import type { LoginRequest } from "@/bindings/LoginRequest"
import type { LoginResponse } from "@/bindings/LoginResponse"
import type { LoginStep } from "@/bindings/LoginStep"
import type { LoginTotpRequest } from "@/bindings/LoginTotpRequest"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RecoveryCodesRequest } from "@/bindings/RecoveryCodesRequest"
import type { RecoveryCodesResponse } from "@/bindings/RecoveryCodesResponse"
import type { ResetPasswordRequest } from "@/bindings/ResetPasswordRequest"
import type { TotpConfirmRequest } from "@/bindings/TotpConfirmRequest"
import type { TotpDisableRequest } from "@/bindings/TotpDisableRequest"
import type { TotpStartResponse } from "@/bindings/TotpStartResponse"
import { RECORD_CHANGED, isVersion } from "@/data-provider/stale-save"
import type { MessageKey } from "@/i18n/keys"

import { decideAccess } from "./access"
import { readAccess, readPermissions, readRoles } from "./authz"
import {
  answerUnlessLeft,
  isSessionEnded,
  SESSION_ENDED_CODE,
  sendWithSignIn,
  type SessionExpiry,
  type SignInWait,
} from "./session-expiry"

/** The sign-in endpoint, relative to the API base path. */
export const LOGIN_PATH = "/auth/login"
/**
 * The sign-in's two-factor step, relative to the API base path: the code of
 * the authenticator app, after a `totp` answer of {@link LOGIN_PATH}.
 */
export const TOTP_PATH = "/auth/totp"
/** The signed-in account's endpoint, relative to the API base path. */
export const ME_PATH = "/auth/me"
/** The sign-out endpoint, relative to the API base path. */
export const LOGOUT_PATH = "/auth/logout"
/** The sliding session refresh, relative to the API base path. */
export const REFRESH_PATH = "/auth/refresh"
/** The own password change, relative to the API base path. */
export const CHANGE_PASSWORD_ENDPOINT = "/auth/change-password"
/** The use of a reset link, relative to the API base path. */
export const RESET_PASSWORD_ENDPOINT = "/auth/reset-password"
/** The own name and e-mail address, relative to the API base path. */
export const ACCOUNT_ENDPOINT = "/account"
/** A new two-factor secret, relative to the API base path. */
export const TOTP_START_ENDPOINT = "/account/totp/start"
/** Turning two-factor sign-in on, relative to the API base path. */
export const TOTP_CONFIRM_ENDPOINT = "/account/totp/confirm"
/** Turning two-factor sign-in off, relative to the API base path. */
export const TOTP_DISABLE_ENDPOINT = "/account/totp/disable"
/** A new set of recovery codes, relative to the API base path. */
export const RECOVERY_CODES_ENDPOINT = "/account/totp/recovery-codes"

/** The message of a sign-in that failed for any reason but a refusal. */
export const SIGN_IN_FAILED_KEY = "auth.sign_in.failed" satisfies MessageKey
/** The message of every `401` answer to a sign-in. */
export const INVALID_CREDENTIALS_KEY =
  "errors.invalid_credentials" satisfies MessageKey
/**
 * What ra-core shows when `checkAuth` finds no session: it translates the
 * rejection's `message` (`useCheckAuth`).
 */
export const NO_SESSION_KEY = "ra.auth.auth_check_error" satisfies MessageKey
/** What ra-core shows when `checkAuth` could not ask the server. */
export const CHECK_FAILED_KEY =
  "ra.notification.http_error" satisfies MessageKey
/** What ra-core shows when `checkError` ends a session that expired. */
export const SESSION_ENDED_KEY = "errors.unauthorized" satisfies MessageKey
/**
 * The message of a sign-out that the server did not confirm and that
 * carries no readable error envelope.
 */
export const SIGN_OUT_FAILED_KEY = "auth.sign_out.failed" satisfies MessageKey
/**
 * The message of a password change that the server neither confirmed nor
 * refused with a readable error envelope.
 */
export const CHANGE_PASSWORD_FAILED_KEY =
  "auth.change_password.failed" satisfies MessageKey
/**
 * The message of the use of a reset link that the server neither confirmed
 * nor refused with a readable error envelope.
 */
export const RESET_PASSWORD_FAILED_KEY =
  "auth.reset_password.failed" satisfies MessageKey
/**
 * The message of a save of the own account that the server neither confirmed
 * nor refused with a readable error envelope.
 */
export const ACCOUNT_FAILED_KEY = "auth.account.failed" satisfies MessageKey
/** The message of a wrong current password, in every form that asks for it. */
export const CURRENT_PASSWORD_WRONG_KEY =
  "auth.change_password.current_wrong" satisfies MessageKey
/**
 * The message of a step of two-factor sign-in that the server neither
 * confirmed nor refused with a readable error envelope.
 */
export const TWO_FACTOR_FAILED_KEY =
  "auth.two_factor.failed" satisfies MessageKey
/**
 * The message of a request for new recovery codes that the server neither
 * answered with the codes nor refused with a readable error envelope: the
 * old set may be void all the same.
 */
export const RECOVERY_CODES_FAILED_KEY =
  "auth.two_factor.regenerate_failed" satisfies MessageKey
/**
 * The message of a `401 invalid_credentials` at `code`, of a turn-off or of
 * the sign-in's code step (`POST /auth/totp`, {@link totpStepError}): the
 * code is wrong, or its 30 seconds were used already.
 */
export const TOTP_CODE_WRONG_KEY =
  "auth.two_factor.code_wrong" satisfies MessageKey
/**
 * The message of a `401 invalid_credentials` at `recovery_code`, of a
 * turn-off or of the sign-in's code step: the recovery code is none of the
 * account's unused ones.
 */
export const RECOVERY_CODE_WRONG_KEY =
  "auth.two_factor.recovery_code_wrong" satisfies MessageKey
/**
 * What the sign-in's code step says: the password was right, and the code of
 * the authenticator app comes next.
 */
export const TOTP_STEP_KEY = "auth.sign_in.totp_intro" satisfies MessageKey
/**
 * The message of a code step that cannot go on: its five minutes are over,
 * or the account changed since the password step (`401 unauthorized`).
 */
export const TOTP_STEP_EXPIRED_KEY =
  "auth.sign_in.totp_expired" satisfies MessageKey

/**
 * The `params` that ask `logout` to end the session on the server: what the
 * user menu's „Kijelentkezés” passes through ra-core's `useLogout`, which
 * hands them to `authProvider.logout` unchanged. ra-core's own calls pass
 * `{}` (see the module documentation).
 */
export const SIGN_OUT_PARAMS = Object.freeze({ endSession: true } as const)

/**
 * What the sign-in page passes to `login` through ra-core's `useLogin`,
 * which hands it to `authProvider.login` unchanged.
 */
export interface SignInParams extends LoginRequest {
  /**
   * Called once the server accepted the sign-in, before `login` resolves and
   * so before ra-core opens a page. Never sent to the server. Not called
   * when the sign-in goes on with the code ({@link TotpStepRequired}).
   */
  readonly onSignedIn?: () => void
}

/**
 * What the sign-in page's code step passes to `login`, after `login` with
 * {@link SignInParams} rejected with {@link TotpStepRequired}: the code of
 * the authenticator app, or a recovery code in its place.
 *
 * A type, not an interface: the generated `LoginTotpRequest` is a union,
 * which an interface cannot extend.
 */
export type CodeSignInParams = LoginTotpRequest & {
  /** As {@link SignInParams.onSignedIn}: called once the code opened a session. */
  readonly onSignedIn?: () => void
}

/**
 * The members of the own account's save that a refusal can name: those that
 * „Fiókom” has an input for, so not the version that the page adds itself.
 */
export type AccountField = Exclude<
  keyof AccountRequest,
  "version" | "overwrite"
>

/**
 * The members of the own account's two-factor requests that a refusal can
 * name: the password, the code, or the recovery code in its place.
 */
export type TwoFactorField = "current_password" | CodeField

/** The two codes, of which every step takes one. */
export type CodeField = "code" | "recovery_code"

/**
 * Whether ra-core's `logout` call is the user's sign-out.
 *
 * @param params - what `useLogout` passed on.
 * @returns `true` only for an object whose `endSession` is exactly `true`,
 *   as {@link SIGN_OUT_PARAMS} has it.
 */
export function isSignOutRequest(params: unknown): boolean {
  return (
    typeof params === "object" &&
    params !== null &&
    (params as { endSession?: unknown }).endSession === true
  )
}

/** Options of {@link createAuthProvider}. */
export interface AuthProviderOptions {
  /**
   * Root-relative base path of the admin API, for example `/api/admin`; the
   * same rule as the data provider's (`src/api/base-path.ts`).
   */
  readonly apiBaseUrl: string
  /**
   * The `fetch` to call. `main.tsx` passes the browser's, bound to `window`;
   * tests pass a stub.
   */
  readonly fetch: typeof globalThis.fetch
  /**
   * How long `refreshSession` waits for an answer before it gives up, in
   * milliseconds; at least 1. {@link REFRESH_TIMEOUT_MS} unless a test says
   * otherwise.
   */
  readonly refreshTimeoutMs?: number
  /**
   * How long `resumeSession` waits for its two answers (the sign-in and
   * `/auth/me`) together before it gives up, in milliseconds; at least 1.
   * {@link RESUME_TIMEOUT_MS} unless a test says otherwise.
   */
  readonly resumeTimeoutMs?: number
  /**
   * The retry queue of the in-place sign-in (`createSessionExpiry`), where
   * the `401 unauthorized` of `checkAuth`, and of the `/auth/me` refetch of
   * a `403`, waits while the layout's dialog is mounted. `main.tsx` passes
   * the one queue that the data provider and the app get too; a queue with
   * no dialog attached hands every `401` back at once.
   */
  readonly sessionExpiry: SessionExpiry
  /**
   * Called after a `/auth/me` answer changed what the signed-in account
   * may do (its access map, permissions, admin flag or scope), so that the
   * answers ra-core cached for `canAccess` are asked again. `main.tsx`
   * passes `invalidateAccessChecks` (`./access-checks.ts`) over the query
   * client it gives `<Admin>`; without it, ra-core re-asks only when a
   * component mounts again. Never called for the first answer of a session.
   */
  readonly onAccessChange?: () => void
}

/**
 * How long `refreshSession` waits for an answer: 30 seconds.
 *
 * Why it is bounded: the activity tracker starts no new refresh while one
 * is open, and neither the browser nor backend3 (Loco's request timeout is
 * off) ends a request that stalls, so one hung call would stop the refresh
 * for good and end a long edit at the token's two hours. The refresh is a
 * small request that answers at once; 30 seconds is far beyond a slow
 * answer and far below the tracker's 10-minute interval.
 */
export const REFRESH_TIMEOUT_MS = 30 * 1000

/**
 * How long `resumeSession`, the in-place sign-in, waits for its answers:
 * 30 seconds.
 *
 * Why it is bounded: the dialog disables both of its buttons while the
 * sign-in is on its way, because leaving then could race a session cookie
 * that the sign-in sets after the sign-out. Neither the browser nor
 * backend3 ends a request that stalls, so without a bound one stalled
 * request would leave a reload as the only way on, and a reload loses the
 * open form that the dialog exists to keep. The bound is the refresh's
 * ({@link REFRESH_TIMEOUT_MS}): far beyond a slow sign-in, which checks one
 * password hash, and short enough that the user can try again or leave.
 */
export const RESUME_TIMEOUT_MS = 30 * 1000

/**
 * Thrown by {@link createAuthProvider} when its options are invalid. The
 * message says which option is wrong and what it must look like.
 */
export class AuthProviderConfigError extends Error {
  /**
   * @param message - the actionable description of the problem.
   */
  constructor(message: string) {
    super(message)
    this.name = "AuthProviderConfigError"
  }
}

/**
 * The rejection of a failed sign-in. The sign-in screen shows
 * {@link SignInError.display}; `message` is the same text as a `hu.ts` key or
 * the server's text, so ra-core's own notification would show it too.
 */
export class SignInError extends Error {
  /** The HTTP status, or `null` when no answer arrived. */
  readonly status: number | null
  /** What the sign-in screen shows. */
  readonly display: UiMessage
  /**
   * Whether the sign-in must start again from the password: a code step
   * whose five minutes are over, or whose account changed since the password
   * step. The code alone can no longer complete it.
   */
  readonly restart: boolean
  /**
   * The code that was refused, the authenticator app's or a recovery code, or
   * `null` for a refusal that is about neither.
   */
  readonly field: CodeField | null

  /**
   * @param status - the HTTP status of the answer, or `null` when the request
   *   failed before an answer arrived.
   * @param display - the message to show.
   * @param restart - see {@link SignInError.restart}; `false` unless given.
   * @param field - see {@link SignInError.field}; `null` unless given.
   */
  constructor(
    status: number | null,
    display: UiMessage,
    restart = false,
    field: CodeField | null = null
  ) {
    super(display.kind === "key" ? display.key : display.text)
    this.name = "SignInError"
    this.status = status
    this.display = display
    this.restart = restart
    this.field = field
  }
}

/**
 * The rejection of a right password whose account signs in with two-factor
 * (ADR 0006 §4, the `totp` step): no session is open yet. The server has set
 * the two-factor step's own cookie, for five minutes, and the sign-in goes
 * on with the code of the authenticator app: `login` with
 * {@link CodeSignInParams} on the sign-in page, or `resumeSession` again with
 * the code in the in-place sign-in.
 *
 * A rejection, not a resolved `login`: ra-core's `useLogin` opens the next
 * page whenever `login` resolves.
 */
export class TotpStepRequired extends Error {
  constructor() {
    super(TOTP_STEP_KEY)
    this.name = "TotpStepRequired"
  }
}

/**
 * The rejection of a sign-out that the server did not confirm. The user
 * menu shows {@link SignOutError.display}; `message` is the same text, as for
 * {@link SignInError}.
 */
export class SignOutError extends Error {
  /** The HTTP status, or `null` when no answer arrived. */
  readonly status: number | null
  /** What the user menu shows. */
  readonly display: UiMessage

  /**
   * @param status - the HTTP status of the answer, or `null` when the request
   *   failed before an answer arrived.
   * @param display - the message to show.
   */
  constructor(status: number | null, display: UiMessage) {
    super(display.kind === "key" ? display.key : display.text)
    this.name = "SignOutError"
    this.status = status
    this.display = display
  }
}

/**
 * The rejection of a password change, or of the use of a reset link, that the
 * server did not confirm.
 */
export class ChangePasswordError extends Error {
  /** The request member that the message belongs to, or `null`. */
  readonly field: keyof ChangePasswordRequest | null
  /** What the password page shows, at the field's input if there is one. */
  readonly display: UiMessage
  /** Whether the session had ended, so that only a new sign-in helps. */
  readonly sessionEnded: boolean

  /**
   * @param field - the refused request member, or `null` for a failure of
   *   the whole request.
   * @param display - the message to show.
   * @param sessionEnded - whether the answer was a `401 unauthorized`.
   */
  constructor(
    field: keyof ChangePasswordRequest | null,
    display: UiMessage,
    sessionEnded = false
  ) {
    super(display.kind === "key" ? display.key : display.text)
    this.name = "ChangePasswordError"
    this.field = field
    this.display = display
    this.sessionEnded = sessionEnded
  }
}

/** The rejection of a save of the own account that the server did not confirm. */
export class AccountError extends Error {
  /** The request member that the message belongs to, or `null`. */
  readonly field: AccountField | null
  /** What the account page shows, at the field's input if there is one. */
  readonly display: UiMessage
  /**
   * Whether the account was saved again since the page read it
   * (`409 record_changed`, ADR 0064): the page then offers to load it or to
   * save over it.
   */
  readonly recordChanged: boolean

  /**
   * @param field - the refused request member, or `null` for a failure of
   *   the whole request.
   * @param display - the message to show.
   * @param recordChanged - see {@link recordChanged}; `false` by default.
   */
  constructor(
    field: AccountField | null,
    display: UiMessage,
    recordChanged = false
  ) {
    super(display.kind === "key" ? display.key : display.text)
    this.name = "AccountError"
    this.field = field
    this.display = display
    this.recordChanged = recordChanged
  }
}

/**
 * The own account as a save of „Fiókom” stored it: the session's account and
 * its new version, which the next save of the page is based on (ADR 0064).
 */
export interface SavedAccount extends SessionAccount {
  /** The account's version after the save. */
  readonly version: string
}

/**
 * The rejection of a step of two-factor sign-in that the server did not
 * confirm.
 */
export class TwoFactorError extends Error {
  /** The request member that the message belongs to, or `null`. */
  readonly field: TwoFactorField | null
  /** What the account page shows, at the field's input if there is one. */
  readonly display: UiMessage

  /**
   * @param field - the refused request member, or `null` for a failure of
   *   the whole request.
   * @param display - the message to show.
   */
  constructor(field: TwoFactorField | null, display: UiMessage) {
    super(display.kind === "key" ? display.key : display.text)
    this.name = "TwoFactorError"
    this.field = field
    this.display = display
  }
}

/**
 * The rejection of `checkAuth`, `checkError` and `getIdentity` when there is
 * no usable session or the server could not be asked. ra-core translates its
 * `message`, a `hu.ts` key.
 */
export class SessionCheckError extends Error {
  /** The HTTP status, or `null` when no answer arrived. */
  readonly status: number | null

  /**
   * @param status - the HTTP status of the answer, or `null`.
   * @param messageKey - the `hu.ts` key ra-core shows.
   */
  constructor(status: number | null, messageKey: MessageKey) {
    super(messageKey)
    this.name = "SessionCheckError"
    this.status = status
  }
}

/**
 * The rejection of an `/auth/me` read whose answer was `401 unauthorized`:
 * the session has ended (`isSessionEnded` of `./session-expiry.ts`).
 *
 * To ra-core it is the {@link SessionCheckError} of any other `401`, with
 * the sign-in prompt. It also carries the retry queue's round in which the
 * read was sent, which a check that may wait for the in-place sign-in hands
 * to `waitForSignIn`: a read that left before the last round ended carries
 * the old cookie and must not open a second dialog.
 */
class SessionEndedError extends SessionCheckError {
  /** The retry queue's round when the read was sent. */
  readonly sentIn: number

  /**
   * @param sentIn - `SessionExpiry.round()`, read right before the request
   *   was sent.
   */
  constructor(sentIn: number) {
    super(401, NO_SESSION_KEY)
    this.sentIn = sentIn
  }
}

/**
 * What `refreshSession` found:
 *
 * - `refreshed`: `204`; the server renewed the session cookie, or kept it
 *   unchanged at the session's absolute limit, where nothing is left to
 *   renew;
 * - `ended`: `401`; there is no session to renew;
 * - `failed`: any other answer, or no answer (a network failure, or none
 *   within {@link REFRESH_TIMEOUT_MS}); the session is as it was.
 */
export type RefreshOutcome = "refreshed" | "ended" | "failed"

/**
 * The account whose session the open page holds: the one that `/auth/me`
 * last answered. The in-place sign-in shows it and signs it in again.
 */
export interface SessionAccount {
  /** The account's public id (`pid`), a UUID. */
  readonly pid: string
  /** The display name. */
  readonly name: string
  /** The sign-in address. */
  readonly email: string
  /**
   * Whether two-factor sign-in was on at that answer, so the in-place
   * sign-in asks for the code at once.
   */
  readonly totpEnabled: boolean
}

/**
 * What `resumeSession` found after a successful sign-in:
 *
 * - `resumed`: the same account holds a full `admin` session again, so the
 *   waiting requests may be sent again;
 * - `restart`: `/auth/me` answered for another account (a sign-in in
 *   another tab overwrote the cookie in the meantime, or the address moved
 *   to another account) or for a session whose scope is not `admin`, or the
 *   sign-in itself answered the `change_password` step. The
 *   waiting requests, built under the old session, must not be sent; the
 *   dialog ends the session that the cookie now holds with the confirmed
 *   sign-out, and ra-core then shows the sign-in page.
 *
 * Only the account whose session ended may continue: the maintainer's
 * answer of 2026-11-15 (research: DECISIONS R37 (D158)). For an account
 * with two-factor on, the session opens only with the code (the `totp`
 * step), and the step that the code opened decides as above.
 */
export type ResumeOutcome = "resumed" | "restart"

/**
 * backend3's auth provider: ra-core's methods, the explicit session refresh
 * that the activity tracker calls (ADR 0006 §1), and the in-place sign-in
 * of the session-expiry dialog.
 */
export interface BackendAuthProvider extends AuthProvider {
  /**
   * Posts `/auth/refresh`.
   *
   * @returns what the server answered; it never rejects.
   */
  refreshSession(): Promise<RefreshOutcome>
  /**
   * The account whose session the open page holds.
   *
   * @returns the account of the last `/auth/me` answer, or `undefined`
   *   before the first one and after a sign-out.
   */
  sessionAccount(): SessionAccount | undefined
  /**
   * Whether a session was open at any time since the page was loaded, of
   * whichever account, and also when it has ended since. An accepted sign-in
   * alone does not count: when the `/auth/me` after it fails, ra-core shows
   * the sign-in page again, and the link's page, which nobody has seen yet,
   * is still the one to open.
   *
   * @returns `true` from the first kept `/auth/me` answer on.
   */
  hadSession(): boolean
  /**
   * Signs {@link BackendAuthProvider.sessionAccount} in again with
   * `password` (`POST /auth/login`), and, when the account signs in with
   * two-factor, with `code` (`POST /auth/totp`), then asks `/auth/me` who
   * holds the new session. It never waits for the dialog: the dialog is what
   * calls it. All the requests together are bounded by the `resumeTimeoutMs`
   * option ({@link RESUME_TIMEOUT_MS}). The remembered account and the kept
   * access answer change only on `resumed`, so after a `restart` they still
   * belong to the account whose session ended.
   *
   * @param password - the password as typed.
   * @param code - the code of the authenticator app as typed, or
   *   `undefined` when the dialog did not ask for one. Sent only when the
   *   password step answers `totp`.
   * @returns `resumed` or `restart`; see {@link ResumeOutcome}.
   * @throws {TotpStepRequired} when the account signs in with two-factor and
   *   `code` is `undefined`: two-factor was turned on after the page read the
   *   account.
   * @throws {SignInError} when the sign-in failed, with the message the
   *   sign-in screen would show, or with `auth.sign_in.failed` when no
   *   account is known, no answer came within the timeout, or `/auth/me`
   *   could not be read after it.
   * @throws {TypeError} when `password` is not a string, or `code` is
   *   neither a string nor `undefined`.
   */
  resumeSession(password: string, code?: string): Promise<ResumeOutcome>
  /**
   * Posts `/auth/change-password`: gives the signed-in account a new
   * password. The account's other sessions end; this one goes on with the
   * cookie that the answer sets. When this session has ended, the request
   * waits for the in-place sign-in and is sent again. After a forced change
   * it resolves once {@link BackendAuthProvider.passwordChangeDue} is false.
   *
   * @param request - the current and the new password as typed.
   * @throws {ChangePasswordError} unless the server answered `204`, with
   *   the message to show and the input it belongs to.
   */
  changePassword(request: ChangePasswordRequest): Promise<void>
  /**
   * Posts `/auth/reset-password`: sets a new password with a one-time reset
   * link, without a session. It signs nobody in.
   *
   * @param request - the link's token, and the new password as typed.
   * @throws {ChangePasswordError} unless the server answered `204`, with
   *   the message to show, at `new_password` when it is about the password.
   */
  resetPassword(request: ResetPasswordRequest): Promise<void>
  /**
   * Whether the signed-in account must set a new password before it can do
   * anything else; a snapshot for `useSyncExternalStore`.
   *
   * @returns `true` from an `/auth/me` answer with the scope
   *   `password_change` on, until one with the scope `admin` or the password
   *   change. A sign-out leaves it as it is, so that the page being left does
   *   not change on the way out.
   */
  passwordChangeDue(): boolean
  /**
   * Makes the next read of `/auth/me` a request of its own: a read that is
   * still on its way was asked before this call, so its answer is neither
   * shared with a later caller nor kept. Whoever asked for it still gets it.
   *
   * It is for a change of the account that the provider does not send itself,
   * and for a page that must know the account as it is now. Read the account
   * right after it, as `useOwnIdentity` does (`./use-own-identity.ts`): the
   * refetch of a `403` that still waits for its turn is dropped too.
   */
  dropAccountReads(): void
  /**
   * Calls `listener` whenever {@link BackendAuthProvider.passwordChangeDue}
   * changes.
   *
   * @param listener - called with no arguments.
   * @returns the function that stops the calls.
   */
  subscribePasswordChangeDue(listener: () => void): () => void
  /**
   * Puts `/account`: saves the signed-in account's name and e-mail address.
   * Every session goes on. When this one has ended, the request waits for the
   * in-place sign-in and is sent again.
   *
   * @param request - the name and the address as typed, for a new address
   *   the current password, and the version of the account that the page
   *   read, with `overwrite: true` to save over a newer one (ADR 0064).
   * @returns the account as the server stored it, with its new version.
   * @throws {AccountError} unless the server answered the saved account, with
   *   the message to show and the input it belongs to, and whether the
   *   account was saved again since the page read it.
   */
  updateAccount(request: AccountRequest): Promise<SavedAccount>
  /**
   * Posts `/account/totp/start`: a new two-factor secret for the signed-in
   * account, which replaces one that a set-up left unconfirmed. Two-factor
   * stays as it is, and so does every session. When this session has
   * ended, the request waits for the in-place sign-in and is sent again.
   *
   * @returns the secret, which no later answer shows again.
   * @throws {TwoFactorError} unless the server answered the secret.
   */
  startTotp(): Promise<TotpStartResponse>
  /**
   * Posts `/account/totp/confirm`: turns two-factor sign-in on with the
   * current password and one code of the started secret (ADR 0069). The
   * account's other sessions end; this one goes on with the cookie that the
   * answer sets. It then reads `/auth/me` again, as
   * {@link BackendAuthProvider.disableTotp} does.
   *
   * @param request - the password and the code as typed.
   * @returns the first recovery codes, which no later answer shows again.
   * @throws {TwoFactorError} unless the server answered them, with the
   *   message to show and the input it belongs to.
   */
  confirmTotp(request: TotpConfirmRequest): Promise<RecoveryCodesResponse>
  /**
   * Posts `/account/totp/disable`: turns two-factor sign-in off with the
   * current password and a current code, or a recovery code in its place.
   * The sessions end and go on as for
   * {@link BackendAuthProvider.confirmTotp}.
   *
   * @param request - the password and the code or the recovery code as
   *   typed.
   * @throws {TwoFactorError} unless the server answered `204`, with the
   *   message to show and the input it belongs to.
   */
  disableTotp(request: TotpDisableRequest): Promise<void>
  /**
   * Posts `/account/totp/recovery-codes`: a new set of recovery codes in
   * place of the old one, with the current password and a current code of
   * the app. Two-factor stays on and every session holds, so nothing that
   * `/auth/me` says changes. When this session has ended, the request waits
   * for the in-place sign-in and is sent again.
   *
   * @param request - the password and the code as typed.
   * @returns the new codes, which no later answer shows again.
   * @throws {TwoFactorError} unless the server answered them, with the
   *   message to show and the input it belongs to.
   */
  regenerateRecoveryCodes(
    request: RecoveryCodesRequest
  ): Promise<RecoveryCodesResponse>
}

/**
 * The outcome of an answer of `/auth/refresh`.
 *
 * @param status - the HTTP status.
 * @returns `refreshed` for `204`, `ended` for `401`, `failed` otherwise
 *   (a `200` too: the endpoint answers no body).
 */
export function refreshOutcome(status: number): RefreshOutcome {
  if (status === 204) {
    return "refreshed"
  }
  return status === 401 ? "ended" : "failed"
}

/** The identity ra-core shows for the signed-in account. */
export interface AdminIdentity extends UserIdentity {
  /** The account's public id (`pid`), a UUID. */
  readonly id: string
  /** The display name. */
  readonly fullName: string
  /** The sign-in address. */
  readonly email: string
  /** What the session may do (ADR 0006 §4). */
  readonly scope: MeResponse["scope"]
  /** Whether two-factor sign-in is on for the account (ADR 0006 §6). */
  readonly totpEnabled: boolean
  /**
   * The version of the account, which a save of „Fiókom” sends back
   * (ADR 0064).
   */
  readonly version: string
}

/**
 * Reads the sign-in form's values as the body of `/auth/login`.
 *
 * @param params - what ra-core's `useLogin` passes on from the form.
 * @returns the request body.
 * @throws {TypeError} when either value is not a string: the sign-in screen
 *   always sends two strings, so anything else is a programming error.
 */
function loginRequest(params: unknown): LoginRequest {
  const email = (params as { email?: unknown } | null)?.email
  const password = (params as { password?: unknown } | null)?.password
  if (typeof email !== "string" || typeof password !== "string") {
    throw new TypeError(
      "authProvider.login expects { email: string, password: string }, the values of the sign-in form, or { code: string }, the value of its code step."
    )
  }
  return { email, password }
}

/**
 * Every step of the generated `LoginStep` union that this build handles.
 *
 * Why a `Record` over the union: the Rust `LoginStep` is the contract
 * (ADR 0005). When the Rust enum gains a step, the regenerated binding makes
 * this object incomplete, so `npm run typecheck` fails here until `login`
 * handles the new step, instead of the provider quietly treating it as a
 * failed sign-in.
 */
const KNOWN_LOGIN_STEPS: Readonly<Record<LoginStep, true>> = {
  done: true,
  change_password: true,
  totp: true,
}

/**
 * Reads what the sign-in page passed to `login`: the password step's
 * values, or the code step's.
 *
 * @param params - what ra-core's `useLogin` passes on from the form.
 * @returns the request body of `/auth/login` or of `/auth/totp`: only the
 *   `code` when `params` holds one, otherwise only the `recovery_code` when
 *   it holds one.
 * @throws {TypeError} when `params` holds neither two strings `email` and
 *   `password` nor one string `code` or `recovery_code`: the sign-in page
 *   always sends one of them, so anything else is a programming error.
 */
function signInRequest(
  params: unknown
):
  | { readonly step: "password"; readonly body: LoginRequest }
  | { readonly step: "code"; readonly body: LoginTotpRequest } {
  const { code, recovery_code } =
    (params as { code?: unknown; recovery_code?: unknown } | null) ?? {}
  if (typeof code === "string") {
    return { step: "code", body: { code } }
  }
  if (typeof recovery_code === "string") {
    return { step: "code", body: { recovery_code } }
  }
  return { step: "password", body: loginRequest(params) }
}

/**
 * Reads a `200` answer of `/auth/login`.
 *
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @returns the answer with only its `step`, or `undefined` when the body is
 *   not an object whose `step` is one of {@link KNOWN_LOGIN_STEPS}.
 */
export function parseLoginResponse(body: unknown): LoginResponse | undefined {
  if (typeof body !== "object" || body === null || Array.isArray(body)) {
    return undefined
  }
  const { step } = body as Record<string, unknown>
  // `Object.hasOwn`, not `in`: a step such as "toString" must not be found
  // on the prototype.
  if (typeof step !== "string" || !Object.hasOwn(KNOWN_LOGIN_STEPS, step)) {
    return undefined
  }
  return { step: step as LoginStep }
}

/**
 * Reads a `200` answer of `/auth/me`.
 *
 * @param body - the parsed JSON body.
 * @returns the account with its roles, effective permissions, admin flag and
 *   access map (ADR 0007 §7), or `undefined` when the body is not a
 *   `MeResponse`: a member is missing or of the wrong type, or a role,
 *   permission or action is one this build does not know (`./authz.ts`).
 *   The server and this build ship together in one image, so an unknown
 *   value means a broken build, and the provider treats the answer as a
 *   server failure rather than guess.
 */
export function parseMeResponse(body: unknown): MeResponse | undefined {
  if (typeof body !== "object" || body === null || Array.isArray(body)) {
    return undefined
  }
  const member = body as Record<string, unknown>
  const { pid, name, email, scope, is_admin, totp_enabled, version } = member
  const roles = readRoles(member.roles)
  const permissions = readPermissions(member.permissions)
  const access = readAccess(member.access)
  if (
    typeof pid !== "string" ||
    pid === "" ||
    typeof name !== "string" ||
    typeof email !== "string" ||
    (scope !== "admin" && scope !== "password_change") ||
    roles === undefined ||
    permissions === undefined ||
    typeof is_admin !== "boolean" ||
    access === undefined ||
    typeof totp_enabled !== "boolean" ||
    !isVersion(version)
  ) {
    return undefined
  }
  return {
    pid,
    name,
    email,
    scope,
    roles,
    permissions,
    is_admin,
    access,
    totp_enabled,
    version,
  }
}

/** The characters of RFC 4648 base32, which a new secret is sent in. */
const BASE32_TEXT = /^[A-Z2-7]+$/

/**
 * Reads a `200` answer of `/account/totp/start`.
 *
 * @param body - the parsed JSON body.
 * @returns the new secret as an `otpauth://totp/` URI and as base32 text,
 *   or `undefined` when the body is not a `TotpStartResponse`: a member is
 *   missing or of the wrong type, the URI is not a TOTP key URI, or the
 *   text is not base32. The page would show a QR code that no app reads.
 */
export function parseTotpStartResponse(
  body: unknown
): TotpStartResponse | undefined {
  if (typeof body !== "object" || body === null || Array.isArray(body)) {
    return undefined
  }
  const { otpauth_uri, secret } = body as Record<string, unknown>
  if (
    typeof otpauth_uri !== "string" ||
    !otpauth_uri.startsWith("otpauth://totp/") ||
    typeof secret !== "string" ||
    !BASE32_TEXT.test(secret)
  ) {
    return undefined
  }
  return { otpauth_uri, secret }
}

/** How many recovery codes a new set holds (ADR 0006 §6). */
export const RECOVERY_CODE_COUNT = 10

/**
 * One recovery code as the server sends it: ten characters of Crockford's
 * base32 alphabet in lower case (`0-9` and `a-z` without `i`, `l`, `o` and
 * `u`), without separators (`src/domain/recovery_codes.rs`).
 */
const RECOVERY_CODE = /^[0-9a-hjkmnp-tv-z]{10}$/

/**
 * Reads a `200` answer of `/account/totp/confirm` or
 * `/account/totp/recovery-codes`.
 *
 * @param body - the parsed JSON body.
 * @returns the new set, or `undefined` when the body is not a
 *   `RecoveryCodesResponse` of {@link RECOVERY_CODE_COUNT} distinct codes of
 *   the server's form: the page would ask the user to keep codes that the
 *   server never stored, the only time it shows them.
 */
export function parseRecoveryCodesResponse(
  body: unknown
): RecoveryCodesResponse | undefined {
  if (typeof body !== "object" || body === null || Array.isArray(body)) {
    return undefined
  }
  const { recovery_codes } = body as Record<string, unknown>
  if (
    !Array.isArray(recovery_codes) ||
    recovery_codes.length !== RECOVERY_CODE_COUNT ||
    new Set(recovery_codes).size !== RECOVERY_CODE_COUNT ||
    !recovery_codes.every(
      (code) => typeof code === "string" && RECOVERY_CODE.test(code)
    )
  ) {
    return undefined
  }
  return { recovery_codes: [...(recovery_codes as string[])] }
}

/**
 * The account that an `/auth/me` answer names, as the in-place sign-in and
 * the own account's page see it.
 *
 * @param me - the answer.
 * @returns its public id, name, address and two-factor flag.
 */
function sessionAccountOf(me: MeResponse): SessionAccount {
  return {
    pid: me.pid,
    name: me.name,
    email: me.email,
    totpEnabled: me.totp_enabled,
  }
}

/**
 * Whether two `/auth/me` answers let the account do the same things.
 *
 * @param before - the answer the provider held.
 * @param after - the answer that replaces it.
 * @returns `true` when the account, the scope, the permissions, the admin
 *   flag and the access map are the same. The server sends each list and
 *   each map in one fixed order, so comparing their JSON is exact.
 */
export function sameAccess(before: MeResponse, after: MeResponse): boolean {
  const facts = (me: MeResponse) =>
    JSON.stringify([me.pid, me.scope, me.is_admin, me.permissions, me.access])
  return facts(before) === facts(after)
}

/**
 * The message the sign-in screen shows for an answer that was not `200`.
 *
 * @param status - the HTTP status.
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @returns `errors.invalid_credentials` for every `401`; the envelope's
 *   message for any other refusal that carries one; otherwise
 *   `auth.sign_in.failed`.
 */
export function signInFailureMessage(status: number, body: unknown): UiMessage {
  if (status === 401) {
    return keyMessage(INVALID_CREDENTIALS_KEY)
  }
  const envelope = parseErrorEnvelope(body)
  return envelope === undefined
    ? keyMessage(SIGN_IN_FAILED_KEY)
    : envelopeMessage(envelope)
}

/**
 * The rejection for an answer of the sign-in's code step (`/auth/totp`)
 * that was not `200`.
 *
 * Unlike the password step, the code step tells its refusals apart: the
 * password was right, so naming the wrong code tells nothing about it.
 *
 * @param status - the HTTP status.
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @returns for an `invalid_credentials`, `auth.two_factor.recovery_code_wrong`
 *   when the envelope names the recovery code, otherwise
 *   `auth.two_factor.code_wrong` (a wrong code, or one whose 30 seconds were
 *   used already); for any other `401`, `auth.sign_in.totp_expired` with
 *   {@link SignInError.restart} set; the envelope's message for any other
 *   refusal that carries one (too many attempts, a code that is not six
 *   digits, a recovery code that is not ten characters); otherwise
 *   `auth.sign_in.failed`. A refusal that names a code has it as its
 *   {@link SignInError.field}.
 */
export function totpStepError(status: number, body: unknown): SignInError {
  const envelope = parseErrorEnvelope(body)
  if (envelope?.error === "invalid_credentials") {
    return envelope.field === "recovery_code"
      ? new SignInError(
          status,
          keyMessage(RECOVERY_CODE_WRONG_KEY),
          false,
          "recovery_code"
        )
      : new SignInError(status, keyMessage(TOTP_CODE_WRONG_KEY), false, "code")
  }
  if (status === 401) {
    return new SignInError(status, keyMessage(TOTP_STEP_EXPIRED_KEY), true)
  }
  if (envelope === undefined) {
    return new SignInError(status, keyMessage(SIGN_IN_FAILED_KEY))
  }
  const { field } = envelope
  return new SignInError(
    status,
    envelopeMessage(envelope),
    false,
    field === "code" || field === "recovery_code" ? field : null
  )
}

/**
 * The message the user menu shows for a sign-out that the server did not
 * confirm.
 *
 * @param body - the parsed JSON body of the answer, or `undefined` when it
 *   was not JSON or no answer arrived.
 * @returns the envelope's message when the body is an error envelope (a
 *   refusal such as a foreign `Origin`), otherwise `auth.sign_out.failed`.
 */
export function signOutFailureMessage(body: unknown): UiMessage {
  const envelope = parseErrorEnvelope(body)
  return envelope === undefined
    ? keyMessage(SIGN_OUT_FAILED_KEY)
    : envelopeMessage(envelope)
}

/**
 * The rejection for an answer of `/auth/change-password` or
 * `/auth/reset-password` that was not `204`.
 *
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @param failed - the message without a readable envelope.
 * @returns `auth.change_password.current_wrong` at `current_password` for an
 *   `invalid_credentials`, which only the change answers; the envelope's
 *   message for any other envelope, at `new_password` when it names that
 *   field; otherwise `failed`.
 */
export function changePasswordError(
  body: unknown,
  failed: MessageKey = CHANGE_PASSWORD_FAILED_KEY
): ChangePasswordError {
  const envelope = parseErrorEnvelope(body)
  if (envelope === undefined) {
    return new ChangePasswordError(null, keyMessage(failed))
  }
  if (envelope.error === "invalid_credentials") {
    return new ChangePasswordError(
      "current_password",
      keyMessage(CURRENT_PASSWORD_WRONG_KEY)
    )
  }
  return new ChangePasswordError(
    envelope.field === "new_password" ? envelope.field : null,
    envelopeMessage(envelope),
    envelope.error === SESSION_ENDED_CODE
  )
}

/**
 * The rejection for an answer of `/account` that was not the saved account.
 *
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @returns `auth.change_password.current_wrong` at `current_password` for an
 *   `invalid_credentials`; the envelope's message for any other envelope, at
 *   the input of the field that it names; otherwise `auth.account.failed`.
 */
export function accountError(body: unknown): AccountError {
  const envelope = parseErrorEnvelope(body)
  if (envelope === undefined) {
    return new AccountError(null, keyMessage(ACCOUNT_FAILED_KEY))
  }
  if (envelope.error === "invalid_credentials") {
    return new AccountError(
      "current_password",
      keyMessage(CURRENT_PASSWORD_WRONG_KEY)
    )
  }
  const { field } = envelope
  return new AccountError(
    field === "name" || field === "email" || field === "current_password"
      ? field
      : null,
    envelopeMessage(envelope),
    envelope.error === RECORD_CHANGED
  )
}

/**
 * The rejection for an answer of a step of two-factor sign-in that was not
 * the expected one.
 *
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @param failed - the message without a readable envelope:
 *   `auth.two_factor.failed`, or {@link RECOVERY_CODES_FAILED_KEY} for a
 *   request for new recovery codes.
 * @returns for an `invalid_credentials`: `auth.two_factor.code_wrong` at
 *   `code` when the envelope names the code,
 *   `auth.two_factor.recovery_code_wrong` at `recovery_code` when it names
 *   the recovery code, otherwise `auth.change_password.current_wrong` at
 *   `current_password`; the envelope's message for any other envelope, at
 *   the input of the field that it names; otherwise `failed`.
 */
export function twoFactorError(
  body: unknown,
  failed: MessageKey = TWO_FACTOR_FAILED_KEY
): TwoFactorError {
  const envelope = parseErrorEnvelope(body)
  if (envelope === undefined) {
    return new TwoFactorError(null, keyMessage(failed))
  }
  const { field } = envelope
  if (envelope.error === "invalid_credentials") {
    if (field === "code") {
      return new TwoFactorError("code", keyMessage(TOTP_CODE_WRONG_KEY))
    }
    if (field === "recovery_code") {
      return new TwoFactorError(
        "recovery_code",
        keyMessage(RECOVERY_CODE_WRONG_KEY)
      )
    }
    return new TwoFactorError(
      "current_password",
      keyMessage(CURRENT_PASSWORD_WRONG_KEY)
    )
  }
  return new TwoFactorError(
    field === "code" ||
      field === "recovery_code" ||
      field === "current_password"
      ? field
      : null,
    envelopeMessage(envelope)
  )
}

/**
 * The status of an error that ra-core hands to `checkError`: the data
 * provider's `HttpError` carries it as `status`.
 *
 * @param error - whatever the failed call rejected with.
 * @returns the status, or `undefined` when the error has none.
 */
function errorStatus(error: unknown): number | undefined {
  const status = (error as { status?: unknown } | null | undefined)?.status
  return typeof status === "number" ? status : undefined
}

/**
 * Parses a response body as JSON, tolerating a body that is not.
 *
 * @param response - the answer.
 * @returns the parsed body, or `undefined` when it is empty or not JSON.
 */
async function readJson(response: Response): Promise<unknown> {
  try {
    return await response.json()
  } catch {
    return undefined
  }
}

/**
 * Reads a timeout option.
 *
 * @param name - the option's name, for the error message.
 * @param value - the option as passed, or `undefined`.
 * @param fallback - the value when the option is left out, and the one the
 *   error message names.
 * @param fallbackName - the constant that holds `fallback`.
 * @returns the timeout in milliseconds.
 * @throws {AuthProviderConfigError} when the value is not a finite number of
 *   at least 1.
 */
function timeoutOption(
  name: string,
  value: number | undefined,
  fallback: number,
  fallbackName: string
): number {
  const timeout = value ?? fallback
  if (!Number.isFinite(timeout) || timeout < 1) {
    throw new AuthProviderConfigError(
      `${name} must be a finite number of milliseconds, at least 1; got ${String(timeout)}. The admin uses ${fallbackName} (${String(fallback / 1000)} seconds).`
    )
  }
  return timeout
}

/**
 * Builds backend3's auth provider.
 *
 * @param options - the API base path, the `fetch` to use, the timeouts of
 *   the refresh and of the in-place sign-in, its retry queue and the
 *   access-change callback; see {@link AuthProviderOptions}.
 * @returns an ra-core `AuthProvider` with `login`, `logout`, `checkAuth`,
 *   `checkError`, `getIdentity` and `canAccess`, and backend3's
 *   `refreshSession`, `sessionAccount`, `hadSession`, `resumeSession`,
 *   `changePassword`, `passwordChangeDue`, `subscribePasswordChangeDue`,
 *   `dropAccountReads`, `updateAccount`, `startTotp`, `confirmTotp`,
 *   `disableTotp` and `regenerateRecoveryCodes`. It has no
 *   `getPermissions`: the access map of `/auth/me` answers every access
 *   question, and the admin API decides every request itself (ADR 0007).
 * @throws {AuthProviderConfigError} when the options are invalid.
 */
export function createAuthProvider(
  options: AuthProviderOptions
): BackendAuthProvider {
  const problem = basePathProblem("apiBaseUrl", options.apiBaseUrl)
  if (problem !== undefined) {
    throw new AuthProviderConfigError(problem)
  }
  if (typeof options.fetch !== "function") {
    throw new AuthProviderConfigError(
      "fetch must be a function; main.tsx passes window.fetch bound to window."
    )
  }
  const refreshTimeoutMs = timeoutOption(
    "refreshTimeoutMs",
    options.refreshTimeoutMs,
    REFRESH_TIMEOUT_MS,
    "REFRESH_TIMEOUT_MS"
  )
  const resumeTimeoutMs = timeoutOption(
    "resumeTimeoutMs",
    options.resumeTimeoutMs,
    RESUME_TIMEOUT_MS,
    "RESUME_TIMEOUT_MS"
  )
  if (typeof options.sessionExpiry?.waitForSignIn !== "function") {
    throw new AuthProviderConfigError(
      "sessionExpiry must be the retry queue of createSessionExpiry(); main.tsx creates one and passes the same queue to both providers and to the app."
    )
  }
  if (
    options.onAccessChange !== undefined &&
    typeof options.onAccessChange !== "function"
  ) {
    throw new AuthProviderConfigError(
      "onAccessChange must be a function or left out; main.tsx passes one that invalidates ra-core's cached canAccess answers."
    )
  }
  const { apiBaseUrl, fetch, sessionExpiry, onAccessChange } = options

  /** The last `/auth/me` answer of this session, or `undefined`. */
  let current: MeResponse | undefined
  /**
   * The account of the last `/auth/me` answer that the provider kept: what
   * the in-place sign-in shows and signs in again. Unlike {@link current},
   * a `401` never clears it, since it names the account whose session
   * ended; every sign-out and every sign-in on the sign-in page does.
   */
  let account: SessionAccount | undefined
  /** The `/auth/me` read in flight, which every caller shares. */
  let reading: Promise<MeResponse> | undefined
  /**
   * The refetch that waits for the read in flight to settle before it
   * sends its own: what a `403` asks for while a read is already on its
   * way ({@link refetchMe}). Every refusal that arrives meanwhile shares it.
   */
  let queued: Promise<void> | undefined
  /**
   * Counts the sign-ins and sign-outs, so a read that was sent before one
   * of them never stores its answer after it.
   */
  let generation = 0

  /**
   * Whether ra-core has left the signed-in pages since the last session
   * this provider knew of: set by every `logout` but one that the server
   * did not confirm, and by ra-core's own `logout({})` even when the cookie
   * still holds a session (a first check that failed without a `401`);
   * cleared by a sign-in and by a kept `/auth/me` answer (a session from
   * another tab). Not the same as having no {@link account}, which is also
   * so before the first answer, when a `401` must still reject.
   */
  let signedOutHere = false

  /**
   * What `hadSession` answers. Nothing clears it: a link opened after a
   * sign-out is a new page load, with a new provider, so whatever page
   * ra-core still remembers in this one is an old account's.
   */
  let hadSession = false

  /** What `passwordChangeDue` answers. */
  let passwordChangeDue = false
  /** The listeners of `subscribePasswordChangeDue`. */
  const dueListeners = new Set<() => void>()

  /**
   * Sets {@link passwordChangeDue} and tells the listeners of a change.
   *
   * @param due - the new value.
   */
  const setPasswordChangeDue = (due: boolean): void => {
    if (due === passwordChangeDue) {
      return
    }
    passwordChangeDue = due
    // A copy: a listener may unsubscribe while the calls run.
    for (const listener of [...dueListeners]) {
      listener()
    }
  }

  /** Drops the kept answer: the session it belonged to is over. */
  const forget = () => {
    generation += 1
    current = undefined
    reading = undefined
    queued = undefined
  }

  /**
   * Forgets the session and the account and tells the retry queue that the
   * signed-in pages are left: no `401` may open the dialog on the way out,
   * and nothing that began before gets an answer any more ("One sign-out is
   * enough" in the module documentation). The next layout's dialog attaches
   * again.
   *
   * @param signedOut - the new {@link signedOutHere}: `true` after a
   *   sign-out, `false` after a sign-in on the sign-in page.
   */
  const leaveSession = (signedOut: boolean): void => {
    forget()
    account = undefined
    signedOutHere = signedOut
    sessionExpiry.leave()
  }

  /**
   * Keeps an `/auth/me` answer of this session: the access answer that
   * `canAccess` reads, and the account that the in-place sign-in names.
   * When it lets the account do something else than the kept answer,
   * `onAccessChange` runs. Its scope says whether a password change is due.
   *
   * @param me - the answer.
   */
  const keep = (me: MeResponse): void => {
    const before = current
    current = me
    account = sessionAccountOf(me)
    signedOutHere = false
    hadSession = true
    if (before !== undefined && !sameAccess(before, me)) {
      onAccessChange?.()
    }
    setPasswordChangeDue(me.scope === "password_change")
  }

  /**
   * Makes sure that no `/auth/me` read still on its way is kept or shared any
   * more: it may carry what a save has just changed.
   */
  const dropReads = (): void => {
    generation += 1
    reading = undefined
    queued = undefined
  }

  /**
   * Sends a form about the own account, which may carry the current password.
   * A session that ended waits for the in-place sign-in and is sent again.
   *
   * @param method - the HTTP method.
   * @param endpoint - the endpoint, relative to the API base path.
   * @param request - the JSON body.
   * @returns the answer, or `undefined` when none arrived.
   */
  const sendForm = async (
    method: "POST" | "PUT",
    endpoint: string,
    request?:
      | AccountRequest
      | ChangePasswordRequest
      | ResetPasswordRequest
      | TotpConfirmRequest
      | TotpDisableRequest
      | RecoveryCodesRequest
  ): Promise<Response | undefined> => {
    // A request without a body (a two-factor start) sends no content type
    // either.
    const body =
      request === undefined
        ? {}
        : {
            headers: {
              Accept: "application/json",
              "Content-Type": "application/json",
            },
            body: JSON.stringify(request),
          }
    try {
      return await sendWithSignIn(
        () =>
          fetch(`${apiBaseUrl}${endpoint}`, {
            method,
            credentials: "same-origin",
            headers: { Accept: "application/json" },
            ...body,
          }),
        sessionExpiry
      )
    } catch {
      return undefined
    }
  }

  /**
   * Turns two-factor sign-in on or off, then reads `/auth/me` again: the
   * answer's cookie holds the account's new session, and the kept answer
   * still says what was before.
   *
   * @param endpoint - {@link TOTP_CONFIRM_ENDPOINT} or
   *   {@link TOTP_DISABLE_ENDPOINT}.
   * @param request - the form's values.
   * @param accept - reads the answer that confirms the change, from its
   *   status and its JSON body (`undefined` when it has none); `undefined`
   *   for any other answer.
   * @returns what `accept` read.
   * @throws {TwoFactorError} unless `accept` read the answer.
   */
  const changeTwoFactor = async <T>(
    endpoint: string,
    request: TotpConfirmRequest | TotpDisableRequest,
    accept: (status: number, body: unknown) => T | undefined
  ): Promise<T> => {
    const began = sessionExpiry.round()
    const send = async () => {
      const response = await sendForm("POST", endpoint, request)
      // A `204` has no body to read.
      const body =
        response === undefined || response.status === 204
          ? undefined
          : await readJson(response)
      const changed =
        response === undefined ? undefined : accept(response.status, body)
      if (changed === undefined) {
        throw twoFactorError(body)
      }
      // A read still on its way may carry the old state.
      dropReads()
      try {
        await readMe()
      } catch {
        // The change holds all the same; the page asks `/auth/me` again by
        // itself.
      }
      return changed
    }
    return answerUnlessLeft(send(), sessionExpiry, began)
  }

  /**
   * Asks `/auth/me` for the signed-in account, once: it never waits for the
   * in-place sign-in.
   *
   * @param signal - ends the request; the in-place sign-in's timeout. The
   *   other reads pass none, as before the in-place sign-in existed.
   * @returns the account.
   * @throws {SessionCheckError} with `ra.auth.auth_check_error` for a `401`
   *   (a {@link SessionEndedError} when it says the session ended) and
   *   `ra.notification.http_error` for any other failure, an aborted
   *   request included.
   */
  const askMe = async (signal?: AbortSignal): Promise<MeResponse> => {
    // Read before the request leaves: a sign-in that ends the round while
    // the request is on its way makes its 401 an old cookie's answer
    // (`session-expiry.ts`, "Rounds").
    const sentIn = sessionExpiry.round()
    let response: Response
    try {
      response = await fetch(`${apiBaseUrl}${ME_PATH}`, {
        method: "GET",
        credentials: "same-origin",
        headers: { Accept: "application/json" },
        ...(signal === undefined ? {} : { signal }),
      })
    } catch {
      throw new SessionCheckError(null, CHECK_FAILED_KEY)
    }
    if (response.status === 401) {
      const ended = await isSessionEnded(response)
      // Nobody reads this 401 (`isSessionEnded` read a copy, and a check
      // that waits sends a new read after the sign-in): release its
      // connection, as `sendWithSignIn` does before its retry.
      await response.body?.cancel().catch(() => undefined)
      throw ended
        ? new SessionEndedError(sentIn)
        : new SessionCheckError(401, NO_SESSION_KEY)
    }
    const me = response.ok
      ? parseMeResponse(await readJson(response))
      : undefined
    if (me === undefined) {
      throw new SessionCheckError(response.status, CHECK_FAILED_KEY)
    }
    return me
  }

  /**
   * Reads `/auth/me` and keeps the answer; callers that ask while a read is
   * in flight share it. A failure leaves the kept answer: the check that
   * ra-core signs out on drops it ({@link checkUntilSignedIn}), and any
   * other caller's failure, `getIdentity`'s `401` included, says nothing
   * final about the session while the in-place sign-in may still renew it.
   *
   * @returns the account.
   * @throws {SessionCheckError} as {@link askMe} does.
   */
  const readMe = (): Promise<MeResponse> => {
    if (reading !== undefined) {
      return reading
    }
    const sentIn = generation
    const read = askMe().then((me) => {
      if (sentIn === generation) {
        keep(me)
      }
      return me
    })
    const shared = read.finally(() => {
      if (reading === shared) {
        reading = undefined
      }
    })
    reading = shared
    return shared
  }

  /**
   * Reads `/auth/me` with a request sent after this call, for a `403`: the
   * server refused although the kept answer allowed the call, so only an
   * answer that the server wrote after the refusal can say what changed.
   *
   * A read in flight was sent before the refusal (as far as the provider
   * can tell) and may carry the old access, so the refetch is not that
   * read: it waits for it to settle and then reads again ({@link readMe},
   * which a read started meanwhile serves, since that one was sent after
   * the refusal too). Refusals that arrive while such a refetch waits share
   * it, so a burst of `403`s sends one more read, not one each. A sign-in
   * or sign-out while it waits cancels it: that session's access is no
   * longer the question.
   *
   * @returns a promise that settles when the new answer is kept.
   * @throws {SessionCheckError} as {@link askMe} does.
   */
  const refetchMe = (): Promise<void> => {
    if (reading === undefined) {
      return readMe().then(() => undefined)
    }
    if (queued !== undefined) {
      return queued
    }
    const queuedIn = generation
    const ignore = () => undefined
    const next: Promise<void> = reading.then(ignore, ignore).then(async () => {
      if (queued === next) {
        queued = undefined
      }
      if (queuedIn === generation) {
        await readMe()
      }
    })
    queued = next
    return next
  }

  /**
   * Runs `read` for a check that ra-core signs out on (`checkAuth`, and
   * `checkError` for a `403`), and waits for the in-place sign-in whenever
   * its `401 unauthorized` says the session ended: after the sign-in it runs
   * `read` again, as `sendWithSignIn` does for the data provider's
   * requests. Without a mounted dialog, or after the user gave up, the
   * `401` rejects at once and drops the kept answer. Any other failure says
   * nothing about the session, so while an answer is kept, the check
   * resolves and the open page stays (see the module documentation).
   *
   * @param read - reads `/auth/me` once ({@link readMe} or
   *   {@link refetchMe}).
   * @param signal - ra-core's abort signal of the check, if it has one: it
   *   ends only the wait, never the read, which other callers may share.
   * @throws {SessionCheckError} as {@link askMe} does, after any wait, for a
   *   `401`, and for any other failure while no answer is kept; with
   *   `ra.notification.http_error` and no status when `signal` ended the
   *   wait.
   */
  const checkUntilSignedIn = async (
    read: () => Promise<unknown>,
    signal?: AbortSignal
  ): Promise<void> => {
    for (;;) {
      const sentIn = generation
      try {
        await read()
        return
      } catch (error) {
        if (error instanceof SessionEndedError) {
          let wait: SignInWait
          try {
            wait = await sessionExpiry.waitForSignIn(error.sentIn, signal)
          } catch (failure) {
            if (signal?.aborted === true) {
              // ra-core cancelled the check: it waits no more, and nothing
              // about the session is decided.
              throw new SessionCheckError(null, CHECK_FAILED_KEY)
            }
            throw failure
          }
          if (wait === "resumed") {
            continue
          }
        }
        if (!(error instanceof SessionCheckError)) {
          throw error
        }
        if (error.status !== 401) {
          if (current !== undefined) {
            return
          }
        } else if (sentIn === generation) {
          // ra-core signs out on this rejection: the session is over.
          current = undefined
        }
        throw error
      }
    }
  }

  /**
   * Posts the e-mail address and password to `/auth/login`, which sets the
   * session cookie.
   *
   * @param body - the request body.
   * @param signal - ends the request; the in-place sign-in's timeout. The
   *   sign-in screen passes none.
   * @returns how the sign-in goes on.
   * @throws {SignInError} with the message the sign-in screen shows (see
   *   the module documentation).
   */
  const signIn = async (
    body: LoginRequest,
    signal?: AbortSignal
  ): Promise<LoginStep> => {
    let response: Response
    try {
      response = await fetch(`${apiBaseUrl}${LOGIN_PATH}`, {
        method: "POST",
        credentials: "same-origin",
        headers: {
          Accept: "application/json",
          "Content-Type": "application/json",
        },
        body: JSON.stringify(body),
        ...(signal === undefined ? {} : { signal }),
      })
    } catch {
      throw new SignInError(null, keyMessage(SIGN_IN_FAILED_KEY))
    }
    const answer = await readJson(response)
    if (!response.ok) {
      throw new SignInError(
        response.status,
        signInFailureMessage(response.status, answer)
      )
    }
    // An answer this build cannot read is a failed sign-in, not a session.
    const step = parseLoginResponse(answer)?.step
    if (step === undefined) {
      throw new SignInError(response.status, keyMessage(SIGN_IN_FAILED_KEY))
    }
    return step
  }

  /**
   * Posts the code of the authenticator app to `/auth/totp`, the sign-in's
   * two-factor step, which reads the cookie of the password step and sets
   * the session cookie (ADR 0006 §4).
   *
   * @param body - the request body.
   * @param signal - ends the request; the in-place sign-in's timeout. The
   *   sign-in screen passes none.
   * @returns the step that the session opened: `done` or `change_password`.
   * @throws {SignInError} as {@link totpStepError} says, and with
   *   `auth.sign_in.failed` when no answer arrived or a `200` carries no
   *   step that opens a session.
   */
  const signInWithCode = async (
    body: LoginTotpRequest,
    signal?: AbortSignal
  ): Promise<LoginStep> => {
    let response: Response
    try {
      response = await fetch(`${apiBaseUrl}${TOTP_PATH}`, {
        method: "POST",
        credentials: "same-origin",
        headers: {
          Accept: "application/json",
          "Content-Type": "application/json",
        },
        body: JSON.stringify(body),
        ...(signal === undefined ? {} : { signal }),
      })
    } catch {
      throw new SignInError(null, keyMessage(SIGN_IN_FAILED_KEY))
    }
    const answer = await readJson(response)
    if (!response.ok) {
      throw totpStepError(response.status, answer)
    }
    // The code completes the sign-in: a second `totp` would be a broken
    // server, and no session to go on with.
    const step = parseLoginResponse(answer)?.step
    if (step === undefined || step === "totp") {
      throw new SignInError(response.status, keyMessage(SIGN_IN_FAILED_KEY))
    }
    return step
  }

  return {
    async login(params: unknown) {
      const request = signInRequest(params)
      if (request.step === "password") {
        // The password alone opens no session for an account with
        // two-factor on: the page asks for the code, and the session that
        // the page had (if any) stays until the code opens the next one.
        if ((await signIn(request.body)) === "totp") {
          throw new TotpStepRequired()
        }
      } else {
        await signInWithCode(request.body)
      }
      // Either step that opens a session does, and `/auth/me` says which.
      // A new session, perhaps of another account: nothing kept from before
      // may answer for it. The next checkAuth reads its /auth/me.
      leaveSession(false)
      // After it: a late answer could fill the emptied cache again.
      ;(params as SignInParams).onSignedIn?.()
      // Resolving without `redirectTo` lets ra-core go back to the page that
      // sent the user here, or to the dashboard.
      return undefined
    },

    async logout(params: unknown) {
      // ra-core's own calls come after it found no session: nothing to end
      // on the server (see the module documentation), and nothing to keep.
      if (!isSignOutRequest(params)) {
        leaveSession(true)
        return undefined
      }
      let response: Response
      try {
        response = await fetch(`${apiBaseUrl}${LOGOUT_PATH}`, {
          method: "POST",
          credentials: "same-origin",
          headers: { Accept: "application/json" },
        })
      } catch {
        throw new SignOutError(null, keyMessage(SIGN_OUT_FAILED_KEY))
      }
      // 204: every session of the account ended, and the cookie is gone.
      // 401: there was no session left to end. Either way the user is
      // signed out, and ra-core shows the sign-in page.
      if (response.status === 204 || response.status === 401) {
        leaveSession(true)
        return undefined
      }
      // Anything else, a 2xx other than 204 included, is not the server's
      // confirmation: the session may still hold.
      throw new SignOutError(
        response.status,
        signOutFailureMessage(await readJson(response))
      )
    },

    async checkAuth(params: unknown) {
      // ra-core passes react-query's abort signal with the check's params.
      const signal = (params as { signal?: unknown } | null | undefined)?.signal
      const began = sessionExpiry.round()
      await answerUnlessLeft(
        checkUntilSignedIn(
          readMe,
          signal instanceof AbortSignal ? signal : undefined
        ),
        sessionExpiry,
        began
      )
    },

    async checkError(error: unknown) {
      const status = errorStatus(error)
      if (status === 401) {
        if (signedOutHere || passwordChangeDue) {
          // A request that the left page sent on its way out: the user is
          // signed out already, and there is nobody to tell. Resolving
          // would show the error on the sign-in page; rejecting would sign
          // out again. Or a request of the page that the forced password
          // change has replaced, whose screen sends nothing that comes here:
          // rejecting would end a session that holds, and ra-core could
          // report a refused save as done.
          return new Promise<void>(() => {})
        }
        throw new SessionCheckError(401, SESSION_ENDED_KEY)
      }
      if (status === 403) {
        // The access map allowed a call that the server refused: the
        // account's roles or grants may have changed (ADR 0007 §7). Ask
        // again, with a read sent after the refusal; readMe tells ra-core
        // to re-ask its access questions when the answer changed. A
        // session that ended in between waits for the in-place sign-in
        // first, so the open page stays.
        const began = sessionExpiry.round()
        try {
          await answerUnlessLeft(
            checkUntilSignedIn(refetchMe),
            sessionExpiry,
            began
          )
        } catch (failure) {
          // The session ended in between and the user gave up, or no
          // dialog can ask: that, not the 403, signs out.
          if (failure instanceof SessionCheckError && failure.status === 401) {
            throw new SessionCheckError(401, SESSION_ENDED_KEY)
          }
          // Any other failure keeps the session and the kept answer; the
          // next checkAuth asks again.
        }
      }
      // Every other error, 403 included, leaves the session alone: the
      // screen shows it, and the user stays signed in.
    },

    async getIdentity(): Promise<AdminIdentity> {
      // Never waits for the in-place sign-in (see the module
      // documentation): its 401 rejects at once and ends nothing.
      const me = await readMe()
      return {
        id: me.pid,
        fullName: me.name,
        email: me.email,
        scope: me.scope,
        totpEnabled: me.totp_enabled,
        version: me.version,
      }
    },

    sessionAccount: () => account,

    hadSession: () => hadSession,

    async resumeSession(
      password: string,
      code?: string
    ): Promise<ResumeOutcome> {
      if (typeof password !== "string") {
        throw new TypeError(
          "authProvider.resumeSession expects the password as a string, the value of the dialog's password input."
        )
      }
      if (code !== undefined && typeof code !== "string") {
        throw new TypeError(
          "authProvider.resumeSession expects the code as a string, the value of the dialog's code input, or undefined when the dialog shows none."
        )
      }
      const expected = account
      if (expected === undefined) {
        // The layout, and so the dialog, renders only after `checkAuth`
        // read an account; without one there is nobody to sign in again.
        throw new SignInError(null, keyMessage(SIGN_IN_FAILED_KEY))
      }
      // One bound for both requests (RESUME_TIMEOUT_MS says why). A request
      // that it ends rejects with a `TimeoutError`, which both steps below
      // report as `auth.sign_in.failed`.
      const signal = AbortSignal.timeout(resumeTimeoutMs)
      // A sign-out while the sign-in is on its way ends this session's
      // claim on the kept answer.
      const sentIn = generation
      let step = await signIn({ email: expected.email, password }, signal)
      if (step === "totp") {
        if (code === undefined) {
          // Two-factor was turned on since the page read the account: the
          // dialog asks for the code and signs in again.
          throw new TotpStepRequired()
        }
        // Within the same bound: the code step reads the cookie that the
        // password step has just set.
        step = await signInWithCode({ code }, signal)
      }
      if (step !== "done") {
        // The new session can only change the password: the open page cannot
        // go on with it.
        return "restart"
      }
      let me: MeResponse
      try {
        // A read of its own, never the shared one: a read in flight was
        // sent with the ended session's cookie. Not through the retry
        // queue either: the dialog that would answer the wait is the
        // caller.
        me = await askMe(signal)
      } catch {
        throw new SignInError(null, keyMessage(SIGN_IN_FAILED_KEY))
      }
      if (me.pid !== expected.pid || me.scope !== "admin") {
        // Not kept: until the dialog's sign-out has ended this session,
        // the dialog keeps naming, and signing in, the account whose
        // session ended, and canAccess keeps answering for it.
        return "restart"
      }
      // The same account, whose access may have changed since the session
      // ended: keeping the answer re-asks ra-core's access questions then.
      if (sentIn === generation) {
        keep(me)
      }
      return "resumed"
    },

    async changePassword(request: ChangePasswordRequest): Promise<void> {
      const began = sessionExpiry.round()
      const send = async () => {
        const response = await sendForm(
          "POST",
          CHANGE_PASSWORD_ENDPOINT,
          request
        )
        if (response?.status !== 204) {
          throw changePasswordError(response && (await readJson(response)))
        }
        if (passwordChangeDue && !sessionExpiry.leftSince(began)) {
          dropReads()
          try {
            await readMe()
          } catch {
            // The password has changed all the same, so the forced screen is
            // done. The pages ask `/auth/me` again by themselves.
            current = undefined
            onAccessChange?.()
            setPasswordChangeDue(false)
          }
        }
      }
      await answerUnlessLeft(send(), sessionExpiry, began)
    },

    async resetPassword(request: ResetPasswordRequest): Promise<void> {
      // The route is public, so no `401` makes this wait for a sign-in.
      const response = await sendForm("POST", RESET_PASSWORD_ENDPOINT, request)
      if (response?.status !== 204) {
        throw changePasswordError(
          response && (await readJson(response)),
          RESET_PASSWORD_FAILED_KEY
        )
      }
    },

    dropAccountReads: dropReads,

    passwordChangeDue: () => passwordChangeDue,

    subscribePasswordChangeDue(listener) {
      dueListeners.add(listener)
      return () => {
        dueListeners.delete(listener)
      }
    },

    async updateAccount(request: AccountRequest): Promise<SavedAccount> {
      const began = sessionExpiry.round()
      const sentIn = generation
      const send = async () => {
        const response = await sendForm("PUT", ACCOUNT_ENDPOINT, request)
        const body = response && (await readJson(response))
        const me = response?.ok ? parseMeResponse(body) : undefined
        if (me === undefined) {
          throw accountError(body)
        }
        if (sentIn === generation) {
          // A read still on its way may carry the old name and address.
          dropReads()
          keep(me)
        }
        return { ...sessionAccountOf(me), version: me.version }
      }
      return answerUnlessLeft(send(), sessionExpiry, began)
    },

    async startTotp(): Promise<TotpStartResponse> {
      const began = sessionExpiry.round()
      const send = async () => {
        const response = await sendForm("POST", TOTP_START_ENDPOINT)
        const body = response && (await readJson(response))
        const started = response?.ok ? parseTotpStartResponse(body) : undefined
        if (started === undefined) {
          throw twoFactorError(body)
        }
        return started
      }
      return answerUnlessLeft(send(), sessionExpiry, began)
    },

    confirmTotp: (request: TotpConfirmRequest) =>
      changeTwoFactor(TOTP_CONFIRM_ENDPOINT, request, (status, body) =>
        status === 200 ? parseRecoveryCodesResponse(body) : undefined
      ),

    async disableTotp(request: TotpDisableRequest): Promise<void> {
      await changeTwoFactor(TOTP_DISABLE_ENDPOINT, request, (status) =>
        status === 204 ? true : undefined
      )
    },

    async regenerateRecoveryCodes(
      request: RecoveryCodesRequest
    ): Promise<RecoveryCodesResponse> {
      const began = sessionExpiry.round()
      const send = async () => {
        const response = await sendForm(
          "POST",
          RECOVERY_CODES_ENDPOINT,
          request
        )
        const body = response && (await readJson(response))
        const codes =
          response?.status === 200
            ? parseRecoveryCodesResponse(body)
            : undefined
        if (codes === undefined) {
          throw twoFactorError(body, RECOVERY_CODES_FAILED_KEY)
        }
        // Nothing that `/auth/me` says changed: no read again.
        return codes
      }
      return answerUnlessLeft(send(), sessionExpiry, began)
    },

    async refreshSession(): Promise<RefreshOutcome> {
      let response: Response
      try {
        response = await fetch(`${apiBaseUrl}${REFRESH_PATH}`, {
          method: "POST",
          credentials: "same-origin",
          headers: { Accept: "application/json" },
          // Bounded, so the activity tracker can call again after its
          // interval (REFRESH_TIMEOUT_MS says why). A timed-out call
          // rejects with a `TimeoutError` and counts as failed below.
          signal: AbortSignal.timeout(refreshTimeoutMs),
        })
      } catch {
        return "failed"
      }
      return refreshOutcome(response.status)
    },

    async canAccess(params: {
      action: string
      resource: string
      record?: unknown
    }) {
      // The kept answer when there is one: no request per question
      // (ADR 0007 §7). Before the first one, every waiting question shares
      // one read. Its failure rejects, and ra-core then hides what it asked
      // about (useCanAccess) or, for a page (useRequireAccess), sends the
      // user to /authentication-error, never to a screen it could not
      // check; a plain "no" sends a page to /access-denied. App.tsx gives
      // both routes backend3's Hungarian pages (ra-core renders nothing
      // there by default). A session that ended under the open page keeps
      // its answer until the in-place sign-in settles (see the module
      // documentation), so the open page's questions never reject then.
      const me = current ?? (await readMe())
      return decideAccess(me, {
        action: params.action,
        resource: params.resource,
        record: params.record,
      })
    },
  }
}
