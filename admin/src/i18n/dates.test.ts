/** The Hungarian date forms of ADR 0021 §5. */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { formatDay, formatInstant, isInstant, parseDay } from "./dates"

/** Any day the server takes, 0001-01-01 to 9999-12-31, as `YYYY-MM-DD`. */
const isoDay = fc
  .date({
    min: new Date("0001-01-01T00:00:00Z"),
    max: new Date("9999-12-31T00:00:00Z"),
    noInvalidDate: true,
  })
  .map((date) => date.toISOString().slice(0, 10))

describe("parseDay", () => {
  it.each([
    ["2026. 10. 24.", "2026-10-24"],
    ["2026. 10. 24", "2026-10-24"],
    ["2026.10.24.", "2026-10-24"],
    ["2026-10-24", "2026-10-24"],
    ["2026/1/5", "2026-01-05"],
    [" 2026. 1. 5. ", "2026-01-05"],
    ["2028. 2. 29.", "2028-02-29"],
    ["0099-12-31", "0099-12-31"],
  ])("reads %j", (text, day) => {
    expect(parseDay(text)).toBe(day)
  })

  it.each([
    "",
    "2026",
    "2026. 10.",
    "2026. 2. 29.",
    "2026. 13. 1.",
    "2026. 0. 1.",
    "0000-01-01",
    "26. 10. 24.",
    "10/24/2026",
    "24. 10. 2026",
    "2026. 10. 24. 14:05",
    "2026 10 24",
  ])("refuses %j", (text) => {
    expect(parseDay(text)).toBeUndefined()
  })

  it("reads back every day that formatDay writes", () => {
    fc.assert(
      fc.property(isoDay, (day) => {
        expect(parseDay(formatDay(day))).toBe(day)
        expect(parseDay(day)).toBe(day)
      })
    )
  })

  it("answers any text with an ISO day or nothing", () => {
    fc.assert(
      fc.property(fc.string({ unit: "binary" }), (text) => {
        expect(parseDay(text) ?? "2026-10-24").toMatch(/^\d{4}-\d{2}-\d{2}$/)
      })
    )
  })
})

describe("formatDay", () => {
  it("writes the form that Intl gives for hu-HU", () => {
    expect(formatDay("2026-10-24")).toBe("2026. 10. 24.")
    expect(formatDay("2026-01-05")).toBe(
      new Intl.DateTimeFormat("hu-HU", { timeZone: "UTC" }).format(
        new Date("2026-01-05T00:00:00Z")
      )
    )
  })

  it("leaves a text that is no ISO day as it is", () => {
    for (const text of ["", "holnap", "2026-1-5"]) {
      expect(formatDay(text)).toBe(text)
    }
  })
})

describe("formatInstant", () => {
  it.each([
    // Summer time, winter time, and midnight on the 24-hour clock.
    ["2026-10-24T12:05:00Z", "2026. 10. 24. 14:05"],
    ["2026-01-04T08:05:59Z", "2026. 01. 04. 09:05"],
    ["2026-01-04T23:00:00Z", "2026. 01. 05. 00:00"],
  ])("writes %s in Budapest time", (instant, text) => {
    expect(formatInstant(instant)).toBe(text)
  })
})

describe("isInstant", () => {
  it("takes a text that names an instant", () => {
    expect(isInstant("2026-10-24T12:05:00Z")).toBe(true)
    expect(isInstant("2026-10-24T12:05:00.123456Z")).toBe(true)
    for (const value of ["", "soha", null, undefined, 0, {}]) {
      expect(isInstant(value)).toBe(false)
    }
  })
})
