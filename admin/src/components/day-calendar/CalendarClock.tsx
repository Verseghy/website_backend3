/**
 * The clock that the admin's calendar reads for the one thing it needs the
 * current time for: which month to show, and which day to focus, when it
 * opens over a field that holds no day.
 *
 * It only chooses the view. The calendar never puts that day into a form:
 * a day that a form fills in by itself is the server's Budapest day (ADR
 * 0018 §1.3, ADR 0010 point 7), which a screen asks the server for, as the
 * post form does with `getDefaults`, because a PC's clock may be wrong.
 *
 * Why a context: backend3 reads the browser's clock in `src/main.tsx` only
 * and passes it down (`admin/CLAUDE.md`, "Configuration is explicit"). The
 * layout (`src/layout/AppLayout.tsx`) provides the clock that `main.tsx`
 * gives `AdminApp`, and a test provides a fixed one. Outside a provider
 * there is no clock, and the calendar opens on {@link FALLBACK_DAY}.
 */
import { createContext, useContext, type ReactNode } from "react"

import { budapestDay } from "./calendar-days"

/**
 * The day that the calendar opens on, outside a provider, over a field that
 * holds no day: the first day of ADR 0021's own example year. The admin
 * always has a provider; only a test that leaves it out gets this.
 */
export const FALLBACK_DAY = "2026-01-01"

/** The current time in milliseconds since the epoch, or no clock. */
const ClockContext = createContext<(() => number) | undefined>(undefined)

/**
 * Provides the calendar's clock to the screens inside it.
 *
 * @param props.now - the current time in milliseconds since the epoch;
 *   `main.tsx` passes `Date.now`.
 * @param props.children - the screens.
 * @returns the children, with the clock.
 */
export function CalendarClockProvider({
  now,
  children,
}: {
  readonly now: () => number
  readonly children: ReactNode
}) {
  return <ClockContext value={now}>{children}</ClockContext>
}

/**
 * Reads the provider's clock at the moment of the call, such as when a
 * calendar opens.
 *
 * @returns a function that gives today's day in Budapest as `YYYY-MM-DD`,
 *   whatever the browser's time zone, or {@link FALLBACK_DAY} without a
 *   provider or for a clock that gives no date.
 */
export function useCalendarToday(): () => string {
  const now = useContext(ClockContext)
  return () =>
    (now === undefined ? undefined : budapestDay(now())) ?? FALLBACK_DAY
}
