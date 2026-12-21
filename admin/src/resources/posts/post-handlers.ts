/**
 * The data-provider handlers of the posts, „bejegyzések” (parity POS-L01 to
 * POS-L03, POS-F01): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/posts`, with the
 * reader of one post and the writer of its request, the date that the form
 * fills in, the history of `src/data-provider/history-handlers.ts`, and the
 * post's address outside the admin with a draft's new preview link (POS-H06,
 * POS-H07), which no list or record answer holds: whoever has a draft's
 * preview link reads the draft without signing in, and the post's body as
 * the body editor loads it (POS-C02, editor.md §8.2), which no record answer
 * holds either. The trash is
 * `src/data-provider/trash-handlers.ts`'s (POS-H01, POS-H10).
 *
 * The server answers a post as the `PostResponse` binding, without its body.
 * A create sends the `PostRequest` binding and the index image in one request,
 * because no post may be without its image (POS-H13), and then uploads the
 * images of the gallery. An update uploads the newly chosen images and then
 * sends the `PostEditRequest`, with the body only when the body editor
 * changed it, so a save of the other fields leaves the stored body byte for
 * byte. A create sends no body: the server's create takes none, so a new
 * post gets its body at its first edit. The answer of an update whose body
 * the sanitiser changed names the body as stored (`normalized`, the drift
 * canary, ADR 0013 §5), and the update notes what each stored save left as
 * the post's body (`./saved-bodies.ts`), so that the post form shows the
 * saved version without reading its body back. Every route asks for `edit
 * posts` (ADR 0007 §4), and a save that publishes or features a post, or
 * changes a published one, for `publish posts` too (ADR 0018 §1.2), as the
 * delete and the restore of a published one do. A restore is refused while
 * the post's author is in the trash (`post.restore_author_trashed`, ADR 0011
 * §3). The permanent delete needs the `admin` role.
 */
import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { ContentResponse } from "@/bindings/ContentResponse"
import type { PostDefaultsResponse } from "@/bindings/PostDefaultsResponse"
import type { PostEditRequest } from "@/bindings/PostEditRequest"
import type { PostLinkResponse } from "@/bindings/PostLinkResponse"
import type { PostRequest } from "@/bindings/PostRequest"
import type { PostResponse } from "@/bindings/PostResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  isRecord,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import {
  createWriteHandlers,
  updateBasis,
} from "@/data-provider/write-handlers"
import { parseDay } from "@/i18n/dates"
import { isWebAddress } from "@/resources/web-address"

import { noteSavedBody, savedBodyOf } from "./saved-bodies"

/** The ra-core resource name of the posts, as the access map names it. */
export const POSTS_RESOURCE = "posts"

/** The posts' path below the admin API. */
export const POSTS_PATH = "/posts"

/**
 * The filter by a post's state (`domain::posts::LIST`): `false` lists the
 * drafts.
 */
export const PUBLISHED_FILTER = "published"

/**
 * What the address of every image starts with: the server sends it
 * root-relative, so the admin loads it from its own host (ADR 0015 §3).
 */
const POST_IMAGES = "/storage/posts_images/"

/**
 * Whether `value` is a string or `null`.
 *
 * @param value - a member of a JSON answer.
 * @returns `true` for either.
 */
function isTextOrNull(value: unknown): value is string | null {
  return value === null || typeof value === "string"
}

/**
 * Whether `value` is a list of record ids.
 *
 * @param value - a member of a JSON answer.
 * @returns `true` for an array of ids, an empty one too.
 */
function isIdList(value: unknown): value is number[] {
  return Array.isArray(value) && value.every(isRecordId)
}

/**
 * Whether `value` is the address of a post's file.
 *
 * @param value - a member of a JSON answer, or an item of one.
 * @returns `true` for an address below `/storage/posts_images/`.
 */
function isPostFile(value: unknown): value is string {
  return typeof value === "string" && value.startsWith(POST_IMAGES)
}

/**
 * Reads one post of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the post, with exactly the binding's fields, when each has its
 *   type, `index_image` is an address below `/storage/posts_images/` or
 *   `null`, every item of `images` is such an address, `version` is a
 *   version (`isVersion`), and `deleted`, which only the list of the trash
 *   sends, a deletion if it is there; otherwise `undefined`.
 */
export function parsePost(value: unknown): PostResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    title,
    description,
    color,
    index_image,
    images,
    label_ids,
    author_id,
    author_name,
    featured,
    date,
    published,
    version,
    deleted,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    !isTextOrNull(description) ||
    typeof color !== "string" ||
    (index_image !== null && !isPostFile(index_image)) ||
    !Array.isArray(images) ||
    !images.every(isPostFile) ||
    !isIdList(label_ids) ||
    (author_id !== null && !isRecordId(author_id)) ||
    !isTextOrNull(author_name) ||
    typeof featured !== "boolean" ||
    !isTextOrNull(date) ||
    typeof published !== "boolean" ||
    !isVersion(version)
  ) {
    return undefined
  }
  const post = {
    id,
    title,
    description,
    color,
    index_image,
    images,
    label_ids,
    author_id,
    author_name,
    featured,
    date,
    published,
    version,
  }
  if (deleted === undefined) {
    return post
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...post, deleted: deletion }
}

/**
 * A post as the answer of one of its saves reads: the post, and the body as
 * the server stored it, which the drift canary names when the stored body
 * differs from the sent one (ADR 0013 §5, editor.md §7.7).
 */
export interface SavedPost extends PostResponse {
  /**
   * The `content` of the answer's `normalized`, the body as stored; `null`
   * for a `normalized` whose `content` is no text, whose stored body the
   * page then does not know; missing when the answer carries no
   * `normalized`. The posts' update handler takes it off before ra-core gets
   * the post, so that no cache and no form holds it. A create's answer never
   * has it: the create takes no body (`PostRequest`).
   */
  readonly storedContent?: string | null
}

/**
 * Reads the answer of a post's create, update or image upload: the post, as
 * {@link parsePost} reads it, and the stored body of the drift canary. Only
 * an update that sent a body that the sanitiser changed answers one; the
 * canary's counts are left for the canary's notice (editor.md §7.7), which
 * comes with a later unit.
 *
 * @param value - the body of the answer.
 * @returns the post, with `storedContent` when the answer carries
 *   `normalized`; `undefined` when the post cannot be read. A `normalized`
 *   that cannot be read does not make the answer unreadable: the server
 *   stored the save, whose version the next save must be based on.
 */
export function parseSavedPost(value: unknown): SavedPost | undefined {
  const post = parsePost(value)
  if (post === undefined || !isRecord(value)) {
    return post
  }
  const { normalized } = value
  if (normalized === undefined) {
    return post
  }
  const content: unknown = isRecord(normalized) ? normalized.content : undefined
  return {
    ...post,
    storedContent: typeof content === "string" ? content : null,
  }
}

/**
 * Reads what the post form fills in.
 *
 * @param value - the body of the defaults route.
 * @returns the binding's one field when it is a day as the API writes it;
 *   otherwise `undefined`.
 */
export function parsePostDefaults(
  value: unknown
): PostDefaultsResponse | undefined {
  const date: unknown = isRecord(value) ? value.date : undefined
  return typeof date === "string" && parseDay(date) === date
    ? { date }
    : undefined
}

/**
 * The request that creates a post, from the post form's values, without the
 * index image, which is a file of its own.
 *
 * @param data - ra-core's form values: the eight properties and, on an edit,
 *   the rest of the record, which the server would refuse (SHR-10).
 * @returns the DTO's eight members and nothing else, the texts as typed: the
 *   server trims and checks them. An emptied title or colour (`null`) is sent
 *   as `""`, and an emptied date as `null`, which the server refuses at that
 *   field; an emptied description as `null` too, which stores none. The labels,
 *   the author and the two flags are sent as the form holds them, `[]` and
 *   `null` for no labels and author: the server refuses a value that is missing
 *   or of another type (`invalid_body`), where a default in its place would
 *   take them off the post or unpublish it.
 */
export function postRequest(
  data: Readonly<Record<string, unknown>>
): PostRequest {
  const { title, description, date, label_ids, author_id, color } = data
  const { featured, published } = data
  return {
    title: typeof title === "string" ? title : "",
    description: typeof description === "string" ? description : null,
    date: typeof date === "string" && date !== "" ? date : null,
    label_ids: label_ids as PostRequest["label_ids"],
    author_id: author_id as PostRequest["author_id"],
    color: typeof color === "string" ? color : "",
    featured: featured as PostRequest["featured"],
    published: published as PostRequest["published"],
  }
}

/**
 * The request that updates a post, from the post form's values.
 *
 * @param data - ra-core's form values. Newly chosen images are uploaded first,
 *   so `index_image` and `images` have their addresses by now.
 * @returns the members of {@link postRequest}; the address of the index image
 *   to keep or to bring back, `null` for a form without one, which the server
 *   refuses at that field; the gallery as the form holds it, because a
 *   default in its place would empty it; and `content`, the body as the body
 *   editor stores it, only when the form holds a string there. The editor
 *   sets one only when the body changed, or when a revision was loaded
 *   (editor.md §12.4); without the member the server keeps the stored body
 *   byte for byte (`PostEditRequest`).
 */
export function postEditRequest(
  data: Readonly<Record<string, unknown>>
): PostEditRequest {
  const { index_image, images, content } = data
  const request: PostEditRequest = {
    ...postRequest(data),
    index_image: typeof index_image === "string" ? index_image : null,
    images: images as PostEditRequest["images"],
  }
  return typeof content === "string" ? { ...request, content } : request
}

/** The reasons of a refused body that the server sends (`ContentRefusal`). */
const CONTENT_REFUSALS: ReadonlySet<string> = new Set([
  "content_too_large",
  "content_too_deep",
  "content_not_normalisable",
  "invariant_violated",
] satisfies ContentRefusal[])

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
  if (Object.keys(rest).length > 0 || !isTextOrNull(content)) {
    return undefined
  }
  if (refusal === undefined) {
    return { content }
  }
  return typeof refusal === "string" &&
    CONTENT_REFUSALS.has(refusal) &&
    content === ""
    ? { content, refusal: refusal as ContentRefusal }
    : undefined
}

/**
 * Reads a post's address outside the admin.
 *
 * @param value - the body of the link route, or of a new preview token.
 * @returns the binding's two fields when `kind` is `preview` with a web
 *   address or `null` (a draft without an author has no link yet), or
 *   `public` with a web address; otherwise `undefined`.
 */
export function parsePostLink(value: unknown): PostLinkResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { kind, url } = value
  if (kind === "preview" && (url === null || isWebAddress(url))) {
    return { kind, url }
  }
  return kind === "public" && isWebAddress(url) ? { kind, url } : undefined
}

/**
 * Builds the posts' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 * The `update` is the generic one's, which also notes what the stored save
 * left as the post's body (`noteSavedBody` of `./saved-bodies.ts`) and
 * answers the post without the canary's stored body.
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, `delete`,
 *   `restore`, `purge`, `trashMany`, `restoreMany`, `getDefaults`, the history
 *   methods, `getPostLink`, `regeneratePreviewToken` and `getContent` for
 *   `posts`.
 */
export function createPostHandlers(): ResourceHandlers {
  const resource = { path: POSTS_PATH, parseRow: parsePost }
  const writes = createWriteHandlers({
    ...resource,
    parseRow: parseSavedPost,
    toRequest: postRequest,
    toUpdateRequest: postEditRequest,
    imageField: "index_image",
    createsWithImage: true,
    galleryField: "images",
  })
  return {
    ...createListHandlers(resource),
    ...writes,
    async update(params, context) {
      const { data } = await writes.update(params, context)
      // The write handlers read every answer with `parseSavedPost`.
      const { storedContent, ...post } = data as SavedPost
      // Before ra-core hears of the save: the form shows the saved version
      // once ra-core has cached it, and then takes the note
      // (`./saved-bodies.ts`).
      const basis = updateBasis(params.data)
      noteSavedBody(
        post.id,
        post.version,
        savedBodyOf({
          sent: postEditRequest(params.data).content,
          normalized: storedContent,
          basis: basis.version,
          overwrite: basis.overwrite,
        })
      )
      return { data: post }
    },
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(POSTS_PATH),
    async getDefaults({ signal }, context) {
      const target = `${POSTS_PATH}/defaults`
      const { status, body } = await requestJson(context, target, signal)
      const data = parsePostDefaults(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async getPostLink({ id, signal }, context) {
      const target = `${recordPath(POSTS_PATH, id)}/link`
      const { status, body } = await requestJson(context, target, signal)
      const data = parsePostLink(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async regeneratePreviewToken({ id }, context) {
      const target = `${recordPath(POSTS_PATH, id)}/preview-token`
      // The route reads no body; the empty one makes it a POST.
      const { status, body } = await requestJson(context, target, undefined, {})
      const data = parsePostLink(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async getContent({ id, signal }, context) {
      const target = `${recordPath(POSTS_PATH, id)}/content`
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
  }
}
