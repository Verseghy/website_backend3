/**
 * The data provider's method for the values that a form fills in and only the
 * server knows: its name and type. So far today's date on the post form
 * (parity SHR-08; ADR 0018 §1.3, ADR 0010 point 7). ra-core has no method for
 * it, so it is backend3's own; it is apart from its handler because
 * `./data-provider.ts`, which a handler's module needs, lists it.
 */
import type { PostDefaultsResponse } from "@/bindings/PostDefaultsResponse"

/** The names of the methods. */
export const DEFAULTS_METHODS = ["getDefaults"] as const

/** What {@link DefaultsMethods.getDefaults} takes. */
export interface DefaultsParams {
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every read of the provider does. */
export interface DefaultsMethods {
  /** What the resource's form fills in when it opens. Writes nothing. */
  getDefaults: (
    resource: string,
    params: DefaultsParams
  ) => Promise<{ data: PostDefaultsResponse }>
}
