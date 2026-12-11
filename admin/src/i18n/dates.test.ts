/** The Hungarian date forms of ADR 0021 §5. */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  formatDay,
  formatInstant,
  formatWallTime,
  formatWallTimeInput,
  isInstant,
  isWallTime,
  parseDay,
  parseWallTime,
  wallTimeOnDay,
} from "./dates"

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

/**
 * Any wall time in the form the server sends, years 0001 to 9999, whole
 * seconds: the UTC reading of a `Date`, with a space for the `T`.
 */
const wallTime = fc
  .date({
    min: new Date("0001-01-01T00:00:00Z"),
    max: new Date("9999-12-31T23:59:59Z"),
    noInvalidDate: true,
  })
  .map((date) => date.toISOString().slice(0, 19).replace("T", " "))

describe("isWallTime", () => {
  it.each([
    "2026-10-24 14:05:00",
    "2026-12-01 00:00:00",
    "2026-12-01 23:59:59",
    "2028-02-29 08:00:00",
    "0001-01-01 00:00:00",
    // The form only: the server never sends a time that the spring change
    // skips, but the text has the form.
    "2026-03-29 02:30:00",
  ])("takes %j", (text) => {
    expect(isWallTime(text)).toBe(true)
  })

  it.each([
    "",
    "2026-10-24",
    "2026-10-24 14:05",
    "2026-10-24T14:05:00",
    "2026-10-24 14:05:00Z",
    "2026-10-24 14:05:00+02:00",
    "2026-10-24 14:05:00.5",
    " 2026-10-24 14:05:00",
    "2026-10-24 14:05:00\n",
    "2026-02-29 08:00:00",
    "2026-13-01 08:00:00",
    "2026-10-00 08:00:00",
    "0000-01-01 00:00:00",
    "2026-10-24 24:00:00",
    "2026-10-24 14:60:00",
    // No leap second, as the server's `EventWallTime` reads none.
    "2026-12-31 23:59:60",
    "2026. 10. 24. 14:05",
  ])("refuses %j", (text) => {
    expect(isWallTime(text)).toBe(false)
  })

  it("refuses what is no text", () => {
    for (const value of [null, undefined, 0, {}, ["2026-10-24 14:05:00"]]) {
      expect(isWallTime(value)).toBe(false)
    }
  })

  it("takes every wall time the server can send", () => {
    fc.assert(
      fc.property(wallTime, (text) => {
        expect(isWallTime(text)).toBe(true)
      })
    )
  })

  it("takes only texts in the form", () => {
    fc.assert(
      fc.property(fc.string({ unit: "binary" }), (text) => {
        if (isWallTime(text)) {
          expect(text).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/)
        }
      })
    )
  })
})

describe("formatWallTime", () => {
  it.each([
    ["2026-10-24 14:05:00", "2026. 10. 24. 14:05"],
    // The seconds are left out, as `formatInstant` leaves them out.
    ["2026-01-04 09:05:59", "2026. 01. 04. 09:05"],
    // A whole-day event (EVT-03).
    ["2026-12-01 00:00:00", "2026. 12. 01. 00:00"],
    ["2026-12-01 23:59:00", "2026. 12. 01. 23:59"],
    // The repeated autumn hour reads as the server sends it.
    ["2026-10-25 02:15:00", "2026. 10. 25. 02:15"],
  ])("writes %s as it is, without converting it", (wall, text) => {
    expect(formatWallTime(wall)).toBe(text)
  })

  it("writes the form that formatInstant gives for the same Budapest time", () => {
    // 12:05 UTC is 14:05 in Budapest on 2026-10-24.
    expect(formatWallTime("2026-10-24 14:05:00")).toBe(
      formatInstant("2026-10-24T12:05:00Z")
    )
  })

  it("writes the form that Intl gives for hu-HU, whatever the time", () => {
    // Read in UTC, Intl writes the wall time itself; years from 1000 on,
    // which Intl writes with four digits.
    const intl = new Intl.DateTimeFormat("hu-HU", {
      timeZone: "UTC",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    })
    fc.assert(
      fc.property(
        wallTime.filter((text) => text >= "1000"),
        (text) => {
          expect(formatWallTime(text)).toBe(
            intl.format(new Date(`${text.replace(" ", "T")}Z`))
          )
        }
      )
    )
  })

  it("leaves a text that is no wall time as it is", () => {
    for (const text of [
      "",
      "holnap",
      "2026-10-24T14:05:00Z",
      "2026-02-29 08:00:00",
    ]) {
      expect(formatWallTime(text)).toBe(text)
    }
  })
})

describe("parseWallTime", () => {
  it.each([
    ["2026. 10. 24. 14:05", "2026-10-24 14:05:00"],
    ["2026. 10. 24. 14:05:52", "2026-10-24 14:05:52"],
    ["2026.10.24. 9:05", "2026-10-24 09:05:00"],
    ["2026.10.24.9:05", "2026-10-24 09:05:00"],
    ["2026. 1. 5. 0:00", "2026-01-05 00:00:00"],
    [" 2026. 12. 31. 23:59 ", "2026-12-31 23:59:00"],
    ["2026-10-24 14:05:00", "2026-10-24 14:05:00"],
    ["2026-10-24 14:05", "2026-10-24 14:05:00"],
    ["2026-10-24T14:05", "2026-10-24 14:05:00"],
    ["2026/10/24 14 : 05", "2026-10-24 14:05:00"],
    ["2028. 2. 29. 08:00", "2028-02-29 08:00:00"],
    // The form only: the server refuses a time that the spring change
    // skips, at the field.
    ["2026. 03. 29. 02:30", "2026-03-29 02:30:00"],
  ])("reads %j", (text, wall) => {
    expect(parseWallTime(text)).toBe(wall)
  })

  it.each([
    "",
    "2026. 10. 24.",
    "2026-10-24",
    "14:05",
    "2026. 10. 24. 14",
    "2026. 10. 24. 24:00",
    "2026. 10. 24. 14:60",
    "2026. 10. 24. 14:05:60",
    "2026. 10. 24. 14:5",
    "2026. 10. 24. 2:05 PM",
    "2026. 2. 29. 08:00",
    "0000. 01. 01. 00:00",
    "10/24/2026 14:05",
    "2026. 10. 2414:05",
    "2026-10-24 14:05:00Z",
    "2026-10-24 14:05:00.5",
  ])("refuses %j", (text) => {
    expect(parseWallTime(text)).toBeUndefined()
  })

  it("reads back every wall time that the input writes, and the API's form", () => {
    fc.assert(
      fc.property(wallTime, (wall) => {
        expect(parseWallTime(formatWallTimeInput(wall))).toBe(wall)
        expect(parseWallTime(wall)).toBe(wall)
      })
    )
  })

  it("answers any text with a wall time or nothing", () => {
    fc.assert(
      fc.property(fc.string({ unit: "binary" }), (text) => {
        const wall = parseWallTime(text)
        expect(wall === undefined || isWallTime(wall)).toBe(true)
      })
    )
  })
})

describe("formatWallTimeInput", () => {
  it.each([
    ["2026-10-24 14:05:00", "2026. 10. 24. 14:05"],
    // A legacy picker second stays in sight, and so in the saved value.
    ["2026-09-01 00:00:52", "2026. 09. 01. 00:00:52"],
    ["2026-12-01 23:59:00", "2026. 12. 01. 23:59"],
    ["holnap", "holnap"],
    ["", ""],
  ])("writes %j as %j", (wall, text) => {
    expect(formatWallTimeInput(wall)).toBe(text)
  })

  it("writes what the lists write, with the seconds only when there are some", () => {
    fc.assert(
      fc.property(wallTime, (wall) => {
        const shown = formatWallTimeInput(wall)
        expect(shown.startsWith(formatWallTime(wall))).toBe(true)
        expect(shown === formatWallTime(wall)).toBe(wall.endsWith(":00"))
      })
    )
  })
})

describe("wallTimeOnDay", () => {
  it("keeps the time that the input holds", () => {
    expect(wallTimeOnDay("2026-12-06", "2026-10-24 14:05:52", "00:00:00")).toBe(
      "2026-12-06 14:05:52"
    )
  })

  it("gives a day without a time the whole-day time", () => {
    for (const current of [undefined, "", "2026. 10. 2"]) {
      expect(wallTimeOnDay("2026-12-06", current, "23:59:00")).toBe(
        "2026-12-06 23:59:00"
      )
    }
  })

  it("names no time of a day that is none", () => {
    for (const day of ["", "2026-02-30", "2026. 12. 06."]) {
      expect(wallTimeOnDay(day, "2026-10-24 14:05:00", "00:00:00")).toBe(
        undefined
      )
    }
  })

  it("gives the picked day with the time that it keeps", () => {
    fc.assert(
      fc.property(isoDay, wallTime, (day, current) => {
        expect(wallTimeOnDay(day, current, "00:00:00")).toBe(
          `${day} ${current.slice(11)}`
        )
      })
    )
  })
})
