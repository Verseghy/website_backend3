/**
 * The data-provider handlers of the partner banners, „partnerbannerek”
 * (parity NEW-02; ADR 0019 §5, ADR 0082): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/banners`, with the
 * reader of one banner and the writer of its request, the trash of
 * `src/data-provider/trash-handlers.ts`, the history of
 * `src/data-provider/history-handlers.ts`, and „Fel” and „Le”, the move of
 * `src/data-provider/list-order-handlers.ts`.
 *
 * The server answers a banner as the `BannerResponse` binding and takes the
 * `BannerRequest` binding. Every route needs `edit banners`, the history's
 * and the move's too (ADR 0007 §4); the permanent delete needs the `admin`
 * role. The image is a path of the media library, `uploads/...`, which the
 * form's picker reads with `manage media` of its own.
 */
import type { BannerRequest } from "@/bindings/BannerRequest"
import type { BannerResponse } from "@/bindings/BannerResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { createListOrderHandlers } from "@/data-provider/list-order-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"

/** The ra-core resource name of the banners, as the access map names it. */
export const BANNERS_RESOURCE = "banners"

/** The banners' path below the admin API. */
export const BANNERS_PATH = "/banners"

/**
 * Tells whether a value is a place in the list: a whole number from 0.
 *
 * @param value - the value of a member.
 * @returns whether it is a non-negative safe integer.
 */
function isPlace(value: unknown): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 0
}

/**
 * Tells whether a value is a banner's height: `null` for the image's own,
 * or a whole number of pixels.
 *
 * @param value - the value of a member.
 * @returns whether it is `null` or a positive safe integer.
 */
function isHeight(value: unknown): value is number | null {
  return (
    value === null || (Number.isSafeInteger(value) && (value as number) > 0)
  )
}

/**
 * Reads one banner of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the banner, with exactly the binding's fields, when `id` is a
 *   record id, `image`, `alt` and `link` strings, `image_src` a
 *   root-relative `/storage/` address or `null`, `height` `null` or a
 *   positive whole number, `visible` a boolean, `position` a whole number
 *   from 0, `version` a version (`isVersion`), and `deleted`, which only the
 *   list of the trash sends, a deletion if it is there; otherwise
 *   `undefined`.
 */
export function parseBanner(value: unknown): BannerResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    image,
    image_src,
    alt,
    link,
    height,
    visible,
    position,
    version,
    deleted,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof image !== "string" ||
    !(
      image_src === null ||
      (typeof image_src === "string" && image_src.startsWith("/storage/"))
    ) ||
    typeof alt !== "string" ||
    typeof link !== "string" ||
    !isHeight(height) ||
    typeof visible !== "boolean" ||
    !isPlace(position) ||
    !isVersion(version)
  ) {
    return undefined
  }
  const banner = {
    id,
    image,
    image_src,
    alt,
    link,
    height,
    visible,
    position,
    version,
  }
  if (deleted === undefined) {
    return banner
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...banner, deleted: deletion }
}

/**
 * The request that saves a banner, from the banner form's values.
 *
 * @param data - ra-core's form values: the five fields and, on an edit,
 *   the rest of the record.
 * @returns the DTO's five members and nothing else, as typed: the server
 *   trims and checks them. An emptied text (`null`) is sent as `""`, which
 *   the server refuses at its input; a height that is no number is sent as
 *   `null`, the image's own height, which is what an emptied height input
 *   holds; and `visible` is `true` unless the form holds `false`.
 */
export function bannerRequest(
  data: Readonly<Record<string, unknown>>
): BannerRequest {
  const { image, alt, link, height, visible } = data
  return {
    image: typeof image === "string" ? image : "",
    alt: typeof alt === "string" ? alt : "",
    link: typeof link === "string" ? link : "",
    height: typeof height === "number" ? height : null,
    visible: visible !== false,
  }
}

/**
 * Builds the banners' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, `delete`,
 *   `restore`, `purge`, the bulk trash steps, the history methods and
 *   `moveInList` for `banners`.
 */
export function createBannerHandlers(): ResourceHandlers {
  const resource = { path: BANNERS_PATH, parseRow: parseBanner }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({ ...resource, toRequest: bannerRequest }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(BANNERS_PATH),
    ...createListOrderHandlers(resource),
  }
}
