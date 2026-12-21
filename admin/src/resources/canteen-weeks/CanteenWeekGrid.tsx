/**
 * The grid of one week of the canteen's week view, „Heti étlap” (ADR 0018
 * §4.2): a row for each day from Monday to Friday, with its date, its
 * dishes labelled by course and a link to the single-day form, and below
 * it the Saturday and Sunday days that exist, read-only, each with a link to
 * its form.
 *
 * This grid only shows the week: it is the screen of an account that may
 * list the week but not save it. An account that may save it gets the week
 * editor instead (`./CanteenWeekEditor.tsx`, ADR 0018 §4.4), which shares
 * the row heading, the columns, the link to a day's form and the weekend's
 * days with this grid. Here a day is created and edited with the single-day
 * form of the canteen days (`src/resources/canteen-days/`, ADR 0018 §4.5):
 * an empty weekday links its create form with the date filled in
 * (`?source=`, which ra-core's create form reads), and a day its edit form.
 * Each link stands behind the access gate of its action on `canteen_days`,
 * as every create and edit button does.
 *
 * Every day is the server's: its date as the calendar day `YYYY-MM-DD`,
 * written as ADR 0021 §5's date, its day of the week, and its dishes by
 * course, soups first and two of one course in the order of the day's slots
 * (ADR 0018 §4.6). The grid keeps that order and turns no day into a
 * JavaScript `Date` (ADR 0010).
 */
import { LinkBase, useCreatePath } from "ra-core"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { Weekday } from "@/bindings/Weekday"
import { buttonVariants } from "@/components/ui/button"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table"
import { formatDay } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { CANTEEN_DAYS_RESOURCE } from "@/resources/canteen-days/canteen-day-handlers"
import { truncateText } from "@/resources/truncate-text"

/**
 * The query of a create form that fills in a canteen day's date: ra-core's
 * create page reads its record from `source`.
 *
 * @param date - the calendar day, `YYYY-MM-DD`.
 * @returns the query, with its `?`.
 */
export function createDaySearch(date: string): string {
  return `?${new URLSearchParams({ source: JSON.stringify({ date }) })}`
}

/**
 * A day's dishes, each labelled by its course, in the server's order, or
 * that the day has no menu.
 *
 * @param props.day - the day, or `null` for a weekday without one.
 * @returns the list of dishes, or the line that says there is none.
 */
function Dishes({ day }: { readonly day: CanteenDayResponse | null }) {
  const t = useT()
  if (day === null) {
    return (
      <span className="text-muted-foreground">{t("canteen.week.no_menu")}</span>
    )
  }
  return (
    <ul className="space-y-0.5">
      {day.dishes.map((dish) => {
        const shown = truncateText(dish.name)
        return (
          <li key={dish.id} title={shown === dish.name ? undefined : dish.name}>
            {t("resources.canteen_days.dish", {
              course: t(`enums.dish_course.${dish.course}`),
              name: shown,
            })}
          </li>
        )
      })}
    </ul>
  )
}

/**
 * The link of a row to the single-day form: the day's edit form, or the
 * create form with the row's date filled in.
 *
 * @param props.date - the row's calendar day.
 * @param props.day - the row's day, or `null` for a weekday without one.
 * @returns the link, for an account that may take that step on canteen
 *   days; nothing otherwise.
 */
export function DayLink({
  date,
  day,
}: {
  readonly date: string
  readonly day: CanteenDayResponse | null
}) {
  const t = useT()
  const createPath = useCreatePath()
  const shown = formatDay(date)
  const className = buttonVariants({ variant: "outline", size: "sm" })
  if (day === null) {
    return (
      <ResourceAccessGate action="create" resource={CANTEEN_DAYS_RESOURCE}>
        <LinkBase
          to={{
            pathname: createPath({
              resource: CANTEEN_DAYS_RESOURCE,
              type: "create",
            }),
            search: createDaySearch(date),
          }}
          aria-label={t("canteen.week.create_day", { date: shown })}
          className={className}
        >
          {t("canteen.week.create")}
        </LinkBase>
      </ResourceAccessGate>
    )
  }
  return (
    <ResourceAccessGate action="edit" resource={CANTEEN_DAYS_RESOURCE}>
      <LinkBase
        to={createPath({
          resource: CANTEEN_DAYS_RESOURCE,
          type: "edit",
          id: day.id,
        })}
        aria-label={t("canteen.week.edit_day", { date: shown })}
        className={className}
      >
        {t("canteen.week.edit")}
      </LinkBase>
    </ResourceAccessGate>
  )
}

/**
 * The heading of a row: the day of the week over its date.
 *
 * @param props.date - the calendar day.
 * @param props.weekday - its day of the week, as the server sends it.
 * @param props.id - the id of the heading, which the week editor's slots
 *   of the row are labelled by; none in the read-only grid.
 * @returns the row's header cell.
 */
export function DayHeading({
  date,
  weekday,
  id,
}: {
  readonly date: string
  readonly weekday: Weekday
  readonly id?: string
}) {
  const t = useT()
  return (
    <TableHead id={id} scope="row" className="align-top font-normal">
      <span className="block font-medium">{t(`enums.weekday.${weekday}`)}</span>
      <time dateTime={date} className="whitespace-nowrap">
        {formatDay(date)}
      </time>
    </TableHead>
  )
}

/**
 * One row of the grid: a day of the week with its date, its dishes and its
 * link.
 *
 * @param props.date - the calendar day.
 * @param props.weekday - its day of the week, as the server sends it.
 * @param props.day - its canteen day, or `null` for none.
 * @returns the row.
 */
function DayRow({
  date,
  weekday,
  day,
}: {
  readonly date: string
  readonly weekday: Weekday
  readonly day: CanteenDayResponse | null
}) {
  return (
    <TableRow data-date={date}>
      <DayHeading date={date} weekday={weekday} />
      <TableCell className="align-top whitespace-normal">
        <Dishes day={day} />
      </TableCell>
      <TableCell className="text-right align-top">
        <DayLink date={date} day={day} />
      </TableCell>
    </TableRow>
  )
}

/**
 * The columns' header of a table of days.
 *
 * @returns the header row.
 */
export function Header() {
  const t = useT()
  return (
    <TableHeader>
      <TableRow>
        <TableHead scope="col">{t("canteen.week.columns.day")}</TableHead>
        <TableHead scope="col">{t("canteen.week.columns.dishes")}</TableHead>
        <TableHead scope="col" className="text-right">
          {t("canteen.week.columns.actions")}
        </TableHead>
      </TableRow>
    </TableHeader>
  )
}

/**
 * The Saturday and Sunday days of a week that exist, read-only, each with
 * the link to its form: the single-day form enters them (ADR 0018 §4.2,
 * §4.5), and a week save never touches them.
 *
 * @param props.week - the week, as the server answered it.
 * @returns the section, or nothing for a week without such a day.
 */
export function WeekendDays({ week }: { readonly week: CanteenWeekResponse }) {
  const t = useT()
  if (week.weekend.length === 0) {
    return null
  }
  return (
    <section aria-labelledby="canteen-week-weekend" className="space-y-2">
      <h3 id="canteen-week-weekend" className="text-lg font-semibold">
        {t("canteen.week.weekend")}
      </h3>
      <p className="text-sm text-muted-foreground">
        {t("canteen.week.weekend_help")}
      </p>
      <Table aria-labelledby="canteen-week-weekend">
        <Header />
        <TableBody>
          {week.weekend.map((day) => (
            <DayRow
              key={day.id}
              date={day.date}
              weekday={day.weekday}
              day={day}
            />
          ))}
        </TableBody>
      </Table>
    </section>
  )
}

/**
 * The read-only grid of one week: Monday to Friday, and the weekend's days
 * that exist.
 *
 * @param props.week - the week, as the server answered it.
 * @param props.label - the week's label, which names the weekdays' table.
 * @returns the tables.
 */
export function CanteenWeekGrid({
  week,
  label,
}: {
  readonly week: CanteenWeekResponse
  readonly label: string
}) {
  return (
    <div className="flex flex-col gap-6">
      <Table aria-label={label}>
        <Header />
        <TableBody>
          {week.weekdays.map((row) => (
            <DayRow
              key={row.date}
              date={row.date}
              weekday={row.weekday}
              day={row.day}
            />
          ))}
        </TableBody>
      </Table>
      <WeekendDays week={week} />
    </div>
  )
}
