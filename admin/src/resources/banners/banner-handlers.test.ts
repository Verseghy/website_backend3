// @vitest-environment node
/**
 * The partner banners' handlers (parity NEW-02): what they read of an
 * answer, what a save sends, the routes they call, the trash and the move.
 * The rules are the server's (`tests/requests/admin_banners.rs` and
 * `tests/requests/admin_banners_move.rs`).
 */
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { BannerResponse } from "@/bindings/BannerResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { UnreadableAnswerError } from "@/data-provider/list-handlers"

import {
  BANNERS_PATH,
  BANNERS_RESOURCE,
  bannerRequest,
  createBannerHandlers,
  parseBanner,
} from "./banner-handlers"

/** A version of a banner, as backend3 sends it (ADR 0064). */
const V = "2026-12-18T08:00:00.000001Z"

/** An invented banner. */
const BANNER: BannerResponse = {
  id: 7,
  image: "uploads/partnerek/logó.png",
  image_src: "/storage/uploads/partnerek/log%C3%B3.png",
  alt: "Partner iskola",
  link: "/pages/partner",
  height: null,
  visible: true,
  position: 0,
  version: V,
}

/** A deletion, as the list of the trash sends it. */
const DELETED = {
  at: "2026-12-18T09:00:00Z",
  by: { kind: "system" },
} as const

/**
 * A provider over the banners' handlers and `fetch`.
 *
 * @param fetch - the stub that answers every request.
 * @returns the provider.
 */
function provider(fetch: typeof globalThis.fetch) {
  return createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [BANNERS_RESOURCE]: createBannerHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
}

describe("parseBanner", () => {
  it("reads a banner with exactly the binding's fields", () => {
    expect(parseBanner({ ...BANNER, created_at: V })).toEqual(BANNER)
    expect(parseBanner({ ...BANNER, height: 120, visible: false })).toEqual({
      ...BANNER,
      height: 120,
      visible: false,
    })
    // A stored path that names no file of the library has no address.
    expect(parseBanner({ ...BANNER, image_src: null })).toEqual({
      ...BANNER,
      image_src: null,
    })
    expect(parseBanner({ ...BANNER, deleted: DELETED })).toEqual({
      ...BANNER,
      deleted: DELETED,
    })
  })

  it.each([
    ["no object", "banner"],
    ["null", null],
    ["an array", [7, "uploads/a.png"]],
    ["an id as text", { ...BANNER, id: "7" }],
    ["id 0", { ...BANNER, id: 0 }],
    ["no image", { ...BANNER, image: undefined }],
    [
      "an image address on another host",
      { ...BANNER, image_src: "https://example.org/a.png" },
    ],
    ["an image address as a number", { ...BANNER, image_src: 7 }],
    ["no alternative text", { ...BANNER, alt: undefined }],
    ["a link that is not text", { ...BANNER, link: null }],
    ["a height as text", { ...BANNER, height: "120" }],
    ["a height of 0", { ...BANNER, height: 0 }],
    ["a fractional height", { ...BANNER, height: 1.5 }],
    ["no height member", { ...BANNER, height: undefined }],
    ["visible as text", { ...BANNER, visible: "true" }],
    ["a negative place", { ...BANNER, position: -1 }],
    ["a fractional place", { ...BANNER, position: 0.5 }],
    ["no place", { ...BANNER, position: undefined }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...BANNER, version: undefined }],
    ["an unreadable deletion", { ...BANNER, deleted: { at: 1 } }],
  ])("refuses %s", (_what, value) => {
    expect(parseBanner(value)).toBeUndefined()
  })
})

describe("bannerRequest", () => {
  it("takes the five writable fields as typed, and nothing else", () => {
    expect(
      bannerRequest({
        ...BANNER,
        alt: " Partner iskola ",
        height: 90,
        visible: false,
        extra: 1,
      })
    ).toEqual({
      image: "uploads/partnerek/logó.png",
      alt: " Partner iskola ",
      link: "/pages/partner",
      height: 90,
      visible: false,
    })
  })

  it("sends emptied texts as empty text, no height as null and the banner as shown unless the form says otherwise", () => {
    expect(bannerRequest({ image: null, alt: null, link: undefined })).toEqual({
      image: "",
      alt: "",
      link: "",
      height: null,
      visible: true,
    })
    for (const height of [undefined, null, "", "90"]) {
      expect(bannerRequest({ ...BANNER, height }).height, String(height)).toBe(
        null
      )
    }
    for (const visible of [undefined, null, true, "false"]) {
      expect(bannerRequest({ ...BANNER, visible }).visible).toBe(true)
    }
  })
})

describe("the banners' handlers", () => {
  it("read /api/admin/banners, and create and edit a banner with its version", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (_input, init) =>
      Response.json(
        (init?.method ?? "GET") === "GET"
          ? { data: [BANNER], total: 1 }
          : BANNER,
        { status: init?.method === "POST" ? 201 : 200 }
      )
    )
    const banners = provider(fetch)
    expect(BANNERS_RESOURCE).toBe("banners")
    await expect(
      banners.getList(BANNERS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "position", order: "ASC" },
        filter: { q: "partner" },
      })
    ).resolves.toEqual({ data: [BANNER], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${BANNERS_PATH}?page=1&perPage=25&sort=position&order=ASC&q=partner`
    )

    await expect(
      banners.create(BANNERS_RESOURCE, {
        data: { image: BANNER.image, alt: "Partner iskola", link: "/" },
      })
    ).resolves.toEqual({ data: BANNER })
    const [created, createInit] = fetch.mock.calls[1] ?? []
    expect([String(created), createInit?.method]).toEqual([
      `/api/admin${BANNERS_PATH}`,
      "POST",
    ])
    expect(JSON.parse(String(createInit?.body))).toEqual({
      image: BANNER.image,
      alt: "Partner iskola",
      link: "/",
      height: null,
      visible: true,
    })

    await expect(
      banners.update(BANNERS_RESOURCE, {
        id: 7,
        data: { ...BANNER, height: 80 },
        previousData: BANNER,
      })
    ).resolves.toEqual({ data: BANNER })
    const [updated, updateInit] = fetch.mock.calls[2] ?? []
    expect([String(updated), updateInit?.method]).toEqual([
      `/api/admin${BANNERS_PATH}/7`,
      "PUT",
    ])
    // Never the place: a save does not move the banner.
    expect(JSON.parse(String(updateInit?.body))).toEqual({
      image: BANNER.image,
      alt: "Partner iskola",
      link: "/pages/partner",
      height: 80,
      visible: true,
      version: V,
    })
  })

  it("move a banner to an index with POST /banners/{id}/move, without a version", async () => {
    const moved = { ...BANNER, position: 2 }
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(moved)
    )
    await expect(
      provider(fetch).moveInList(BANNERS_RESOURCE, { id: 7, index: 2 })
    ).resolves.toEqual({ data: moved })
    const [target, init] = fetch.mock.calls[0] ?? []
    expect([String(target), init?.method]).toEqual([
      `/api/admin${BANNERS_PATH}/7/move`,
      "POST",
    ])
    expect(JSON.parse(String(init?.body))).toEqual({ index: 2 })
  })

  it("refuse a move's answer that is not the moved banner", async () => {
    for (const answer of [{ ...BANNER, id: 8 }, { data: [BANNER] }, {}]) {
      const fetch = vi.fn<typeof globalThis.fetch>(async () =>
        Response.json(answer)
      )
      await expect(
        provider(fetch).moveInList(BANNERS_RESOURCE, { id: 7, index: 0 })
      ).rejects.toBeInstanceOf(UnreadableAnswerError)
    }
  })

  it("refuse a move of an id that names no banner without a request", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>()
    await expect(
      provider(fetch).moveInList(BANNERS_RESOURCE, { id: "x", index: 0 })
    ).rejects.toMatchObject({ status: 404 })
    expect(fetch).not.toHaveBeenCalled()
  })

  it("delete, restore and purge a banner, and read the trash", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      String(input).endsWith("/purge")
        ? new Response(null, { status: 204 })
        : String(input).includes("trashed=true")
          ? Response.json({ data: [{ ...BANNER, deleted: DELETED }], total: 1 })
          : Response.json(BANNER)
    )
    const banners = provider(fetch)
    await banners.getList(BANNERS_RESOURCE, {
      pagination: { page: 1, perPage: 25 },
      sort: { field: "position", order: "ASC" },
      filter: { trashed: true },
    })
    await banners.delete(BANNERS_RESOURCE, { id: 7, previousData: BANNER })
    await banners.restore(BANNERS_RESOURCE, { id: 7 })
    await banners.purge(BANNERS_RESOURCE, { id: 7 })
    expect(
      fetch.mock.calls.map(([input, init]) => [
        String(input),
        init?.method ?? "GET",
      ])
    ).toEqual([
      [
        `/api/admin${BANNERS_PATH}?page=1&perPage=25&sort=position&order=ASC&trashed=true`,
        "GET",
      ],
      [`/api/admin${BANNERS_PATH}/7`, "DELETE"],
      [`/api/admin${BANNERS_PATH}/7/restore`, "POST"],
      [`/api/admin${BANNERS_PATH}/7/purge`, "POST"],
    ])
  })
})

describe("the banners' history", () => {
  it("reads the revisions, one revision and the entries under /api/admin/banners", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      Response.json(
        String(input).includes("/revisions/")
          ? { revision_no: 1, fields: [] }
          : { data: [], total: 0 }
      )
    )
    const banners = provider(fetch)
    await banners.getRevisions(BANNERS_RESOURCE, { id: 7, page: 1 })
    await banners.getRevisionFields(BANNERS_RESOURCE, { id: 7, revisionNo: 1 })
    await banners.getActivity(BANNERS_RESOURCE, { id: 7, page: 1 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${BANNERS_PATH}/7/revisions?page=1`,
      `/api/admin${BANNERS_PATH}/7/revisions/1`,
      `/api/admin${BANNERS_PATH}/7/activity?page=1`,
    ])
  })
})
