/**
 * The react-query keys of „Heti étlap” (ADR 0018 §4.2): one week, which the
 * page reads (`./CanteenWeekPage.tsx`) and the week editor replaces with a
 * save's answer or reads again after a refused one
 * (`./CanteenWeekEditor.tsx`), and the opening week. They live apart from
 * both screens so that neither imports the other.
 */
import { CANTEEN_WEEKS_RESOURCE } from "./canteen-week-handlers"

/**
 * The react-query key of one week.
 *
 * @param isoYear - the ISO year.
 * @param isoWeek - the week's number.
 * @returns the key, which a test or a screen may read or refresh.
 */
export function canteenWeekQueryKey(isoYear: number, isoWeek: number) {
  return [CANTEEN_WEEKS_RESOURCE, "getCanteenWeek", isoYear, isoWeek] as const
}

/** The react-query key of the opening week. */
export const OPENING_WEEK_QUERY_KEY = [
  CANTEEN_WEEKS_RESOURCE,
  "getDefaults",
] as const
