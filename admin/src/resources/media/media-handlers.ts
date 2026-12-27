/**
 * The data-provider handlers of the media library, „Médiatár” (ADR 0015 §5;
 * parity FILE-01).
 *
 * A „record” is a folder or a file of `uploads/`, and its id is its path, such
 * as `uploads/posts`. `getList` reads one folder, the one its `path` filter
 * names, whole: the server does not page or sort a folder, and refuses any
 * other query parameter. The rows come back folders first, each group by name
 * in the Hungarian order of the server's lists (ADR 0021 §5).
 * `create` makes a folder from a `MediaFolderRequest`, or uploads the file of
 * a {@link MediaUpload}. `renameMedia` and `moveMedia` rename a file or a
 * folder and move it into another folder, and answer it under its new path;
 * `getMediaReferences` reads the records that name one, and
 * `getManyMediaReferences` those of several in one request
 * (`src/data-provider/media-methods.ts`).
 *
 * `deleteMedia` moves entries into the media trash, „Lomtár”, and `getList`
 * with the `trash` filter lists its items, the latest delete first, whole,
 * each with its trash id, a number of its own, since its path may be taken
 * again (ADR 0111). A list of the trash is a read of this resource, so every
 * step that reads the folders again reads it too. The trash steps of an
 * item, `restore`, `purge` and `restoreMany`, take that id and send what
 * those of every resource with a trash send (`sendTrashStep` and
 * `takeBulkStep` of `src/data-provider/trash-handlers.ts`), but are written
 * here, not by `createTrashHandlers`: a restore answers the entry back in
 * its folder, whose id is a path, not a row of the trash's list.
 */
import type { MediaConflict } from "@/bindings/MediaConflict"
import type {
  MediaDeleteOutcome,
  MediaReferencesOutcome,
} from "@/data-provider/media-methods"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaFolderRequest } from "@/bindings/MediaFolderRequest"
import type { MediaKind } from "@/bindings/MediaKind"
import type { MediaReferenceResource } from "@/bindings/MediaReferenceResource"
import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { MediaMoveRequest } from "@/bindings/MediaMoveRequest"
import type { MediaRenameRequest } from "@/bindings/MediaRenameRequest"
import type { MediaTrashEntryResponse } from "@/bindings/MediaTrashEntryResponse"
import { parseErrorEnvelope } from "@/api/error-envelope"
import type {
  DataProviderContext,
  ResourceHandlers,
} from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  getPage,
  isCount,
  isRecord,
  readJson,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import {
  parseDeletion,
  sendTrashStep,
  takeBulkStep,
} from "@/data-provider/trash-handlers"
import { isInstant } from "@/i18n/dates"
import { hu } from "@/i18n/hu"

/** The ra-core resource name of the media library. */
export const MEDIA_RESOURCE = "media"

/** The list's path below the admin API. */
export const MEDIA_PATH = "/media"

/** The new folder's path below the admin API. */
export const MEDIA_FOLDERS_PATH = "/media/folders"

/** The upload's path below the admin API. */
export const MEDIA_FILES_PATH = "/media/files"

/** The references' path below the admin API, of one entry and of several. */
export const MEDIA_REFERENCES_PATH = "/media/references"

/** The rename's path below the admin API. */
export const MEDIA_RENAME_PATH = "/media/rename"

/** The move's path below the admin API. */
export const MEDIA_MOVE_PATH = "/media/move"

/** The delete's path below the admin API. */
export const MEDIA_DELETE_PATH = "/media/delete"

/** The media trash's path below the admin API. */
export const MEDIA_TRASH_PATH = "/media/trash"

/** The library's top folder. */
export const UPLOADS = "uploads"

/** The `data` of a `create` that uploads a file. */
export interface MediaUpload {
  /** The file, sent under its own name. */
  readonly file: File
  /** The path of the folder that gets it. */
  readonly folder: string
  /** What to do with a file of that name; without it the server refuses. */
  readonly conflict: MediaConflict | undefined
}

/** The order of names, the same as in every other admin list (ADR 0020 §4). */
const BY_NAME = new Intl.Collator("hu")

/**
 * Whether `value` is a kind this build knows (`enums.media_kind`).
 *
 * @param value - a member of a JSON answer.
 * @returns `true` for a {@link MediaKind}.
 */
function isMediaKind(value: unknown): value is MediaKind {
  return typeof value === "string" && Object.hasOwn(hu.enums.media_kind, value)
}

/**
 * Reads one entry of an answer.
 *
 * @param value - one row of the list's `data`, or the new folder.
 * @returns the entry, with exactly the binding's fields, when each has its
 *   type, and the size and the two addresses are there for a file and only
 *   for a file; otherwise `undefined`.
 */
export function parseMediaEntry(
  value: unknown
): MediaEntryResponse | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { id, name, kind, size, modified_at, src, public_url } =
    value as Record<string, unknown>
  if (
    typeof id !== "string" ||
    typeof name !== "string" ||
    !isMediaKind(kind) ||
    !isInstant(modified_at)
  ) {
    return undefined
  }
  if (kind === "folder") {
    return size === null && src === null && public_url === null
      ? { id, name, kind, size, modified_at, src, public_url }
      : undefined
  }
  return isCount(size) &&
    typeof src === "string" &&
    typeof public_url === "string"
    ? { id, name, kind, size, modified_at, src, public_url }
    : undefined
}

/**
 * Compares two entries: folders first, then by name.
 *
 * @param a - an entry.
 * @param b - another entry.
 * @returns a negative number when `a` comes first, as `Array.sort` takes it.
 */
export function compareEntries(
  a: MediaEntryResponse,
  b: MediaEntryResponse
): number {
  return (
    Number(b.kind === "folder") - Number(a.kind === "folder") ||
    BY_NAME.compare(a.name, b.name)
  )
}

/** The resources whose records name an entry, as the server sends them. */
const REFERENCE_RESOURCES: readonly MediaReferenceResource[] = [
  "diaktoll_issues",
  "banners",
  "posts",
  "pages",
  "menu_items",
  "notices",
  "events",
]

/**
 * Reads one record of the references.
 *
 * @param value - one row of the answer's `data`.
 * @returns the record, with exactly the binding's fields, when each has its
 *   type; otherwise `undefined`.
 */
export function parseMediaReference(
  value: unknown
): MediaReferenceResponse | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { resource, id, title, date, place, trashed, blocks } = value as Record<
    string,
    unknown
  >
  const known = REFERENCE_RESOURCES.find((name) => name === resource)
  return known !== undefined &&
    typeof id === "number" &&
    Number.isSafeInteger(id) &&
    typeof title === "string" &&
    (date === null || typeof date === "string") &&
    (place === null || typeof place === "number") &&
    typeof trashed === "boolean" &&
    typeof blocks === "boolean"
    ? { resource: known, id, title, date, place, trashed, blocks }
    : undefined
}

/**
 * Reads one item of the media trash.
 *
 * @param value - one row of the answer's `data`.
 * @returns the item, with exactly the binding's fields, when each has its
 *   type and a size comes with a file and only with a file; otherwise
 *   `undefined`.
 */
export function parseMediaTrashEntry(
  value: unknown
): MediaTrashEntryResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, path, name, kind, size } = value
  const deleted = parseDeletion(value.deleted)
  const bytes = size === null || isCount(size) ? size : undefined
  if (
    !isRecordId(id) ||
    typeof path !== "string" ||
    typeof name !== "string" ||
    !isMediaKind(kind) ||
    deleted === undefined ||
    bytes === undefined ||
    (kind === "folder") !== (bytes === null)
  ) {
    return undefined
  }
  return { id, path, name, kind, size: bytes, deleted }
}

/**
 * Reads what a delete did with one path.
 *
 * @param value - one item of the answer's `results`.
 * @param path - the path that the request named in its place.
 * @returns the result: a trash id or a refusal, never both; or `undefined`
 *   for another shape than the binding's, or another path.
 */
export function parseMediaDeleteResult(
  value: unknown,
  path: string
): MediaDeleteOutcome | undefined {
  if (!isRecord(value) || value.path !== path) {
    return undefined
  }
  const { id, refusal } = value
  if (refusal === null) {
    return isRecordId(id) ? { path, id, refusal: null } : undefined
  }
  const envelope = parseErrorEnvelope(refusal)
  return id === null && envelope !== undefined
    ? { path, id: null, refusal: envelope }
    : undefined
}

/**
 * Reads what names one of several paths.
 *
 * @param value - one item of the answer's `results`.
 * @param path - the path that the request named in its place.
 * @returns the result: the records or a refusal, never both; or `undefined`
 *   for another shape than the binding's, or another path.
 */
export function parseMediaReferencesResult(
  value: unknown,
  path: string
): MediaReferencesOutcome | undefined {
  if (!isRecord(value) || value.path !== path) {
    return undefined
  }
  const { references, refusal } = value
  if (refusal === null) {
    if (!Array.isArray(references)) {
      return undefined
    }
    const records = references.flatMap((row) => parseMediaReference(row) ?? [])
    return records.length === references.length
      ? { path, references: records, refusal: null }
      : undefined
  }
  const envelope = parseErrorEnvelope(refusal)
  return references === null && envelope !== undefined
    ? { path, references: null, refusal: envelope }
    : undefined
}

/**
 * Sends the paths of several entries and reads the answer's result for each.
 *
 * @param context - the provider's context.
 * @param target - the route below the admin API.
 * @param paths - the entries' paths, all that the request names: the server
 *   refuses another member.
 * @param parseResult - reads the result of one path, `undefined` for another
 *   shape than the binding's.
 * @param signal - ends the request, when a query sends it.
 * @returns one outcome per path, in their order.
 * @throws {UnreadableAnswerError} when a path has no readable result.
 * Rejects as {@link requestJson} does for a refusal of the whole request.
 */
async function resultsOfPaths<Outcome>(
  context: DataProviderContext,
  target: string,
  paths: readonly string[],
  parseResult: (value: unknown, path: string) => Outcome | undefined,
  signal?: AbortSignal
): Promise<{ data: Outcome[] }> {
  const { status, body } = await requestJson(context, target, signal, { paths })
  const results: unknown = isRecord(body) ? body.results : undefined
  const data = Array.isArray(results)
    ? paths.flatMap((path, index) => parseResult(results[index], path) ?? [])
    : []
  if (data.length !== paths.length) {
    throw new UnreadableAnswerError(`${context.apiBaseUrl}${target}`, status)
  }
  return { data }
}

/**
 * Sends a rename or a move and reads the entry it answers.
 *
 * @param context - the provider's context.
 * @param target - the route below the admin API.
 * @param payload - the request body.
 * @returns the entry under its new path.
 * @throws {UnreadableAnswerError} when the answer is no entry.
 * Rejects as {@link requestJson} does for a refusal.
 */
async function relocate(
  context: DataProviderContext,
  target: string,
  payload: MediaRenameRequest | MediaMoveRequest
): Promise<{ data: MediaEntryResponse }> {
  // ra-core passes a write no signal, and the dialog waits for the answer.
  const { status, body } = await requestJson(
    context,
    target,
    undefined,
    payload
  )
  const entry = parseMediaEntry(body)
  if (entry === undefined) {
    throw new UnreadableAnswerError(`${context.apiBaseUrl}${target}`, status)
  }
  return { data: entry }
}
/**
 * The request of a `create`.
 *
 * @param data - the `create`'s `data`.
 * @returns the path below the admin API, with any query, and the payload.
 */
function createRequest(data: MediaFolderRequest | MediaUpload): {
  target: string
  payload: MediaFolderRequest | FormData
} {
  if (!("file" in data)) {
    const { parent, name } = data
    return { target: MEDIA_FOLDERS_PATH, payload: { parent, name } }
  }
  const { file, folder, conflict } = data
  const query = new URLSearchParams({ path: folder })
  if (conflict !== undefined) {
    query.set("conflict", conflict)
  }
  const payload = new FormData()
  payload.set("file", file)
  return { target: `${MEDIA_FILES_PATH}?${query}`, payload }
}

/**
 * Builds the media library's handlers.
 *
 * @returns `getList`, `create`, the methods of `MEDIA_METHODS`, and the trash
 *   steps of an item, `restore`, `purge` and `restoreMany`, for `media`.
 */
export function createMediaHandlers(): ResourceHandlers {
  // ra-core's `delete` and the bulk `trashMany` take a record's id, the path,
  // and answer it: `deleteMedia` stands for both. The steps of an item take
  // its trash id, as `createTrashHandlers` sends them, but a restore answers
  // an entry, whose id is a path.
  return {
    async restore({ id }, context) {
      const target = `${recordPath(MEDIA_PATH, id)}/restore`
      const response = await sendTrashStep(context, "POST", target)
      const entry = parseMediaEntry(await readJson(response))
      if (entry === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          response.status
        )
      }
      return { data: entry }
    },

    async purge({ id }, context) {
      await sendTrashStep(
        context,
        "POST",
        `${recordPath(MEDIA_PATH, id)}/purge`
      )
      return { data: { id } }
    },

    restoreMany: ({ records }, context) =>
      takeBulkStep(context, `${MEDIA_PATH}/restore`, records, {
        ids: records.map(({ id }) => id),
      }),

    deleteMedia: ({ paths }, context) =>
      resultsOfPaths(context, MEDIA_DELETE_PATH, paths, parseMediaDeleteResult),

    async getList(params, context) {
      const { path, trash } = params.filter as {
        path?: string
        trash?: boolean
      }
      if (trash === true) {
        // The server sends the whole trash in its order and takes no query.
        return getPage(
          { path: MEDIA_TRASH_PATH, parseRow: parseMediaTrashEntry },
          context,
          new URLSearchParams(),
          params.signal
        )
      }
      const { data, total } = await getPage(
        { path: MEDIA_PATH, parseRow: parseMediaEntry },
        context,
        new URLSearchParams(path === undefined ? {} : { path }),
        params.signal
      )
      return { data: data.sort(compareEntries), total }
    },

    async create(params, context) {
      const { target, payload } = createRequest(
        params.data as MediaFolderRequest | MediaUpload
      )
      // The upload dialog's „Megszakítás”; ra-core passes a create no signal.
      const { signal } = (params.meta ?? {}) as { signal?: AbortSignal }
      const { status, body } = await requestJson(
        context,
        target,
        signal,
        payload
      )
      const entry = parseMediaEntry(body)
      if (entry === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data: entry }
    },

    async getMediaReferences({ path, signal }, context) {
      const { data } = await getPage(
        { path: MEDIA_REFERENCES_PATH, parseRow: parseMediaReference },
        context,
        new URLSearchParams({ path }),
        signal
      )
      return { data }
    },

    getManyMediaReferences: ({ paths, signal }, context) =>
      resultsOfPaths(
        context,
        MEDIA_REFERENCES_PATH,
        paths,
        parseMediaReferencesResult,
        signal
      ),

    renameMedia({ data }, context) {
      const { path, name } = data
      return relocate(context, MEDIA_RENAME_PATH, { path, name })
    },

    moveMedia({ data }, context) {
      const { path, folder } = data
      return relocate(context, MEDIA_MOVE_PATH, { path, folder })
    },
  }
}
