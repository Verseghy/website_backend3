// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  ACTIVITY_RESOURCE,
  createActivityHandlers,
  parseLogActor,
  parseLogEntry,
} from "./activity-handlers"

/** A changed label, as the server sends its entry. */
const ENTRY = {
  id: 9,
  occurred_at: "2026-11-15T08:30:00Z",
  action: "update",
  actor: { kind: "system" },
  changed_fields: ["name"],
  revision_no: 2,
  parent_change: null,
  entity_type: "labels",
  entity_id: 7,
  label: "Sport",
  record_state: "live",
  old_path: null,
  new_path: null,
  client_address: null,
}

/** An account of the filter. */
const ACTOR = { id: 5, name: "Próba Szerkesztő", active: false }

/**
 * The real provider with the log over one canned answer.
 *
 * @param body - the answer's body.
 * @returns the provider and the `fetch` stub.
 */
function answering(body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(
    async () => new Response(JSON.stringify(body), { status: 200 })
  )
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [ACTIVITY_RESOURCE]: createActivityHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

describe("the activity log's handlers", () => {
  it("list the entries with the filters as the server names them", async () => {
    const { provider, fetch } = answering({
      data: [{ ...ENTRY, request_id: "keres-1" }],
      total: 40,
    })
    await expect(
      provider.getList(ACTIVITY_RESOURCE, {
        pagination: { page: 2, perPage: 25 },
        sort: { field: "occurred_at", order: "DESC" },
        filter: { actor: "system", entity_id: 7 },
      })
    ).resolves.toEqual({ data: [ENTRY], total: 40 })
    expect(fetch.mock.calls[0][0]).toBe(
      "/api/admin/activity?page=2&perPage=25&sort=occurred_at&order=DESC&actor=system&entity_id=7"
    )
  })

  it("read the accounts of the filter without a parameter", async () => {
    const { provider, fetch } = answering({ data: [ACTOR], total: 1 })
    await expect(provider.getActors(ACTIVITY_RESOURCE, {})).resolves.toEqual({
      data: [ACTOR],
      total: 1,
    })
    expect(fetch.mock.calls[0][0]).toBe("/api/admin/activity/actors")
  })

  it.each([
    { entity_type: null, entity_id: null, label: null, record_state: null },
    { old_path: "a/x.pdf", new_path: "b/x.pdf" },
    { record_state: "trashed" },
    { record_state: "purged", revision_no: null },
    { action: "login", client_address: "2001:db8::7" },
    {
      action: "reorder",
      entity_type: "menu_items",
      changed_fields: [],
      revision_no: null,
      parent_change: {
        old_parent: null,
        new_parent: { id: 4, name: "Rólunk" },
      },
    },
  ])("accept an entry with %j", (change) => {
    const entry = { ...ENTRY, ...change }
    expect(parseLogEntry(entry)).toEqual(entry)
  })

  it.each([
    { action: "unknown" },
    { entity_type: undefined },
    { entity_id: "7" },
    { label: 7 },
    { record_state: "gone" },
    { record_state: "toString" },
    { old_path: undefined },
    { new_path: 1 },
    { client_address: undefined },
    { parent_change: undefined },
    { parent_change: { old_parent: { id: 4, name: "Rólunk" } } },
  ])("refuse an entry with %j", (change) => {
    expect(parseLogEntry({ ...ENTRY, ...change })).toBeUndefined()
  })

  it.each([
    null,
    { ...ACTOR, id: "5" },
    { ...ACTOR, name: null },
    { ...ACTOR, active: undefined },
  ])("refuse the account %j", (value) => {
    expect(parseLogActor(value)).toBeUndefined()
  })
})
