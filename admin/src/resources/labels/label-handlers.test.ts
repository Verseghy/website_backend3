// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  LABELS_PATH,
  LABELS_RESOURCE,
  createLabelHandlers,
  labelRequest,
  parseLabel,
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
