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
 * `getMediaReferences` reads the posts and pages whose body names one
 * (`src/data-provider/media-methods.ts`).
 */
import type { MediaConflict } from "@/bindings/MediaConflict"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaFolderRequest } from "@/bindings/MediaFolderRequest"
import type { MediaKind } from "@/bindings/MediaKind"
import type { MediaReferenceResource } from "@/bindings/MediaReferenceResource"
import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { MediaMoveRequest } from "@/bindings/MediaMoveRequest"
import type { MediaRenameRequest } from "@/bindings/MediaRenameRequest"
import type {
  DataProviderContext,
  ResourceHandlers,
} from "@/data-provider/data-provider"
import {
  UnreadableAnswerError,
  getPage,
  isCount,
  requestJson,
} from "@/data-provider/list-handlers"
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

/** The references' path below the admin API. */
export const MEDIA_REFERENCES_PATH = "/media/references"

/** The rename's path below the admin API. */
export const MEDIA_RENAME_PATH = "/media/rename"

/** The move's path below the admin API. */
export const MEDIA_MOVE_PATH = "/media/move"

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
  "posts",
  "pages",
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
  const { resource, id, title, trashed } = value as Record<string, unknown>
  const known = REFERENCE_RESOURCES.find((name) => name === resource)
  return known !== undefined &&
    typeof id === "number" &&
    Number.isSafeInteger(id) &&
    typeof title === "string" &&
    typeof trashed === "boolean"
    ? { resource: known, id, title, trashed }
    : undefined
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
 * @returns `getList`, `create` and the methods of `MEDIA_METHODS` for
 *   `media`.
 */
export function createMediaHandlers(): ResourceHandlers {
  return {
    async getList(params, context) {
      const { path } = params.filter as { path?: string }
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
