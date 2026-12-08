// @vitest-environment node
import { describe, expect, it } from "vitest"

import { filterSearch } from "./list-link"

describe("filterSearch", () => {
  it.each<[Record<string, string | number>, Record<string, true>]>([
    [{}, {}],
    [
      { resource: "labels", id: 3 },
      { resource: true, id: true },
    ],
    [{ q: "Ő & ű = #1? 100%+" }, { q: true }],
  ])("sets exactly the filters %j and keeps them in view", (filter, shown) => {
    const search = filterSearch(filter)
    expect(search).toMatch(/^\?/)
    const params = [...new URLSearchParams(search)]
    expect(params).toEqual([
      ["filter", JSON.stringify(filter)],
      ["displayedFilters", JSON.stringify(shown)],
    ])
  })
})
