// @vitest-environment node
/**
 * The words of the canteen's week view (`./week-label.ts`): the week
 * picker's label of ADR 0018 §4.2 with the months' abbreviations of
 * `hu.ts`, and the week's address on the screen.
 */
import { describe, expect, it } from "vitest"

import type { TypedTranslate } from "@/i18n/keys"
import { createI18nProvider } from "@/i18n/provider"

import {
  MONTHS,
  formatShortDay,
  formatWeekLabel,
  readWeekPath,
  weekPath,
} from "./week-label"

/** The admin's Hungarian translate function, reporting a missing key. */
const t: TypedTranslate = (key, values) =>
  createI18nProvider({ reportMissingKeys: true }).translate(key, values)

describe("formatWeekLabel", () => {
  it("writes ADR 0018 §4.2's example", () => {
    expect(
      formatWeekLabel(t, {
        isoYear: 2026,
        isoWeek: 44,
        monday: "2026-10-26",
        friday: "2026-10-30",
      })
    ).toBe("2026. 44. hét (okt. 26. – okt. 30.)")
  })

  it("names the ISO year at the year's end, whose Friday is in the next calendar year", () => {
    expect(
      formatWeekLabel(t, {
        isoYear: 2026,
        isoWeek: 53,
        monday: "2026-12-28",
        friday: "2027-01-01",
      })
    ).toBe("2026. 53. hét (dec. 28. – jan. 1.)")
    // 2027-W01 starts on 4 January, and 2025-W01 on 29 December 2024.
    expect(
      formatWeekLabel(t, {
        isoYear: 2027,
        isoWeek: 1,
        monday: "2027-01-04",
        friday: "2027-01-08",
      })
    ).toBe("2027. 1. hét (jan. 4. – jan. 8.)")
    expect(
      formatWeekLabel(t, {
        isoYear: 2025,
        isoWeek: 1,
        monday: "2024-12-30",
        friday: "2025-01-03",
      })
    ).toBe("2025. 1. hét (dec. 30. – jan. 3.)")
  })

  it("writes the first and the last weeks of the view", () => {
    expect(
      formatWeekLabel(t, {
        isoYear: 1,
        isoWeek: 1,
        monday: "0001-01-01",
        friday: "0001-01-05",
      })
    ).toBe("1. 1. hét (jan. 1. – jan. 5.)")
    expect(
      formatWeekLabel(t, {
        isoYear: 2099,
        isoWeek: 52,
        monday: "2099-12-21",
        friday: "2099-12-25",
      })
    ).toBe("2099. 52. hét (dec. 21. – dec. 25.)")
  })
})

describe("formatShortDay", () => {
  it("abbreviates every month as Hungarian dates do", () => {
    expect(
      MONTHS.map((_, index) =>
        formatShortDay(t, `2026-${String(index + 1).padStart(2, "0")}-09`)
      )
    ).toEqual([
      "jan. 9.",
      "febr. 9.",
      "márc. 9.",
      "ápr. 9.",
      "máj. 9.",
      "jún. 9.",
      "júl. 9.",
      "aug. 9.",
      "szept. 9.",
      "okt. 9.",
      "nov. 9.",
      "dec. 9.",
    ])
  })

  it("uses the abbreviations that Intl's Hungarian dates use (ADR 0021 §5)", () => {
    const short = new Intl.DateTimeFormat("hu-HU", {
      month: "short",
      timeZone: "UTC",
    })
    for (const [index, name] of MONTHS.entries()) {
      const month = short.format(Date.UTC(2026, index, 15))
      expect(t(`canteen.months.${name}`), name).toBe(month)
    }
  })

  it("drops the day's leading zero and keeps the last days of a month", () => {
    expect(formatShortDay(t, "2026-10-01")).toBe("okt. 1.")
    expect(formatShortDay(t, "2028-02-29")).toBe("febr. 29.")
    expect(formatShortDay(t, "2026-12-31")).toBe("dec. 31.")
  })

  it.each(["", "2026. 10. 26.", "2026-13-01", "2026-00-10", "26-10-2026"])(
    "leaves %j, which is no day of the API, as it is",
    (text) => {
      expect(formatShortDay(t, text)).toBe(text)
    }
  )
})

describe("the week's address", () => {
  it("is the ISO year and the week below the screen's", () => {
    expect(weekPath(2026, 53)).toBe("2026/53")
    expect(readWeekPath("2026", "53")).toEqual({ isoYear: 2026, isoWeek: 53 })
    // Leading zeros are read, as the server reads them.
    expect(readWeekPath("02026", "09")).toEqual({ isoYear: 2026, isoWeek: 9 })
  })

  it.each([
    [undefined, "1"],
    ["2026", undefined],
    ["", "1"],
    ["-2026", "1"],
    ["2026", "1.0"],
    ["2026", "W1"],
    [" 2026", "1"],
    ["٢٠٢٦", "1"],
    ["1234567890", "1"],
  ])("refuses %j and %j", (isoYear, isoWeek) => {
    expect(readWeekPath(isoYear, isoWeek)).toBeUndefined()
  })

  it("reads back every week that it writes", () => {
    for (const [isoYear, isoWeek] of [
      [1, 1],
      [2026, 53],
      [2099, 52],
      [9999, 1],
    ] as const) {
      expect(
        readWeekPath(
          ...(weekPath(isoYear, isoWeek).split("/") as [string, string])
        )
      ).toEqual({
        isoYear,
        isoWeek,
      })
    }
  })
})
