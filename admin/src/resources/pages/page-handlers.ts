/**
 * The data-provider handlers of the information pages, „oldalak” (parity
 * PAGE-01): the generic list reads of `src/data-provider/list-handlers.ts`
 * over `/api/admin/pages`, with the reader of one page.
 *
 * The server answers a page as the `PageResponse` binding, without its body.
 * Both routes ask for `edit pages`, or `edit menu` for the menu form's page
 * picker (ADR 0007 §4). The writes come with their own slices.
 */
import type { PageResponse } from "@/bindings/PageResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { isInstant } from "@/i18n/dates"

/** The ra-core resource name of the pages, as the access map names it. */
export const PAGES_RESOURCE = "pages"

/** The pages' path below the admin API. */
export const PAGES_PATH = "/pages"

/**
 * Reads one page of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the page, with exactly the binding's fields, when each has its
 *   type and `updated_at` is an instant; otherwise `undefined`.
 */
export function parsePage(value: unknown): PageResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const { id, title, slug, published, updated_at } = value as Record<
    string,
    unknown
  >
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    typeof slug !== "string" ||
    typeof published !== "boolean" ||
    !isInstant(updated_at)
  ) {
    return undefined
  }
  return { id, title, slug, published, updated_at }
}

/**
 * Builds the pages' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne` and `getMany` for `pages`.
 */
export function createPageHandlers(): ResourceHandlers {
  return createListHandlers({ path: PAGES_PATH, parseRow: parsePage })
}
