/**
 * The Hungarian names of the months, from `hu.ts` and not from `Intl`, whose
 * names follow the browser's data: for the calendar's heading and days
 * (`./DayCalendar.tsx`) and for the months that the dashboard counts
 * (`src/dashboard/PostStatistics.tsx`).
 */
import type { TypedTranslate } from "@/i18n/keys"

import type { CalendarMonth } from "./calendar-days"

/** The months of the year as the keys of `app.form.calendar.months` name them. */
const MONTH_NAMES = [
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

/**
 * The Hungarian name of a month.
 *
 * @param t - the typed translate function.
 * @param month - the month.
 * @returns the name, such as „október”.
 */
export function monthName(t: TypedTranslate, { month }: CalendarMonth): string {
  return t(`app.form.calendar.months.${MONTH_NAMES[month - 1] ?? "january"}`)
}

/**
 * The Hungarian name of a month of a year.
 *
 * @param t - the typed translate function.
 * @param month - the month.
 * @returns the name, such as „2026. október”.
 */
export function yearMonthName(t: TypedTranslate, month: CalendarMonth): string {
  return t("app.form.calendar.month", {
    year: month.year,
    month: monthName(t, month),
  })
}
