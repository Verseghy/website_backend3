/**
 * The handlers of a record's history (ADR 0011 §8): `getRevisions`,
 * `getRevisionFields` and `getActivity` over `<path>/<id>/revisions`,
 * `<path>/<id>/revisions/<no>` and `<path>/<id>/activity`, which every
 * resource with a history answers the same way. A slice registers them with
 * one call of {@link createHistoryHandlers}.
 *
 * A resource with a rich-text body says so, and the list of its revisions
 * then has the address of each body that the import kept as it was
 * (editor.md §12.3), which the browser downloads without these handlers.
 *
 * They send and refuse as the reads of `./list-handlers.ts` do. An answer is
 * read into its binding member by member, so what the panel shows is what
 * the binding promises.
 */
import { basePathProblem } from "@/api/base-path"
import type { ActivityAction } from "@/bindings/ActivityAction"
import type { ActivityEntryResponse } from "@/bindings/ActivityEntryResponse"
import type { ActorResponse } from "@/bindings/ActorResponse"
import type { MenuParentResponse } from "@/bindings/MenuParentResponse"
import type { ParentChangeResponse } from "@/bindings/ParentChangeResponse"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionReason } from "@/bindings/RevisionReason"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { isInstant } from "@/i18n/dates"
import { hu } from "@/i18n/hu"

import { isContentRefusal } from "./content-handlers"
import { DataProviderConfigError, type ResourceHandlers } from "./data-provider"
import type { HISTORY_METHODS, ListedRevision } from "./history-methods"
import { PAGE_PARAM, isRecordId } from "./list-contract"
import {
  UnreadableAnswerError,
  getPage,
  isRecord,
  recordPath,
  requestJson,
} from "./list-handlers"

/**
 * Reads who acted.
 *
 * @param value - the `actor` of a revision or an entry, or the `by` of a
 *   trashed record's deletion.
 * @returns the actor, or `undefined` for another shape.
 */
export function parseActor(value: unknown): ActorResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { kind, name, active } = value
  if (kind === "system" || kind === "import") {
    return { kind }
  }
  return kind === "user" &&
    typeof name === "string" &&
    typeof active === "boolean"
    ? { kind, name, active }
    : undefined
}

/**
 * Reads one revision of the list.
 *
 * @param value - one row of the answer's `data`.
 * @returns the revision with exactly the binding's members, or `undefined`
 *   for another shape.
 */
export function parseRevision(value: unknown): RevisionResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { revision_no, created_at, reason } = value
  const actor = parseActor(value.actor)
  if (
    !isRecordId(revision_no) ||
    !isInstant(created_at) ||
    typeof reason !== "string" ||
    !Object.hasOwn(hu.history.reason, reason) ||
    actor === undefined
  ) {
    return undefined
  }
  return { revision_no, created_at, reason: reason as RevisionReason, actor }
}

/**
 * Reads the fields of one revision.
 *
 * @param value - the answer's body.
 * @returns the fields in the server's order, a field's `refusal` only when it
 *   is one of the four reasons beside the empty body, as the server sends a
 *   rich-text body that it refused (research: DECISIONS R70 (D327)), or
 *   `undefined` for another shape.
 */
export function parseRevisionFields(
  value: unknown
): RevisionFieldsResponse | undefined {
  if (
    !isRecord(value) ||
    !isRecordId(value.revision_no) ||
    !Array.isArray(value.fields)
  ) {
    return undefined
  }
  const fields: RevisionFieldResponse[] = []
  for (const field of value.fields as unknown[]) {
    if (!isRecord(field)) {
      return undefined
    }
    const { name, value: stored, purged_ids, refusal } = field
    if (
      typeof name !== "string" ||
      stored === undefined ||
      !Array.isArray(purged_ids) ||
      !purged_ids.every(isRecordId) ||
      (refusal !== undefined && !(isContentRefusal(refusal) && stored === ""))
    ) {
      return undefined
    }
    fields.push(
      refusal === undefined
        ? { name, value: stored, purged_ids }
        : { name, value: stored, purged_ids, refusal }
    )
  }
  return { revision_no: value.revision_no, fields }
}

/**
 * Reads one parent of a menu item's move (ADR 0098).
 *
 * @param value - the `old_parent` or `new_parent` of a `parent_change`.
 * @returns the parent with exactly the binding's members, `null` for the top
 *   level, or `undefined` for another shape.
 */
function parseMenuParent(
  value: unknown
): MenuParentResponse | null | undefined {
  if (value === null) {
    return null
  }
  if (!isRecord(value)) {
    return undefined
  }
  const { id, name } = value
  return isRecordId(id) && (name === null || typeof name === "string")
    ? { id, name }
    : undefined
}

/**
 * Reads where a menu item's move to another parent took it (ADR 0098).
 *
 * @param value - the `parent_change` of an entry.
 * @returns the two parents with exactly the binding's members, `null` for an
 *   entry without them, or `undefined` for another shape.
 */
export function parseParentChange(
  value: unknown
): ParentChangeResponse | null | undefined {
  if (value === null) {
    return null
  }
  if (!isRecord(value)) {
    return undefined
  }
  const old_parent = parseMenuParent(value.old_parent)
  const new_parent = parseMenuParent(value.new_parent)
  return old_parent === undefined || new_parent === undefined
    ? undefined
    : { old_parent, new_parent }
}

/**
 * Reads one activity entry of the list.
 *
 * @param value - one row of the answer's `data`.
 * @returns the entry with exactly the binding's members, or `undefined` for
 *   another shape.
 */
export function parseActivityEntry(
  value: unknown
): ActivityEntryResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, occurred_at, action, changed_fields, revision_no } = value
  const actor = parseActor(value.actor)
  const parent_change = parseParentChange(value.parent_change)
  if (
    !isRecordId(id) ||
    !isInstant(occurred_at) ||
    typeof action !== "string" ||
    !Object.hasOwn(hu.activity.action, action) ||
    actor === undefined ||
    !Array.isArray(changed_fields) ||
    !changed_fields.every((name) => typeof name === "string") ||
    !(revision_no === null || isRecordId(revision_no)) ||
    parent_change === undefined
  ) {
    return undefined
  }
  return {
    id,
    occurred_at,
    action: action as ActivityAction,
    actor,
    changed_fields,
    revision_no,
    parent_change,
  }
}

/** The options of {@link createHistoryHandlers}. */
export interface HistoryHandlersOptions {
  /**
   * Whether the resource has a rich-text body, and so the route
   * `<path>/<id>/revisions/<no>/raw` for the body that an `import_original`
   * revision holds (editor.md §12.3). By default it has none.
   */
  readonly hasRichText?: boolean
}

/**
 * Builds the history handlers of one resource.
 *
 * @param path - the resource's path below the admin API, for example
 *   `/labels`.
 * @param options - see {@link HistoryHandlersOptions}.
 * @returns the three handlers, for `createDataProvider`'s `resources`. A
 *   page has the server's default size, 25 rows.
 * @throws {DataProviderConfigError} when `path` is not a root-relative path.
 */
export function createHistoryHandlers(
  path: string,
  { hasRichText = false }: HistoryHandlersOptions = {}
): Required<Pick<ResourceHandlers, (typeof HISTORY_METHODS)[number]>> {
  const problem = basePathProblem("path", path)
  if (problem !== undefined) {
    throw new DataProviderConfigError(problem)
  }
  const pageSearch = (page: number) =>
    new URLSearchParams({ [PAGE_PARAM]: String(page) })
  return {
    async getRevisions({ id, page, signal }, context) {
      const list = `${recordPath(path, id)}/revisions`
      return getPage(
        {
          path: list,
          parseRow(value): ListedRevision | undefined {
            const revision = parseRevision(value)
            // The address goes with the row, because only this module knows
            // where the API is; the browser follows it by itself.
            return hasRichText && revision?.reason === "import_original"
              ? {
                  ...revision,
                  originalHref: `${context.apiBaseUrl}${list}/${revision.revision_no}/raw`,
                }
              : revision
          },
        },
        context,
        pageSearch(page),
        signal
      )
    },

    async getRevisionFields({ id, revisionNo, signal }, context) {
      const target = `${recordPath(path, id)}/revisions/${revisionNo}`
      const { status, body } = await requestJson(context, target, signal)
      const data = parseRevisionFields(body)
      // Another revision's fields under this number would be a wrong
      // comparison, which is worse than an error.
      if (data?.revision_no !== revisionNo) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },

    async getActivity({ id, page, signal }, context) {
      const list = `${recordPath(path, id)}/activity`
      return getPage(
        { path: list, parseRow: parseActivityEntry },
        context,
        pageSearch(page),
        signal
      )
    },
  }
}
