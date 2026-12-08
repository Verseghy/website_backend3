/**
 * The data-provider handlers of the media library, „Médiatár” (ADR 0015 §5;
 * parity FILE-01).
 *
 * A „record” is a folder or a file of `uploads/`, and its id is its path, such
 * as `uploads/posts`. `getList` reads one folder, the one its `path` filter
 * names, whole: the server does not page or sort a folder, and refuses any
 * other query parameter. The rows come back folders first, each group by name
 * in the Hungarian order of the server's lists (ADR 0021 §5).
 * `create` makes a folder from a `MediaFolderRequest`.
 */
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaFolderRequest } from "@/bindings/MediaFolderRequest"
import type { MediaKind } from "@/bindings/MediaKind"
import type { ResourceHandlers } from "@/data-provider/data-provider"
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

/** The library's top folder. */
export const UPLOADS = "uploads"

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
 *   type, and the size and the public URL are there for a file and only for
 *   a file; otherwise `undefined`.
 */
export function parseMediaEntry(
  value: unknown
): MediaEntryResponse | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { id, name, kind, size, modified_at, public_url } = value as Record<
    string,
    unknown
  >
  if (
    typeof id !== "string" ||
    typeof name !== "string" ||
    !isMediaKind(kind) ||
    !isInstant(modified_at)
  ) {
    return undefined
  }
  if (kind === "folder") {
    return size === null && public_url === null
      ? { id, name, kind, size, modified_at, public_url }
      : undefined
  }
  return isCount(size) && typeof public_url === "string"
    ? { id, name, kind, size, modified_at, public_url }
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

/**
 * Builds the media library's handlers.
 *
 * @returns `getList` and `create` for `media`.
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
      const { parent, name } = params.data as MediaFolderRequest
      const { status, body } = await requestJson(
        context,
        MEDIA_FOLDERS_PATH,
        undefined,
        { parent, name } satisfies MediaFolderRequest
      )
      const folder = parseMediaEntry(body)
      if (folder === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${MEDIA_FOLDERS_PATH}`,
          status
        )
      }
      return { data: folder }
    },
  }
}
