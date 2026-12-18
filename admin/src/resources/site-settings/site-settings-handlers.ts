/**
 * The data-provider handlers of the site settings, „Oldalbeállítások”
 * (parity NEW-03; ADR 0019 §5): the one record that the public site's footer
 * shows, read with `GET /api/admin/site-settings` and saved with `PUT` on the
 * same path, and its history.
 *
 * Why not the shared list handlers: the record has no list, no id in its
 * routes and no create or delete. The server answers it as the
 * `SiteSettingsResponse` binding, with id 1, also before its first save,
 * when every text is `null`, the list of phones is empty and the version is
 * the never-saved one; the first save sends that version back like any
 * other (ADR 0064). So ra-core's edit page reads record
 * {@link SITE_SETTINGS_ID} with `getOne`, and the shared write handlers save
 * it on {@link SITE_SETTINGS_PATH} (their `recordPath`), which takes the
 * `SiteSettingsRequest` binding. The history routes do carry the id
 * (`/site-settings/1/revisions`, ...), so `createHistoryHandlers` serves them
 * as any resource's. Every route needs `edit site settings` (ADR 0007 §4).
 */
import { HttpError, type Identifier } from "ra-core"

import { errorCodeKey } from "@/api/error-envelope"
import type { SitePhone } from "@/bindings/SitePhone"
import type { SiteSettingsRequest } from "@/bindings/SiteSettingsRequest"
import type { SiteSettingsResponse } from "@/bindings/SiteSettingsResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { recordId } from "@/data-provider/list-contract"
import {
  UnreadableAnswerError,
  isRecord,
  requestJson,
} from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import { createWriteHandlers } from "@/data-provider/write-handlers"

/**
 * The ra-core resource name of the site settings, the table's name as the
 * access map has it; the routes have a hyphen instead (`/site-settings`).
 */
export const SITE_SETTINGS_RESOURCE = "site_settings"

/** The record's path below the admin API: no id, as there is one record. */
export const SITE_SETTINGS_PATH = "/site-settings"

/** The id of the one record, which its answers and history carry. */
export const SITE_SETTINGS_ID = 1

/**
 * Tells whether a value is a text or `null`, as a member of the binding that
 * may be empty is.
 *
 * @param value - the value of a member.
 * @returns whether it is a string or `null`.
 */
function isTextOrNull(value: unknown): value is string | null {
  return value === null || typeof value === "string"
}

/**
 * Reads one phone number of an answer.
 *
 * @param value - an item of the answer's `phones`.
 * @returns the phone, with exactly the binding's two members, when `number`
 *   is a string and `label` a string or `null`; otherwise `undefined`.
 */
export function parseSitePhone(value: unknown): SitePhone | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { number, label } = value
  if (typeof number !== "string" || !isTextOrNull(label)) {
    return undefined
  }
  return { number, label }
}

/**
 * Reads the site settings of an answer.
 *
 * @param value - the body of `GET` or `PUT /api/admin/site-settings`.
 * @returns the record, with exactly the binding's members, when `id` is
 *   {@link SITE_SETTINGS_ID}, each text a string or `null`, `phones` a list of
 *   phones ({@link parseSitePhone}) and `version` a version (`isVersion`);
 *   otherwise `undefined`.
 */
export function parseSiteSettings(
  value: unknown
): SiteSettingsResponse | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const {
    id,
    address,
    phones,
    contact_email,
    footer_email,
    om_identifier,
    version,
  } = value
  if (
    id !== SITE_SETTINGS_ID ||
    !isTextOrNull(address) ||
    !Array.isArray(phones) ||
    !isTextOrNull(contact_email) ||
    !isTextOrNull(footer_email) ||
    !isTextOrNull(om_identifier) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const read = phones.map(parseSitePhone)
  if (read.some((phone) => phone === undefined)) {
    return undefined
  }
  return {
    id,
    address,
    phones: read as SitePhone[],
    contact_email,
    footer_email,
    om_identifier,
    version,
  }
}

/**
 * A text member of the request from a form value: an emptied input is
 * `null` in ra-core's values, and so is one that the form never had.
 *
 * @param value - the form's value.
 * @returns the text as typed, or `null`.
 */
function textOrNull(value: unknown): string | null {
  return typeof value === "string" ? value : null
}

/**
 * The request that saves the site settings, from the form's values.
 *
 * @param data - ra-core's form values: the five fields and the rest of the
 *   record.
 * @returns the DTO's five members and nothing else, as typed: the server
 *   trims and checks them. An emptied text is `null`, which clears its field;
 *   a list of phones that the form does not hold is `[]`. A phone keeps its
 *   place in the list, so that a refusal names the input it belongs to
 *   (`phones.<index>.number`): an emptied number is sent as `""`, which the
 *   server refuses at that input, and an emptied label as `null`.
 */
export function siteSettingsRequest(
  data: Readonly<Record<string, unknown>>
): SiteSettingsRequest {
  const { address, phones, contact_email, footer_email, om_identifier } = data
  return {
    address: textOrNull(address),
    phones: Array.isArray(phones)
      ? phones.map((phone: unknown) => {
          const { number, label } = isRecord(phone) ? phone : {}
          return {
            number: typeof number === "string" ? number : "",
            label: textOrNull(label),
          }
        })
      : [],
    contact_email: textOrNull(contact_email),
    footer_email: textOrNull(footer_email),
    om_identifier: textOrNull(om_identifier),
  }
}

/**
 * Refuses an id that is not the one record's.
 *
 * @param id - ra-core's id: the record's own, or the text of the URL.
 * @throws {HttpError} with the Hungarian `not_found` message and status
 *   `404`, as the server answers the history of another id, for any id but
 *   {@link SITE_SETTINGS_ID}.
 */
function refuseOtherIds(id: Identifier): void {
  if (recordId(id) !== SITE_SETTINGS_ID) {
    throw new HttpError(errorCodeKey("not_found"), 404, null)
  }
}

/**
 * Builds the site settings' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * - `getOne` asks `/site-settings` for record {@link SITE_SETTINGS_ID}.
 * - `update` saves the record with `PUT /site-settings`, based on the
 *   version that the form was filled with.
 *
 * Both reject any other id ({@link refuseOtherIds}) without a request.
 *
 * @returns `getOne`, `update` and the history methods for `site_settings`;
 *   no list, create or delete.
 */
export function createSiteSettingsHandlers(): ResourceHandlers {
  const { update } = createWriteHandlers({
    path: SITE_SETTINGS_PATH,
    parseRow: parseSiteSettings,
    toRequest: siteSettingsRequest,
    recordPath: () => SITE_SETTINGS_PATH,
  })
  return {
    async getOne(params, context) {
      refuseOtherIds(params.id)
      const { status, body } = await requestJson(
        context,
        SITE_SETTINGS_PATH,
        params.signal
      )
      const record = parseSiteSettings(body)
      if (record === undefined) {
        throw new UnreadableAnswerError(
          `${context.apiBaseUrl}${SITE_SETTINGS_PATH}`,
          status
        )
      }
      return { data: record }
    },
    async update(params, context) {
      refuseOtherIds(params.id)
      return update(params, context)
    },
    ...createHistoryHandlers(SITE_SETTINGS_PATH),
  }
}
