/**
 * The handlers that every resource with a rich-text body shares, so far the
 * posts and the pages (parity POS-C02, PAGE-02, EDIT-01; editor.md §4.5,
 * §7.7, §8.2): `getContent`, the record's body as the body editor loads it
 * (`GET <path>/<id>/content`, `serve_content`), `uploadEditorImage`, an image
 * for that body (`POST <path>/<id>/editor-images`, §10.1), and the `update`
 * around the resource's own, which notes what each stored save left as the
 * record's body (`./saved-bodies.ts`), reports what the server changed in it
 * (`./body-changes.ts`) and answers the record without either. A slice
 * registers them with one call of
 * {@link createContentHandlers}, after `createWriteHandlers`, whose answers
 * it reads with {@link withStoredContent}.
 *
 * Why it exists: the record's own answer carries no body, so the list and
 * the record keep one shape, and a save of the other fields sends none
 * (`PostEditRequest`, `PageEditRequest`). The body comes from its own route,
 * and the answer of a save whose body the sanitiser changed names the body
 * as stored (`normalized`, the drift canary, ADR 0013 §5), which only the
 * note of the save may keep, and counts what was changed, which only the
 * notice of the save shows: no cache and no form holds them.
 */
import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { ContentResponse } from "@/bindings/ContentResponse"
import type { EditorImageResponse } from "@/bindings/EditorImageResponse"

import {
  parseBodyChanges,
  reportBodyChanges,
  type BodyChange,
} from "./body-changes"
import type { ResourceHandlers } from "./data-provider"
import {
  UnreadableAnswerError,
  isCount,
  isRecord,
  recordPath,
  requestJson,
} from "./list-handlers"
import { noteSavedBody, savedBodyOf } from "./saved-bodies"
import { updateBasis, type VersionedRow } from "./write-handlers"

/** The reasons of a refused body that the server sends (`ContentRefusal`). */
const CONTENT_REFUSALS: ReadonlySet<string> = new Set([
  "content_too_large",
  "content_too_deep",
  "content_not_normalisable",
  "invariant_violated",
] satisfies ContentRefusal[])

/**
 * Whether a member of an answer names why the server refused a stored body:
 * the `refusal` of the body read and of a revision's rich-text field
 * (research: DECISIONS R69 (D325), R70 (D327)).
 *
 * @param value - the member.
 * @returns whether it is one of the four reasons.
 */
export function isContentRefusal(value: unknown): value is ContentRefusal {
  return typeof value === "string" && CONTENT_REFUSALS.has(value)
}

/**
 * Reads a record's body as the body editor loads it.
 *
 * @param value - the body of the content route.
 * @returns the binding's members when `content` is a string or `null` and
 *   `refusal`, if it is there, is one of the four reasons beside an empty
 *   body, as the server sends it; otherwise `undefined`, also for an object
 *   with another member.
 */
export function parseContent(value: unknown): ContentResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { content, refusal, ...rest } = value
  if (
    Object.keys(rest).length > 0 ||
    (content !== null && typeof content !== "string")
  ) {
    return undefined
  }
  if (refusal === undefined) {
    return { content }
  }
  return isContentRefusal(refusal) && content === ""
    ? { content, refusal }
    : undefined
}

/**
 * Reads the answer of an image upload.
 *
 * @param value - the body of the upload route.
 * @returns the address and the size, or `undefined` when a member is missing
 *   or has another type. Whether a body may name the address is the editor's
 *   check (`src/rich-text/extensions/pending-images.ts`).
 */
export function parseEditorImage(
  value: unknown
): EditorImageResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { src, width, height } = value
  return typeof src === "string" && isCount(width) && isCount(height)
    ? { src, width, height }
    : undefined
}

/**
 * What the answer of a record's save adds to the record: the body as the
 * server stored it, which the drift canary names when the stored body
 * differs from the sent one, and what was changed (ADR 0013 §5, editor.md
 * §7.7). The update of {@link createContentHandlers} takes both off before
 * ra-core gets the record. A create's answer never has them: a create takes
 * no body.
 */
export interface SavedContent {
  /**
   * The `content` of the answer's `normalized`, the body as stored; `null`
   * for a `normalized` whose `content` is no text, whose stored body the
   * page then does not know; missing when the answer carries no
   * `normalized`.
   */
  readonly storedContent?: string | null
  /**
   * What the answer's `normalized` counts (`parseBodyChanges`); missing
   * when it counts nothing, as for a rewrite that no rule of the server
   * recorded, whose `storedContent` alone says that the body was changed.
   */
  readonly bodyChanges?: readonly BodyChange[]
}

/**
 * Reads the answer of a record's save with the resource's row reader and
 * the stored body and the counts of the drift canary. Only an update that
 * sent a body that the sanitiser changed answers one.
 *
 * @param parseRow - the resource's reader of one record, which reads the
 *   record's own members and ignores `normalized`.
 * @returns a reader that gives the record, with {@link SavedContent} when the
 *   answer carries `normalized`, or `undefined` when the record cannot be
 *   read. A `normalized` that cannot be read does not make the answer
 *   unreadable: the server stored the save, whose version the next save must
 *   be based on.
 */
export function withStoredContent<Row extends object>(
  parseRow: (value: unknown) => Row | undefined
): (value: unknown) => (Row & SavedContent) | undefined {
  return (value) => {
    const row = parseRow(value)
    if (row === undefined || !isRecord(value)) {
      return row
    }
    const { normalized } = value
    if (normalized === undefined) {
      return row
    }
    const content: unknown = isRecord(normalized)
      ? normalized.content
      : undefined
    const bodyChanges = parseBodyChanges(normalized)
    return {
      ...row,
      storedContent: typeof content === "string" ? content : null,
      ...(bodyChanges.length > 0 && { bodyChanges }),
    }
  }
}

/** Options of {@link createContentHandlers}. */
export interface ContentHandlersOptions {
  /**
   * The ra-core resource name, such as `posts`, under which a note of a
   * saved body is kept: a post and a page may have the same id.
   */
  readonly resource: string
  /** The resource's path below the admin API, for example `/posts`. */
  readonly path: string
  /**
   * The resource's own `update`, from `createWriteHandlers`, whose answers
   * are read with {@link withStoredContent}.
   */
  readonly update: NonNullable<ResourceHandlers["update"]>
  /**
   * The body that an update sends for the form's values: the
   * `content` of the resource's update request, `undefined` for none.
   */
  readonly sentBody: (
    data: Readonly<Record<string, unknown>>
  ) => string | undefined
}

/**
 * Builds the body handlers of one resource.
 *
 * @param options - see {@link ContentHandlersOptions}.
 * @returns `getContent`, which reads `<path>/<id>/content` with the caller's
 *   signal, and `uploadEditorImage`, which posts the file to
 *   `<path>/<id>/editor-images` as the form's part `file`; both reject an
 *   answer that {@link parseContent} or {@link parseEditorImage} cannot read
 *   with `UnreadableAnswerError`. And `update`, which calls the resource's own,
 *   notes what the stored save left as the record's body (`noteSavedBody`)
 *   before ra-core hears of the save, reports what the server changed in it
 *   (`reportBodyChanges`), and answers the record without
 *   {@link SavedContent}. A refused save rejects as the resource's own does,
 *   leaves the note of the page's last stored save as it was, and reports
 *   nothing.
 */
export function createContentHandlers(
  options: ContentHandlersOptions
): Required<
  Pick<ResourceHandlers, "getContent" | "uploadEditorImage" | "update">
> {
  const { resource, path, update, sentBody } = options
  return {
    async update(params, context) {
      const { data } = await update(params, context)
      // The resource's update reads every answer with `withStoredContent`.
      const {
        storedContent,
        bodyChanges = [],
        ...row
      } = data as VersionedRow & SavedContent
      // Before ra-core hears of the save: the form shows the saved version
      // once ra-core has cached it, and then takes the note
      // (`./saved-bodies.ts`).
      const basis = updateBasis(params.data)
      noteSavedBody(
        resource,
        row.id,
        row.version,
        savedBodyOf({
          sent: sentBody(params.data),
          normalized: storedContent,
          basis: basis.version,
          overwrite: basis.overwrite,
        })
      )
      if (storedContent !== undefined) {
        reportBodyChanges({ resource, record: row, changes: bodyChanges })
      }
      return { data: row }
    },
    async getContent({ id, signal }, context) {
      const target = `${recordPath(path, id)}/content`
      const { status, body } = await requestJson(context, target, signal)
      const data = parseContent(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async uploadEditorImage({ id, file, signal }, context) {
      const target = `${recordPath(path, id)}/editor-images`
      const payload = new FormData()
      payload.set("file", file)
      const { status, body } = await requestJson(
        context,
        target,
        signal,
        payload
      )
      const data = parseEditorImage(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
  }
}
