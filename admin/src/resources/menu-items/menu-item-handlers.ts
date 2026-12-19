/**
 * The data-provider handlers of the Információk menü's items, „menüpontok”
 * (parity MENU-01, MENU-02): the generic list reads of
 * `src/data-provider/list-handlers.ts` and saves of
 * `src/data-provider/write-handlers.ts` over `/api/admin/menu-items`, with
 * the reader of one item and the writers of its two requests, the trash of
 * `src/data-provider/trash-handlers.ts` and the history of
 * `src/data-provider/history-handlers.ts`.
 *
 * The ra-core resource is named `menu_items`, as the table and the access map
 * name it, while its path keeps the hyphen of the API's routes. The server
 * answers an item as the `MenuItemResponse` binding, with the title of its
 * page, whether the public menu leaves it out for its page (`page_hidden`),
 * and the name of its menücsoport. A create sends the `MenuItemCreateRequest`
 * binding, which states the parent, and an edit the `MenuItemEditRequest`
 * binding, which has none: an edit never moves an item (ADR 0018 §3.3).
 * The tree screen reads every live item at once with `getTree` and moves an
 * item among its siblings or to another parent with `moveInTree`, which
 * sends the `MenuItemMoveRequest` binding and answers the whole tree
 * (`src/data-provider/tree-handlers.ts`, `GET /api/admin/menu-items/tree`
 * and `POST /api/admin/menu-items/{id}/move`). Every route needs `edit menu`,
 * the history's, the tree's, the move's, the delete, the restore and the
 * list of the trash included; the permanent delete needs the `admin` role
 * (ADR 0011 §6). The server refuses the delete of an item that live items
 * are under, and the restore of one whose parent or page is in the trash
 * (ADR 0011 §3, ADR 0018 §3.3); the trash's steps show its message.
 */
import type { MenuItemCreateRequest } from "@/bindings/MenuItemCreateRequest"
import type { MenuItemEditRequest } from "@/bindings/MenuItemEditRequest"
import type { MenuItemKind } from "@/bindings/MenuItemKind"
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import type { ResourceHandlers } from "@/data-provider/data-provider"
import { createHistoryHandlers } from "@/data-provider/history-handlers"
import { isRecordId } from "@/data-provider/list-contract"
import { createListHandlers } from "@/data-provider/list-handlers"
import { isVersion } from "@/data-provider/stale-save"
import {
  createTrashHandlers,
  parseDeletion,
} from "@/data-provider/trash-handlers"
import { createTreeHandlers } from "@/data-provider/tree-handlers"
import { createWriteHandlers } from "@/data-provider/write-handlers"
import { isInstant } from "@/i18n/dates"

/** The ra-core resource name of the menu items, as the access map names it. */
export const MENU_ITEMS_RESOURCE = "menu_items"

/** The menu items' path below the admin API. */
export const MENU_ITEMS_PATH = "/menu-items"

/**
 * How deep the Információk menü goes: a top-level item and the items in it
 * (ADR 0018 §3.2). The server's `domain::menu::MENU_MAX_DEPTH` is the rule;
 * this copy only decides which nodes of the tree offer a new item.
 */
export const MENU_MAX_DEPTH = 2

/**
 * The three kinds of a menu item, in the order the form offers them: a page
 * of the site, another path of the site, and an address elsewhere.
 */
export const MENU_ITEM_KINDS = [
  "page_link",
  "internal_link",
  "external_link",
] as const satisfies readonly MenuItemKind[]

/**
 * Tells whether a value is one of the kinds of the binding.
 *
 * @param value - the value of a member.
 * @returns whether it is `page_link`, `internal_link` or `external_link`.
 */
export function isMenuItemKind(value: unknown): value is MenuItemKind {
  return (MENU_ITEM_KINDS as readonly unknown[]).includes(value)
}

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
 * Tells whether a value is a record id or `null`, as an optional reference
 * of the binding is.
 *
 * @param value - the value of a member.
 * @returns whether it is a record id or `null`.
 */
function isIdOrNull(value: unknown): value is number | null {
  return value === null || isRecordId(value)
}

/**
 * Reads one menu item of an answer.
 *
 * @param value - one row of the list's `data`, or the record route's body.
 * @returns the item, with exactly the binding's fields, when each has its
 *   type: `id` a record id, `name` a string, `kind` one of the three kinds,
 *   `page_id` and `parent_id` a record id or `null`, `page_title`, `link` and
 *   `parent_name` a string or `null`, `page_hidden` a boolean, `position` a
 *   whole number from 0, `version` a version (`isVersion`) and `updated_at`
 *   an instant, and `deleted`, which only the list of the trash sends, a
 *   deletion if it is there; otherwise `undefined`. A link is only ever shown as text,
 *   never followed, so any text is read.
 */
export function parseMenuItem(value: unknown): MenuItemResponse | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined
  }
  const {
    id,
    name,
    kind,
    page_id,
    page_title,
    page_hidden,
    link,
    parent_id,
    parent_name,
    position,
    version,
    updated_at,
    deleted,
  } = value as Record<string, unknown>
  if (
    !isRecordId(id) ||
    typeof name !== "string" ||
    !isMenuItemKind(kind) ||
    !isIdOrNull(page_id) ||
    !isTextOrNull(page_title) ||
    typeof page_hidden !== "boolean" ||
    !isTextOrNull(link) ||
    !isIdOrNull(parent_id) ||
    !isTextOrNull(parent_name) ||
    typeof position !== "number" ||
    !Number.isSafeInteger(position) ||
    position < 0 ||
    !isVersion(version) ||
    !isInstant(updated_at)
  ) {
    return undefined
  }
  const item = {
    id,
    name,
    kind,
    page_id,
    page_title,
    page_hidden,
    link,
    parent_id,
    parent_name,
    position,
    version,
    updated_at,
  }
  if (deleted === undefined) {
    return item
  }
  const deletion = parseDeletion(deleted)
  return deletion && { ...item, deleted: deletion }
}

/**
 * The request that saves a menu item's own fields, from the form's values.
 *
 * @param data - ra-core's form values: the four fields and, on an edit, the
 *   rest of the record.
 * @returns the edit DTO's four members and nothing else: an emptied name is
 *   sent as `""`, which the server refuses at that field, and a kind that is
 *   none of the three as `page_link`, the form's default. Only the target
 *   that the kind uses is sent, the other one as `null`: the form keeps both
 *   inputs' values while the editor switches the kind, and the server refuses
 *   a value that the kind does not use (`menu.kind_mismatch`). A page that is
 *   not chosen is `null` and an emptied link `""`, which the server refuses
 *   at their inputs. The server trims and checks the texts.
 */
export function menuItemEditRequest(
  data: Readonly<Record<string, unknown>>
): MenuItemEditRequest {
  const { name, kind, page_id, link } = data
  const checkedKind = isMenuItemKind(kind) ? kind : "page_link"
  const linksPage = checkedKind === "page_link"
  return {
    name: typeof name === "string" ? name : "",
    kind: checkedKind,
    page_id: linksPage && isRecordId(page_id) ? page_id : null,
    link: linksPage ? null : typeof link === "string" ? link : "",
  }
}

/**
 * The request that creates a menu item, from the form's values.
 *
 * @param data - ra-core's form values: the four fields of
 *   {@link menuItemEditRequest} and the parent.
 * @returns the edit request with the parent: its id, or `null` for the top
 *   level.
 */
export function menuItemCreateRequest(
  data: Readonly<Record<string, unknown>>
): MenuItemCreateRequest {
  const { parent_id } = data
  return {
    ...menuItemEditRequest(data),
    parent_id: isRecordId(parent_id) ? parent_id : null,
  }
}

/**
 * Builds the menu items' handlers. They send through the data provider's
 * `request`, as every handler does (`src/data-provider/list-handlers.ts`).
 *
 * @returns `getList`, `getOne`, `getMany`, `create`, `update`, the trash's
 *   `delete`, `trashMany`, `restore`, `restoreMany` and `purge`, the
 *   history methods, and `getTree` and `moveInTree` for `menu_items`.
 */
export function createMenuItemHandlers(): ResourceHandlers {
  const resource = { path: MENU_ITEMS_PATH, parseRow: parseMenuItem }
  return {
    ...createListHandlers(resource),
    ...createWriteHandlers({
      ...resource,
      toRequest: menuItemCreateRequest,
      toUpdateRequest: menuItemEditRequest,
    }),
    ...createTrashHandlers(resource),
    ...createHistoryHandlers(MENU_ITEMS_PATH),
    ...createTreeHandlers(resource),
  }
}

/**
 * Where a menu item leads, for the line under its name in the tree and the
 * column of the trash.
 *
 * @param item - the item.
 * @returns the linked page's title, `#` and its id while the title is
 *   unknown, or the link.
 */
export function menuItemTarget(item: MenuItemResponse): string {
  return item.kind === "page_link"
    ? (item.page_title ?? `#${String(item.page_id)}`)
    : (item.link ?? "")
}
