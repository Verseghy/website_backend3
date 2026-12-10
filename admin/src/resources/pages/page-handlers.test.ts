// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  PAGES_PATH,
  PAGES_RESOURCE,
  createPageHandlers,
  pageRequest,
  parsePage,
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
}

describe("parsePage", () => {
  it("reads a page with exactly the binding's fields", () => {
    expect(parsePage({ ...PAGE, content: "<p></p>" })).toEqual(PAGE)
    const described = { ...PAGE, internal_note: null, seo_description: "Ősz" }
    expect(parsePage(described)).toEqual(described)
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
