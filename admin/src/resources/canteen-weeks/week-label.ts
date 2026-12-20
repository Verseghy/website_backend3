/**
 * The words of the canteen's week view, „Heti étlap”: the week picker's
 * label, as ADR 0018 §4.2 writes it, „2026. 44. hét (okt. 26. – okt. 30.)”,
 * and the address of a week on the admin's screen.
 *
 * The label is made from what the server sends: the ISO year and number of
 * the week, and the calendar days of its Monday and Friday as `YYYY-MM-DD`
 * (ADR 0010). The month's abbreviation comes from `canteen.months` of
 * `hu.ts` (ADR 0021 §5), and no day becomes a JavaScript `Date`, whose time
 * zone could move it, nor goes through `Intl`, whose abbreviations change
 * with the browser's data.
 */
import type { TypedTranslate } from "@/i18n/keys"

/** The months of the year as the keys of `canteen.months` name them. */
export const MONTHS = [
  "january",
  "february",
  "march",
  "april",
  "may",
  "june",
  "july",
  "august",
  "september",
  "october",
  "november",
  "december",
] as const

/** A calendar day as the API writes it, with its month and its day. */
const ISO_DAY = /^\d{4}-(\d{2})-(\d{2})$/

/**
 * Writes a calendar day as the week picker's label writes it: the month's
 * abbreviation and the day of the month, „okt. 26.”.
 *
 * @param t - the typed translate function of the admin.
 * @param day - the calendar day as the API writes it, `YYYY-MM-DD`.
 * @returns the short day; the text itself for one that is no such day,
 *   which the readers of the answers never pass on.
 */
export function formatShortDay(t: TypedTranslate, day: string): string {
  const [, month, dayOfMonth] = ISO_DAY.exec(day) ?? []
  const name = MONTHS[Number(month) - 1]
  if (name === undefined || dayOfMonth === undefined) {
    return day
  }
  return t("canteen.week.short_day", {
    month: t(`canteen.months.${name}`),
    day: Number(dayOfMonth),
  })
}

/** What the label of a week is made of. */
export interface WeekLabelParts {
  /** The ISO week-numbering year. */
  readonly isoYear: number
  /** The week's number in its ISO year. */
  readonly isoWeek: number
  /** The week's Monday, `YYYY-MM-DD`. */
  readonly monday: string
  /** The week's Friday, `YYYY-MM-DD`. */
  readonly friday: string
}

/**
 * The week picker's label of a week, „2026. 44. hét (okt. 26. – okt. 30.)”.
 * The year is the ISO year, which at the year's end differs from the
 * calendar year of some of its days: „2026. 53. hét (dec. 28. – jan. 1.)”.
 *
 * @param t - the typed translate function of the admin.
 * @param parts - the week's ISO year and number, and its Monday and Friday.
 * @returns the label.
 */
export function formatWeekLabel(
  t: TypedTranslate,
  { isoYear, isoWeek, monday, friday }: WeekLabelParts
): string {
  return t("canteen.week.label", {
    year: isoYear,
    week: isoWeek,
    from: formatShortDay(t, monday),
    to: formatShortDay(t, friday),
  })
}

/**
 * The address of a week below the screen's own, `<year>/<week>`, as the
 * screen's routes read it.
 *
 * @param isoYear - the ISO year.
 * @param isoWeek - the week's number.
 * @returns the relative path, such as `2026/53`.
 */
export function weekPath(isoYear: number, isoWeek: number): string {
  return `${isoYear}/${isoWeek}`
}

/**
 * Reads a week's address segments, as the screen's routes hand them over.
 *
 * @param isoYear - the year's segment.
 * @param isoWeek - the week's segment.
 * @returns the two numbers when both segments are ASCII digits, which the
 *   server then judges; otherwise `undefined`.
 */
export function readWeekPath(
  isoYear: string | undefined,
  isoWeek: string | undefined
): { readonly isoYear: number; readonly isoWeek: number } | undefined {
  const digits = /^\d{1,9}$/
  if (
    isoYear === undefined ||
    isoWeek === undefined ||
    !digits.test(isoYear) ||
    !digits.test(isoWeek)
  ) {
    return undefined
  }
  return { isoYear: Number(isoYear), isoWeek: Number(isoWeek) }
}
