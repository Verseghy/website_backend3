/**
 * The data provider's methods for a record's history, „Előzmények”, and for
 * the activity log of all records (ADR 0011 §8): their names and types.
 * ra-core has none, so these are backend3's own. `./history-handlers.ts`
 * implements the history's and
 * `src/resources/activity/activity-handlers.ts` the log's; they are apart
 * because `./data-provider.ts`, which those modules need, lists them.
 */
import type { Identifier } from "ra-core"

import type { ActivityEntryResponse } from "@/bindings/ActivityEntryResponse"
import type { LogActorResponse } from "@/bindings/LogActorResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"

import type { ListPage } from "./list-handlers"

/** The names of the history methods. */
export const HISTORY_METHODS = [
  "getRevisions",
  "getRevisionFields",
  "getActivity",
] as const

/** The names of the methods that only the activity log has. */
export const ACTIVITY_LOG_METHODS = ["getActors"] as const

/** What the two lists of a history take. */
export interface HistoryPageParams {
  /** The record. */
  readonly id: Identifier
  /** The page, from 1; the newest rows are on page 1. */
  readonly page: number
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link HistoryMethods.getRevisionFields} takes. */
export interface RevisionFieldsParams {
  /** The record. */
  readonly id: Identifier
  /** The number of one of its revisions. */
  readonly revisionNo: number
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** One row of the list of revisions. */
export interface ListedRevision extends RevisionResponse {
  /**
   * The same-origin address where the browser downloads the rich-text body as
   * the old admin had stored it, which nobody checked (editor.md §12.3). Only
   * on an `import_original` revision of a resource with such a body.
   */
  readonly originalHref?: string
}

/**
 * The history methods. Each takes the ra-core resource and its parameters,
 * and rejects as every read of the provider does.
 */
export interface HistoryMethods {
  /** One page of a record's revisions, newest first, without their fields. */
  getRevisions: (
    resource: string,
    params: HistoryPageParams
  ) => Promise<ListPage<ListedRevision>>
  /** The fields that the record had at one revision. */
  getRevisionFields: (
    resource: string,
    params: RevisionFieldsParams
  ) => Promise<{ data: RevisionFieldsResponse }>
  /** One page of the activity entries about a record, newest first. */
  getActivity: (
    resource: string,
    params: HistoryPageParams
  ) => Promise<ListPage<ActivityEntryResponse>>
}

/** What {@link ActivityLogMethods.getActors} takes. */
export interface LogActorsParams {
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods of the activity log; its entries are ra-core's `getList`. */
export interface ActivityLogMethods {
  /** Every account that the log names as an actor, by name. */
  getActors: (
    resource: string,
    params: LogActorsParams
  ) => Promise<ListPage<LogActorResponse>>
}
