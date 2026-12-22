import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  FIRST_DAY,
  LAST_DAY,
  WEEKDAYS,
  budapestDay,
  daysInMonth,
  isCalendarDay,
  isSameMonth,
  monthOf,
  monthWeeks,
  movedDay,
  shiftDays,
  shiftMonth,
  shiftMonths,
  weekdayOf,
  type CalendarMonth,
} from "./calendar-days"

/** Any day of the calendar's range, as the form holds it. */
const anyDay = fc
  .date({
    min: new Date("0001-01-01T00:00:00Z"),
    max: new Date("9999-12-31T00:00:00Z"),
    noInvalidDate: true,
  })
  .map((date) => date.toISOString().slice(0, 10))

/** Any month of the calendar's range. */
const anyMonth: fc.Arbitrary<CalendarMonth> = fc.record({
  year: fc.integer({ min: 1, max: 9999 }),
  month: fc.integer({ min: 1, max: 12 }),
})

/** A key that moves the focus, with or without Shift. */
const anyMove = fc.record({
  key: fc.constantFrom(
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "Home",
    "End",
    "PageUp",
    "PageDown"
  ),
  shiftKey: fc.boolean(),
})

/**
 * Counts the days between two days.
 *
 * @param from - the earlier day.
 * @param to - the later day.
 * @returns how many days `to` is after `from`.
 */
const daysBetween = (from: string, to: string) =>
  (Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / 86_400_000

describe("isCalendarDay", () => {
  it.each(["2026-10-24", "2024-02-29", FIRST_DAY, LAST_DAY, "0099-06-30"])(
    "takes %s",
    (day) => {
      expect(isCalendarDay(day)).toBe(true)
    }
  )

  it.each([
    "2026-02-29",
    "2026-04-31",
    "2026-13-01",
    "0000-12-31",
    "10000-01-01",
    "2026-1-5",
    "2026. 10. 24.",
    " 2026-10-24",
    "",
  ])("refuses %j", (text) => {
    expect(isCalendarDay(text)).toBe(false)
  })

  it("takes exactly the days that a date writes back", () => {
    fc.assert(
      fc.property(anyDay, (day) => {
        expect(isCalendarDay(day)).toBe(true)
      })
    )
    fc.assert(
      fc.property(fc.string(), (text) => {
        expect(isCalendarDay(text)).toBe(
          /^\d{4}-\d{2}-\d{2}$/.test(text) &&
            text >= FIRST_DAY &&
            !Number.isNaN(Date.parse(`${text}T00:00:00Z`)) &&
            new Date(`${text}T00:00:00Z`).toISOString().startsWith(text)
        )
      })
    )
  })
})

describe("monthOf and daysInMonth", () => {
  it.each([
    ["2026-10-24", { year: 2026, month: 10 }, 31],
    ["2024-02-01", { year: 2024, month: 2 }, 29],
    ["2100-02-28", { year: 2100, month: 2 }, 28],
    ["0004-02-10", { year: 4, month: 2 }, 29],
    [LAST_DAY, { year: 9999, month: 12 }, 31],
  ])("gives %s the month %j of %d days", (day, month, count) => {
    expect(monthOf(day)).toEqual(month)
    expect(daysInMonth(month)).toBe(count)
  })

  it("refuses a text that is no day", () => {
    expect(() => monthOf("2026-02-30")).toThrow(RangeError)
  })
})

describe("weekdayOf", () => {
  it.each([
    ["2026-10-24", "saturday"],
    ["2026-10-26", "monday"],
    ["2026-12-21", "monday"],
    ["2027-01-03", "sunday"],
    // The proleptic Gregorian calendar, as the server's.
    [FIRST_DAY, "monday"],
    [LAST_DAY, "friday"],
  ])("gives %s %s", (day, weekday) => {
    expect(weekdayOf(day)).toBe(weekday)
  })

  it("goes round the week day by day", () => {
    fc.assert(
      fc.property(anyDay, (day) => {
        fc.pre(day !== LAST_DAY)
        const index = WEEKDAYS.indexOf(weekdayOf(day))
        expect(WEEKDAYS.indexOf(weekdayOf(shiftDays(day, 1)))).toBe(
          (index + 1) % 7
        )
      })
    )
  })
})

describe("monthWeeks", () => {
  it("lays out October 2026 from Monday, with the 1st on a Thursday", () => {
    const weeks = monthWeeks({ year: 2026, month: 10 })
    expect(weeks).toHaveLength(5)
    expect(weeks[0]).toEqual([
      null,
      null,
      null,
      "2026-10-01",
      "2026-10-02",
      "2026-10-03",
      "2026-10-04",
    ])
    expect(weeks[4]).toEqual([
      "2026-10-26",
      "2026-10-27",
      "2026-10-28",
      "2026-10-29",
      "2026-10-30",
      "2026-10-31",
      null,
    ])
  })

  it("gives a February of four weeks that starts on a Monday no empty place", () => {
    const weeks = monthWeeks({ year: 2027, month: 2 })
    expect(weeks).toHaveLength(4)
    expect(weeks.flat()).not.toContain(null)
  })

  it("lays out a month that starts on a Sunday in six weeks", () => {
    // 1 March 2026 is a Sunday.
    const weeks = monthWeeks({ year: 2026, month: 3 })
    expect(weeks).toHaveLength(6)
    expect(weeks[0]?.[6]).toBe("2026-03-01")
  })

  it("puts every day of the month once, in order, under its own weekday", () => {
    fc.assert(
      fc.property(anyMonth, (month) => {
        const weeks = monthWeeks(month)
        expect(weeks.length).toBeGreaterThanOrEqual(4)
        expect(weeks.length).toBeLessThanOrEqual(6)
        for (const week of weeks) {
          expect(week).toHaveLength(7)
          week.forEach((day, place) => {
            if (day !== null) {
              expect(weekdayOf(day)).toBe(WEEKDAYS[place])
              expect(monthOf(day)).toEqual(month)
            }
          })
        }
        const days = weeks.flat().filter((day) => day !== null)
        expect(days).toHaveLength(daysInMonth(month))
        days.forEach((day, index) => {
          expect(Number(day.slice(8))).toBe(index + 1)
        })
        // Empty places only before the 1st and after the last day.
        const flat = weeks.flat()
        const firstDay = flat.indexOf(days[0] ?? "")
        expect(flat.slice(firstDay, firstDay + days.length)).toEqual(days)
        expect(weeks[0]?.some((day) => day !== null)).toBe(true)
        expect(weeks.at(-1)?.some((day) => day !== null)).toBe(true)
      })
    )
  })
})

describe("shiftMonth and isSameMonth", () => {
  it.each([
    [{ year: 2026, month: 12 }, 1, { year: 2027, month: 1 }],
    [{ year: 2026, month: 1 }, -1, { year: 2025, month: 12 }],
    [{ year: 2026, month: 10 }, -22, { year: 2024, month: 12 }],
    [{ year: 1, month: 1 }, -1, { year: 1, month: 1 }],
    [{ year: 9999, month: 12 }, 1, { year: 9999, month: 12 }],
    [{ year: 9999, month: 11 }, 100, { year: 9999, month: 12 }],
  ])("gives %j and %d months %j", (month, months, shifted) => {
    expect(shiftMonth(month, months)).toEqual(shifted)
  })

  it("goes back where it came from, within the range", () => {
    fc.assert(
      fc.property(anyMonth, fc.integer({ min: -240, max: 240 }), (month, n) => {
        const there = shiftMonth(month, n)
        expect(there.month).toBeGreaterThanOrEqual(1)
        expect(there.month).toBeLessThanOrEqual(12)
        expect(there.year).toBeGreaterThanOrEqual(1)
        expect(there.year).toBeLessThanOrEqual(9999)
        const index = ({ year, month: m }: CalendarMonth) => year * 12 + m
        const clamped = index(there) - index(month) !== n
        if (!clamped) {
          expect(isSameMonth(shiftMonth(there, -n), month)).toBe(true)
        }
      })
    )
  })

  it("tells the same month from another", () => {
    expect(
      isSameMonth({ year: 2026, month: 10 }, { year: 2026, month: 10 })
    ).toBe(true)
    expect(
      isSameMonth({ year: 2026, month: 10 }, { year: 2025, month: 10 })
    ).toBe(false)
    expect(
      isSameMonth({ year: 2026, month: 10 }, { year: 2026, month: 11 })
    ).toBe(false)
  })
})

describe("shiftDays", () => {
  it.each([
    ["2026-10-31", 1, "2026-11-01"],
    ["2027-01-01", -1, "2026-12-31"],
    ["2024-02-28", 1, "2024-02-29"],
    // The day of a clock change is a day like any other.
    ["2026-03-28", 2, "2026-03-30"],
    [FIRST_DAY, -1, FIRST_DAY],
    [LAST_DAY, 7, LAST_DAY],
  ])("gives %s and %d days %s", (day, days, shifted) => {
    expect(shiftDays(day, days)).toBe(shifted)
  })

  it("moves by exactly that many days within the range", () => {
    fc.assert(
      fc.property(anyDay, fc.integer({ min: -800, max: 800 }), (day, n) => {
        const shifted = shiftDays(day, n)
        expect(isCalendarDay(shifted)).toBe(true)
        if (shifted !== FIRST_DAY && shifted !== LAST_DAY) {
          expect(daysBetween(day, shifted)).toBe(n)
        }
      })
    )
  })
})

describe("shiftMonths", () => {
  it.each([
    ["2026-01-31", 1, "2026-02-28"],
    ["2024-01-31", 1, "2024-02-29"],
    ["2026-03-31", -1, "2026-02-28"],
    ["2026-10-24", 12, "2027-10-24"],
    ["2024-02-29", 12, "2025-02-28"],
    ["9999-12-15", 1, "9999-12-15"],
    ["0001-01-15", -12, "0001-01-15"],
  ])("gives %s and %d months %s", (day, months, shifted) => {
    expect(shiftMonths(day, months)).toBe(shifted)
  })

  it("keeps the day of the month, or takes the month's last one", () => {
    fc.assert(
      fc.property(anyDay, fc.integer({ min: -24, max: 24 }), (day, n) => {
        const shifted = shiftMonths(day, n)
        const month = monthOf(shifted)
        expect(month).toEqual(shiftMonth(monthOf(day), n))
        expect(Number(shifted.slice(8))).toBe(
          Math.min(Number(day.slice(8)), daysInMonth(month))
        )
      })
    )
  })
})

describe("movedDay", () => {
  it.each([
    ["ArrowLeft", false, "2026-10-23"],
    ["ArrowRight", false, "2026-10-25"],
    ["ArrowUp", false, "2026-10-17"],
    ["ArrowDown", false, "2026-10-31"],
    // 24 October 2026 is a Saturday.
    ["Home", false, "2026-10-19"],
    ["End", false, "2026-10-25"],
    ["PageUp", false, "2026-09-24"],
    ["PageDown", false, "2026-11-24"],
    ["PageUp", true, "2025-10-24"],
    ["PageDown", true, "2027-10-24"],
  ])("moves 2026-10-24 on %s (Shift: %s) to %s", (key, shiftKey, moved) => {
    expect(movedDay("2026-10-24", { key, shiftKey })).toBe(moved)
  })

  it.each(["Enter", " ", "Escape", "Tab", "a"])(
    "moves nothing on %j",
    (key) => {
      expect(movedDay("2026-10-24", { key, shiftKey: false })).toBeUndefined()
    }
  )

  it("keeps Home and End in the day's week, Monday to Sunday", () => {
    fc.assert(
      fc.property(anyDay, (day) => {
        const monday = movedDay(day, { key: "Home", shiftKey: false })
        const sunday = movedDay(day, { key: "End", shiftKey: false })
        if (monday !== undefined && monday !== FIRST_DAY) {
          expect(weekdayOf(monday)).toBe("monday")
          expect(daysBetween(monday, day)).toBeLessThan(7)
        }
        if (sunday !== undefined && sunday !== LAST_DAY) {
          expect(weekdayOf(sunday)).toBe("sunday")
          expect(daysBetween(day, sunday)).toBeLessThan(7)
        }
      })
    )
  })

  it("always lands on a day of the range", () => {
    fc.assert(
      fc.property(anyDay, anyMove, (day, key) => {
        const moved = movedDay(day, key)
        expect(moved !== undefined && isCalendarDay(moved)).toBe(true)
      })
    )
  })
})

describe("budapestDay", () => {
  it.each([
    // Budapest is an hour ahead of UTC in winter and two in summer.
    ["2026-12-21T22:59:59Z", "2026-12-21"],
    ["2026-12-21T23:00:00Z", "2026-12-22"],
    ["2026-07-01T21:59:59Z", "2026-07-01"],
    ["2026-07-01T22:00:00Z", "2026-07-02"],
  ])("gives the instant %s the day %s", (instant, day) => {
    expect(budapestDay(Date.parse(instant))).toBe(day)
  })

  it("keeps the day within the range", () => {
    expect(budapestDay(Date.parse("-000100-01-01T00:00:00Z"))).toBe(FIRST_DAY)
    expect(budapestDay(Date.parse("+010000-06-01T00:00:00Z"))).toBe(LAST_DAY)
  })

  it("gives no day for an instant that is no date", () => {
    expect(budapestDay(Number.NaN)).toBeUndefined()
    expect(budapestDay(Infinity)).toBeUndefined()
  })

  it("is a day of the range, the UTC day or the one after it", () => {
    fc.assert(
      fc.property(
        fc.date({
          min: new Date("0001-01-02T00:00:00Z"),
          max: new Date("9999-12-30T00:00:00Z"),
          noInvalidDate: true,
        }),
        (date) => {
          const day = budapestDay(date.getTime()) ?? ""
          expect(isCalendarDay(day)).toBe(true)
          const utc = date.toISOString().slice(0, 10)
          expect([utc, shiftDays(utc, 1)]).toContain(day)
        }
      )
    )
  })
})
