import { describe, expect, it } from "vitest"

import { idDigits, isAboveLargestId } from "./record-filters"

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
    // The largest id, as it may be copied from elsewhere.
    ["9 007 199 254 740 991", "9007199254740991"],
  ])("makes %j into %j", (text, expected) => {
    expect(idDigits(text)).toBe(expected)
  })
})

describe("isAboveLargestId", () => {
  it.each([
    ["", false],
    ["7", false],
    // An id of the media trash: 16 digits.
    ["5368709120112233", false],
    ["9007199254740991", false],
    ["9007199254740992", true],
    // Read as a number, it is the one before it.
    ["9007199254740993", true],
    ["10000000000000000", true],
    ["9".repeat(400), true],
  ])("of %j is %j", (digits, expected) => {
    expect(isAboveLargestId(digits)).toBe(expected)
  })
})
