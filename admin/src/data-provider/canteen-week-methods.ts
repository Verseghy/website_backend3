/**
 * The data provider's methods for one ISO week of canteen days, the week
 * view and editor „Heti étlap” (ADR 0018 §4.2, §4.4): their names and
 * types. A week is no record of ra-core's methods (it has no id, and it
 * answers five rows and the weekend's days at once), so the methods are
 * backend3's own: `getCanteenWeek`, `GET` on
 * `/api/admin/canteen-weeks/{isoYear}/{isoWeek}`, and `saveCanteenWeek`,
 * `PUT` on the same path. They are apart from their handlers
 * (`src/resources/canteen-weeks/canteen-week-handlers.ts`) because
 * `./data-provider.ts`, which a handler's module needs, lists them.
 */
import type { CanteenWeekRequest } from "@/bindings/CanteenWeekRequest"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"

/** The names of the methods. */
export const CANTEEN_WEEK_METHODS = [
  "getCanteenWeek",
  "saveCanteenWeek",
] as const

/** What {@link CanteenWeekMethods.getCanteenWeek} takes. */
export interface CanteenWeekParams {
  /** The ISO week-numbering year, 1 to 9999. */
  readonly isoYear: number
  /** The week's number in that year, 1 to 53. */
  readonly isoWeek: number
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link CanteenWeekMethods.saveCanteenWeek} takes. */
export interface SaveCanteenWeekParams {
  /** The ISO week-numbering year, 1 to 9999. */
  readonly isoYear: number
  /** The week's number in that year, 1 to 53. */
  readonly isoWeek: number
  /**
   * The rows of the save, each with its date, the day that the page loaded
   * on it with that day's version, and its three slots.
   */
  readonly data: CanteenWeekRequest
}

/** The methods; they reject as every read and write of the provider does. */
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
  /**
   * Saves the rows of one week in one transaction and answers the saved
   * week, as {@link getCanteenWeek} reads it then. A refused save writes
   * nothing: a refusal of a row's slots rejects with ra-core's `errors` at
   * the slots' path in the request (`days.2.dish_ids.1`), which the grid's
   * form shows there, and a week that changed since it was loaded with
   * `409 record_changed`, after which the page reads the week again.
   */
  saveCanteenWeek: (
    resource: string,
    params: SaveCanteenWeekParams
  ) => Promise<{ data: CanteenWeekResponse }>
}
