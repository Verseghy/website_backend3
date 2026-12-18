/**
 * The data provider's methods for how many live posts use a label, or at
 * least one of several (parity LBL-04; ADR 0011 §3): their names and types.
 * ra-core has no method for it, so they are backend3's own; they are apart
 * from their handlers (`src/resources/labels/label-handlers.ts`) because
 * `./data-provider.ts`, which a handler's module needs, lists them.
 *
 * The question of a label's delete reads the number when it opens, so that it
 * warns with the number of the moment: „Ezt a címkét N élő bejegyzés
 * használja.” The question of a delete of several selected labels reads that
 * of all of them, each post counted once (ADR 0056 §3).
 */
import type { Identifier } from "ra-core"

import type { LabelUsageResponse } from "@/bindings/LabelUsageResponse"

/** The names of the methods. */
export const LABEL_USAGE_METHODS = [
  "getLabelUsage",
  "getLabelUsageOfMany",
] as const

/** What {@link LabelUsageMethods.getLabelUsage} takes. */
export interface LabelUsageParams {
  /** The label. */
  readonly id: Identifier
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link LabelUsageMethods.getLabelUsageOfMany} takes. */
export interface LabelUsageOfManyParams {
  /**
   * The labels, 1 to 100 of them, as many as one page of the list selects
   * (ADR 0056 §1); a repeated one counts once.
   */
  readonly ids: readonly Identifier[]
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every call of the provider does. */
export interface LabelUsageMethods {
  /**
   * How many live posts, drafts included, carry the live label. Writes
   * nothing. The server answers `404 not_found` for a label in the trash and
   * asks for what the delete asks, `edit labels`.
   */
  getLabelUsage: (
    resource: string,
    params: LabelUsageParams
  ) => Promise<{ data: LabelUsageResponse }>
  /**
   * How many live posts, drafts included, carry at least one of the live
   * labels, each post counted once. Writes nothing. A label in the trash, or
   * an id of none, adds nothing; the server asks for what the delete asks,
   * `edit labels`.
   */
  getLabelUsageOfMany: (
    resource: string,
    params: LabelUsageOfManyParams
  ) => Promise<{ data: LabelUsageResponse }>
}
