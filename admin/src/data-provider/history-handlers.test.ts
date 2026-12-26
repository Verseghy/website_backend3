// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"

import { DataProviderConfigError, createDataProvider } from "./data-provider"
import {
  createHistoryHandlers,
  type HistoryHandlersOptions,
} from "./history-handlers"

const REVISION = {
  revision_no: 2,
  created_at: "2026-10-24T12:05:00Z",
  reason: "update",
  actor: { kind: "user", name: "Próba Szerkesztő", active: true },
}

const ENTRY = {
  id: 9,
  occurred_at: "2026-10-24T12:05:00Z",
  action: "delete",
  actor: { kind: "system" },
  changed_fields: [],
  revision_no: null,
  parent_change: null,
}

/** A menu item's move from Rólunk to the top level (ADR 0098). */
const MOVE = {
  ...ENTRY,
  action: "reorder",
  parent_change: {
    old_parent: { id: 4, name: "Rólunk" },
    new_parent: null,
  },
}

/**
 * The real provider with a history of `/labels` over one canned answer.
 *
 * @param body - the answer's body.
 * @param status - its status.
 * @param options - the options of the history's handlers.
 * @returns the provider and the `fetch` stub.
 */
function provider(
  body: unknown,
  status = 200,
  options?: HistoryHandlersOptions
) {
  const fetch = vi.fn<typeof globalThis.fetch>(() =>
    Promise.resolve(new Response(JSON.stringify(body), { status }))
  )
  return {
    fetch,
    provider: createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { labels: createHistoryHandlers("/labels", options) },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

describe("createHistoryHandlers", () => {
  it("asks for a page of each list with the caller's signal", async () => {
    const { signal } = new AbortController()
    const revisions = provider({ data: [REVISION], total: 30 })
    await expect(
      revisions.provider.getRevisions("labels", { id: "7", page: 2, signal })
    ).resolves.toEqual({ data: [REVISION], total: 30 })
    expect(revisions.fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/labels/7/revisions?page=2",
      expect.objectContaining({ method: "GET", signal })
    )

    const activity = provider({ data: [ENTRY], total: 1 })
    await expect(
      activity.provider.getActivity("labels", { id: 7, page: 1, signal })
    ).resolves.toEqual({ data: [ENTRY], total: 1 })
    expect(activity.fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/labels/7/activity?page=1",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("gives the address of an original body, only where the resource has one", async () => {
    const original = { ...REVISION, revision_no: 1, reason: "import_original" }
    const list = async (options?: HistoryHandlersOptions) => {
      const { provider: data } = provider(
        { data: [REVISION, original], total: 2 },
        200,
        options
      )
      return (await data.getRevisions("labels", { id: "7", page: 1 })).data
    }
    await expect(list({ hasRichText: true })).resolves.toEqual([
      REVISION,
      {
        ...original,
        originalHref: "/api/admin/labels/7/revisions/1/raw",
      },
    ])
    await expect(list()).resolves.toEqual([REVISION, original])
  })

  it("asks for the fields of one revision", async () => {
    const body = {
      revision_no: 2,
      fields: [
        { name: "name", value: null, purged_ids: [] },
        { name: "label_ids", value: [3, 1], purged_ids: [1] },
      ],
    }
    const { provider: data, fetch } = provider(body)
    await expect(
      data.getRevisionFields("labels", { id: 7, revisionNo: 2 })
    ).resolves.toEqual({ data: body })
    expect(fetch.mock.calls[0][0]).toBe("/api/admin/labels/7/revisions/2")
  })

  it("reads the reason of a rich-text body that the server refused, beside its empty copy", async () => {
    // research: DECISIONS R70 (D327)
    const body = {
      revision_no: 2,
      fields: [
        { name: "title", value: "Hírek", purged_ids: [] },
        {
          name: "content",
          value: "",
          purged_ids: [],
          refusal: "content_not_normalisable",
        },
      ],
    }
    const { provider: data } = provider(body)
    await expect(
      data.getRevisionFields("labels", { id: 7, revisionNo: 2 })
    ).resolves.toEqual({ data: body })
  })

  it("keeps only the members of the bindings", async () => {
    const extra = { email: "proba@example.test" }
    const { provider: data } = provider({
      data: [{ ...ENTRY, ...extra, actor: { kind: "system", ...extra } }],
      total: 1,
    })
    await expect(
      data.getActivity("labels", { id: 7, page: 1 })
    ).resolves.toEqual({ data: [ENTRY], total: 1 })
  })

  it("reads the parents of a move, a parent without a name and the top level", async () => {
    const extra = { position: 3 }
    const nameless = {
      ...MOVE,
      id: 10,
      parent_change: {
        old_parent: null,
        new_parent: { id: 12, name: null },
      },
    }
    const { provider: data } = provider({
      data: [
        {
          ...MOVE,
          parent_change: {
            ...MOVE.parent_change,
            ...extra,
            old_parent: { ...MOVE.parent_change.old_parent, ...extra },
          },
        },
        nameless,
      ],
      total: 2,
    })
    await expect(
      data.getActivity("labels", { id: 7, page: 1 })
    ).resolves.toEqual({ data: [MOVE, nameless], total: 2 })
  })

  it.each([
    null,
    { ...REVISION, revision_no: 0 },
    { ...REVISION, created_at: "tegnap" },
    { ...REVISION, reason: "toString" },
    { ...REVISION, reason: null },
    { ...REVISION, actor: null },
    { ...REVISION, actor: { kind: "robot" } },
    { ...REVISION, actor: { kind: "user", name: "Próba" } },
  ])("refuses the revision %j", async (row) => {
    const { provider: data } = provider({ data: [row], total: 1 })
    await expect(
      data.getRevisions("labels", { id: 7, page: 1 })
    ).rejects.toThrow("ra.notification.http_error")
  })

  it.each([
    null,
    { ...ENTRY, id: "9" },
    { ...ENTRY, occurred_at: null },
    { ...ENTRY, action: "explode" },
    { ...ENTRY, actor: undefined },
    { ...ENTRY, changed_fields: [1] },
    { ...ENTRY, changed_fields: "name" },
    { ...ENTRY, revision_no: undefined },
    { ...ENTRY, parent_change: undefined },
    { ...ENTRY, parent_change: "Rólunk" },
    { ...MOVE, parent_change: { old_parent: null } },
    { ...MOVE, parent_change: { old_parent: 4, new_parent: null } },
    {
      ...MOVE,
      parent_change: {
        old_parent: { id: "4", name: "Rólunk" },
        new_parent: null,
      },
    },
    { ...MOVE, parent_change: { old_parent: { id: 4 }, new_parent: null } },
    {
      ...MOVE,
      parent_change: { old_parent: { id: 4, name: 7 }, new_parent: null },
    },
  ])("refuses the entry %j", async (row) => {
    const { provider: data } = provider({ data: [row], total: 1 })
    await expect(
      data.getActivity("labels", { id: 7, page: 1 })
    ).rejects.toThrow("ra.notification.http_error")
  })

  it.each([
    null,
    { revision_no: 3, fields: [] },
    { revision_no: 2, fields: {} },
    { revision_no: 2, fields: [{ name: 1, value: 1, purged_ids: [] }] },
    { revision_no: 2, fields: [{ name: "name", purged_ids: [] }] },
    { revision_no: 2, fields: [{ name: "name", value: 1 }] },
    { revision_no: 2, fields: [{ name: "a", value: 1, purged_ids: ["1"] }] },
    // A refusal is one of the four reasons, and only beside the empty body.
    {
      revision_no: 2,
      fields: [
        { name: "content", value: "", purged_ids: [], refusal: "too_big" },
      ],
    },
    {
      revision_no: 2,
      fields: [{ name: "content", value: "", purged_ids: [], refusal: null }],
    },
    {
      revision_no: 2,
      fields: [
        {
          name: "content",
          value: "<p>Hír</p>",
          purged_ids: [],
          refusal: "content_too_deep",
        },
      ],
    },
    {
      revision_no: 2,
      fields: [
        {
          name: "content",
          value: null,
          purged_ids: [],
          refusal: "content_too_deep",
        },
      ],
    },
  ])("refuses the fields %j of revision 2", async (body) => {
    const { provider: data } = provider(body)
    await expect(
      data.getRevisionFields("labels", { id: 7, revisionNo: 2 })
    ).rejects.toThrow("ra.notification.http_error")
  })

  it("rejects a refusal with the Hungarian message of its code", async () => {
    const { provider: data } = provider(
      { error: "not_found", description: "d", field: null, params: {} },
      404
    )
    await expect(
      data.getRevisions("labels", { id: 7, page: 1 })
    ).rejects.toMatchObject({ message: "errors.not_found", status: 404 })
  })

  it("answers 404 without a request for an id that names no record", async () => {
    const { provider: data, fetch } = provider({})
    for (const call of [
      data.getRevisions("labels", { id: "x", page: 1 }),
      data.getRevisionFields("labels", { id: "x", revisionNo: 1 }),
      data.getActivity("labels", { id: "x", page: 1 }),
    ]) {
      await expect(call).rejects.toMatchObject({ status: 404 })
    }
    expect(fetch).not.toHaveBeenCalled()
  })

  it("refuses a path that could leave the admin's origin", () => {
    expect(() => createHistoryHandlers("//example.test")).toThrow(
      DataProviderConfigError
    )
  })
})
