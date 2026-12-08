/**
 * The data provider's methods for the trash, „Lomtár” (parity NEW-05;
 * ADR 0011 §3, §6, §8): their names and types. Moving a record to the trash
 * is ra-core's `delete`; ra-core has no method for the way back and for the
 * permanent delete, so these two are backend3's own. `./trash-handlers.ts`
 * implements all three; the names are apart because `./data-provider.ts`,
 * which that module needs, lists them.
 */
import type { Identifier, RaRecord } from "ra-core"

/** The names of backend3's own trash methods. */
export const TRASH_METHODS = ["restore", "purge"] as const

/** What a trash method takes. */
export interface TrashStepParams {
  /** The trashed record. */
  readonly id: Identifier
}

/**
 * The trash methods. Each takes the ra-core resource and its parameters, and
 * rejects as every call of the provider does.
 */
export interface TrashMethods {
  /** Brings a record back from the trash and returns it. */
  restore: (
    resource: string,
    params: TrashStepParams
  ) => Promise<{ data: RaRecord }>
  /**
   * Deletes a trashed record for good, with its revisions, and returns its
   * id: the server has no record left to send.
   */
  purge: (
    resource: string,
    params: TrashStepParams
  ) => Promise<{ data: RaRecord }>
}
