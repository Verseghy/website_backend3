// @vitest-environment node
import { describe, expect, it } from "vitest"

import { parsePage } from "./page-handlers"

/** An invented page. */
const PAGE = {
  id: 7,
  title: "Őszi próbaoldal",
  slug: "oszi-probaoldal",
  published: true,
  updated_at: "2026-10-24T12:05:00Z",
}

describe("parsePage", () => {
  it("reads a page with exactly the binding's fields", () => {
    expect(parsePage({ ...PAGE, content: "<p></p>" })).toEqual(PAGE)
  })

  it.each([
    ["no object", "oldal"],
    ["null", null],
    ["an array", [PAGE]],
    ["an id as text", { ...PAGE, id: "7" }],
    ["no title", { ...PAGE, title: undefined }],
    ["a slug that is not text", { ...PAGE, slug: null }],
    ["a state that is no boolean", { ...PAGE, published: "true" }],
    ["no last change", { ...PAGE, updated_at: undefined }],
    ["a last change that is no instant", { ...PAGE, updated_at: "tegnap" }],
  ])("refuses %s", (_what, value) => {
    expect(parsePage(value)).toBeUndefined()
  })
})
