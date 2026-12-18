/**
 * The data provider's method that resets another account's two-factor sign-in
 * (parity NEW-09; ADR 0006 §6, "Lost device and lost codes"): its name and
 * type. It is no edit, because the server has a route of its own for it, and
 * ra-core has no method that fits. It is apart from its handler
 * (`src/resources/users/user-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists it.
 */
import type { Identifier } from "ra-core"

import type { UserResponse } from "@/bindings/UserResponse"

/** The names of the methods. */
export const TWO_FACTOR_RESET_METHODS = ["resetTwoFactor"] as const

/** What {@link TwoFactorResetMethods.resetTwoFactor} takes. */
export interface TwoFactorResetParams {
  /**
   * The account. No version: the reset is an account event, which changes no
   * field of the record that a form edits (ADR 0064).
   */
  readonly id: Identifier
}

/** The methods; they reject as every call of the provider does. */
export interface TwoFactorResetMethods {
  /**
   * Clears an account's two-factor secret and recovery codes, which ends its
   * sessions, and returns the account, with two-factor off.
   */
  resetTwoFactor: (
    resource: string,
    params: TwoFactorResetParams
  ) => Promise<{ data: UserResponse }>
}
