import { describe, expect, it } from "vitest"

import { idDigits } from "./record-filters"

describe("idDigits", () => {
  it.each([
    ["", ""],
    ["7", "7"],
    [" 1 200 ", "1200"],
    ["#12", "12"],
    ["007", "7"],
    ["100", "100"],
    ["0", ""],
    ["-3.5", "35"],
    ["x", ""],
    // Only ASCII digits are digits to the server.
    ["٣4", "4"],
  ])("makes %j into %j", (text, expected) => {
    expect(idDigits(text)).toBe(expected)
  })
})
