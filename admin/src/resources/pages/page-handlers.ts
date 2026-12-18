/**
 * The data-provider handlers of the information pages, „oldalak” (parity
 * PAGE-01, PAGE-02): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/pages`, with the
 * reader of one page and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts`, the history of
 * `src/data-provider/history-handlers.ts`, and the live menu items that link
 * a page and those under them (`getPageMenuItems`), which the page form's
 * warning names before the page is hidden (ADR 0018 §2.5, §3.5).
 *
 * The server answers a page as the `PageResponse` binding, without its body,
 * with its address on the public site, which only the server builds
 * (`domain::public_urls`), and with whether a live menu item links it, the
 * list's „Menüpont”. The list and the record routes let in `edit pages`, and
 * `edit menu` for the menu form's page picker (ADR 0007 §4), which may not
 * list the trash. A save sends the `PageRequest` binding and needs `edit
 * pages`, as the delete, the restore, the history and the read of the menu
 * items do, and so does the copy of a page, `clone` (ADR 0018 §2.4), a create
 * that sends no values and answers the new page. The permanent delete needs
 * the `admin` role. The content comes with its own slice.
 */
import type { PageMenuItemsResponse } from "@/bindings/PageMenuItemsResponse"
import type { PageRequest } from "@/bindings/PageRequest"
import type { PageResponse } from "@/bindings/PageResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  isCount,
  isRecord,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"
import { isInstant } from "@/i18n/dates"
import { isWebAddress } from "@/resources/web-address"

/** The ra-core resource name of the pages, as the access map names it. */
export const PAGES_RESOURCE = "pages"

/** The pages' path below the admin API. */
export const PAGES_PATH = "/pages"

/**
 * Tells whether a value is text or `null`, as an optional text of the
 * binding is.
 *
 * @param value - the value of a member.
 * @returns whether it is a string or `null`.
 */
function isTextOrNull(value: unknown): value is string | null {
  return value === null || typeof value === "string"
}

/**
 * Reads one page of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the page, with exactly the binding's fields, when each has its
 *   type: `id` a record id, `title` and `slug` strings, `public_url` a web
 *   address (`isWebAddress`: never one that a link could run), the note and
 *   the SEO description a string or `null`, `published` a boolean,
 *   `version` a version (`isVersion`), `updated_at` an instant and
 *   `has_menu_item` a boolean, and `deleted`, which only the list of the
 *   trash sends, a deletion if it is there; otherwise `undefined`.
 */
export function parsePage(value: unknown): PageResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    title,
    slug,
    internal_note,
    seo_description,
    published,
    public_url,
    version,
    updated_at,
    has_menu_item,
    deleted,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof title !== "string" ||
    typeof slug !== "string" ||
    !isTextOrNull(internal_note) ||
    !isTextOrNull(seo_description) ||
    typeof published !== "boolean" ||
    !isWebAddress(public_url) ||
    !isVersion(version) ||
    !isInstant(updated_at) ||
    typeof has_menu_item !== "boolean"
  ) {
    return undefined
  }
  const page = {
    id,
    title,
    slug,
    internal_note,
    seo_description,
    published,
    public_url,
    version,
    updated_at,
    has_menu_item,
  }
  if (deleted === undefined) {
    return page
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...page, deleted: deletion }
}

/**
 * Tells whether a number of items and their names belong together.
 *
 * @param count - the number, as the server sent it.
 * @param items - the names, as the server sent them.
 * @returns `true` when `count` is a whole number, zero or more, that
 *   JavaScript holds exactly (`isCount`), and `items` the names as one text,
 *   empty exactly when the count is zero.
 */
function isNamedCount(count: unknown, items: unknown): count is number {
  return (
    isCount(count) &&
    typeof items === "string" &&
    (count === 0) === (items === "")
  )
}

/**
 * Reads the live menu items that leave the public menu with a hidden page:
 * those that link it, and those under them.
 *
 * @param value - the body of the menu items route.
 * @returns the binding's four fields when each number goes with its names
 *   (`isNamedCount`) and no item is under the linking ones while none links
 *   the page; otherwise `undefined`.
 */
export function parsePageMenuItems(
  value: unknown
): PageMenuItemsResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { count, items, under_count, under_items } = value
  return isNamedCount(count, items) &&
    typeof items === "string" &&
    isNamedCount(under_count, under_items) &&
    typeof under_items === "string" &&
    (count > 0 || under_count === 0)
    ? { count, items, under_count, under_items }
    : undefined
}

/**
 * Reads an optional text of the form's values.
 *
 * @param value - the input's value: ra-core makes an emptied input `null`.
 * @returns the text as typed, or `null` for none, which the server also
 *   takes for an empty text.
 */
function optionalText(value: unknown): string | null {
  return typeof value === "string" ? value : null
}

/**
 * The request that saves a page, from the page form's values.
 *
 * @param data - ra-core's form values: the five fields and, on an edit, the
 *   rest of the record.
 * @returns the DTO's five members and nothing else, as typed: the server
 *   trims and checks them. An emptied title is sent as `""`, which the
 *   server refuses at that field; an emptied slug as `null`, which has the
 *   server make one from the title on a create and refuses at that field on
 *   an edit (ADR 0018 §2.3); and `published` is `true` only when the switch
 *   is on.
 */
export function pageRequest(
  data: Readonly<Record<string, unknown>>
): PageRequest {
  const { title, slug, internal_note, seo_description, published } = data
  return {
    title: typeof title === "string" ? title : "",
    slug: optionalText(slug),
    internal_note: optionalText(internal_note),
    seo_description: optionalText(seo_description),
    published: published === true,
  }
}

/**
 * Builds the pages' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, `delete`,
 *   `restore`, `purge`, the trash steps of several pages, the history
 *   methods, `clone` and `getPageMenuItems` for `pages`.
 */
export function createPageHandlers(): ResourceHandlers {
  const resource = { path: PAGES_PATH, parseRow: parsePage }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: pageRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(PAGES_PATH),
    async clone({ id }, context) {
      const target = `${recordPath(PAGES_PATH, id)}/clone`
      // The route reads no body and states no version, because a copy is a
      // create (ADR 0064); the empty body makes it a POST.
      const { status, body } = await requestJson(context, target, undefined, {})
      const data = parsePage(body)
      if (data === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${target}`,
          status
        )
      }
      return { data }
    },
    async getPageMenuItems({ id, signal }, context) {
      const target = `${recordPath(PAGES_PATH, id)}/menu-items`
      const { status, body } = await requestJson(context, target, signal)
      const data = parsePageMenuItems(body)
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
