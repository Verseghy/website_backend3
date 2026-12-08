/**
 * The handlers of a record's history (ADR 0011 §8): `getRevisions`,
 * `getRevisionFields` and `getActivity` over `<path>/<id>/revisions`,
 * `<path>/<id>/revisions/<no>` and `<path>/<id>/activity`, which every
 * resource with a history answers the same way. A slice registers them with
 * one call of {@link createHistoryHandlers}.
 *
 * They send and refuse as the reads of `./list-handlers.ts` do. An answer is
 * read into its binding member by member, so what the panel shows is what
 * the binding promises.
 */
import { HttpError, type Identifier } from "ra-core"

import { basePathProblem } from "@/api/base-path"
import { errorCodeKey } from "@/api/error-envelope"
import type { ActivityAction } from "@/bindings/ActivityAction"
import type { ActivityEntryResponse } from "@/bindings/ActivityEntryResponse"
import type { ActorResponse } from "@/bindings/ActorResponse"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionReason } from "@/bindings/RevisionReason"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { isInstant } from "@/i18n/dates"
import { hu } from "@/i18n/hu"

import { DataProviderConfigError, type ResourceHandlers } from "./data-provider"
import type { HISTORY_METHODS } from "./history-methods"
import { PAGE_PARAM, isRecordId, recordId } from "./list-contract"
import {
  UnreadableAnswerError,
  getPage,
  isRecord,
  requestJson,
} from "./list-handlers"

/**
 * Reads who acted.
 *
 * @param value - the `actor` of a revision or an entry.
 * @returns the actor, or `undefined` for another shape.
 */
function parseActor(value: unknown): ActorResponse | undefined {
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
 * @returns the fields in the server's order, or `undefined` for another
 *   shape.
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
    if (
      !isRecord(field) ||
      typeof field.name !== "string" ||
      field.value === undefined
    ) {
      return undefined
    }
    fields.push({ name: field.name, value: field.value })
  }
  return { revision_no: value.revision_no, fields }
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
  if (
    !isRecordId(id) ||
    !isInstant(occurred_at) ||
    typeof action !== "string" ||
    !Object.hasOwn(hu.activity.action, action) ||
    actor === undefined ||
    !Array.isArray(changed_fields) ||
    !changed_fields.every((name) => typeof name === "string") ||
    !(revision_no === null || isRecordId(revision_no))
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
  }
}

/**
 * The path of a record.
 *
 * @param path - the resource's path.
 * @param id - ra-core's id of the record.
 * @returns the path.
 * @throws {HttpError} `404` for an id that cannot name a record, as the
 *   server would answer.
 */
function recordPath(path: string, id: Identifier): string {
  const record = recordId(id)
  if (record === undefined) {
    throw new HttpError(errorCodeKey("not_found"), 404, null)
  }
  return `${path}/${record}`
}

/**
 * Builds the history handlers of one resource.
 *
 * @param path - the resource's path below the admin API, for example
 *   `/labels`.
 * @returns the three handlers, for `createDataProvider`'s `resources`. A
 *   page has the server's default size, 25 rows.
 * @throws {DataProviderConfigError} when `path` is not a root-relative path.
 */
export function createHistoryHandlers(
  path: string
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
        { path: list, parseRow: parseRevision },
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
