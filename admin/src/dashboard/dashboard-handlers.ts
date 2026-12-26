/**
 * The data-provider handler of the dashboard, „Irányítópult” (ADR 0019 §6;
 * parity NEW-12): `getDashboard`, from `GET /api/admin/dashboard`
 * (`src/data-provider/dashboard-methods.ts`).
 *
 * The provider dispatches by a resource's name, so the dashboard has one,
 * {@link DASHBOARD}, though it is no ra-core resource: it has no `<Resource>`,
 * no list and no line in the access map, because every signed-in account
 * opens it. The server leaves out the sections that the account may not see,
 * so the reader accepts an answer without any of them.
 */
import type { DashboardResponse } from "@/bindings/DashboardResponse"
import type { MediaMeasurementResponse } from "@/bindings/MediaMeasurementResponse"
import type { MediaPlaceKind } from "@/bindings/MediaPlaceKind"
import type { MediaPlaceResponse } from "@/bindings/MediaPlaceResponse"
import type { MediaStorageResponse } from "@/bindings/MediaStorageResponse"
import type { MonthCountResponse } from "@/bindings/MonthCountResponse"
import type { NamedCountResponse } from "@/bindings/NamedCountResponse"
import type { PostStatisticsResponse } from "@/bindings/PostStatisticsResponse"
import type { RankingResponse } from "@/bindings/RankingResponse"
import type { WaitingDraftResponse } from "@/bindings/WaitingDraftResponse"
import type { WaitingDraftsResponse } from "@/bindings/WaitingDraftsResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import {
  isCount,
  isRecord,
  requestJson,
  UnreadableAnswerError,
} from "@/data-provider/list-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { isInstant, parseDay } from "@/i18n/dates"

/** The name that the data provider serves the dashboard under. */
export const DASHBOARD = "dashboard"

/** The dashboard's path below the admin API. */
export const DASHBOARD_PATH = "/dashboard"

/**
 * Reads every member of a list.
 *
 * @param value - the list of an answer.
 * @param read - reads one member; `undefined` for one it does not accept.
 * @returns the members, or `undefined` for a value that is no list or has a
 *   member that `read` does not accept.
 */
function readAll<Row>(
  value: unknown,
  read: (member: unknown) => Row | undefined
): Row[] | undefined {
  if (!Array.isArray(value)) {
    return undefined
  }
  const rows = value.map((member) => read(member))
  return rows.every((row) => row !== undefined) ? rows : undefined
}

/**
 * Reads one draft of the section of the waiting drafts.
 *
 * @param value - a member of its `oldest`.
 * @returns the draft with exactly the binding's fields, or `undefined`.
 */
function parseDraft(value: unknown): WaitingDraftResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, title, author_name, created_at } = value
  return isRecordId(id) &&
    typeof title === "string" &&
    (author_name === null || typeof author_name === "string") &&
    isInstant(created_at)
    ? { id, title, author_name, created_at }
    : undefined
}

/**
 * Reads the section of the waiting drafts.
 *
 * @param value - the answer's `waiting_drafts`.
 * @returns the section, or `undefined` for a value that is not its binding.
 */
function parseDrafts(value: unknown): WaitingDraftsResponse | undefined {
  if (!isRecord(value) || !isCount(value.total)) {
    return undefined
  }
  const oldest = readAll(value.oldest, parseDraft)
  return oldest === undefined || oldest.length > value.total
    ? undefined
    : { total: value.total, oldest }
}

/**
 * Reads one month of the post statistics.
 *
 * @param value - a member of its `months`.
 * @returns the month with exactly the binding's fields, or `undefined`.
 */
function parseMonth(value: unknown): MonthCountResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { month, posts } = value
  return typeof month === "string" &&
    parseDay(month) === month &&
    isCount(posts)
    ? { month, posts }
    : undefined
}

/**
 * Reads one author or label of the post statistics.
 *
 * @param value - a member of a ranking's `rows`.
 * @returns the row with exactly the binding's fields, or `undefined`.
 */
function parseNamedCount(value: unknown): NamedCountResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, name, posts } = value
  return isRecordId(id) && typeof name === "string" && isCount(posts)
    ? { id, name, posts }
    : undefined
}

/**
 * Reads the authors or the labels of the post statistics.
 *
 * @param value - its `authors` or `labels`.
 * @returns the ranking, or `undefined` for a value that is not its binding.
 */
function parseRanking(value: unknown): RankingResponse | undefined {
  if (!isRecord(value) || !isCount(value.others)) {
    return undefined
  }
  const rows = readAll(value.rows, parseNamedCount)
  return rows === undefined ? undefined : { rows, others: value.others }
}

/**
 * Reads the post statistics.
 *
 * @param value - the answer's `post_statistics`.
 * @returns the section, or `undefined` for a value that is not its binding.
 */
function parseStatistics(value: unknown): PostStatisticsResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const months = readAll(value.months, parseMonth)
  const authors = parseRanking(value.authors)
  const labels = parseRanking(value.labels)
  return months === undefined || authors === undefined || labels === undefined
    ? undefined
    : { months, authors, labels }
}

/** Every kind of place, so that an answer's own is one of them. */
const PLACE_KINDS = {
  folder: true,
  root: true,
  trash: true,
} satisfies Record<MediaPlaceKind, true>

/**
 * Whether `value` is the kind of a place of the uploads volume.
 *
 * @param value - a member of an answer.
 * @returns `true` for one of the binding's kinds.
 */
function isPlaceKind(value: unknown): value is MediaPlaceKind {
  return typeof value === "string" && Object.hasOwn(PLACE_KINDS, value)
}

/**
 * Reads one place of the media storage.
 *
 * @param value - a member of its `places`.
 * @returns the place with exactly the binding's fields, or `undefined`.
 */
function parsePlace(value: unknown): MediaPlaceResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { kind, name, bytes, files } = value
  return isPlaceKind(kind) &&
    typeof name === "string" &&
    isCount(bytes) &&
    isCount(files)
    ? { kind, name, bytes, files }
    : undefined
}

/**
 * Reads the figures of the media storage.
 *
 * @param value - its `measurement`, which is not `null`.
 * @returns the figures, or `undefined` for a value that is not their binding.
 */
function parseMeasurement(
  value: unknown
): MediaMeasurementResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { measured_at, total_bytes, total_files, other_folders } = value
  const places = readAll(value.places, parsePlace)
  return isInstant(measured_at) &&
    isCount(total_bytes) &&
    isCount(total_files) &&
    isCount(other_folders) &&
    places !== undefined
    ? { measured_at, total_bytes, total_files, places, other_folders }
    : undefined
}

/**
 * Reads the media storage.
 *
 * @param value - the answer's `media_storage`.
 * @returns the section, or `undefined` for a value that is not its binding.
 */
function parseStorage(value: unknown): MediaStorageResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { failed_at } = value
  const measurement =
    value.measurement === null ? null : parseMeasurement(value.measurement)
  return measurement !== undefined &&
    (failed_at === null || isInstant(failed_at))
    ? { measurement, failed_at }
    : undefined
}

/**
 * Reads the answer of the dashboard.
 *
 * @param value - the body of `GET /api/admin/dashboard`.
 * @returns the sections that the answer has, each with exactly its binding's
 *   fields; `undefined` when the body is no object, or when a section that is
 *   there is not its binding. A section that this build does not know, which
 *   a newer server may send during a deployment, is left out.
 */
export function parseDashboard(value: unknown): DashboardResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const dashboard: DashboardResponse = {}
  if (value.waiting_drafts !== undefined) {
    const drafts = parseDrafts(value.waiting_drafts)
    if (drafts === undefined) {
      return undefined
    }
    dashboard.waiting_drafts = drafts
  }
  if (value.post_statistics !== undefined) {
    const statistics = parseStatistics(value.post_statistics)
    if (statistics === undefined) {
      return undefined
    }
    dashboard.post_statistics = statistics
  }
  if (value.media_storage !== undefined) {
    const storage = parseStorage(value.media_storage)
    if (storage === undefined) {
      return undefined
    }
    dashboard.media_storage = storage
  }
  return dashboard
}

/**
 * Builds the dashboard's handler. It sends through the data provider's
 * `request`, with the caller's signal, as every read does.
 *
 * @returns `getDashboard` for {@link DASHBOARD}.
 */
export function createDashboardHandlers(): ResourceHandlers {
  return {
    async getDashboard({ signal }, context) {
      const { status, body } = await requestJson(
        context,
        DASHBOARD_PATH,
        signal
      )
      const data = parseDashboard(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${DASHBOARD_PATH}`,
          status
        )
      }
      return { data }
    },
  }
}
