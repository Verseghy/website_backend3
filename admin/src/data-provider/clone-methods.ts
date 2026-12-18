/**
 * The data provider's method for the copy of a record (Clone; parity PAGE-01;
 * ADR 0018 §2.4): its name and types. ra-core has no method for it, so it is
 * backend3's own; it is apart from its handler
 * (`src/resources/pages/page-handlers.ts`) because `./data-provider.ts`,
 * which a handler's module needs, lists it.
 *
 * A copy is a create (ADR 0007 §4) that takes its values from the stored
 * record, not from a form, so the method takes only the source's id and
 * answers the new record as `create` does.
 */
import type { Identifier, RaRecord } from "ra-core"

/** The names of the methods. */
export const CLONE_METHODS = ["clone"] as const

/** What {@link CloneMethods.clone} takes. */
export interface CloneParams {
  /** The record to copy. */
  readonly id: Identifier
}

/** The methods; they reject as every call of the provider does. */
export interface CloneMethods {
  /**
   * Copies the stored record into a new one and answers the copy. The server
   * refuses a record that is missing or in the trash (`404 not_found`), and a
   * copy whose made slug other saves took meanwhile
   * (`409 page.clone_slug_taken`).
   */
  clone: (resource: string, params: CloneParams) => Promise<{ data: RaRecord }>
}
