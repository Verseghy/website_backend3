// @vitest-environment node
/**
 * The handler of a list's hand-set order (`./list-order-handlers.ts`, ADR
 * 0082), driven through backend3's data provider against a `fetch` stub that
 * answers as `POST /api/admin/<resource>/<id>/move` does: the moved record.
 */
import { HttpError } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"

import { DataProviderConfigError, createDataProvider } from "./data-provider"
import { UnreadableAnswerError } from "./list-handlers"
import { createListOrderHandlers } from "./list-order-handlers"

/** The probe resource's row: a record with its place and a name. */
interface ProbeRow {
  readonly id: number
  readonly position: number
  readonly name: string
}

/** The probe at its new place. */
const MOVED: ProbeRow = { id: 2, position: 0, name: "Második" }

/**
 * Reads a probe row, with exactly the members of {@link ProbeRow}.
 *
 * @param value - an answer's body.
 * @returns the row, or `undefined`.
 */
function parseProbe(value: unknown): ProbeRow | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined
  }
  const { id, position, name } = value as Record<string, unknown>
  return typeof id === "number" &&
    typeof position === "number" &&
    typeof name === "string"
    ? { id, position, name }
    : undefined
}

/**
 * The provider with the probe resource's move over one canned answer.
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
        probes: createListOrderHandlers({
          path: "/probes",
          parseRow: parseProbe,
        }),
      },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

describe("moveInList", () => {
  it("posts { index } to <path>/<id>/move and answers the moved record with only its binding's members", async () => {
    const { fetch, provider: data } = provider(200, { ...MOVED, secret: "x" })
    await expect(
      data.moveInList("probes", { id: 2, index: 0 })
    ).resolves.toEqual({ data: MOVED })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/2/move",
      expect.objectContaining({ method: "POST" })
    )
    expect(JSON.parse(String(fetch.mock.calls[0][1]?.body))).toEqual({
      index: 0,
    })
  })

  it("takes an id given as text, as ra-core's routes give it", async () => {
    const { fetch, provider: data } = provider(200, MOVED)
    await expect(
      data.moveInList("probes", { id: "2", index: 0 })
    ).resolves.toEqual({ data: MOVED })
    expect(fetch.mock.calls[0][0]).toBe("/api/admin/probes/2/move")
  })

  it.each(["abc", "0", "-1", "1.5"])(
    "rejects the id %j, which cannot name a record, as not found without a request",
    async (id) => {
      const { fetch, provider: data } = provider(200, MOVED)
      const error = await data
        .moveInList("probes", { id, index: 0 })
        .catch((e: unknown) => e)
      expect(error).toBeInstanceOf(HttpError)
      expect(error).toMatchObject({ status: 404, message: "errors.not_found" })
      expect(fetch).not.toHaveBeenCalled()
    }
  )

  it("rejects a refusal with the envelope's Hungarian message", async () => {
    const { provider: data } = provider(404, {
      error: "not_found",
      description: "English text",
      field: null,
      params: {},
    })
    const error = await data
      .moveInList("probes", { id: 2, index: 0 })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(HttpError)
    expect(error).toMatchObject({ status: 404, message: "errors.not_found" })
  })

  it.each([
    ["another record", { ...MOVED, id: 3 }],
    ["a row of another shape", { id: 2, position: "0", name: "x" }],
    ["the list instead of the record", { data: [MOVED], total: 1 }],
    ["no body", null],
  ])("rejects %s as an unreadable answer", async (_what, body) => {
    const { provider: data } = provider(200, body)
    const error = await data
      .moveInList("probes", { id: 2, index: 0 })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(UnreadableAnswerError)
    expect(error).toMatchObject({
      message: "ra.notification.http_error",
      url: "/api/admin/probes/2/move",
    })
  })

  it.each(["", "probes", "//evil.example"])(
    "refuses the path %j with an actionable message",
    (path) => {
      expect(() =>
        createListOrderHandlers({ path, parseRow: parseProbe })
      ).toThrow(DataProviderConfigError)
    }
  )
})
