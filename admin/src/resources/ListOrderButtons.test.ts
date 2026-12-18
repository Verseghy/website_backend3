// @vitest-environment node
/**
 * The pure parts of a list's „Fel” and „Le” (`./ListOrderButtons.tsx`, ADR
 * 0082): when the rows on screen are neighbours in the hand-set order, and
 * the key that holds every other row's buttons while a move is on its way.
 * The buttons themselves are tested on the banners' list
 * (`banners/BannerList.test.tsx`).
 */
import { describe, expect, it } from "vitest"

import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"

import { inOwnOrder, listMoveKey } from "./ListOrderButtons"

/** The list's own order. */
const BY_PLACE = { field: "position", order: "ASC" } as const

describe("inOwnOrder", () => {
  it("holds by the place ascending with no filter, or with only empty ones", () => {
    expect(inOwnOrder(BY_PLACE, {}, "position")).toBe(true)
    expect(
      inOwnOrder(
        BY_PLACE,
        {
          [SEARCH_PARAM]: "  ",
          [TRASH_PARAM]: undefined,
          other: null,
          empty: "",
        },
        "position"
      )
    ).toBe(true)
  })

  it.each([
    ["the place descending", { field: "position", order: "DESC" }, {}],
    ["another column", { field: "alt", order: "ASC" }, {}],
    ["a search term", BY_PLACE, { [SEARCH_PARAM]: "alma" }],
    ["the trash", BY_PLACE, { [TRASH_PARAM]: true }],
    ["another filter", BY_PLACE, { visible: false }],
    ["a zero filter", BY_PLACE, { height: 0 }],
  ])("fails with %s", (_what, sort, filterValues) => {
    expect(inOwnOrder(sort, filterValues, "position")).toBe(false)
  })

  it("compares the sort with the given place field", () => {
    expect(inOwnOrder(BY_PLACE, {}, "rank")).toBe(false)
    expect(inOwnOrder({ field: "rank", order: "ASC" }, {}, "rank")).toBe(true)
  })
})

describe("listMoveKey", () => {
  it("is one key per resource", () => {
    expect(listMoveKey("banners")).toEqual(["banners", "moveInList"])
    expect(listMoveKey("banners")).toEqual(listMoveKey("banners"))
    expect(listMoveKey("banners")).not.toEqual(listMoveKey("diaktoll"))
  })
})
