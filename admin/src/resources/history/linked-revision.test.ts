// @vitest-environment node
import { describe, expect, it } from "vitest"

import { linkedPair, revisionSearch } from "./linked-revision"

describe("a link to a revision", () => {
  it.each([2, 3, 2147483647])("reads back as revision %i", (number) => {
    expect(linkedPair(new URLSearchParams(revisionSearch(number)))).toEqual({
      before: number - 1,
      after: number,
    })
  })

  it.each(["", "revision=", "revision=1", "revision=0", "revision=-2"])(
    "is none in %j",
    (search) => {
      expect(linkedPair(new URLSearchParams(search))).toBeUndefined()
    }
  )

  it.each(["2.5", "02", "2e1", " 2", "x", "99999999999"])(
    "does not take %j for a number",
    (text) => {
      const search = new URLSearchParams({ revision: text })
      expect(linkedPair(search)).toBeUndefined()
    }
  )
})
