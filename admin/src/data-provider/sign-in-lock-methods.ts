/**
 * The data provider's methods for an account's sign-in lock, „Bejelentkezési
 * zárolás”, and „Zárolás feloldása”, which ends it (parity AUTH-03; ADR 0006
 * §5, ADR 0023 §3): their names and types. ra-core has no method for them, so
 * they are backend3's own; they are apart from their handlers
 * (`src/resources/users/user-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists them.
 *
 * The lock is not a member of the account's record: the list and every write
 * of an account answer that record too, and none of them reads the sign-in
 * throttle, so the account's page asks for the lock on its own.
 */
import type { Identifier } from "ra-core"

import type { SignInLockResponse } from "@/bindings/SignInLockResponse"

/** The names of the methods. */
export const SIGN_IN_LOCK_METHODS = ["getSignInLock", "unlock"] as const

/** What {@link SignInLockMethods.getSignInLock} takes. */
export interface SignInLockParams {
  /** The account. */
  readonly id: Identifier
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link SignInLockMethods.unlock} takes. */
export interface UnlockParams {
  /** The account whose lock ends. */
  readonly id: Identifier
}

/** The methods; they reject as every call of the provider does. */
export interface SignInLockMethods {
  /**
   * The sign-in lock that failed sign-ins put on the account's e-mail address,
   * as the server's clock and rules judge it now: when it ends, or `null`.
   * Writes nothing.
   */
  getSignInLock: (
    resource: string,
    params: SignInLockParams
  ) => Promise<{ data: SignInLockResponse }>
  /**
   * Ends the account's sign-in lock, with an `account_unlocked` entry, and
   * answers the lock as it is then, `null`. An account without a lock is
   * answered the same, and nothing is written. The lock of a client address
   * stays. The server refuses an admin's lock to an account without the role
   * (`403 user.admin_unlock`).
   */
  unlock: (
    resource: string,
    params: UnlockParams
  ) => Promise<{ data: SignInLockResponse }>
}
