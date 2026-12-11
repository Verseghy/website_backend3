/**
 * Days and instants in the Hungarian forms of ADR 0021 §5: a day is
 * `2026. 10. 24.`, a date and time `2026. 10. 24. 14:05` in Europe/Budapest
 * (ADR 0010). The API only ever sees ISO 8601, and an event's start and end
 * as the Budapest wall time `YYYY-MM-DD HH:MM:SS`, which the server converts.
 */

/** A day as the API writes it: `YYYY-MM-DD`. */
const ISO_DAY = /^(\d{4})-(\d{2})-(\d{2})$/

/**
 * A day as an editor types it: year, month and day in this order, separated
 * by a dot, a hyphen or a slash, with or without spaces and the last dot.
 */
const TYPED_DAY =
  /^\s*(\d{4})\s*[-./]\s*(\d{1,2})\s*[-./]\s*(\d{1,2})\s*\.?\s*$/

/** ADR 0021 §5's date and time. */
const DATE_TIME = new Intl.DateTimeFormat("hu-HU", {
  timeZone: "Europe/Budapest",
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
})

/**
 * Whether the calendar has the day.
 *
 * @param year - the year; the server takes 1 to 9999.
 * @param month - the month, from 1.
 * @param day - the day of the month, from 1.
 * @returns `false` for a day such as 30 February.
 */
function isCalendarDay(year: number, month: number, day: number): boolean {
  const date = new Date(0)
  // Not `Date.UTC`, which reads the years 0 to 99 as 1900 to 1999.
  date.setUTCFullYear(year, month - 1, day)
  return (
    year >= 1 && date.getUTCMonth() === month - 1 && date.getUTCDate() === day
  )
}

/**
 * Reads a day that an editor typed, in the Hungarian or the ISO form.
 *
 * @param text - the text, such as `2026. 10. 24.`, `2026.10.24` or
 *   `2026-10-24`.
 * @returns the day as `YYYY-MM-DD`, or `undefined` when the text names no day
 *   of the calendar.
 */
export function parseDay(text: string): string | undefined {
  const [, year, month, day] = TYPED_DAY.exec(text) ?? []
  if (
    year === undefined ||
    !isCalendarDay(Number(year), Number(month), Number(day))
  ) {
    return undefined
  }
  return `${year}-${month.padStart(2, "0")}-${day.padStart(2, "0")}`
}

/**
 * Writes a day in the Hungarian form.
 *
 * @param day - the day as `YYYY-MM-DD`.
 * @returns the day such as `2026. 10. 24.`; any other text unchanged, so that
 *   an input never hides what its form holds.
 */
export function formatDay(day: string): string {
  return day.replace(ISO_DAY, "$1. $2. $3.")
}

/**
 * Writes an instant as a date and time in Europe/Budapest.
 *
 * @param instant - an RFC 3339 instant, as the API sends it.
 * @returns the time such as `2026. 10. 24. 14:05`, on the 24-hour clock.
 * @throws {RangeError} when the text is no instant; check it with
 *   {@link isInstant} where an answer is read.
 */
export function formatInstant(instant: string): string {
  return DATE_TIME.format(new Date(instant))
}

/**
 * Whether a value is an instant that {@link formatInstant} can write.
 *
 * @param value - any value, such as a member of a JSON answer.
 * @returns `true` for a text that names an instant.
 */
export function isInstant(value: unknown): value is string {
  return typeof value === "string" && !Number.isNaN(Date.parse(value))
}

/**
 * An event's start or end as the API writes it: the Europe/Budapest wall time
 * `YYYY-MM-DD HH:MM:SS` (ADR 0010, `EventWallTime` of the bindings).
 */
const WALL_TIME = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):(\d{2})$/

/**
 * Whether a value is a wall time in the API's form, which
 * {@link formatWallTime} writes in the Hungarian form.
 *
 * It checks the form only, as the server's `EventWallTime` reads it: a day of
 * the calendar from year 1, hours 00 to 23, minutes and seconds 00 to 59 (no
 * leap second). Whether Budapest's clocks show that time is the server's
 * question: it never sends a time that the spring change skips.
 *
 * @param value - any value, such as a member of a JSON answer.
 * @returns `true` for a text such as `2026-10-24 14:05:00`.
 */
export function isWallTime(value: unknown): value is string {
  if (typeof value !== "string") {
    return false
  }
  const [, year, month, day, hour, minute, second] = WALL_TIME.exec(value) ?? []
  return (
    year !== undefined &&
    isCalendarDay(Number(year), Number(month), Number(day)) &&
    Number(hour) <= 23 &&
    Number(minute) <= 59 &&
    Number(second) <= 59
  )
}

/**
 * Writes an event's wall time as ADR 0021 §5's date and time.
 *
 * The text already is Budapest's time, so nothing converts it: the browser's
 * own time zone never moves it. The seconds, which the date and time form
 * does not show, are left out, as {@link formatInstant} leaves them out.
 *
 * @param wall - the wall time as the API sends it, `YYYY-MM-DD HH:MM:SS`.
 * @returns the time such as `2026. 10. 24. 14:05`; any other text unchanged,
 *   so that a cell never hides what the answer held.
 */
export function formatWallTime(wall: string): string {
  return isWallTime(wall) ? wall.replace(WALL_TIME, "$1. $2. $3. $4:$5") : wall
}

/**
 * A wall time as an editor types it: a day in one of {@link parseDay}'s
 * forms, then the time on the 24-hour clock, hours and minutes with or
 * without the seconds. The day and the time are parted by white space, the
 * day's last dot or a `T`.
 */
const TYPED_WALL_TIME =
  /^\s*(\d{4})\s*[-./]\s*(\d{1,2})\s*[-./]\s*(\d{1,2})(?:\s*\.\s*|\s+|\s*T\s*)(\d{1,2})\s*:\s*(\d{2})(?:\s*:\s*(\d{2}))?\s*$/

/**
 * Reads an event's start or end that an editor typed, in the Hungarian or the
 * API's form.
 *
 * Nothing converts it: the text is Budapest's time, and so is the result.
 * Whether Budapest's clocks show that time is the server's question
 * (`field_invalid_time` for one that the spring change skips).
 *
 * @param text - the text, such as `2026. 10. 24. 14:05`,
 *   `2026. 10. 24. 14:05:52`, `2026.10.24. 9:05` or `2026-10-24 14:05:00`.
 * @returns the wall time as `YYYY-MM-DD HH:MM:SS`, the seconds `00` when the
 *   text has none, or `undefined` when the text names no time of a calendar
 *   day: hours 0 to 23, minutes and seconds 0 to 59.
 */
export function parseWallTime(text: string): string | undefined {
  const [, year, month, day, hour, minute, second = "00"] =
    TYPED_WALL_TIME.exec(text) ?? []
  if (
    year === undefined ||
    !isCalendarDay(Number(year), Number(month), Number(day)) ||
    Number(hour) > 23 ||
    Number(minute) > 59 ||
    Number(second) > 59
  ) {
    return undefined
  }
  const pad = (part: string) => part.padStart(2, "0")
  return `${year}-${pad(month)}-${pad(day)} ${pad(hour)}:${minute}:${second}`
}

/**
 * Writes an event's wall time as the date and time input shows it: ADR 0021
 * §5's form, with the seconds when they are not zero.
 *
 * The 136 legacy events whose picker left seconds (ADR 0010, "Context") show
 * them here, so that a save that leaves the field as it is keeps the stored
 * time to the second; {@link formatWallTime}, which lists show, leaves them
 * out.
 *
 * @param wall - the wall time as the API sends it, `YYYY-MM-DD HH:MM:SS`.
 * @returns the time such as `2026. 10. 24. 14:05` or
 *   `2026. 10. 24. 00:00:52`; any other text unchanged, so that an input
 *   never hides what its form holds.
 */
export function formatWallTimeInput(wall: string): string {
  if (!isWallTime(wall)) {
    return wall
  }
  const seconds = wall.slice(17)
  return seconds === "00"
    ? formatWallTime(wall)
    : `${formatWallTime(wall)}:${seconds}`
}

/**
 * The wall time of another day at the time that `current` has.
 *
 * @param day - the day as `YYYY-MM-DD`, such as a calendar's pick.
 * @param current - the wall time that the input holds, if it holds one.
 * @param time - the time of day, `HH:MM:SS`, for a `current` that is no wall
 *   time: the start of a whole-day event is `00:00:00`, its end `23:59:00`
 *   (parity EVT-03).
 * @returns `day` at that time as `YYYY-MM-DD HH:MM:SS`, or `undefined` when
 *   `day` names no day of the calendar.
 */
export function wallTimeOnDay(
  day: string,
  current: string | undefined,
  time: string
): string | undefined {
  if (parseDay(day) !== day) {
    return undefined
  }
  const wall = `${day} ${current !== undefined && isWallTime(current) ? current.slice(11) : time}`
  return isWallTime(wall) ? wall : undefined
}
