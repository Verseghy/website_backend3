/**
 * The admin's own calendar, in Hungarian with weeks from Monday to Sunday
 * (ADR 0021 §5), which `DateInput` and `WallTimeInput` open from their
 * calendar button in place of the browser's own popup: that one followed the
 * browser's language and first weekday, Sunday in an American English
 * browser.
 *
 * - `DayCalendarButton` is the button and its popup, a dialog of Base UI's
 *   popover, as the record picker's (`src/resources/RecordPicker.tsx`): it
 *   opens on the field's day, or without one on today's day in Budapest by
 *   the clock of `CalendarClock.tsx`, closes on Escape or a click outside,
 *   and gives the focus back to the button, at once when a day is picked or
 *   Escape closes it, so that a Tab pressed right after goes on to the next
 *   field (`src/components/popup-focus/popup-focus.ts`).
 * - `DayCalendar` is the month: a grid of its days under the weekdays, with
 *   the months before and after it. The keyboard works as in the date
 *   picker dialog of the WAI-ARIA Authoring Practices: the arrows move by a
 *   day or a week, Home and End to Monday and Sunday, Page Up and Page Down
 *   by a month, with Shift by a year, and Enter or Space picks the day,
 *   once however long Enter is held down. Only the focused day is in the tab
 *   order, after the month buttons.
 *
 * Every word comes from `app.form.calendar` of `hu.ts` (ADR 0048), never
 * from `Intl`, whose month and weekday names follow the browser's data. The
 * pure rules are in `calendar-days.ts`.
 */
import { CalendarIcon, ChevronLeft, ChevronRight } from "lucide-react"
import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
} from "react"

import { repeatsEnter, returnFocus } from "@/components/popup-focus/popup-focus"
import { Button } from "@/components/ui/button"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { useT, type TypedTranslate } from "@/i18n/keys"

import {
  WEEKDAYS,
  isCalendarDay,
  isSameMonth,
  monthOf,
  monthWeeks,
  movedDay,
  shiftMonth,
  shiftMonths,
  weekdayOf,
} from "./calendar-days"
import { useCalendarToday } from "./CalendarClock"
import { monthName, yearMonthName } from "./month-name"

/**
 * The name of a day that its button has: „2026. október 24., szombat”.
 *
 * @param t - the typed translate function.
 * @param day - a day of the calendar's range.
 * @returns the name.
 */
function dayName(t: TypedTranslate, day: string): string {
  const month = monthOf(day)
  return t("app.form.calendar.day", {
    year: month.year,
    month: monthName(t, month),
    day: Number(day.slice(8)),
    weekday: t(`app.form.calendar.weekdays.${weekdayOf(day)}`),
  })
}

/** Props of {@link DayCalendar}. */
export interface DayCalendarProps {
  /** The day that the field holds, `YYYY-MM-DD`; none is marked without it. */
  readonly selected: string | undefined
  /** The day that has the focus first, whose month is shown first. */
  readonly initial: string
  /**
   * Gets the day that the editor picked with the pointer, Enter or Space.
   *
   * @param day - the day as `YYYY-MM-DD`.
   */
  readonly onPick: (day: string) => void
  /**
   * The element that gets the focused day's button, for the popup's first
   * focus.
   */
  readonly focusedDayRef?: Ref<HTMLButtonElement>
}

/**
 * The month of the calendar, with the buttons of the months around it.
 *
 * @param props - see {@link DayCalendarProps}.
 * @returns the month's title, its two buttons and the grid of its days.
 */
export function DayCalendar({
  selected,
  initial,
  onPick,
  focusedDayRef,
}: DayCalendarProps) {
  const t = useT()
  const titleId = useId()
  const [focused, setFocused] = useState(initial)
  const shown = monthOf(focused)
  const grid = useRef<HTMLTableElement>(null)
  // Set by a key that moved the focus, so that the moved day's button takes
  // it once it is rendered; a month button keeps the focus for itself.
  const moveFocus = useRef(false)
  useEffect(() => {
    if (moveFocus.current) {
      moveFocus.current = false
      grid.current
        ?.querySelector<HTMLButtonElement>('button[tabindex="0"]')
        ?.focus()
    }
  }, [focused])

  const showMonth = (months: number) => {
    setFocused(shiftMonths(focused, months))
  }
  const onKeyDown = (event: KeyboardEvent) => {
    // The Enter that opened the calendar is still down: it picks nothing.
    if (repeatsEnter(event)) {
      event.preventDefault()
      return
    }
    // The browser's and the desktop's own shortcuts, such as Alt and an
    // arrow for the page before this one, are not the calendar's.
    if (event.altKey || event.ctrlKey || event.metaKey) {
      return
    }
    const next = movedDay(focused, event)
    if (next === undefined) {
      return
    }
    // The page would scroll on the arrows and the page keys.
    event.preventDefault()
    // A key that keeps the day (Home on a Monday) leaves the focus there.
    moveFocus.current = next !== focused
    setFocused(next)
  }
  const first = isSameMonth(shiftMonth(shown, -1), shown)
  const last = isSameMonth(shiftMonth(shown, 1), shown)
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <Button
          type="button"
          variant="ghost"
          size="icon"
          aria-label={t("app.form.calendar.previous_month")}
          disabled={first}
          onClick={() => {
            showMonth(-1)
          }}
        >
          <ChevronLeft />
        </Button>
        <div id={titleId} aria-live="polite" className="font-medium">
          {yearMonthName(t, shown)}
        </div>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          aria-label={t("app.form.calendar.next_month")}
          disabled={last}
          onClick={() => {
            showMonth(1)
          }}
        >
          <ChevronRight />
        </Button>
      </div>
      <table
        ref={grid}
        role="grid"
        aria-labelledby={titleId}
        className="border-collapse text-center"
      >
        <thead>
          <tr>
            {WEEKDAYS.map((weekday) => (
              <th
                key={weekday}
                scope="col"
                abbr={t(`app.form.calendar.weekdays.${weekday}`)}
                className="size-9 text-xs font-normal text-muted-foreground"
              >
                {t(`app.form.calendar.weekdays_short.${weekday}`)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody onKeyDown={onKeyDown}>
          {monthWeeks(shown).map((week) => (
            <tr key={week.find((day) => day !== null)}>
              {week.map((day, place) =>
                day === null ? (
                  <td key={`empty-${String(place)}`} role="gridcell" />
                ) : (
                  <td
                    key={day}
                    // Explicit: not every tool maps a cell of a `grid` table.
                    role="gridcell"
                    aria-selected={day === selected}
                  >
                    <Button
                      ref={day === focused ? focusedDayRef : undefined}
                      type="button"
                      variant={day === selected ? "default" : "ghost"}
                      size="icon"
                      tabIndex={day === focused ? 0 : -1}
                      aria-label={dayName(t, day)}
                      className="font-normal tabular-nums"
                      onClick={() => {
                        onPick(day)
                      }}
                    >
                      {Number(day.slice(8))}
                    </Button>
                  </td>
                )
              )}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** Props of {@link DayCalendarButton}. */
export interface DayCalendarButtonProps {
  /** The id of the field's label, which names the button. */
  readonly labelledBy: string
  /** The day that the field holds; any other value counts as none. */
  readonly selected: unknown
  /** Whether the field is disabled. */
  readonly disabled?: boolean
  /** The button's classes, for its place beside the field. */
  readonly className?: string
  /**
   * Gets the day that the editor picked; the popup closes after it.
   *
   * @param day - the day as `YYYY-MM-DD`.
   */
  readonly onPick: (day: string) => void
}

/**
 * The calendar button of a date field, and the calendar that it opens.
 *
 * @param props - see {@link DayCalendarButtonProps}.
 * @returns the button, with its popup while it is open.
 */
export function DayCalendarButton({
  labelledBy,
  selected,
  disabled,
  className,
  onPick,
}: DayCalendarButtonProps) {
  const t = useT()
  const today = useCalendarToday()
  const [isOpen, setOpen] = useState(false)
  // Read when the popup opens: a page left open over midnight opens on the
  // new day. Kept while it is open.
  const [initial, setInitial] = useState<string>()
  const focusedDay = useRef<HTMLButtonElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const popup = useRef<HTMLDivElement>(null)
  const day =
    typeof selected === "string" && isCalendarDay(selected)
      ? selected
      : undefined
  return (
    <Popover
      open={isOpen}
      onOpenChange={(open, { reason }) => {
        if (open) {
          setInitial(day ?? today())
        } else if (reason === "escape-key") {
          // Only for Escape: a press outside the popup keeps its target, and
          // Tab out of the popup moves the focus itself.
          returnFocus(popup.current, trigger.current)
        }
        setOpen(open)
      }}
    >
      <PopoverTrigger
        ref={trigger}
        aria-labelledby={labelledBy}
        disabled={disabled}
        onKeyDown={(event) => {
          // The Enter that picked is still down: it opens nothing.
          if (repeatsEnter(event)) {
            event.preventDefault()
          }
        }}
        render={
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className={className}
          />
        }
      >
        <CalendarIcon />
      </PopoverTrigger>
      <PopoverContent
        ref={popup}
        align="end"
        aria-label={t("app.form.calendar.label")}
        className="w-auto p-3"
        initialFocus={focusedDay}
      >
        {initial === undefined ? null : (
          <DayCalendar
            selected={day}
            initial={initial}
            focusedDayRef={focusedDay}
            onPick={(picked) => {
              returnFocus(popup.current, trigger.current)
              setOpen(false)
              onPick(picked)
            }}
          />
        )}
      </PopoverContent>
    </Popover>
  )
}
