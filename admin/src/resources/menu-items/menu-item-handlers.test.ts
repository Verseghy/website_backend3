// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  MENU_ITEMS_PATH,
  MENU_ITEMS_RESOURCE,
  MENU_ITEM_KINDS,
  MENU_MAX_DEPTH,
  createMenuItemHandlers,
  isMenuItemKind,
  menuItemCreateRequest,
  menuItemEditRequest,
  menuItemTarget,
  parseMenuItem,
} from "./menu-item-handlers"

/** A version of a menu item, as backend3 sends it (ADR 0064). */
const V = "2026-12-10T08:00:00.000001Z"

/** An invented page link to a hidden page, in a menücsoport. */
const ITEM: MenuItemResponse = {
  id: 7,
  name: "Beiskolázás",
  kind: "page_link",
  page_id: 3,
  page_title: "Felvételi tájékoztató",
  page_hidden: true,
  link: null,
  parent_id: 2,
  parent_name: "További információk",
  position: 0,
  version: V,
  updated_at: "2026-12-10T08:00:00Z",
}

/** How the list of the trash sends when and by whom an item was deleted. */
const DELETED = {
  at: "2026-12-11T09:00:00Z",
  by: { kind: "user", name: "Próba Adminisztrátor", active: true },
} as const

/** An invented top-level internal link. */
const LINK: MenuItemResponse = {
  ...ITEM,
  id: 8,
  name: "Hírek",
  kind: "internal_link",
  page_id: null,
  page_title: null,
  page_hidden: false,
  link: "/hirek",
  parent_id: null,
  parent_name: null,
  position: 3,
}

describe("isMenuItemKind", () => {
  it("takes the three kinds of the binding and nothing else", () => {
    expect(MENU_ITEM_KINDS.filter(isMenuItemKind)).toEqual([
      "page_link",
      "internal_link",
      "external_link",
    ])
    for (const value of ["link", "PAGE_LINK", "", null, undefined, 0, {}]) {
      expect(isMenuItemKind(value)).toBe(false)
    }
  })
})

describe("parseMenuItem", () => {
  it("reads an item with exactly the binding's fields", () => {
    expect(parseMenuItem({ ...ITEM, lft: 1, deleted_at: null })).toEqual(ITEM)
    expect(parseMenuItem(LINK)).toEqual(LINK)
    const external = {
      ...LINK,
      kind: "external_link",
      link: "https://example.org/",
    }
    expect(parseMenuItem(external)).toEqual(external)
  })

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...LINK, deleted: DELETED }
    expect(parseMenuItem(trashed)).toEqual(trashed)
    const bySystem = {
      ...ITEM,
      deleted: { ...DELETED, by: { kind: "system" } },
    }
    expect(parseMenuItem(bySystem)).toEqual(bySystem)
  })

  it.each([
    ["no object", "menüpont"],
    ["null", null],
    ["an array", [ITEM]],
    ["an id as text", { ...ITEM, id: "7" }],
    ["no name", { ...ITEM, name: undefined }],
    ["an unknown kind", { ...ITEM, kind: "link" }],
    ["a page id as text", { ...ITEM, page_id: "3" }],
    ["no page id", { ...ITEM, page_id: undefined }],
    ["a page title that is no text", { ...ITEM, page_title: 1 }],
    ["a hidden flag that is no boolean", { ...ITEM, page_hidden: "true" }],
    ["no page flag", { ...ITEM, page_hidden: undefined }],
    ["a link that is no text", { ...LINK, link: 1 }],
    ["a parent id that is no record id", { ...ITEM, parent_id: 0 }],
    ["a parent name that is no text", { ...ITEM, parent_name: false }],
    ["no place", { ...ITEM, position: undefined }],
    ["a place below 0", { ...ITEM, position: -1 }],
    ["a place that is no whole number", { ...ITEM, position: 1.5 }],
    ["a place as text", { ...ITEM, position: "0" }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...ITEM, version: undefined }],
    ["an empty version", { ...ITEM, version: "" }],
    ["a last change that is no instant", { ...ITEM, updated_at: "tegnap" }],
    ["a deletion that is none", { ...ITEM, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...ITEM, deleted: null }],
    [
      "a deletion by a user without a name",
      { ...ITEM, deleted: { at: DELETED.at, by: { kind: "user" } } },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parseMenuItem(value)).toBeUndefined()
  })
})

describe("menuItemEditRequest", () => {
  it("sends a page link's page and no link, and nothing but the four members", () => {
    expect(
      menuItemEditRequest({ ...ITEM, name: " Beiskolázás ", link: "/x" })
    ).toEqual({
      name: " Beiskolázás ",
      kind: "page_link",
      page_id: 3,
      link: null,
    })
  })

  it("sends a link's text as typed and no page, whatever the form still holds", () => {
    for (const kind of ["internal_link", "external_link"] as const) {
      expect(
        menuItemEditRequest({ name: "Hírek", kind, page_id: 3, link: " /x " })
      ).toEqual({ name: "Hírek", kind, page_id: null, link: " /x " })
    }
  })

  it("sends what is missing so that the server refuses it at its input", () => {
    expect(menuItemEditRequest({})).toEqual({
      name: "",
      kind: "page_link",
      page_id: null,
      link: null,
    })
    expect(
      menuItemEditRequest({
        name: null,
        kind: "internal_link",
        page_id: "3",
        link: null,
      })
    ).toEqual({ name: "", kind: "internal_link", page_id: null, link: "" })
    expect(
      menuItemEditRequest({ name: "Oldal", kind: "page_link", page_id: "3" })
    ).toEqual({ name: "Oldal", kind: "page_link", page_id: null, link: null })
    // An unknown kind is the form's default.
    expect(
      menuItemEditRequest({ name: "Oldal", kind: "link", page_id: 3 })
    ).toEqual({ name: "Oldal", kind: "page_link", page_id: 3, link: null })
  })
})

describe("menuItemCreateRequest", () => {
  it("adds the parent, or none for the top level", () => {
    expect(menuItemCreateRequest(ITEM)).toEqual({
      name: ITEM.name,
      kind: "page_link",
      page_id: 3,
      link: null,
      parent_id: 2,
    })
    for (const parent_id of [null, undefined, "2", 0]) {
      expect(menuItemCreateRequest({ ...LINK, parent_id }).parent_id).toBeNull()
    }
  })
})

describe("the menu items' handlers", () => {
  it("read /api/admin/menu-items, create with the parent and edit without it, with the version", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      Response.json(
        (init?.method ?? "GET") === "GET" ? { data: [ITEM], total: 1 } : ITEM,
        { status: init?.method === "POST" ? 201 : 200 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [MENU_ITEMS_RESOURCE]: createMenuItemHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    expect(MENU_ITEMS_RESOURCE).toBe("menu_items")
    await expect(
      provider.getList(MENU_ITEMS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "id", order: "DESC" },
        filter: { top_level: true },
      })
    ).resolves.toEqual({ data: [ITEM], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${MENU_ITEMS_PATH}?page=1&perPage=25&sort=id&order=DESC&top_level=true`
    )

    await expect(
      provider.create(MENU_ITEMS_RESOURCE, {
        data: { name: "Hírek", kind: "internal_link", link: "/hirek" },
      })
    ).resolves.toEqual({ data: ITEM })
    const [created, createInit] = fetch.mock.calls[1] ?? []
    expect([String(created), createInit?.method]).toEqual([
      `/api/admin${MENU_ITEMS_PATH}`,
      "POST",
    ])
    expect(JSON.parse(String(createInit?.body))).toEqual({
      name: "Hírek",
      kind: "internal_link",
      page_id: null,
      link: "/hirek",
      parent_id: null,
    })

    await expect(
      provider.update(MENU_ITEMS_RESOURCE, {
        id: 7,
        data: { ...ITEM, name: "Felvételi" },
        previousData: ITEM,
      })
    ).resolves.toEqual({ data: ITEM })
    const [updated, updateInit] = fetch.mock.calls[2] ?? []
    expect([String(updated), updateInit?.method]).toEqual([
      `/api/admin${MENU_ITEMS_PATH}/7`,
      "PUT",
    ])
    expect(JSON.parse(String(updateInit?.body))).toEqual({
      name: "Felvételi",
      kind: "page_link",
      page_id: 3,
      link: null,
      version: V,
    })
  })
})

describe("the menu items' history", () => {
  it("reads the revisions, one revision and the entries under /api/admin/menu-items", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      Response.json(
        String(input).includes("/revisions/")
          ? { revision_no: 1, fields: [] }
          : { data: [], total: 0 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [MENU_ITEMS_RESOURCE]: createMenuItemHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getRevisions(MENU_ITEMS_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    await expect(
      provider.getRevisionFields(MENU_ITEMS_RESOURCE, {
        id: 7,
        revisionNo: 1,
      })
    ).resolves.toEqual({ data: { revision_no: 1, fields: [] } })
    await expect(
      provider.getActivity(MENU_ITEMS_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${MENU_ITEMS_PATH}/7/revisions?page=1`,
      `/api/admin${MENU_ITEMS_PATH}/7/revisions/1`,
      `/api/admin${MENU_ITEMS_PATH}/7/activity?page=1`,
    ])
  })
})

describe("the menu items' tree", () => {
  it("reads every item from /api/admin/menu-items/tree, without a query", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json({ data: [LINK, ITEM], total: 2 })
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [MENU_ITEMS_RESOURCE]: createMenuItemHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    const { signal } = new AbortController()
    await expect(
      provider.getTree(MENU_ITEMS_RESOURCE, { signal })
    ).resolves.toEqual({ data: [LINK, ITEM] })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      `/api/admin${MENU_ITEMS_PATH}/tree`,
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("caps the menu at two levels, as the server does", () => {
    expect(MENU_MAX_DEPTH).toBe(2)
  })
})

describe("menuItemTarget", () => {
  it("names the linked page, its id while the title is unknown, or the link", () => {
    expect(menuItemTarget(ITEM)).toBe("Felvételi tájékoztató")
    expect(menuItemTarget({ ...ITEM, page_title: null })).toBe("#3")
    expect(menuItemTarget(LINK)).toBe("/hirek")
    expect(menuItemTarget({ ...LINK, link: null })).toBe("")
  })
})

describe("the menu items' trash", () => {
  /**
   * A provider of the menu items over a `fetch` that answers `body`, or
   * `204` to a purge.
   *
   * @param body - every other answer's body.
   * @returns the provider and its `fetch`.
   */
  function trashProvider(body: unknown) {
    const fetch = vi.fn<typeof globalThis.fetch>((target, init) =>
      Promise.resolve(
        init?.method === "POST" && String(target).endsWith("/purge")
          ? new Response(null, { status: 204 })
          : Response.json(body)
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [MENU_ITEMS_RESOURCE]: createMenuItemHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    return { provider, fetch }
  }

  it("has every step of the trash beside the reads, the saves, the history and the tree", () => {
    const methods = Object.keys(createMenuItemHandlers())
    for (const method of [
      "getList",
      "getMany",
      "getOne",
      "create",
      "update",
      "delete",
      "trashMany",
      "restore",
      "restoreMany",
      "purge",
      "getRevisions",
      "getTree",
      "moveInTree",
    ]) {
      expect(methods).toContain(method)
    }
  })

  it("moves an item to the trash, back, and away for good", async () => {
    const { provider, fetch } = trashProvider(LINK)
    await expect(
      provider.delete(MENU_ITEMS_RESOURCE, { id: 8, previousData: LINK })
    ).resolves.toEqual({ data: LINK })
    await expect(
      provider.restore(MENU_ITEMS_RESOURCE, { id: 8 })
    ).resolves.toEqual({ data: LINK })
    await provider.purge(MENU_ITEMS_RESOURCE, { id: 8 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${MENU_ITEMS_PATH}/8`],
      ["POST", `/api/admin${MENU_ITEMS_PATH}/8/restore`],
      ["POST", `/api/admin${MENU_ITEMS_PATH}/8/purge`],
    ])
  })

  it.each([
    ["trashMany", `/api/admin${MENU_ITEMS_PATH}/delete`],
    ["restoreMany", `/api/admin${MENU_ITEMS_PATH}/restore`],
  ] as const)(
    "sends %s with the ids, and returns what became of each",
    async (method, path) => {
      const records = [7, 8].map((id) => ({
        resource: MENU_ITEMS_RESOURCE,
        id,
      }))
      const inTheWay = {
        error: "menu.has_children",
        field: null,
        params: { count: 1, items: "„Beiskolázás”" },
        description: "The menu item cannot be moved to the trash",
      }
      const results = [
        { ...records[0], refusal: inTheWay },
        { ...records[1], refusal: null },
      ]
      const { provider, fetch } = trashProvider({ results })
      await expect(
        provider[method](MENU_ITEMS_RESOURCE, { records })
      ).resolves.toEqual({ data: results })
      const [url, init] = fetch.mock.calls[0] ?? []
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 8] }),
      ])
    }
  )

  it("reads a page of the trash with when and by whom each was deleted", async () => {
    const trashed = { ...LINK, deleted: DELETED }
    const { provider, fetch } = trashProvider({ data: [trashed], total: 1 })
    await expect(
      provider.getList(MENU_ITEMS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "id", order: "DESC" },
        filter: { trashed: true },
      })
    ).resolves.toEqual({ data: [trashed], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${MENU_ITEMS_PATH}?page=1&perPage=25&sort=id&order=DESC&trashed=true`
    )
  })
})
