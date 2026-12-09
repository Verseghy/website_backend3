/**
 * The data provider's methods that deactivate an account and activate it again
 * (parity NEW-10; ADR 0006 §7): their names and types. They are no edit,
 * because the server has routes of its own for them, and ra-core has no method
 * that fits. They are apart from their handlers
 * (`src/resources/users/user-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists them.
 */
import type { Identifier } from "ra-core"

import type { UserResponse } from "@/bindings/UserResponse"

import type { BulkTrashStepParams, TrashStepOutcome } from "./trash-methods"

/** The names of the methods. */
export const ACCOUNT_STATE_METHODS = [
  "activate",
  "deactivate",
  "deactivateMany",
] as const

/** What the methods of one account take. */
export interface AccountStateParams {
  /** The account. */
  readonly id: Identifier
}

/**
 * The methods; they reject as every call of the provider does. An account that
 * is already as asked is done, too.
 */
export interface AccountStateMethods {
  /** Lets a deactivated account sign in again, and returns it. */
  activate: (
    resource: string,
    params: AccountStateParams
  ) => Promise<{ data: UserResponse }>
  /** Deactivates an account, which ends its sessions, and returns it. */
  deactivate: (
    resource: string,
    params: AccountStateParams
  ) => Promise<{ data: UserResponse }>
  /**
   * Deactivates at most 100 accounts, each on its own, as `trashMany` deletes
   * records.
   */
  deactivateMany: (
    resource: string,
    params: BulkTrashStepParams
  ) => Promise<{ data: TrashStepOutcome[] }>
}
