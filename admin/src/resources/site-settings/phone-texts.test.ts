// @vitest-environment node
/**
 * The site settings' phones as the history panel writes them
 * (`./phone-texts.ts`). Every number is invented.
 */
import { describe, expect, it } from "vitest"

import { phoneTexts } from "./phone-texts"

describe("phoneTexts", () => {
  it("writes each phone as its number, with its label in brackets when it has one, in order", () => {
    expect(
      phoneTexts([
        { number: "56/514-953", label: "Titkárság" },
        { number: "20/540-4896", label: null },
        { number: "+36 1 234 5678", label: "Porta (este)" },
      ])
    ).toEqual([
      "56/514-953 (Titkárság)",
      "20/540-4896",
      "+36 1 234 5678 (Porta (este))",
    ])
    expect(phoneTexts([])).toEqual([])
  })

  it.each([
    ["no list", "56/514-953"],
    ["null", null],
    ["a missing field", undefined],
    [
      "a list with an item of another shape",
      [{ number: "1", label: null }, { number: 2 }],
    ],
    ["a list of texts", ["56/514-953"]],
  ])("leaves %s as stored", (_what, value) => {
    expect(phoneTexts(value)).toBe(value)
  })
})
