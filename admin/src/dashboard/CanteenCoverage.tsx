/**
 * The dashboard's card of the canteen coverage (ADR 0019 §6; parity NEW-12):
 * the weekdays of the next two weeks that have no menu yet, by week, each week
 * with a link to its page in the week view, „Heti étlap”, where the menu is
 * entered.
 *
 * It only tells what is there and what is not. backend3 does not know the
 * school holidays, so a missing day may be exactly right: nothing here is red
 * or says that something is wrong, and a line says why a holiday is listed.
 *
 * The server says which days it looked at, which of them are missing and in
 * which ISO week each is, so this card counts no days and no weeks (ADR 0010).
 */
import { LinkBase, useCreatePath } from "ra-core"

import type { CanteenCoverageResponse } from "@/bindings/CanteenCoverageResponse"
import type { UncoveredWeekResponse } from "@/bindings/UncoveredWeekResponse"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { weekdayOf } from "@/components/day-calendar/calendar-days"
import { formatDay } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { CANTEEN_WEEKS_RESOURCE } from "@/resources/canteen-weeks/canteen-week-handlers"
import { formatShortDay, weekPath } from "@/resources/canteen-weeks/week-label"

/**
 * One week with a missing day: its number, which opens the week, over the days
 * without a menu.
 *
 * @param props.uncovered - the week with its missing days.
 * @returns the list item.
 */
function WeekItem({
  uncovered,
}: {
  readonly uncovered: UncoveredWeekResponse
}) {
  const t = useT()
  const createPath = useCreatePath()
  const { iso_year: year, iso_week: week } = uncovered.week
  const weeks = createPath({ resource: CANTEEN_WEEKS_RESOURCE, type: "list" })
  return (
    <li className="flex flex-col gap-1 py-2">
      <LinkBase
        to={`${weeks}/${weekPath(year, week)}`}
        className="self-start font-medium underline underline-offset-4 hover:no-underline"
      >
        {t("dashboard.canteen.week", { year, week })}
      </LinkBase>
      <ul className="flex flex-wrap gap-x-6 text-muted-foreground">
        {uncovered.days.map((day) => (
          <li key={day}>
            {t("dashboard.canteen.day", {
              weekday: t(`enums.weekday.${weekdayOf(day)}`),
              date: formatShortDay(t, day),
            })}
          </li>
        ))}
      </ul>
    </li>
  )
}

/** Props of {@link CanteenCoverage}. */
export interface CanteenCoverageProps {
  /** The section, as the server answered it. */
  readonly coverage: CanteenCoverageResponse
}

/**
 * The card of the canteen coverage.
 *
 * @param props - see {@link CanteenCoverageProps}.
 * @returns the card with the weeks that miss a day, or with the sentence that
 *   every weekday has its menu.
 */
export function CanteenCoverage({ coverage }: CanteenCoverageProps) {
  const t = useT()
  const { weeks } = coverage
  const looked = {
    from: formatDay(coverage.first),
    through: formatDay(coverage.last),
  }
  const missing = weeks.reduce((sum, { days }) => sum + days.length, 0)
  return (
    <Card data-testid="canteen-coverage">
      <CardHeader>
        <CardTitle>
          <h2>{t("dashboard.canteen.title")}</h2>
        </CardTitle>
        {missing === 0 ? (
          <CardDescription>
            {t("dashboard.canteen.none", looked)}
          </CardDescription>
        ) : (
          <CardDescription>
            <p>
              {t("dashboard.canteen.missing", {
                ...looked,
                smart_count: missing,
              })}
            </p>
            <p>{t("dashboard.canteen.holidays")}</p>
          </CardDescription>
        )}
      </CardHeader>
      {missing === 0 ? null : (
        <CardContent>
          <ul className="divide-y">
            {weeks.map((uncovered) => (
              <WeekItem
                key={weekPath(uncovered.week.iso_year, uncovered.week.iso_week)}
                uncovered={uncovered}
              />
            ))}
          </ul>
        </CardContent>
      )}
    </Card>
  )
}
