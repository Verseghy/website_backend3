/**
 * The data provider's methods for the trash, „Lomtár” (parity NEW-05;
 * ADR 0011 §3, §6, §8): their names and types. Moving a record to the trash
 * is ra-core's `delete`; ra-core has no method for the way back and for the
 * permanent delete, so these are backend3's own. Nor does its `deleteMany`
 * fit the delete of several records (ADR 0056): it can only succeed or fail
 * as a whole. `./trash-handlers.ts` implements what every resource with a
 * trash has, the steps of one record and the delete and the restore of
 * several, and `src/resources/trash/global-trash-handlers.ts` the steps of
 * the global trash, which take records of several types; the names are apart
 * because `./data-provider.ts`, which those modules need, lists them.
 */
import type { Identifier, RaRecord } from "ra-core"

import type { ReceivedErrorEnvelope } from "@/api/error-envelope"
import type { TrashRecordRef } from "@/bindings/TrashRecordRef"

/** The names of the trash methods that take one record. */
export const TRASH_METHODS = ["restore", "purge"] as const

/**
 * The names of the trash methods that take several records. A resource with a
 * trash has the first two, and the global trash the last two.
 */
export const BULK_TRASH_METHODS = [
  "trashMany",
  "restoreMany",
  "purgeMany",
] as const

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

/** What a method that takes several records takes. */
export interface BulkTrashStepParams {
  /**
   * The records, at most 100: of the resource itself, or in the global trash
   * of any type.
   */
  readonly records: readonly TrashRecordRef[]
}

/**
 * What a method that takes several records did with one of them: the
 * `TrashStepResult` binding, whose refusal may have a code that this build
 * does not know.
 */
export interface TrashStepOutcome extends TrashRecordRef {
  /** Why the record was left as it was, or `null` when the step was done. */
  readonly refusal: ReceivedErrorEnvelope | null
}

/**
 * The trash methods that take several records. Each record is a step of its
 * own on the server, so a refused one leaves the others' as they are, and the
 * call resolves: it returns one outcome per record, in the order they were
 * given.
 */
export interface BulkTrashMethods {
  /** Moves live records to the trash. */
  trashMany: (
    resource: string,
    params: BulkTrashStepParams
  ) => Promise<{ data: TrashStepOutcome[] }>
  /** Brings records back from the trash. */
  restoreMany: (
    resource: string,
    params: BulkTrashStepParams
  ) => Promise<{ data: TrashStepOutcome[] }>
  /** Deletes trashed records for good, with their revisions. */
  purgeMany: (
    resource: string,
    params: BulkTrashStepParams
  ) => Promise<{ data: TrashStepOutcome[] }>
}
