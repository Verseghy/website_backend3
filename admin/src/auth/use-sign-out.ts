/**
 * The user's own sign-out, „Kijelentkezés” in the user menu and on the forced
 * password change (ADR 0006 §2).
 *
 * Why a hook of its own instead of ra-core's `useLogout()` alone: ra-core
 * calls the same `authProvider.logout` by itself after it found no session,
 * with `{}`, and there the server has nothing to end. This hook passes
 * {@link SIGN_OUT_PARAMS}, the one call that makes the auth provider post
 * `/auth/logout` and revoke every session of the account. ra-core's
 * `useLogout` neither catches a rejected `logout` nor tells the user, so
 * this hook shows the failure: the user stays signed in, on the page, with a
 * Hungarian notification that says the sign-out did not happen.
 *
 * After a confirmed sign-out ra-core clears its store and query cache and
 * shows the sign-in page. The next sign-in starts at the dashboard, not at
 * the page this user left: on a shared computer it may be someone else's.
 *
 * A double click signs out once. A second request found the session ended,
 * which led to the sign-in page a second time, and one that failed for another
 * reason put its refusal over the sign-in page, after a sign-out that worked.
 *
 * The in-place sign-in dialog signs out the same confirmed way through
 * {@link useConfirmedSignOut}, which leaves the failure to the dialog. Its
 * „Kilépés” starts the next sign-in at the dashboard too: the maintainer's
 * answer of 2026-12-08, "Start at the dashboard, like the user menu"
 * (research: DECISIONS R41 (D180)).
 */
import { useCallback } from "react"
import { useLogout, useNotify } from "ra-core"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import { usePressOnce } from "@/resources/use-press-once"

import {
  SIGN_OUT_FAILED_KEY,
  SIGN_OUT_PARAMS,
  SignOutError,
} from "./auth-provider"

/**
 * The message for whatever the sign-out rejected with.
 *
 * @param error - the rejection of ra-core's `logout`.
 * @returns the provider's message for a {@link SignOutError}, and the generic
 *   `auth.sign_out.failed` for anything else.
 */
export function signOutErrorMessage(error: unknown): UiMessage {
  return error instanceof SignOutError
    ? error.display
    : keyMessage(SIGN_OUT_FAILED_KEY)
}

/**
 * Returns the sign-out of the in-place sign-in dialog („Kilépés”, and the
 * end of a session that the dialog's sign-in left with another account):
 * the same confirmed sign-out as the user menu's, which posts
 * `/auth/logout` through {@link SIGN_OUT_PARAMS}, but one that rejects
 * instead of notifying, because the dialog shows the failure itself, over
 * the page that ra-core's notifications sit behind.
 *
 * @returns a function that resolves once the server confirmed that no
 *   session is left (`204`, or `401` for one that had ended already) and
 *   ra-core is on its way to the sign-in page, and rejects with the auth
 *   provider's {@link SignOutError} (or whatever else `logout` rejected
 *   with) when the server did not confirm it; the user then stays where
 *   they are.
 */
export function useConfirmedSignOut(): () => Promise<void> {
  const logout = useLogout()
  return useCallback(async () => {
    // `undefined`: the provider's default target, the sign-in page.
    // `false`: no return to the current page after the next sign-in.
    await logout(SIGN_OUT_PARAMS, undefined, false)
  }, [logout])
}

/** What {@link useSignOut} returns. */
export interface SignOut {
  /** Whether „Kijelentkezés” takes no press. */
  readonly isClosed: boolean
  /**
   * Signs the user out on the server and then shows the sign-in page, or, when
   * the server did not confirm it, keeps the user signed in and notifies why.
   * Does nothing while a sign-out is under way, or once one was confirmed.
   */
  readonly signOut: () => void
}

/**
 * Prepares a „Kijelentkezés”.
 *
 * @returns what signs out, and whether it takes a press.
 */
export function useSignOut(): SignOut {
  const confirmedSignOut = useConfirmedSignOut()
  const notify = useNotify()
  const { isClosed, press } = usePressOnce()
  return {
    isClosed,
    signOut: () => {
      press((end) => {
        // A confirmed sign-out never ends the press: the button goes with the
        // signed-in pages.
        confirmedSignOut().catch((error: unknown) => {
          const message = signOutErrorMessage(error)
          if (message.kind === "key") {
            notify(message.key, { type: "error", messageArgs: message.values })
          } else {
            // The server's own text for a code this build does not know
            // (ADR 0021 §4). The notification translates its message, so the
            // text is also the fallback that polyglot returns for it.
            notify(message.text, {
              type: "error",
              messageArgs: { _: message.text },
            })
          }
          end(error)
        })
      })
    },
  }
}
