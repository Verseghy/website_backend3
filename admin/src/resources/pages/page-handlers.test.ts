// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"
import { savedBodyAt } from "@/data-provider/saved-bodies"

import {
  PAGES_PATH,
  PAGES_RESOURCE,
  createPageHandlers,
  pageEditRequest,
  pageRequest,
  parsePage,
  parsePageMenuItems,
  parseSavedPage,
} from "./page-handlers"

/** A version of a page, as backend3 sends it (ADR 0064). */
const V = "2026-12-10T08:00:00.000001Z"

/** An invented page. */
const PAGE = {
  id: 7,
  title: "Őszi próbaoldal",
  slug: "oszi-probaoldal",
  internal_note: "Csak az adminban",
  seo_description: null,
  published: true,
  public_url: "http://localhost:5150/information/oszi-probaoldal",
  version: V,
  updated_at: "2026-10-24T12:05:00Z",
  has_menu_item: true,
}

/** How the list of the trash sends when and by whom a page was deleted. */
const DELETED = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: "Próba Szerkesztő", active: true },
}

describe("parsePage", () => {
  it("reads a page with exactly the binding's fields", () => {
    expect(parsePage({ ...PAGE, content: "<p></p>" })).toEqual(PAGE)
    const described = { ...PAGE, internal_note: null, seo_description: "Ősz" }
    expect(parsePage(described)).toEqual(described)
  })

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...PAGE, has_menu_item: false, deleted: DELETED }
    expect(parsePage(trashed)).toEqual(trashed)
  })

  it.each([
    ["no object", "oldal"],
    ["null", null],
    ["an array", [PAGE]],
    ["an id as text", { ...PAGE, id: "7" }],
    ["no title", { ...PAGE, title: undefined }],
    ["a slug that is not text", { ...PAGE, slug: null }],
    ["no internal note", { ...PAGE, internal_note: undefined }],
    ["a SEO description that is no text", { ...PAGE, seo_description: 1 }],
    ["a state that is no boolean", { ...PAGE, published: "true" }],
    ["no public address", { ...PAGE, public_url: undefined }],
    // A link runs what its `href` holds.
    [
      "a public address that a link could run",
      { ...PAGE, public_url: "javascript:alert(1)" },
    ],
    ["a relative public address", { ...PAGE, public_url: "/information/a" }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...PAGE, version: undefined }],
    ["an empty version", { ...PAGE, version: "" }],
    ["no last change", { ...PAGE, updated_at: undefined }],
    ["a last change that is no instant", { ...PAGE, updated_at: "tegnap" }],
    // The list's „Menüpont” (ADR 0018 §2.5).
    ["no menu item flag", { ...PAGE, has_menu_item: undefined }],
    ["a menu item flag that is no boolean", { ...PAGE, has_menu_item: 1 }],
    ["a deletion that is none", { ...PAGE, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...PAGE, deleted: null }],
  ])("refuses %s", (_what, value) => {
    expect(parsePage(value)).toBeUndefined()
  })
})

describe("pageRequest", () => {
  it("takes the five writable fields as typed, and nothing else", () => {
    expect(
      pageRequest({
        ...PAGE,
        title: " Ősz ",
        slug: " osz ",
        seo_description: "Leírás",
        extra: 1,
      })
    ).toEqual({
      title: " Ősz ",
      slug: " osz ",
      internal_note: "Csak az adminban",
      seo_description: "Leírás",
      published: true,
    })
  })

  it("sends an emptied title as empty text, the other emptied texts as none, and a hidden page unless the switch is on", () => {
    expect(
      pageRequest({
        title: null,
        slug: null,
        internal_note: null,
        seo_description: null,
        published: null,
      })
    ).toEqual({
      title: "",
      slug: null,
      internal_note: null,
      seo_description: null,
      published: false,
    })
    expect(pageRequest({})).toEqual({
      title: "",
      slug: null,
      internal_note: null,
      seo_description: null,
      published: false,
    })
  })
})

describe("the pages' handlers", () => {
  it("read /api/admin/pages and save the request with the version it is based on", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      Response.json(
        (init?.method ?? "GET") === "GET" ? { data: [PAGE], total: 1 } : PAGE,
        { status: init?.method === "POST" ? 201 : 200 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [PAGES_RESOURCE]: createPageHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getList(PAGES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "id", order: "DESC" },
        filter: {},
      })
    ).resolves.toEqual({ data: [PAGE], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${PAGES_PATH}?page=1&perPage=25&sort=id&order=DESC`
    )

    await expect(
      provider.update(PAGES_RESOURCE, {
        id: 7,
        data: { ...PAGE, title: "Új cím" },
        previousData: PAGE,
      })
    ).resolves.toEqual({ data: PAGE })
    const [input, init] = fetch.mock.calls[1] ?? []
    expect([String(input), init?.method]).toEqual([
      `/api/admin${PAGES_PATH}/7`,
      "PUT",
    ])
    expect(JSON.parse(String(init?.body))).toEqual({
      title: "Új cím",
      slug: PAGE.slug,
      internal_note: PAGE.internal_note,
      seo_description: null,
      published: true,
      version: V,
    })
  })

  it("give the address of the body that the old admin had stored", async () => {
    const original = {
      revision_no: 1,
      created_at: "2026-12-10T08:00:00Z",
      reason: "import_original",
      actor: { kind: "import" },
    }
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [PAGES_RESOURCE]: createPageHandlers() },
      fetch: vi.fn<typeof globalThis.fetch>(async () =>
        Response.json({ data: [original], total: 1 })
      ),
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getRevisions(PAGES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({
      data: [
        { ...original, originalHref: "/api/admin/pages/7/revisions/1/raw" },
      ],
      total: 1,
    })
  })
})

describe("pageEditRequest", () => {
  it("takes the body beside the five fields when the editor set one", () => {
    expect(pageEditRequest({ ...PAGE, content: "<p>Törzs</p>" })).toEqual({
      ...pageRequest(PAGE),
      content: "<p>Törzs</p>",
    })
  })

  it("sends an empty body, which empties the page", () => {
    expect(pageEditRequest({ ...PAGE, content: "" })).toEqual({
      ...pageRequest(PAGE),
      content: "",
    })
  })

  it.each([
    ["no body", {}],
    ["a body that is no text", { content: null }],
  ])("leaves the body out for %s, so the server keeps it", (_, extra) => {
    const request = pageEditRequest({ ...PAGE, ...extra })
    expect(request).toEqual(pageRequest(PAGE))
    expect(request).not.toHaveProperty("content")
  })

  it("never adds the body to a create's request", () => {
    expect(
      pageRequest({ ...PAGE, content: "<p>Törzs</p>" })
    ).not.toHaveProperty("content")
  })
})

describe("parseSavedPage", () => {
  it("reads a save's answer without a canary as the page alone", () => {
    expect(parseSavedPage(PAGE)).toEqual(PAGE)
  })

  it("reads the canary's stored body beside the page", () => {
    const normalized = { content: "<p>x</p>", rules: [], removals: [] }
    expect(parseSavedPage({ ...PAGE, normalized })).toEqual({
      ...PAGE,
      storedContent: "<p>x</p>",
    })
  })

  it("refuses an answer that is no page", () => {
    expect(parseSavedPage({ ...PAGE, version: 1 })).toBeUndefined()
  })
})

describe("the page's body", () => {
  /** The version that the save below answers. */
  const SAVED = "2026-12-10T08:00:05.000001Z"

  /**
   * The real provider with the pages' handlers over one canned answer.
   *
   * @param answer - the body of every answer.
   * @returns the provider and the `fetch` stub.
   */
  function provider(answer: unknown) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(Response.json(answer))
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { [PAGES_RESOURCE]: createPageHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  it("reads the page's body from its own route, as the editor loads it", async () => {
    const answer = { content: "", refusal: "content_too_large" }
    const { provider: data, fetch } = provider(answer)
    await expect(data.getContent(PAGES_RESOURCE, { id: 7 })).resolves.toEqual({
      data: answer,
    })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${PAGES_PATH}/7/content`
    )
  })

  it("sends the body with the save, and notes the canary's stored body under the page", async () => {
    const normalized = { content: "<p>Új</p>", rules: [], removals: [] }
    const { provider: data, fetch } = provider({
      ...PAGE,
      version: SAVED,
      normalized,
    })
    const { data: saved } = await data.update(PAGES_RESOURCE, {
      id: 7,
      data: { ...PAGE, content: "<p>Új</p >" },
      previousData: PAGE,
    })
    expect(saved).toEqual({ ...PAGE, version: SAVED })
    expect(JSON.parse(String(fetch.mock.calls[0]?.[1]?.body))).toEqual({
      ...pageRequest(PAGE),
      content: "<p>Új</p >",
      version: V,
    })
    expect(savedBodyAt(PAGES_RESOURCE, 7, SAVED)).toEqual({
      kind: "written",
      content: "<p>Új</p>",
    })
    expect(savedBodyAt("posts", 7, SAVED)).toBeUndefined()
  })
})

describe("clone", () => {
  /**
   * A provider over a `fetch` that answers `body` with `status`.
   *
   * @param body - the answer's body.
   * @param status - its status.
   * @returns the provider and its `fetch`.
   */
  function provider(body: unknown, status = 201) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(Response.json(body, { status }))
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { [PAGES_RESOURCE]: createPageHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  /** The copy of {@link PAGE}, as the server answers it. */
  const COPY = {
    ...PAGE,
    id: 8,
    slug: "oszi-probaoldal-1",
    published: false,
    public_url: "http://localhost:5150/information/oszi-probaoldal-1",
  }

  it("posts to the page's copy route without values or a version, and answers the copy", async () => {
    const { provider: data, fetch } = provider(COPY)
    await expect(data.clone(PAGES_RESOURCE, { id: 7 })).resolves.toEqual({
      data: COPY,
    })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      `/api/admin${PAGES_PATH}/7/clone`,
      expect.objectContaining({ method: "POST", body: "{}" })
    )
  })

  it("refuses an answer that is no page", async () => {
    const { provider: data } = provider({ ...COPY, version: undefined })
    await expect(data.clone(PAGES_RESOURCE, { id: 7 })).rejects.toThrow()
  })

  it("rejects the server's refusal with its envelope", async () => {
    const envelope = {
      error: "page.clone_slug_taken",
      description: "taken",
      field: null,
      params: { slug: "oszi-probaoldal-2" },
    }
    const { provider: data } = provider(envelope, 409)
    await expect(data.clone(PAGES_RESOURCE, { id: 7 })).rejects.toMatchObject({
      status: 409,
      body: envelope,
    })
  })

  it("sends nothing for an id that names no page", async () => {
    const { provider: data, fetch } = provider(COPY)
    await expect(
      data.clone(PAGES_RESOURCE, { id: "abc" })
    ).rejects.toMatchObject({ status: 404 })
    expect(fetch).not.toHaveBeenCalled()
  })
})

describe("the pages' trash", () => {
  it("moves a page to the trash, back, and away for good", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      init?.method === "POST" && String(_input).endsWith("/purge")
        ? new Response(null, { status: 204 })
        : Response.json(PAGE)
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [PAGES_RESOURCE]: createPageHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.delete(PAGES_RESOURCE, { id: 7, previousData: PAGE })
    ).resolves.toEqual({ data: PAGE })
    await expect(provider.restore(PAGES_RESOURCE, { id: 7 })).resolves.toEqual({
      data: PAGE,
    })
    await provider.purge(PAGES_RESOURCE, { id: 7 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${PAGES_PATH}/7`],
      ["POST", `/api/admin${PAGES_PATH}/7/restore`],
      ["POST", `/api/admin${PAGES_PATH}/7/purge`],
    ])
  })
})

describe("parsePageMenuItems", () => {
  /** No item under the linking ones. */
  const NONE_UNDER = { under_count: 0, under_items: "" }

  it("reads the number and the names of the items and of those under them", () => {
    const read = {
      count: 2,
      items: "„Felvételi”, „Ebéd”",
      under_count: 1,
      under_items: "„Jelentkezés”",
    }
    expect(parsePageMenuItems({ ...read, extra: 1 })).toEqual(read)
    const none = { count: 0, items: "", ...NONE_UNDER }
    expect(parsePageMenuItems(none)).toEqual(none)
  })

  it.each([
    ["no object", "2"],
    ["null", null],
    ["an array", [2]],
    ["no count", { items: "„Felvételi”", ...NONE_UNDER }],
    ["a count as text", { count: "1", items: "„Felvételi”", ...NONE_UNDER }],
    ["a negative count", { count: -1, items: "„Felvételi”", ...NONE_UNDER }],
    [
      "a count that is no whole number",
      { count: 1.5, items: "„Felvételi”", ...NONE_UNDER },
    ],
    [
      "names that are no text",
      { count: 1, items: ["Felvételi"], ...NONE_UNDER },
    ],
    ["a count without names", { count: 1, items: "", ...NONE_UNDER }],
    [
      "names without a count",
      { count: 0, items: "„Felvételi”", ...NONE_UNDER },
    ],
    ["nothing under them", { count: 1, items: "„Felvételi”" }],
    [
      "a count under them as text",
      { count: 1, items: "„Felvételi”", under_count: "1", under_items: "„A”" },
    ],
    [
      "a count under them without names",
      { count: 1, items: "„Felvételi”", under_count: 1, under_items: "" },
    ],
    [
      "names under them without a count",
      { count: 1, items: "„Felvételi”", under_count: 0, under_items: "„A”" },
    ],
    [
      "items under none",
      { count: 0, items: "", under_count: 1, under_items: "„A”" },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parsePageMenuItems(value)).toBeUndefined()
  })
})

describe("getPageMenuItems", () => {
  /**
   * A provider over a `fetch` that answers `body` with `status`.
   *
   * @param body - the answer's body.
   * @param status - its status.
   * @returns the provider and its `fetch`.
   */
  function provider(body: unknown, status = 200) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(Response.json(body, { status }))
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { [PAGES_RESOURCE]: createPageHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  const ITEMS = {
    count: 1,
    items: "„Felvételi”",
    under_count: 1,
    under_items: "„Jelentkezés”",
  }

  it("reads the page's menu items route and answers its items", async () => {
    const { provider: data, fetch } = provider(ITEMS)
    await expect(
      data.getPageMenuItems(PAGES_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: ITEMS })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      `/api/admin${PAGES_PATH}/7/menu-items`,
      expect.not.objectContaining({ method: "POST" })
    )
  })

  it("refuses an answer that is no list of items", async () => {
    const { provider: data } = provider({ count: 1 })
    await expect(
      data.getPageMenuItems(PAGES_RESOURCE, { id: 7 })
    ).rejects.toThrow()
  })

  it("rejects the server's 404 for a page in the trash with its envelope", async () => {
    const envelope = {
      error: "not_found",
      description: "not found",
      field: null,
      params: {},
    }
    const { provider: data } = provider(envelope, 404)
    await expect(
      data.getPageMenuItems(PAGES_RESOURCE, { id: 7 })
    ).rejects.toMatchObject({ status: 404, body: envelope })
  })

  it("sends nothing for an id that names no page", async () => {
    const { provider: data, fetch } = provider(ITEMS)
    await expect(
      data.getPageMenuItems(PAGES_RESOURCE, { id: "abc" })
    ).rejects.toMatchObject({ status: 404 })
    expect(fetch).not.toHaveBeenCalled()
  })
})
