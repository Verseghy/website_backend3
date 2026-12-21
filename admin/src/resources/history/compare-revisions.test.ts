// @vitest-environment node
import { describe, expect, it } from "vitest"

import { compareFields, fieldText, latestPair } from "./compare-revisions"

describe("latestPair", () => {
  it("is the newest revision and the one before it", () => {
    expect(latestPair([7, 6, 5])).toEqual({ before: 6, after: 7 })
  })

  it("is nothing when there are fewer than two revisions", () => {
    expect(latestPair([])).toBeUndefined()
    expect(latestPair([1])).toBeUndefined()
  })
})

describe("compareFields", () => {
  it("has one row per field, in the form's order, with the changed ones marked", () => {
    expect(
      compareFields(
        [
          { name: "name", value: "Hírek" },
          { name: "color", value: "#111111" },
        ],
        [
          { name: "name", value: "Hír" },
          { name: "color", value: "#111111" },
        ]
      )
    ).toEqual([
      { name: "name", before: "Hírek", after: "Hír", changed: true },
      { name: "color", before: "#111111", after: "#111111", changed: false },
    ])
  })

  it("keeps a field that only one of the two has", () => {
    expect(
      compareFields([{ name: "old", value: 1 }], [{ name: "new", value: null }])
    ).toEqual([
      { name: "new", before: undefined, after: null, changed: true },
      { name: "old", before: 1, after: undefined, changed: true },
    ])
  })

  it("compares lists by their items and their order", () => {
    const changed = (before: unknown, after: unknown) =>
      compareFields(
        [{ name: "label_ids", value: before }],
        [{ name: "label_ids", value: after }]
      )[0].changed
    expect(changed([1, 2], [1, 2])).toBe(false)
    expect(changed([1, 2], [2, 1])).toBe(true)
  })

  it('names the refusal of a body that the server sent as `""`, and counts a change of it', () => {
    // The server sends a refused body as `""` with the reason beside it
    // (research: DECISIONS R70 (D327)): a refused body is not an empty one.
    const refused = {
      name: "content",
      value: "",
      refusal: "content_too_deep",
    } as const
    expect(compareFields([{ name: "content", value: "" }], [refused])).toEqual([
      {
        name: "content",
        before: "",
        after: "",
        beforeRefusal: undefined,
        afterRefusal: "content_too_deep",
        changed: true,
      },
    ])
    expect(compareFields([refused], [refused])).toEqual([
      {
        name: "content",
        before: "",
        after: "",
        beforeRefusal: "content_too_deep",
        afterRefusal: "content_too_deep",
        changed: false,
      },
    ])
    expect(
      compareFields(
        [{ ...refused, refusal: "content_too_large" }],
        [refused]
      )[0].changed
    ).toBe(true)
    expect(
      compareFields([refused], [{ name: "content", value: "<p>Hír</p>" }])[0]
    ).toMatchObject({
      beforeRefusal: "content_too_deep",
      afterRefusal: undefined,
      changed: true,
    })
  })
})

describe("fieldText", () => {
  it.each([
    ["<b>Hírek</b>\n", "<b>Hírek</b>\n"],
    ["", ""],
    [null, ""],
    [undefined, ""],
    [0, "0"],
    [true, "Igen"],
    [false, "Nem"],
    [[], ""],
    [[3, "a", true], "3, a, Igen"],
    [{ a: 1 }, '{"a":1}'],
  ])("writes %j as %j", (value, text) => {
    expect(fieldText(value, { yes: "Igen", no: "Nem" })).toBe(text)
  })
})
