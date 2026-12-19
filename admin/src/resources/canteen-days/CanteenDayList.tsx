/**
 * The „Menzanapok” list (parity CAN-01; SHR-02, SHR-03, SHR-05; ADR 0018
 * §4.6): the live canteen days, by date, the latest first
 * (`domain::canteen::LIST`), each with its date, its day of the week and its
 * dishes labelled by course.
 *
 * A `ResourceList` (25 rows to a page, 10, 25, 50 or 100 on offer, no "all")
 * over `GET /api/admin/canteen-days`. The date is the calendar day that the
 * server sends, written as ADR 0021 §5's date without any conversion, and
 * the day of the week is the server's too: a day never becomes a JavaScript
 * `Date`, whose time zone could move it (ADR 0010). Only the date sorts: the
 * day of the week and the dishes are no stored column of a day, and the
 * server refuses a sort on them. The server breaks a tie by id, descending
 * (SHR-03), which only trashed days of one date could need.
 *
 * The dishes come by course, soups first and two of one course in the order
 * of the day's slots, as the server orders them; the screen keeps that
 * order and labels each dish with its course. A dish name longer than 40
 * characters is cut, with the whole name in its tooltip (SHR-05). A day has
 * no text to search, so the list has no search box. A row opens the day's
 * single-day form, and „Új” the create form (`./CanteenDayForm.tsx`). The
 * week editor and the trash come with their own slices, so the list selects
 * no rows.
 */
import type { SortPayload } from "ra-core"

import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import { DataTable } from "@/components/admin"
import { formatDay } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { truncateText } from "@/resources/truncate-text"

/**
 * The canteen days' default order: the latest date first, as the server
 * orders them when a request names no sort (CAN-01,
 * `domain::canteen::LIST`).
 */
export const CANTEEN_DAY_LIST_SORT: SortPayload = {
  field: "date",
  order: "DESC",
}

/**
 * A day's date, as ADR 0021 §5's date.
 *
 * @param props.date - the calendar day as the server sends it.
 * @returns the `<time>` element, whose `dateTime` keeps the API's form.
 */
function Day({ date }: { readonly date: string }) {
  return (
    <time dateTime={date} className="whitespace-nowrap">
      {formatDay(date)}
    </time>
  )
}

/**
 * A day's day of the week, in words.
 *
 * @param props.day - the row's day.
 * @returns the cell's content.
 */
function Weekday({ day }: { readonly day: CanteenDayResponse }) {
  const t = useT()
  return <>{t(`enums.weekday.${day.weekday}`)}</>
}

/**
 * A day's dishes, each labelled by its course, in the server's order.
 *
 * @param props.day - the row's day.
 * @returns the list of dishes.
 */
function Dishes({ day }: { readonly day: CanteenDayResponse }) {
  const t = useT()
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
 * The list screen of the `canteen_days` resource.
 *
 * @returns the list page.
 */
export function CanteenDayList() {
  return (
    <ResourceList<CanteenDayResponse> sort={CANTEEN_DAY_LIST_SORT}>
      <DataTable<CanteenDayResponse> bulkActionButtons={false}>
        <DataTable.Col<CanteenDayResponse>
          source="date"
          render={({ date }) => <Day date={date} />}
        />
        <DataTable.Col<CanteenDayResponse>
          source="weekday"
          disableSort
          render={(day) => <Weekday day={day} />}
        />
        <DataTable.Col<CanteenDayResponse>
          source="dishes"
          disableSort
          render={(day) => <Dishes day={day} />}
        />
      </DataTable>
    </ResourceList>
  )
}
