/**
 * The data-provider handlers of the posts, „bejegyzések” (parity POS-L01 to
 * POS-L03): the generic list reads of `src/data-provider/list-handlers.ts`
 * over `/api/admin/posts`, with the reader of one post.
 *
 * The server answers a post as the `PostResponse` binding, without its body;
 * both routes ask for `edit posts` (ADR 0007 §4). The writes come with their
 * own slices.
 */
import type { PostResponse } from "@/bindings/PostResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"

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
 * What every index image's address starts with: the server sends it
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
 * Reads one post of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the post, with exactly the binding's fields, when each has its
 *   type and `index_image` is an address below `/storage/posts_images/` or
 *   `null`; otherwise `undefined`.
 */
export function parsePost(value: unknown): PostResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    title,
    color,
    index_image,
    author_name,
    featured,
    date,
    published,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    typeof color !== "string" ||
    !isTextOrNull(index_image) ||
    (index_image !== null && !index_image.startsWith(POST_IMAGES)) ||
    !isTextOrNull(author_name) ||
    typeof featured !== "boolean" ||
    !isTextOrNull(date) ||
    typeof published !== "boolean"
  ) {
    return undefined
  }
  return {
    id,
    title,
    color,
    index_image,
    author_name,
    featured,
    date,
    published,
  }
}

/**
 * Builds the posts' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne` and `getMany` for `posts`.
 */
export function createPostHandlers(): ResourceHandlers {
  return createListHandlers({ path: POSTS_PATH, parseRow: parsePost })
}
