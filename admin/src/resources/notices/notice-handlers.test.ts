// @vitest-environment node
import fc from "fast-check"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  NOTICES_PATH,
  NOTICES_RESOURCE,
  NOTICE_PRIORITIES,
  createNoticeHandlers,
  isNoticePriority,
  noticeRequest,
  parseNotice,
} from "./notice-handlers"

/** An invented notice, as the server answers it. */
const NOTICE = {
  id: 4,
  message: "Az iskola holnap zárva tart.",
  link: "/pages/zarva",
  priority: "high",
  // The Budapest wall time of the end, as an event's times go.
  visible_until: "2026-10-22 06:00:00",
  version: "2026-12-18T08:00:00.000001Z",
}

/** How the list of the trash sends when and by whom a notice was deleted. */
const DELETED = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: "Próba Adminisztrátor", active: true },
}

/**
 * A provider of the notices over a `fetch` that answers `body`.
 *
 * @param body - every answer's body.
 * @returns the provider and its `fetch`.
 */
function provider(body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(() =>
    Promise.resolve(Response.json(body))
  )
  return {
    fetch,
    provider: createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [NOTICES_RESOURCE]: createNoticeHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

describe("isNoticePriority", () => {
  it("takes the three priorities of the binding, the lowest first", () => {
    expect(NOTICE_PRIORITIES).toEqual(["low", "medium", "high"])
    for (const priority of NOTICE_PRIORITIES) {
      expect(isNoticePriority(priority)).toBe(true)
    }
  })

  it("refuses every other value", () => {
    for (const value of ["High", "urgent", "", null, undefined, 2, ["low"]]) {
      expect(isNoticePriority(value)).toBe(false)
    }
    fc.assert(
      fc.property(fc.string(), (text) => {
        expect(isNoticePriority(text)).toBe(
          (NOTICE_PRIORITIES as readonly string[]).includes(text)
        )
      })
    )
  })
})

describe("parseNotice", () => {
  it("reads a notice with exactly the binding's fields", () => {
    expect(parseNotice({ ...NOTICE, created_by: 1 })).toEqual(NOTICE)
    const plain = {
      ...NOTICE,
      link: null,
      priority: "low",
      visible_until: null,
    }
    expect(parseNotice(plain)).toEqual(plain)
    const absolute = {
      ...NOTICE,
      link: "https://example.org/felveteli",
      priority: "medium",
      visible_until: "2026-07-01 08:00:00",
    }
    expect(parseNotice(absolute)).toEqual(absolute)
    // The bounds of the wire's wall times, and a time of the repeated
    // autumn hour, which the server sends as it is.
    for (const end of [
      "0001-01-01 00:00:00",
      "9999-12-31 23:59:59",
      "2026-10-25 02:30:00",
    ]) {
      const bound = { ...NOTICE, visible_until: end }
      expect(parseNotice(bound)).toEqual(bound)
    }
  })

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...NOTICE, deleted: DELETED }
    expect(parseNotice(trashed)).toEqual(trashed)
    const by_system = {
      ...NOTICE,
      deleted: { ...DELETED, by: { kind: "system" } },
    }
    expect(parseNotice(by_system)).toEqual(by_system)
  })

  it.each([
    ["no object", "értesítés"],
    ["null", null],
    ["an array", [NOTICE]],
    ["an id as text", { ...NOTICE, id: "4" }],
    ["id 0", { ...NOTICE, id: 0 }],
    ["no message", { ...NOTICE, message: undefined }],
    ["a message that is no text", { ...NOTICE, message: 1 }],
    ["no link", { ...NOTICE, link: undefined }],
    ["a link that is no text", { ...NOTICE, link: ["/a"] }],
    ["no priority", { ...NOTICE, priority: undefined }],
    ["an unknown priority", { ...NOTICE, priority: "urgent" }],
    ["no end", { ...NOTICE, visible_until: undefined }],
    // An instant is no wall time: the server sends the end as an event's.
    [
      "an end as an RFC 3339 instant",
      { ...NOTICE, visible_until: "2026-10-22T04:00:00Z" },
    ],
    ["an end with a T", { ...NOTICE, visible_until: "2026-10-22T06:00:00" }],
    [
      "an end that names no day",
      { ...NOTICE, visible_until: "2026-02-30 08:00:00" },
    ],
    [
      "an end without seconds",
      { ...NOTICE, visible_until: "2026-10-22 06:00" },
    ],
    ["an end that is no text", { ...NOTICE, visible_until: 1_792_641_600 }],
    ["no version", { ...NOTICE, version: undefined }],
    ["an empty version", { ...NOTICE, version: "" }],
    ["a deletion that is none", { ...NOTICE, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...NOTICE, deleted: null }],
  ])("refuses %s", (_what, value) => {
    expect(parseNotice(value)).toBeUndefined()
  })
})

describe("noticeRequest", () => {
  it("takes the four writable fields as typed, and nothing else", () => {
    expect(noticeRequest({ ...NOTICE, message: " Zárva ", extra: 1 })).toEqual({
      message: " Zárva ",
      link: NOTICE.link,
      priority: NOTICE.priority,
      visible_until: NOTICE.visible_until,
    })
  })

  it("sends the wall time that the form holds, unconverted", () => {
    // The server converts it, a time of the repeated autumn hour and one
    // that the spring change skips included (ADR 0010 point 6).
    for (const wall of [
      "2026-12-24 12:00:00",
      "2026-10-25 02:30:00",
      "2026-03-29 02:30:00",
    ]) {
      expect(noticeRequest({ visible_until: wall }).visible_until).toBe(wall)
    }
  })

  it("sends an emptied message as empty, and an emptied link, priority and end as none", () => {
    expect(
      noticeRequest({
        message: null,
        link: null,
        priority: "urgent",
        visible_until: undefined,
      })
    ).toEqual({ message: "", link: null, priority: null, visible_until: null })
    // The date and time input holds `""` once the editor empties it.
    expect(noticeRequest({ visible_until: "" }).visible_until).toBeNull()
    expect(noticeRequest({ visible_until: null }).visible_until).toBeNull()
  })
})

describe("the notices' handlers", () => {
  it("read, save, take the steps of the trash and read the history", () => {
    const methods = Object.keys(createNoticeHandlers())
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
      "getRevisionFields",
    ]) {
      expect(methods).toContain(method)
    }
  })

  it("move a notice to the trash, back, and away for good", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>((target, init) =>
      Promise.resolve(
        init?.method === "POST" && String(target).endsWith("/purge")
          ? new Response(null, { status: 204 })
          : Response.json(NOTICE)
      )
    )
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [NOTICES_RESOURCE]: createNoticeHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.delete(NOTICES_RESOURCE, { id: 4, previousData: NOTICE })
    ).resolves.toEqual({ data: NOTICE })
    await expect(data.restore(NOTICES_RESOURCE, { id: 4 })).resolves.toEqual({
      data: NOTICE,
    })
    await data.purge(NOTICES_RESOURCE, { id: 4 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${NOTICES_PATH}/4`],
      ["POST", `/api/admin${NOTICES_PATH}/4/restore`],
      ["POST", `/api/admin${NOTICES_PATH}/4/purge`],
    ])
  })

  it.each([
    ["trashMany", `/api/admin${NOTICES_PATH}/delete`],
    ["restoreMany", `/api/admin${NOTICES_PATH}/restore`],
  ] as const)(
    "send %s with the ids, and return what became of each",
    async (method, path) => {
      const records = [4, 5].map((id) => ({ resource: NOTICES_RESOURCE, id }))
      const gone = {
        error: "not_found",
        field: null,
        params: {},
        description: "Not found",
      }
      const results = [
        { ...records[0], refusal: null },
        { ...records[1], refusal: gone },
      ]
      const { provider: data, fetch } = provider({ results })
      await expect(
        data[method](NOTICES_RESOURCE, { records })
      ).resolves.toEqual({ data: results })
      const [url, init] = fetch.mock.calls[0] ?? []
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [4, 5] }),
      ])
    }
  )

  it("read a page of the trash with when and by whom each was deleted", async () => {
    const trashed = { ...NOTICE, deleted: DELETED }
    const { provider: data, fetch } = provider({ data: [trashed], total: 1 })
    await expect(
      data.getList(NOTICES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "id", order: "DESC" },
        filter: { trashed: true },
      })
    ).resolves.toEqual({ data: [trashed], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${NOTICES_PATH}?page=1&perPage=25&sort=id&order=DESC&trashed=true`
    )
  })

  it("create a notice with exactly the request's members", async () => {
    const { provider: data, fetch } = provider(NOTICE)
    await expect(
      data.create(NOTICES_RESOURCE, {
        data: {
          message: " Az iskola holnap zárva tart. ",
          link: null,
          priority: "low",
          visible_until: "2026-10-22 06:00:00",
        },
      })
    ).resolves.toEqual({ data: NOTICE })
    const [target, init] = fetch.mock.calls[0] ?? []
    expect(String(target)).toBe(`/api/admin${NOTICES_PATH}`)
    expect(init?.method).toBe("POST")
    expect(JSON.parse(String(init?.body))).toEqual({
      message: " Az iskola holnap zárva tart. ",
      link: null,
      priority: "low",
      visible_until: "2026-10-22 06:00:00",
    })
  })

  it("update a notice with its fields and the version that the form read", async () => {
    const { provider: data, fetch } = provider(NOTICE)
    await data.update(NOTICES_RESOURCE, {
      id: 4,
      data: { ...NOTICE, message: "Holnap nyitva" },
      previousData: NOTICE,
    })
    const [target, init] = fetch.mock.calls[0] ?? []
    expect(String(target)).toBe(`/api/admin${NOTICES_PATH}/4`)
    expect(init?.method).toBe("PUT")
    expect(JSON.parse(String(init?.body))).toEqual({
      message: "Holnap nyitva",
      link: NOTICE.link,
      priority: NOTICE.priority,
      visible_until: NOTICE.visible_until,
      version: NOTICE.version,
    })
  })

  it("read a page of /api/admin/notices, the newest first, with the search", async () => {
    const { provider: data, fetch } = provider({ data: [NOTICE], total: 1 })
    await expect(
      data.getList(NOTICES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "id", order: "DESC" },
        filter: { q: "zárva" },
      })
    ).resolves.toEqual({ data: [NOTICE], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${NOTICES_PATH}?page=1&perPage=25&sort=id&order=DESC&q=z%C3%A1rva`
    )
  })

  it("read one notice, and refuse an answer that is no notice", async () => {
    const { provider: data, fetch } = provider(NOTICE)
    await expect(data.getOne(NOTICES_RESOURCE, { id: 4 })).resolves.toEqual({
      data: NOTICE,
    })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(`/api/admin${NOTICES_PATH}/4`)
    const { provider: broken } = provider({ ...NOTICE, priority: "urgent" })
    await expect(broken.getOne(NOTICES_RESOURCE, { id: 4 })).rejects.toThrow()
  })

  it("read several notices by id", async () => {
    const { provider: data, fetch } = provider({ data: [NOTICE], total: 1 })
    await expect(
      data.getMany(NOTICES_RESOURCE, { ids: [4, "4", "abc"] })
    ).resolves.toEqual({ data: [NOTICE] })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${NOTICES_PATH}?perPage=100&id=4`
    )
  })
})
