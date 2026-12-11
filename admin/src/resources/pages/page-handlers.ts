/**
 * The data-provider handlers of the information pages, „oldalak” (parity
 * PAGE-01, PAGE-02): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/pages`, with the
 * reader of one page and the writer of its request, and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The server answers a page as the `PageResponse` binding, without its body,
 * and with its address on the public site, which only the server builds
 * (`domain::public_urls`). The list and the record routes let in `edit pages`,
 * and `edit menu` for the menu form's page picker (ADR 0007 §4). A save sends
 * the `PageRequest` binding and needs `edit pages`, as the history does, and
 * so does the copy of a page, `clone` (ADR 0018 §2.4), a create that sends no
 * values and answers the new page. The content and the trash come with their
 * own slices.
 */
import type { PageRequest } from "@/bindings/PageRequest"
import type { PageResponse } from "@/bindings/PageResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  createListHandlers,
  recordPath,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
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
 *   `version` a version (`isVersion`) and `updated_at` an instant;
 *   otherwise `undefined`.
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
    !isInstant(updated_at)
  ) {
    return undefined
  }
  return {
    id,
    title,
    slug,
    internal_note,
    seo_description,
    published,
    public_url,
    version,
    updated_at,
  }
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
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the history
 *   methods and `clone` for `pages`.
 */
export function createPageHandlers(): ResourceHandlers {
  const resource = { path: PAGES_PATH, parseRow: parsePage }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: pageRequest }),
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
  }
}
