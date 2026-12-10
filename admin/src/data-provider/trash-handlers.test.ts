// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { parseLabel } from "@/resources/labels/label-handlers"

import { DataProviderConfigError, createDataProvider } from "./data-provider"
import { createTrashHandlers, parseDeletion } from "./trash-handlers"

const LABEL = {
  id: 7,
  name: "Ünnepség",
  color: "#1E88E5",
  version: "2026-11-30T08:00:00.000001Z",
}

/**
 * The real provider with the trash of `/labels` over one canned answer.
 *
 * @param answer - makes the answer; it may throw, as `fetch` does.
 * @returns the provider and the `fetch` stub.
 */
function provider(answer: () => Response) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () => answer())
  return {
    fetch,
    provider: createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: {
        labels: createTrashHandlers({ path: "/labels", parseRow: parseLabel }),
      },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

/** A provider whose every answer is `body` with `status`. */
const answering = (body: unknown, status = 200) =>
  provider(() => new Response(JSON.stringify(body), { status }))

/** The three steps of label `id`, each as a call. */
const steps = (
  data: ReturnType<typeof provider>["provider"],
  id: number | string
) => [
  () => data.delete("labels", { id }),
  () => data.restore("labels", { id }),
  () => data.purge("labels", { id }),
]

describe("createTrashHandlers", () => {
  it("sends each step to its route without a body, and returns the record", async () => {
    const { provider: data, fetch } = answering({ ...LABEL, extra: 1 })
    const [remove, restore] = steps(data, "7")
    await expect(remove()).resolves.toEqual({ data: LABEL })
    await expect(restore()).resolves.toEqual({ data: LABEL })
    expect(
      fetch.mock.calls.map(([url, init]) => [init?.method, url, init?.body])
    ).toEqual([
      ["DELETE", "/api/admin/labels/7", undefined],
      ["POST", "/api/admin/labels/7/restore", undefined],
    ])
  })

  it("returns a purged record's id, which the empty 204 does not have", async () => {
    const { provider: data, fetch } = provider(
      () => new Response(null, { status: 204 })
    )
    await expect(data.purge("labels", { id: 7 })).resolves.toEqual({
      data: { id: 7 },
    })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/labels/7/purge",
      expect.objectContaining({ method: "POST" })
    )
  })

  it("rejects a refusal with its message, its status and its values", async () => {
    const body = {
      error: "label.restore_name_taken",
      description: "d",
      field: null,
      params: { name: "ÜNNEPSÉG" },
    }
    const { provider: data } = answering(body, 409)
    for (const step of steps(data, 7)) {
      await expect(step()).rejects.toMatchObject({
        message: "errors.label.restore_name_taken",
        status: 409,
        body: { params: { name: "ÜNNEPSÉG" } },
      })
    }
  })

  it("rejects a failed request and an answer that is no record", async () => {
    const offline = provider(() => {
      throw new TypeError("Failed to fetch")
    })
    for (const step of steps(offline.provider, 7)) {
      await expect(step()).rejects.toThrow("ra.notification.http_error")
    }
    const [remove, restore] = steps(answering({ id: 7 }).provider, 7)
    await expect(remove()).rejects.toThrow("ra.notification.http_error")
    await expect(restore()).rejects.toThrow("ra.notification.http_error")
  })

  it("answers 404 without a request for an id that names no record", async () => {
    const { provider: data, fetch } = answering(LABEL)
    for (const step of steps(data, "x")) {
      await expect(step()).rejects.toMatchObject({ status: 404 })
    }
    expect(fetch).not.toHaveBeenCalled()
  })

  it("sends the ids of several records, and returns what became of each", async () => {
    const refusal = {
      error: "not_found",
      description: "d",
      field: null,
      params: {},
    }
    const data = [
      { resource: "labels", id: 8, refusal },
      { resource: "labels", id: 7, refusal: null },
    ]
    const { provider: labels, fetch } = answering({ results: data })
    const records = data.map(({ resource, id }) => ({ resource, id }))
    for (const [method, route] of [
      ["trashMany", "delete"],
      ["restoreMany", "restore"],
    ] as const) {
      await expect(labels[method]("labels", { records })).resolves.toEqual({
        data,
      })
      const [url, init] = fetch.mock.calls.at(-1)!
      expect([init?.method, url]).toEqual([
        "POST",
        `/api/admin/labels/${route}`,
      ])
      expect(JSON.parse(String(init?.body))).toEqual({ ids: [8, 7] })
      // An answer about other records does not say what became of these.
      await expect(
        labels[method]("labels", { records: records.toReversed() })
      ).rejects.toThrow("ra.notification.http_error")
    }
  })

  it("refuses a path that could leave the admin's origin", () => {
    expect(() =>
      createTrashHandlers({ path: "//example.test", parseRow: parseLabel })
    ).toThrow(DataProviderConfigError)
  })
})

describe("parseDeletion", () => {
  const at = "2026-11-15T08:30:00Z"

  it("keeps only the members of the binding", () => {
    expect(
      parseDeletion({ at, by: { kind: "system", id: 1 }, reason: "x" })
    ).toEqual({ at, by: { kind: "system" } })
  })

  it.each([
    null,
    at,
    { at },
    { by: { kind: "system" } },
    { at: "tegnap", by: { kind: "system" } },
    { at, by: { kind: "robot" } },
  ])("refuses %j", (value) => {
    expect(parseDeletion(value)).toBeUndefined()
  })
})
