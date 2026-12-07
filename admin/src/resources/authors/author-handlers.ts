/**
 * The data-provider handlers of the authors, „szerzők” (parity AUT-01): the
 * generic list reads of `src/data-provider/list-handlers.ts` over
 * `/api/admin/authors`, with the reader of one author.
 *
 * The server answers an author as the `AuthorResponse` binding; the list and
 * the record routes let in `edit authors`, and `edit posts` for the post
 * form's author picker (ADR 0007 §4). The writes come with their own slices.
 */
import type { AuthorResponse } from "@/bindings/AuthorResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"

/** The ra-core resource name of the authors, as the access map names it. */
export const AUTHORS_RESOURCE = "authors"

/** The authors' path below the admin API. */
export const AUTHORS_PATH = "/authors"

/**
 * What every author image's address starts with: the server sends it
 * root-relative, so the admin loads it from its own host (ADR 0015 §3).
 */
const AUTHOR_IMAGES = "/storage/authors_images/"

/**
 * Reads one author of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the author, with exactly the binding's four fields, when `id` is
 *   a record id, `name` a string, `description` a string or `null`, and
 *   `image` an address below `/storage/authors_images/` or `null`;
 *   otherwise `undefined`.
 */
export function parseAuthor(value: unknown): AuthorResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, description, image } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    (description !== null && typeof description !== "string") ||
    (image !== null &&
      (typeof image !== "string" || !image.startsWith(AUTHOR_IMAGES)))
  ) {
    return undefined
  }
  return { id, name, description, image }
}

/**
 * Builds the authors' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne` and `getMany` for `authors`.
 */
export function createAuthorHandlers(): ResourceHandlers {
  return createListHandlers({ path: AUTHORS_PATH, parseRow: parseAuthor })
}
