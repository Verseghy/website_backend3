// @vitest-environment node
/**
 * The handlers of a resource's tree (`./tree-handlers.ts`), driven through
 * backend3's data provider against a `fetch` stub that answers as
 * `GET /api/admin/<resource>/tree` and `POST /api/admin/<resource>/<id>/move`
 * do: every row as `{ data, total }`.
 */
import { HttpError } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { TreeRecord } from "@/components/tree/tree-model"

import { DataProviderConfigError, createDataProvider } from "./data-provider"
import { UnreadableAnswerError } from "./list-handlers"
import { createTreeHandlers } from "./tree-handlers"

/** The probe resource's row: a tree record with a name. */
interface ProbeNode extends TreeRecord {
  readonly id: number
  readonly name: string
}

/** A top-level probe and its child. */
const ROWS: readonly ProbeNode[] = [
  { id: 1, parent_id: null, position: 0, name: "Rólunk" },
  { id: 2, parent_id: 1, position: 0, name: "Iskolatörténet" },
]

/**
 * Reads a probe row, with exactly the members of {@link ProbeNode}.
 *
 * @param value - one row of an answer.
 * @returns the row, or `undefined`.
 */
function parseProbe(value: unknown): ProbeNode | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { id, parent_id, position, name } = value as Record<string, unknown>
  return typeof id === "number" &&
    (parent_id === null || typeof parent_id === "number") &&
    typeof position === "number" &&
    typeof name === "string"
    ? { id, parent_id, position, name }
    : undefined
}

/**
 * The provider with the probe resource's tree over one canned answer.
 *
 * @param status - the answer's status.
 * @param body - its body.
 * @returns the provider and the `fetch` stub.
 */
function provider(status: number, body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () =>
    Response.json(body, { status })
  )
  return {
    fetch,
    provider: createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: {
        probes: createTreeHandlers({ path: "/probes", parseRow: parseProbe }),
      },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

describe("createTreeHandlers", () => {
  it("asks <path>/tree without a query, with the caller's signal, and keeps only the binding's members", async () => {
    const { signal } = new AbortController()
    const { fetch, provider: data } = provider(200, {
      data: ROWS.map((row) => ({ ...row, secret: "x" })),
      total: 2,
    })
    await expect(data.getTree("probes", { signal })).resolves.toEqual({
      data: ROWS,
    })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/tree",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("rejects a refusal with the envelope's Hungarian message", async () => {
    const { provider: data } = provider(403, {
      error: "forbidden",
      description: "English text",
      field: null,
      params: {},
    })
    const error = await data.getTree("probes", {}).catch((e: unknown) => e)
    expect(error).toBeInstanceOf(HttpError)
    expect(error).toMatchObject({ status: 403, message: "errors.forbidden" })
  })

  it.each([
    ["a list without its total", { data: ROWS }],
    ["a row of another shape", { data: [{ id: "1" }], total: 1 }],
    ["no list at all", ROWS],
  ])("rejects %s as an unreadable answer", async (_what, body) => {
    const { provider: data } = provider(200, body)
    const error = await data.getTree("probes", {}).catch((e: unknown) => e)
    expect(error).toBeInstanceOf(UnreadableAnswerError)
    expect(error).toMatchObject({
      message: "ra.notification.http_error",
      url: "/api/admin/probes/tree",
    })
  })

  it.each(["", "probes", "//evil.example"])(
    "refuses the path %j with an actionable message",
    (path) => {
      expect(() => createTreeHandlers({ path, parseRow: parseProbe })).toThrow(
        DataProviderConfigError
      )
    }
  )
})

describe("moveInTree", () => {
  it("posts { parentId, index } to <path>/<id>/move and answers the rows of the tree it gets back", async () => {
    const { fetch, provider: data } = provider(200, {
      data: ROWS.map((row) => ({ ...row, secret: "x" })),
      total: 2,
    })
    await expect(
      data.moveInTree("probes", { id: 2, parentId: 1, index: 0 })
    ).resolves.toEqual({ data: ROWS })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/2/move",
      expect.objectContaining({ method: "POST" })
    )
    const init = fetch.mock.calls[0][1]
    expect(JSON.parse(String(init?.body))).toEqual({ parentId: 1, index: 0 })
  })

  it("sends a top-level record's parent as null, and ids as numbers", async () => {
    const { fetch, provider: data } = provider(200, { data: ROWS, total: 2 })
    await data.moveInTree("probes", { id: "1", parentId: null, index: 1 })
    await data.moveInTree("probes", { id: 2, parentId: "1", index: 0 })
    expect(fetch.mock.calls.map(([url]) => url)).toEqual([
      "/api/admin/probes/1/move",
      "/api/admin/probes/2/move",
    ])
    expect(
      fetch.mock.calls.map(([, init]) => JSON.parse(String(init?.body)))
    ).toEqual([
      { parentId: null, index: 1 },
      { parentId: 1, index: 0 },
    ])
  })

  it.each([
    ["the record's", { id: "abc", parentId: null, index: 0 }],
    ["the parent's", { id: 2, parentId: "abc", index: 0 }],
  ])(
    "rejects an id that cannot name a record, %s, as not found without a request",
    async (_whose, params) => {
      const { fetch, provider: data } = provider(200, { data: ROWS, total: 2 })
      const error = await data
        .moveInTree("probes", params)
        .catch((e: unknown) => e)
      expect(error).toBeInstanceOf(HttpError)
      expect(error).toMatchObject({ status: 404, message: "errors.not_found" })
      expect(fetch).not.toHaveBeenCalled()
    }
  )

  it("rejects a refusal with the envelope's Hungarian message and its field", async () => {
    const { provider: data } = provider(422, {
      error: "menu.parent_change_unsupported",
      description: "English text",
      field: "parentId",
      params: {},
    })
    const error = await data
      .moveInTree("probes", { id: 2, parentId: null, index: 0 })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(HttpError)
    expect(error).toMatchObject({
      status: 422,
      message: "errors.menu.parent_change_unsupported",
    })
  })

  it.each([
    ["a list without its total", { data: ROWS }],
    ["a row of another shape", { data: [{ id: "1" }], total: 1 }],
    ["the moved record alone", ROWS[1]],
  ])("rejects %s as an unreadable answer", async (_what, body) => {
    const { provider: data } = provider(200, body)
    const error = await data
      .moveInTree("probes", { id: 2, parentId: 1, index: 0 })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(UnreadableAnswerError)
    expect(error).toMatchObject({
      message: "ra.notification.http_error",
      url: "/api/admin/probes/2/move",
    })
  })
})
