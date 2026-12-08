// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  TRASH_RESOURCE,
  createGlobalTrashHandlers,
  parseTrashRow,
} from "./global-trash-handlers"

/** A trashed label and a trashed person, as the server sends them. */
const DELETED = { at: "2026-11-15T08:30:00Z", by: { kind: "system" } }
const LABEL = { resource: "labels", id: 7, label: "Sport", deleted: DELETED }
const PERSON = { resource: "users", id: 7, label: null, deleted: DELETED }

/** The envelope of a refused record. */
const REFUSAL = {
  error: "label.restore_name_taken",
  description: "d",
  field: null,
  params: { name: "SPORT" },
}

/** Two records with the same id, which only their types tell apart. */
const RECORDS = [
  { resource: "labels", id: 7 },
  { resource: "users", id: 7 },
]

/**
 * The real provider with the global trash over one canned answer.
 *
 * @param body - the answer's body.
 * @param status - its status.
 * @returns the provider and the `fetch` stub.
 */
function answering(body: unknown, status = 200) {
  const fetch = vi.fn<typeof globalThis.fetch>(
    async () => new Response(JSON.stringify(body), { status })
  )
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [TRASH_RESOURCE]: createGlobalTrashHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

describe("the global trash's list", () => {
  it("gives each record a row id of its own", async () => {
    const { provider, fetch } = answering({ data: [LABEL, PERSON], total: 9 })
    await expect(
      provider.getList(TRASH_RESOURCE, {
        pagination: { page: 2, perPage: 25 },
        sort: { field: "deleted_at", order: "DESC" },
        filter: {},
      })
    ).resolves.toEqual({
      data: [
        { ...LABEL, id: "labels/7", recordId: 7 },
        { ...PERSON, id: "users/7", recordId: 7 },
      ],
      total: 9,
    })
    expect(fetch.mock.calls[0][0]).toBe(
      "/api/admin/trash?page=2&perPage=25&sort=deleted_at&order=DESC"
    )
  })

  it.each([
    null,
    { ...LABEL, resource: 1 },
    { ...LABEL, id: "7" },
    { ...LABEL, label: undefined },
    { ...LABEL, deleted: undefined },
  ])("refuses the row %j", (value) => {
    expect(parseTrashRow(value)).toBeUndefined()
  })
})

describe("the global trash's steps", () => {
  it("send the records' types and ids only, and return what became of each", async () => {
    const { provider, fetch } = answering({
      results: [
        { ...RECORDS[0], refusal: REFUSAL },
        { ...RECORDS[1], refusal: null },
      ],
    })
    const records = RECORDS.map((record) => ({ ...record, label: "Sport" }))
    for (const step of ["restore", "purge"] as const) {
      await expect(
        provider[`${step}Many`](TRASH_RESOURCE, { records })
      ).resolves.toEqual({
        data: [
          { ...RECORDS[0], refusal: REFUSAL },
          { ...RECORDS[1], refusal: null },
        ],
      })
      const [url, init] = fetch.mock.calls.at(-1)!
      expect([init?.method, url]).toEqual(["POST", `/api/admin/trash/${step}`])
      expect(JSON.parse(String(init?.body))).toEqual({ records: RECORDS })
    }
  })

  it("reject an answer that does not say what became of each record", async () => {
    const done = RECORDS.map((record) => ({ ...record, refusal: null }))
    for (const body of [
      null,
      {},
      { results: "x" },
      { results: [done[0]] },
      { results: [done[1], done[0]] },
      { results: [done[0], { ...done[1], refusal: "not_found" }] },
      { results: [done[0], RECORDS[1]] },
    ]) {
      await expect(
        answering(body).provider.purgeMany(TRASH_RESOURCE, { records: RECORDS })
      ).rejects.toThrow("ra.notification.http_error")
    }
  })

  it("reject a refused request", async () => {
    const forbidden = { ...REFUSAL, error: "forbidden", params: {} }
    await expect(
      answering(forbidden, 403).provider.restoreMany(TRASH_RESOURCE, {
        records: RECORDS,
      })
    ).rejects.toMatchObject({ message: "errors.forbidden", status: 403 })
  })
})
