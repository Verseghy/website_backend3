/**
 * The data provider's method for the values that a screen fills in and only
 * the server knows: its name and type. So far today's date on the post form
 * (parity SHR-08; ADR 0018 §1.3) and the week that the canteen's week view
 * opens on (ADR 0018 §4.2), both from the server's clock in Budapest (ADR
 * 0010 point 7), never the browser's. ra-core has no method for it, so it is
 * backend3's own; it is apart from its handlers because `./data-provider.ts`,
 * which a handler's module needs, lists it.
 */
import type { CanteenWeekDefaultsResponse } from "@/bindings/CanteenWeekDefaultsResponse"
import type { PostDefaultsResponse } from "@/bindings/PostDefaultsResponse"

/** The names of the methods. */
export const DEFAULTS_METHODS = ["getDefaults"] as const

/** What {@link DefaultsMethods.getDefaults} takes. */
export interface DefaultsParams {
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/**
 * What each resource's `getDefaults` answers, by its ra-core name: the
 * binding of its `GET /api/admin/<path>/defaults`.
 */
export interface DefaultsResponses {
  /** The date of a new post and of a draft without one. */
  readonly posts: PostDefaultsResponse
  /** The week that the week view opens on. */
  readonly canteen_weeks: CanteenWeekDefaultsResponse
}

/** The methods; they reject as every read of the provider does. */
export interface DefaultsMethods {
  /**
   * What the resource's screen fills in when it opens: the answer of its
   * binding for a resource of {@link DefaultsResponses}. Writes nothing.
   */
  getDefaults: <Resource extends keyof DefaultsResponses>(
    resource: Resource,
    params: DefaultsParams
  ) => Promise<{ data: DefaultsResponses[Resource] }>
}
