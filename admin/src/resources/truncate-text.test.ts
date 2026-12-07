// @vitest-environment node
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { LIST_CELL_MAX_CHARACTERS, truncateText } from "./truncate-text"

describe("truncateText", () => {
  it("cuts at 40 characters (SHR-05)", () => {
    expect(LIST_CELL_MAX_CHARACTERS).toBe(40)
    expect(truncateText("")).toBe("")
    expect(truncateText("ő".repeat(40))).toBe("ő".repeat(40))
    expect(truncateText("ő".repeat(41))).toBe(`${"ő".repeat(40)}…`)
  })

  it.each([
    ["an emoji of two UTF-16 units", "🎓"],
    ["an emoji joined from several", "👩‍🏫"],
    ["a letter with a combining accent", "ő"],
  ])("counts %s as one character and never splits it", (_what, character) => {
    expect(truncateText(character.repeat(40))).toBe(character.repeat(40))
    expect(truncateText(character.repeat(41))).toBe(`${character.repeat(40)}…`)
  })

  it("returns the value itself, or a start of it with an ellipsis", () => {
    fc.assert(
      fc.property(fc.string({ unit: "grapheme", maxLength: 120 }), (text) => {
        const shown = truncateText(text)
        if (shown !== text) {
          expect(shown.endsWith("…")).toBe(true)
          expect(text.startsWith(shown.slice(0, -1))).toBe(true)
          expect(shown.length).toBeGreaterThan(LIST_CELL_MAX_CHARACTERS)
        }
      })
    )
  })
})
