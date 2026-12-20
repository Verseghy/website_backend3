/**
 * The data provider's method for one ISO week of canteen days, the week
 * view „Heti étlap” (ADR 0018 §4.2, §4.4): its name and type. A week is
 * no record of ra-core's methods (it has no id, and it answers five rows
 * and the weekend's days at once), so the method is backend3's own,
 * `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`. It is apart from its
 * handler (`src/resources/canteen-weeks/canteen-week-handlers.ts`) because
 * `./data-provider.ts`, which a handler's module needs, lists it.
 */
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"

/** The names of the methods. */
export const CANTEEN_WEEK_METHODS = ["getCanteenWeek"] as const

/** What {@link CanteenWeekMethods.getCanteenWeek} takes. */
export interface CanteenWeekParams {
  /** The ISO week-numbering year, 1 to 9999. */
  readonly isoYear: number
  /** The week's number in that year, 1 to 53. */
  readonly isoWeek: number
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every read of the provider does. */
export interface CanteenWeekMethods {
  /**
   * One ISO week: Monday to Friday, each with its live canteen day or none,
   * the Saturday and Sunday days that exist, and the weeks before and after
   * it. A week that the server cannot hold days for (2027-W53, which does
   * not exist, or one after 2099) is `404 not_found`. Writes nothing.
   */
  getCanteenWeek: (
    resource: string,
    params: CanteenWeekParams
  ) => Promise<{ data: CanteenWeekResponse }>
}
