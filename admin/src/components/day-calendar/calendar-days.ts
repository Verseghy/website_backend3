/**
 * The days of the admin's own calendar, which the date inputs open (ADR 0021
 * §5: a week starts on Monday): a month laid out as weeks from Monday to
 * Sunday, the moves of the keyboard among its days, and the day of an
 * instant in Budapest.
 *
 * Why it exists: the browser's own calendar popup follows the browser's
 * language and its first weekday, which is Sunday in an American English
 * browser. These are the pure rules of the calendar that replaces it;
 * `DayCalendar.tsx` draws them.
 *
 * A day is the form's `YYYY-MM-DD` text throughout, as `DateInput` holds it,
 * from `0001-01-01` to `9999-12-31`, the days that `parseDay` of
 * `src/i18n/dates.ts` reads. The arithmetic runs on dates at midnight UTC,
 * so neither the browser's time zone nor a change of its clocks ever moves a
 * day.
 */
import type { Weekday } from "@/bindings/Weekday"

/** The first day that the calendar shows. */
export const FIRST_DAY = "0001-01-01"

/** The last day that the calendar shows. */
export const LAST_DAY = "9999-12-31"

/** The days of the week in the calendar's columns, Monday first. */
export const WEEKDAYS: readonly Weekday[] = [
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
  "sunday",
]

/** A month of the calendar. */
export interface CalendarMonth {
  /** The year, from 1 to 9999. */
  readonly year: number
  /** The month of the year, from 1 (January) to 12. */
  readonly month: number
}

/** A day in the form's form, with its parts. */
const ISO_DAY = /^(\d{4})-(\d{2})-(\d{2})$/

/** How many milliseconds a day has at midnight UTC, which has no clock change. */
const DAY_MS = 86_400_000

/**
 * Makes the date at midnight UTC of a year, a month and a day of the month,
 * which may lie outside the month: JavaScript's dates carry them over.
 *
 * @param year - the year; years below 100 are not read as 1900 to 1999.
 * @param month - the month, from 1; 0 and 13 are the months around the year.
 * @param day - the day of the month, from 1; 0 is the last of the month
 *   before.
 * @returns the date.
 */
function utcDate(year: number, month: number, day: number): Date {
  const date = new Date(0)
  // Not `Date.UTC`, which reads the years 0 to 99 as 1900 to 1999.
  date.setUTCFullYear(year, month - 1, day)
  return date
}

/**
 * Writes a date at midnight UTC as a day.
 *
 * @param date - the date.
 * @returns the day as `YYYY-MM-DD`, the year with four digits.
 */
function isoDay(date: Date): string {
  const year = String(date.getUTCFullYear()).padStart(4, "0")
  const month = String(date.getUTCMonth() + 1).padStart(2, "0")
  const day = String(date.getUTCDate()).padStart(2, "0")
  return `${year}-${month}-${day}`
}

/**
 * Reads a day of the calendar's range.
 *
 * @param day - the text.
 * @returns its date at midnight UTC, or `undefined` for a text that is no
 *   `YYYY-MM-DD` day from {@link FIRST_DAY} to {@link LAST_DAY}, such as
 *   `2026-02-30`.
 */
function readDay(day: string): Date | undefined {
  const [, year, month, dayOfMonth] = ISO_DAY.exec(day) ?? []
  if (year === undefined || Number(year) < 1) {
    return undefined
  }
  const date = utcDate(Number(year), Number(month), Number(dayOfMonth))
  return isoDay(date) === day ? date : undefined
}

/**
 * Whether a text is a day that the calendar can show.
 *
 * @param day - any text, such as the value of a form.
 * @returns `true` for a `YYYY-MM-DD` day from {@link FIRST_DAY} to
 *   {@link LAST_DAY}.
 */
export function isCalendarDay(day: string): boolean {
  return readDay(day) !== undefined
}

/**
 * Reads a day that the caller has checked, as a date at midnight UTC.
 *
 * @param day - a day of the calendar's range.
 * @returns its date.
 * @throws {RangeError} for any other text: a caller's mistake.
 */
function checkedDay(day: string): Date {
  const date = readDay(day)
  if (date === undefined) {
    throw new RangeError(`not a day of the calendar: ${day}`)
  }
  return date
}

/**
 * Keeps a date within the calendar's range.
 *
 * @param time - the date's milliseconds since the epoch.
 * @returns the day, {@link FIRST_DAY} or {@link LAST_DAY} for a date beyond
 *   them.
 */
function clampedDay(time: number): string {
  const first = checkedDay(FIRST_DAY).getTime()
  const last = checkedDay(LAST_DAY).getTime()
  return isoDay(new Date(Math.min(Math.max(time, first), last)))
}

/**
 * The month that holds a day.
 *
 * @param day - a day of the calendar's range.
 * @returns its year and month.
 * @throws {RangeError} for a text that is no such day.
 */
export function monthOf(day: string): CalendarMonth {
  const date = checkedDay(day)
  return { year: date.getUTCFullYear(), month: date.getUTCMonth() + 1 }
}

/**
 * How many days a month has.
 *
 * @param month - the month.
 * @returns 28 to 31.
 */
export function daysInMonth({ year, month }: CalendarMonth): number {
  return utcDate(year, month + 1, 0).getUTCDate()
}

/**
 * The day of the week of a day.
 *
 * @param day - a day of the calendar's range.
 * @returns its day of the week.
 * @throws {RangeError} for a text that is no such day.
 */
export function weekdayOf(day: string): Weekday {
  // getUTCDay counts from Sunday, 0; the calendar's weeks start on Monday.
  const index = (checkedDay(day).getUTCDay() + 6) % 7
  return WEEKDAYS[index] as Weekday
}

/**
 * A month laid out in the calendar's weeks, Monday to Sunday.
 *
 * @param month - the month, from January of year 1 to December of 9999.
 * @returns its weeks, four to six, each with seven places in the order of
 *   {@link WEEKDAYS}: the month's days in order, and `null` where a day of
 *   the months around it would stand.
 */
export function monthWeeks(
  month: CalendarMonth
): readonly (readonly (string | null)[])[] {
  const count = daysInMonth(month)
  const first = utcDate(month.year, month.month, 1)
  // The places before the 1st: none when it is a Monday.
  const before = (first.getUTCDay() + 6) % 7
  const weeks: (string | null)[][] = []
  for (let start = -before; start < count; start += 7) {
    const week: (string | null)[] = []
    for (let place = start; place < start + 7; place += 1) {
      week.push(
        place >= 0 && place < count
          ? isoDay(utcDate(month.year, month.month, place + 1))
          : null
      )
    }
    weeks.push(week)
  }
  return weeks
}

/**
 * The month some months before or after another, within the calendar's
 * range.
 *
 * @param month - the month.
 * @param months - how many months later; a negative number for earlier.
 * @returns that month, or the range's first or last month for one beyond
 *   them.
 */
export function shiftMonth(
  month: CalendarMonth,
  months: number
): CalendarMonth {
  const index = Math.min(
    Math.max((month.year - 1) * 12 + month.month - 1 + months, 0),
    9999 * 12 - 1
  )
  return { year: Math.floor(index / 12) + 1, month: (index % 12) + 1 }
}

/**
 * Whether two months are the same.
 *
 * @param one - a month.
 * @param other - another one.
 * @returns `true` for the same year and month.
 */
export function isSameMonth(one: CalendarMonth, other: CalendarMonth): boolean {
  return one.year === other.year && one.month === other.month
}

/**
 * The day some days before or after another, within the calendar's range.
 *
 * @param day - a day of the calendar's range.
 * @param days - how many days later; a negative number for earlier.
 * @returns that day, or {@link FIRST_DAY} or {@link LAST_DAY} for one beyond
 *   them.
 * @throws {RangeError} for a `day` that is no such day.
 */
export function shiftDays(day: string, days: number): string {
  return clampedDay(checkedDay(day).getTime() + days * DAY_MS)
}

/**
 * The same day of the month some months before or after a day, or the
 * month's last day when it has no such day (31 January and one month later
 * is 28 or 29 February).
 *
 * @param day - a day of the calendar's range.
 * @param months - how many months later; a negative number for earlier.
 * @returns that day, within the calendar's range.
 * @throws {RangeError} for a `day` that is no such day.
 */
export function shiftMonths(day: string, months: number): string {
  const date = checkedDay(day)
  const target = shiftMonth(monthOf(day), months)
  const dayOfMonth = Math.min(date.getUTCDate(), daysInMonth(target))
  return isoDay(utcDate(target.year, target.month, dayOfMonth))
}

/** A key that moves the focus among the calendar's days. */
export interface CalendarKey {
  /** The key's `KeyboardEvent.key`. */
  readonly key: string
  /** Whether Shift was held. */
  readonly shiftKey: boolean
}

/**
 * Where a key moves the focus from a day of the calendar, as the date picker
 * of the WAI-ARIA Authoring Practices moves it: the arrows by a day or a
 * week, Home and End to the week's Monday and Sunday, Page Up and Page Down
 * by a month, and with Shift by a year, to the same day of the month or the
 * month's last day.
 *
 * @param day - the day that has the focus, a day of the calendar's range.
 * @param key - the key pressed.
 * @returns the day that gets the focus, within the calendar's range, or
 *   `undefined` for a key that moves nothing.
 * @throws {RangeError} for a `day` that is no such day.
 */
export function movedDay(
  day: string,
  { key, shiftKey }: CalendarKey
): string | undefined {
  switch (key) {
    case "ArrowLeft":
      return shiftDays(day, -1)
    case "ArrowRight":
      return shiftDays(day, 1)
    case "ArrowUp":
      return shiftDays(day, -7)
    case "ArrowDown":
      return shiftDays(day, 7)
    case "Home":
      return shiftDays(day, -WEEKDAYS.indexOf(weekdayOf(day)))
    case "End":
      return shiftDays(day, 6 - WEEKDAYS.indexOf(weekdayOf(day)))
    case "PageUp":
      return shiftMonths(day, shiftKey ? -12 : -1)
    case "PageDown":
      return shiftMonths(day, shiftKey ? 12 : 1)
    default:
      return undefined
  }
}

/** The calendar day of an instant in Budapest, by its numeric parts. */
const BUDAPEST_DAY = new Intl.DateTimeFormat("en-GB", {
  timeZone: "Europe/Budapest",
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
})

/**
 * The calendar day of an instant in Budapest, the school's time zone (ADR
 * 0010), whatever the browser's own zone is.
 *
 * @param instant - the instant, in milliseconds since the epoch.
 * @returns the day as `YYYY-MM-DD`, kept within the calendar's range;
 *   `undefined` for an instant that is no finite date, such as `NaN`.
 */
export function budapestDay(instant: number): string | undefined {
  const date = new Date(instant)
  if (Number.isNaN(date.getTime())) {
    return undefined
  }
  // Before the first day, Intl would write the years before Christ without
  // their era: year 0 as 1.
  if (instant < checkedDay(FIRST_DAY).getTime()) {
    return FIRST_DAY
  }
  const parts = new Map(
    BUDAPEST_DAY.formatToParts(date).map(({ type, value }) => [type, value])
  )
  const year = Number(parts.get("year"))
  if (year > 9999) {
    return LAST_DAY
  }
  return isoDay(
    utcDate(year, Number(parts.get("month")), Number(parts.get("day")))
  )
}
