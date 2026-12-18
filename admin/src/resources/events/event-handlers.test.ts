// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  EVENTS_PATH,
  EVENTS_RESOURCE,
  createEventHandlers,
  eventRequest,
  parseEvent,
} from "./event-handlers"

/** An invented event, as the server answers it. */
const EVENT = {
  id: 7,
  title: "Őszi próbatúra",
  description: "Háromnapos kirándulás",
  color: "#FDD835",
  starts_at: "2026-10-24 19:00:00",
  ends_at: "2026-10-26 18:00:00",
  version: "2026-12-11T08:00:00.000001Z",
}

/** How the list of the trash sends when and by whom an event was deleted. */
const DELETED = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: "Próba Titkár", active: true },
}

/**
 * A provider of the events over a `fetch` that answers `body`.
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
      resources: { [EVENTS_RESOURCE]: createEventHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

describe("parseEvent", () => {
  it("reads an event with exactly the binding's fields", () => {
    expect(parseEvent({ ...EVENT, created_by: 1 })).toEqual(EVENT)
    const whole_day = {
      ...EVENT,
      description: null,
      color: "#43a047",
      starts_at: "2026-12-01 00:00:00",
      ends_at: "2026-12-01 23:59:00",
    }
    expect(parseEvent(whole_day)).toEqual(whole_day)
  })

  it("reads a row of the trash with its deletion", () => {
    const trashed = { ...EVENT, deleted: DELETED }
    expect(parseEvent(trashed)).toEqual(trashed)
    const by_system = {
      ...EVENT,
      deleted: { ...DELETED, by: { kind: "system" } },
    }
    expect(parseEvent(by_system)).toEqual(by_system)
  })

  it("takes an end that reads earlier than the start, as in the repeated autumn hour", () => {
    // 02:45 summer time, then 02:15 winter time: the server keeps the order
    // on the stored instants (ADR 0010).
    const autumn = {
      ...EVENT,
      starts_at: "2026-10-25 02:45:00",
      ends_at: "2026-10-25 02:15:00",
    }
    expect(parseEvent(autumn)).toEqual(autumn)
  })

  it.each([
    ["no object", "esemény"],
    ["null", null],
    ["an array", [EVENT]],
    ["an id as text", { ...EVENT, id: "7" }],
    ["id 0", { ...EVENT, id: 0 }],
    ["no title", { ...EVENT, title: undefined }],
    ["a title that is no text", { ...EVENT, title: 1 }],
    ["no description", { ...EVENT, description: undefined }],
    ["a description that is no text", { ...EVENT, description: false }],
    // A colour goes into an element's style.
    ["a colour that is no #rrggbb", { ...EVENT, color: "red" }],
    ["no colour", { ...EVENT, color: undefined }],
    ["no start", { ...EVENT, starts_at: undefined }],
    ["a start as an instant", { ...EVENT, starts_at: "2026-10-24T17:00:00Z" }],
    ["a start without seconds", { ...EVENT, starts_at: "2026-10-24 19:00" }],
    ["no end", { ...EVENT, ends_at: null }],
    ["an end that names no day", { ...EVENT, ends_at: "2026-02-30 08:00:00" }],
    ["no version", { ...EVENT, version: undefined }],
    ["an empty version", { ...EVENT, version: "" }],
    ["a version that is no text", { ...EVENT, version: 1 }],
    ["a deletion that is none", { ...EVENT, deleted: { at: "tegnap" } }],
    ["a deletion that is null", { ...EVENT, deleted: null }],
    [
      "a deletion by nobody",
      { ...EVENT, deleted: { at: DELETED.at, by: { kind: "user" } } },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parseEvent(value)).toBeUndefined()
  })
})

describe("eventRequest", () => {
  it("takes the five writable fields as typed, and nothing else", () => {
    expect(eventRequest({ ...EVENT, title: " Túra ", extra: 1 })).toEqual({
      title: " Túra ",
      description: EVENT.description,
      color: EVENT.color,
      starts_at: EVENT.starts_at,
      ends_at: EVENT.ends_at,
    })
  })

  it("sends the wall times as the form holds them, unconverted", () => {
    // A legacy picker second, and a time that only the server can refuse.
    const request = eventRequest({
      starts_at: "2026-03-29 02:30:00",
      ends_at: "2026-09-01 23:59:52",
    })
    expect(request.starts_at).toBe("2026-03-29 02:30:00")
    expect(request.ends_at).toBe("2026-09-01 23:59:52")
  })

  it("sends an emptied description as none and an emptied text as empty", () => {
    expect(
      eventRequest({
        title: null,
        description: null,
        color: null,
        starts_at: null,
        ends_at: undefined,
      })
    ).toEqual({
      title: "",
      description: null,
      color: "",
      starts_at: "",
      ends_at: "",
    })
  })
})

describe("the events' handlers", () => {
  it("read, save, take the steps of the trash and read the history", () => {
    const methods = Object.keys(createEventHandlers())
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

  it("move an event to the trash, back, and away for good", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>((target, init) =>
      Promise.resolve(
        init?.method === "POST" && String(target).endsWith("/purge")
          ? new Response(null, { status: 204 })
          : Response.json(EVENT)
      )
    )
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [EVENTS_RESOURCE]: createEventHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.delete(EVENTS_RESOURCE, { id: 7, previousData: EVENT })
    ).resolves.toEqual({ data: EVENT })
    await expect(data.restore(EVENTS_RESOURCE, { id: 7 })).resolves.toEqual({
      data: EVENT,
    })
    await data.purge(EVENTS_RESOURCE, { id: 7 })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${EVENTS_PATH}/7`],
      ["POST", `/api/admin${EVENTS_PATH}/7/restore`],
      ["POST", `/api/admin${EVENTS_PATH}/7/purge`],
    ])
  })

  it.each([
    ["trashMany", `/api/admin${EVENTS_PATH}/delete`],
    ["restoreMany", `/api/admin${EVENTS_PATH}/restore`],
  ] as const)(
    "send %s with the ids, and return what became of each",
    async (method, path) => {
      const records = [7, 8].map((id) => ({ resource: EVENTS_RESOURCE, id }))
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
      await expect(data[method](EVENTS_RESOURCE, { records })).resolves.toEqual(
        { data: results }
      )
      const [url, init] = fetch.mock.calls[0] ?? []
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 8] }),
      ])
    }
  )

  it("read a page of the trash with when and by whom each was deleted", async () => {
    const trashed = { ...EVENT, deleted: DELETED }
    const { provider: data, fetch } = provider({ data: [trashed], total: 1 })
    await expect(
      data.getList(EVENTS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "starts_at", order: "DESC" },
        filter: { trashed: true },
      })
    ).resolves.toEqual({ data: [trashed], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${EVENTS_PATH}?page=1&perPage=25&sort=starts_at&order=DESC&trashed=true`
    )
  })

  it("create an event with exactly the request's members", async () => {
    const { provider: data, fetch } = provider(EVENT)
    await expect(
      data.create(EVENTS_RESOURCE, {
        data: {
          title: " Őszi próbatúra ",
          description: "Háromnapos kirándulás",
          color: "#FDD835",
          starts_at: "2026-10-24 19:00:00",
          ends_at: "2026-10-26 18:00:00",
        },
      })
    ).resolves.toEqual({ data: EVENT })
    const [target, init] = fetch.mock.calls[0] ?? []
    expect(String(target)).toBe(`/api/admin${EVENTS_PATH}`)
    expect(init?.method).toBe("POST")
    expect(JSON.parse(String(init?.body))).toEqual({
      title: " Őszi próbatúra ",
      description: "Háromnapos kirándulás",
      color: "#FDD835",
      starts_at: "2026-10-24 19:00:00",
      ends_at: "2026-10-26 18:00:00",
    })
  })

  it("update an event with its fields and the version that the form read", async () => {
    const { provider: data, fetch } = provider(EVENT)
    await data.update(EVENTS_RESOURCE, {
      id: 7,
      data: { ...EVENT, title: "Téli próbatúra" },
      previousData: EVENT,
    })
    const [target, init] = fetch.mock.calls[0] ?? []
    expect(String(target)).toBe(`/api/admin${EVENTS_PATH}/7`)
    expect(init?.method).toBe("PUT")
    expect(JSON.parse(String(init?.body))).toEqual({
      title: "Téli próbatúra",
      description: EVENT.description,
      color: EVENT.color,
      starts_at: EVENT.starts_at,
      ends_at: EVENT.ends_at,
      version: EVENT.version,
    })
  })

  it("read a page of /api/admin/events by start, the latest first", async () => {
    const { provider: data, fetch } = provider({ data: [EVENT], total: 1 })
    await expect(
      data.getList(EVENTS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "starts_at", order: "DESC" },
        filter: { q: "ősz" },
      })
    ).resolves.toEqual({ data: [EVENT], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${EVENTS_PATH}?page=1&perPage=25&sort=starts_at&order=DESC&q=%C5%91sz`
    )
  })

  it("read one event, and refuse an answer that is no event", async () => {
    const { provider: data, fetch } = provider(EVENT)
    await expect(data.getOne(EVENTS_RESOURCE, { id: 7 })).resolves.toEqual({
      data: EVENT,
    })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(`/api/admin${EVENTS_PATH}/7`)
    const { provider: broken } = provider({ ...EVENT, ends_at: "holnap" })
    await expect(broken.getOne(EVENTS_RESOURCE, { id: 7 })).rejects.toThrow()
  })

  it("read several events by id", async () => {
    const { provider: data, fetch } = provider({ data: [EVENT], total: 1 })
    await expect(
      data.getMany(EVENTS_RESOURCE, { ids: [7, "7", "abc"] })
    ).resolves.toEqual({ data: [EVENT] })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${EVENTS_PATH}?perPage=100&id=7`
    )
  })
})
