// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"
import { MAX_FILTER_IDS } from "@/data-provider/list-contract"

import {
  LABELS_PATH,
  LABELS_RESOURCE,
  createLabelHandlers,
  labelRequest,
  labelUsageQuery,
  parseLabel,
  parseLabelUsage,
} from "./label-handlers"

/** A version of a label, as backend3 sends it (ADR 0064). */
const V = "2026-11-30T08:00:00.000001Z"

describe("parseLabel", () => {
  it("reads a label with exactly the binding's fields", () => {
    expect(
      parseLabel({
        id: 7,
        name: "Ünnepség",
        color: "#1E88E5",
        version: V,
        created_at: "2026-11-15T08:00:00Z",
      })
    ).toEqual({ id: 7, name: "Ünnepség", color: "#1E88E5", version: V })
    expect(
      parseLabel({ id: 1, name: "", color: "#abcdef", version: V })
    ).toEqual({ id: 1, name: "", color: "#abcdef", version: V })
  })

  it("reads when and by whom a label of the trash was deleted", () => {
    const deleted = { at: "2026-11-15T08:30:00Z", by: { kind: "system" } }
    const trashed = {
      id: 7,
      name: "Ünnepség",
      color: "#1E88E5",
      version: V,
      deleted,
    }
    expect(parseLabel(trashed)).toEqual(trashed)
  })

  it.each([
    ["no object", "címke"],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { id: 7, name: "a", color: "#1E88E5" }],
    ["an empty version", { id: 7, name: "a", color: "#1E88E5", version: "" }],
    [
      "a version that is no text",
      { id: 7, name: "a", color: "#1E88E5", version: 1 },
    ],
    ["null", null],
    ["an array", [7, "Ünnepség", "#1E88E5"]],
    ["an id as text", { id: "7", name: "a", color: "#1E88E5" }],
    ["id 0", { id: 0, name: "a", color: "#1E88E5" }],
    ["an id above 2^53 − 1", { id: 2 ** 53, name: "a", color: "#1E88E5" }],
    ["no name", { id: 7, color: "#1E88E5" }],
    ["a name that is not text", { id: 7, name: 7, color: "#1E88E5" }],
    ["no colour", { id: 7, name: "a" }],
    ["a colour without #", { id: 7, name: "a", color: "1E88E5" }],
    ["a short colour", { id: 7, name: "a", color: "#1E8" }],
    ["a colour name", { id: 7, name: "a", color: "red" }],
    // Read as a live label, it would be offered for editing.
    [
      "a deletion it cannot read",
      { id: 7, name: "a", color: "#1E88E5", deleted: null },
    ],
    [
      "a colour that would break out of a style",
      { id: 7, name: "a", color: "#1E88E5; background: url(x)" },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parseLabel(value)).toBeUndefined()
  })
})

describe("labelRequest", () => {
  it("takes the two writable fields as typed, and nothing else", () => {
    expect(
      labelRequest({ id: 7, name: " Hírek ", color: "#1E88E5", extra: 1 })
    ).toEqual({ name: " Hírek ", color: "#1E88E5" })
  })

  it("sends an emptied or missing field as empty text", () => {
    expect(labelRequest({ name: null })).toEqual({ name: "", color: "" })
  })
})

describe("the labels' handlers", () => {
  it("read /api/admin/labels for the labels resource", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(
      async () =>
        new Response(
          JSON.stringify({
            data: [{ id: 2, name: "ábra", color: "#43A047", version: V }],
            total: 1,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } }
        )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [LABELS_RESOURCE]: createLabelHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getList(LABELS_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "name", order: "ASC" },
        filter: {},
      })
    ).resolves.toEqual({
      data: [{ id: 2, name: "ábra", color: "#43A047", version: V }],
      total: 1,
    })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${LABELS_PATH}?page=1&perPage=25&sort=name&order=ASC`
    )
  })
})

describe("parseLabelUsage", () => {
  it("reads the number of live posts, none included", () => {
    expect(parseLabelUsage({ live_posts: 12 })).toEqual({ live_posts: 12 })
    expect(parseLabelUsage({ live_posts: 0, more: 1 })).toEqual({
      live_posts: 0,
    })
  })

  it.each([
    ["no object", 12],
    ["null", null],
    ["no number", {}],
    ["a number as text", { live_posts: "12" }],
    ["a fraction", { live_posts: 1.5 }],
    ["a negative number", { live_posts: -1 }],
    ["a number above 2^53 − 1", { live_posts: 2 ** 53 }],
    ["not a number", { live_posts: Number.NaN }],
  ])("refuses %s", (_what, value) => {
    expect(parseLabelUsage(value)).toBeUndefined()
  })
})

/**
 * The real provider with the labels' handlers, answering every request with
 * `body` and `status`.
 *
 * @param body - the answer's body.
 * @param status - the answer's status; 200 by default.
 * @returns the provider and the `fetch` stub.
 */
function provider(body: unknown, status = 200) {
  const fetch = vi.fn<typeof globalThis.fetch>(() =>
    Promise.resolve(
      new Response(JSON.stringify(body), {
        status,
        headers: { "Content-Type": "application/json" },
      })
    )
  )
  return {
    fetch,
    provider: createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [LABELS_RESOURCE]: createLabelHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    }),
  }
}

/** The answer of a label in the trash, as the server sends it. */
const NOT_FOUND = {
  error: "not_found",
  description: "Not found.",
  field: null,
  params: {},
}

describe("getLabelUsage", () => {
  it("reads the label's usage with the caller's signal", async () => {
    const { signal } = new AbortController()
    const { provider: data, fetch } = provider({ live_posts: 12 })
    await expect(
      data.getLabelUsage(LABELS_RESOURCE, { id: "7", signal })
    ).resolves.toEqual({ data: { live_posts: 12 } })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      `/api/admin${LABELS_PATH}/7/usage`,
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("refuses an answer that is no usage", async () => {
    const { provider: data } = provider({ live_posts: "12" })
    await expect(
      data.getLabelUsage(LABELS_RESOURCE, { id: 7 })
    ).rejects.toThrow()
  })

  it("passes the server's refusal on, such as a label in the trash", async () => {
    const { provider: data } = provider(NOT_FOUND, 404)
    await expect(
      data.getLabelUsage(LABELS_RESOURCE, { id: 7 })
    ).rejects.toMatchObject({ status: 404 })
  })

  it("sends nothing for an id that names no label", async () => {
    const { provider: data, fetch } = provider({ live_posts: 1 })
    await expect(
      data.getLabelUsage(LABELS_RESOURCE, { id: "abc" })
    ).rejects.toMatchObject({ status: 404 })
    expect(fetch).not.toHaveBeenCalled()
  })
})

describe("labelUsageQuery", () => {
  it("names each label once, in ascending order, as getMany does", () => {
    expect(labelUsageQuery([7])).toBe("id=7")
    expect(labelUsageQuery([7, "3", 7, "0012"])).toBe("id=3&id=7&id=12")
  })

  it("leaves out an id that names no label, and gives nothing for none", () => {
    expect(labelUsageQuery(["abc", 0, -1, 1.5, 2])).toBe("id=2")
    expect(labelUsageQuery([])).toBeUndefined()
    expect(labelUsageQuery(["../x", " 7"])).toBeUndefined()
  })

  it("takes as many labels as one page selects, and refuses more", () => {
    const page = Array.from({ length: MAX_FILTER_IDS }, (_, index) => index + 1)
    expect(labelUsageQuery(page)?.split("&")).toHaveLength(MAX_FILTER_IDS)
    // A repeated id counts once.
    expect(labelUsageQuery([...page, 1])?.split("&")).toHaveLength(
      MAX_FILTER_IDS
    )
    expect(() => labelUsageQuery([...page, MAX_FILTER_IDS + 1])).toThrow(
      RangeError
    )
  })
})

describe("getLabelUsageOfMany", () => {
  it("reads the usage of the labels with the caller's signal", async () => {
    const { signal } = new AbortController()
    const { provider: data, fetch } = provider({ live_posts: 14 })
    await expect(
      data.getLabelUsageOfMany(LABELS_RESOURCE, { ids: [7, "3"], signal })
    ).resolves.toEqual({ data: { live_posts: 14 } })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      `/api/admin${LABELS_PATH}/usage?id=3&id=7`,
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("refuses an answer that is no usage", async () => {
    const { provider: data } = provider({ live_posts: -1 })
    await expect(
      data.getLabelUsageOfMany(LABELS_RESOURCE, { ids: [1, 2] })
    ).rejects.toThrow()
  })

  it("passes the server's refusal on", async () => {
    const envelope = { ...NOT_FOUND, error: "invalid_filter", field: "id" }
    const { provider: data } = provider(envelope, 422)
    await expect(
      data.getLabelUsageOfMany(LABELS_RESOURCE, { ids: [1, 2] })
    ).rejects.toMatchObject({ status: 422 })
  })

  it("answers 0 without a request when no id names a label", async () => {
    const { provider: data, fetch } = provider({ live_posts: 1 })
    await expect(
      data.getLabelUsageOfMany(LABELS_RESOURCE, { ids: ["abc"] })
    ).resolves.toEqual({ data: { live_posts: 0 } })
    expect(fetch).not.toHaveBeenCalled()
  })

  it("sends nothing for more labels than one page selects", async () => {
    const { provider: data, fetch } = provider({ live_posts: 1 })
    const ids = Array.from({ length: MAX_FILTER_IDS + 1 }, (_, i) => i + 1)
    await expect(
      data.getLabelUsageOfMany(LABELS_RESOURCE, { ids })
    ).rejects.toThrow(RangeError)
    expect(fetch).not.toHaveBeenCalled()
  })
})
