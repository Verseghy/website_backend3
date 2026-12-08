/**
 * The data-provider handlers of the activity log of all records,
 * „Tevékenységnapló” (parity NEW-07; ADR 0011 §5, §8): its list, and the
 * accounts that its filter offers. One record's entries are in the history
 * panel (`src/data-provider/history-handlers.ts`).
 *
 * Both let in `view logs`. The accounts have a route of their own because
 * the list of `users` asks for `edit users`.
 */
import type { LogActorResponse } from "@/bindings/LogActorResponse"
import type { LogEntryResponse } from "@/bindings/LogEntryResponse"
import type { RecordState } from "@/bindings/RecordState"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { parseActivityEntry } from "@/data-provider/history-handlers"
import { isRecordId, listSearchParams } from "@/data-provider/list-contract"
import { getPage, isRecord } from "@/data-provider/list-handlers"

/** The ra-core resource name of the log, as the access map has it. */
export const ACTIVITY_RESOURCE = "activity"

/** The log's path below the admin API. */
const ACTIVITY_PATH = "/activity"

/** The log's filters, as the server names them (`domain::history::LOG`). */
export const ACTIVITY_FILTERS = {
  /** An account's id, `system` or `import`. */
  actor: "actor",
  /** The type of the record. */
  entityType: "entity_type",
  /** The record's id, which names a record only beside its type. */
  entityId: "entity_id",
  /** What was done. */
  action: "action",
  /** The first day. */
  from: "occurred_from",
  /** The last day. */
  until: "occurred_until",
} as const

/** Every state, so that a new one of the binding does not compile here. */
const RECORD_STATES: Readonly<Record<RecordState, true>> = {
  live: true,
  trashed: true,
  purged: true,
}

/**
 * Whether a member is a text or `null`.
 *
 * @param value - the member.
 * @returns `false` for anything else, also for a missing one.
 */
function isTextOrNull(value: unknown): value is string | null {
  return value === null || typeof value === "string"
}

/**
 * Whether a member is the state of a record or `null`.
 *
 * @param value - the member.
 * @returns `false` for anything else.
 */
function isStateOrNull(value: unknown): value is RecordState | null {
  return (
    value === null ||
    (typeof value === "string" && Object.hasOwn(RECORD_STATES, value))
  )
}

/**
 * Reads one entry of the log.
 *
 * @param value - one row of the answer's `data`.
 * @returns the entry with exactly the binding's members, or `undefined` for
 *   another shape.
 */
export function parseLogEntry(value: unknown): LogEntryResponse | undefined {
  const entry = parseActivityEntry(value)
  if (entry === undefined || !isRecord(value)) {
    return undefined
  }
  const {
    entity_type,
    entity_id,
    label,
    record_state,
    old_path,
    new_path,
    client_address,
  } = value
  if (
    !isTextOrNull(entity_type) ||
    !(entity_id === null || isRecordId(entity_id)) ||
    !isTextOrNull(label) ||
    !isStateOrNull(record_state) ||
    !isTextOrNull(old_path) ||
    !isTextOrNull(new_path) ||
    !isTextOrNull(client_address)
  ) {
    return undefined
  }
  return {
    ...entry,
    entity_type,
    entity_id,
    label,
    record_state,
    old_path,
    new_path,
    client_address,
  }
}

/**
 * Reads one account of the filter.
 *
 * @param value - one row of the answer's `data`.
 * @returns the account with exactly the binding's members, or `undefined`
 *   for another shape.
 */
export function parseLogActor(value: unknown): LogActorResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, name, active } = value
  return isRecordId(id) &&
    typeof name === "string" &&
    typeof active === "boolean"
    ? { id, name, active }
    : undefined
}

/**
 * Builds the log's handlers.
 *
 * @returns `getList` and `getActors` for `activity`.
 */
export function createActivityHandlers(): ResourceHandlers {
  return {
    async getList(params, context) {
      const { data, total } = await getPage(
        { path: ACTIVITY_PATH, parseRow: parseLogEntry },
        context,
        listSearchParams(params),
        params.signal
      )
      return { data, total }
    },
    getActors: ({ signal }, context) =>
      getPage(
        { path: `${ACTIVITY_PATH}/actors`, parseRow: parseLogActor },
        context,
        new URLSearchParams(),
        signal
      ),
  }
}
