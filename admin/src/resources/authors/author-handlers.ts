/**
 * The data-provider handlers of the authors, „szerzők” (parity AUT-01 to
 * AUT-04): the generic list reads of `src/data-provider/list-handlers.ts` and
 * saves of `src/data-provider/write-handlers.ts` over `/api/admin/authors`,
 * with the reader of one author and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The server answers an author as the `AuthorResponse` binding; the list and
 * the record routes let in `edit authors`, and `edit posts` for the post
 * form's author picker (ADR 0007 §4), which may not list the trash. A create
 * sends the `AuthorRequest` binding, and then uploads a chosen image; an
 * update sends the `AuthorEditRequest` after the upload. They need `edit
 * authors`, as the delete, the restore and the history do. The permanent
 * delete needs the `admin` role.
 */
import type { AuthorEditRequest } from "@/bindings/AuthorEditRequest"
import type { AuthorRequest } from "@/bindings/AuthorRequest"
import type { AuthorResponse } from "@/bindings/AuthorResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"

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
 * @returns the author, with exactly the binding's fields, when `id` is a
 *   record id, `name` a string, `description` a string or `null`, `image` an
 *   address below `/storage/authors_images/` or `null`, `version` a version
 *   (`isVersion`), and `deleted`, which
 *   only the list of the trash sends, a deletion if it is there; otherwise
 *   `undefined`.
 */
export function parseAuthor(value: unknown): AuthorResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, name, description, image, version, deleted } = value as Record<
    string,
    unknown
  >
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isVersion(version) ||
    (description !== null && typeof description !== "string") ||
    (image !== null &&
      (typeof image !== "string" || !image.startsWith(AUTHOR_IMAGES)))
  ) {
    return undefined
  }
  const author = { id, name, description, image, version }
  if (deleted === undefined) {
    return author
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...author, deleted: deletion }
}

/**
 * The request that creates an author, from the author form's values.
 *
 * @param data - ra-core's form values.
 * @returns the DTO's two members and nothing else, as typed: the server
 *   trims and checks them. An emptied name (`null`) is sent as `""`, which
 *   the server refuses at that field, and an emptied description as `null`.
 */
export function authorRequest(
  data: Readonly<Record<string, unknown>>
): AuthorRequest {
  const { name, description } = data
  return {
    name: typeof name === "string" ? name : "",
    description: typeof description === "string" ? description : null,
  }
}

/**
 * The request that updates an author, from the author form's values.
 *
 * @param data - ra-core's form values: the fields and the rest of the record,
 *   whose `id` the server would refuse (SHR-10). A newly chosen image is
 *   uploaded first, so `image` is its address by now.
 * @returns the members of {@link authorRequest}, and the address of the image
 *   to keep or to bring back, or `null` to clear it.
 */
export function authorEditRequest(
  data: Readonly<Record<string, unknown>>
): AuthorEditRequest {
  const { image } = data
  return {
    ...authorRequest(data),
    image: typeof image === "string" ? image : null,
  }
}

/**
 * Builds the authors' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, `delete`,
 *   `restore`, `purge` and the history methods for `authors`.
 */
export function createAuthorHandlers(): ResourceHandlers {
  const resource = { path: AUTHORS_PATH, parseRow: parseAuthor }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({
      ...resource,
      toRequest: authorRequest,
      toUpdateRequest: authorEditRequest,
      imageField: "image",
    }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(AUTHORS_PATH),
  }
}
