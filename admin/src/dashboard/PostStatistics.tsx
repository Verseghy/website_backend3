/**
 * The dashboard's card of the published posts, counted by month, by author and
 * by label (ADR 0019 §6; parity NEW-12), each as a table of bars
 * (`./BarTable.tsx`).
 *
 * The server says which posts count and which months: those of the last
 * twelve months by the posts' own dates in Budapest, the latest first. The
 * browser's clock decides nothing here (ADR 0010 point 7).
 */
import type { PostStatisticsResponse } from "@/bindings/PostStatisticsResponse"
import type { RankingResponse } from "@/bindings/RankingResponse"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { monthOf } from "@/components/day-calendar/calendar-days"
import { yearMonthName } from "@/components/day-calendar/month-name"
import { useT } from "@/i18n/keys"

import { BarTable } from "./BarTable"
import type { BarRow } from "./figures"

/**
 * The rows of a ranking's bars.
 *
 * @param ranking - the authors or the labels.
 * @returns one row for each, in the server's order.
 */
function rankingRows(ranking: RankingResponse): BarRow[] {
  return ranking.rows.map(({ id, name, posts }) => ({
    key: id,
    name,
    value: posts,
  }))
}

/** Props of {@link PostStatistics}. */
export interface PostStatisticsProps {
  /** The section, as the server answered it. */
  readonly statistics: PostStatisticsResponse
}

/**
 * The card of the post statistics.
 *
 * @param props - see {@link PostStatisticsProps}.
 * @returns the card with its three tables, side by side where they fit, or
 *   with a sentence instead of them when none of the months has a post.
 */
export function PostStatistics({ statistics }: PostStatisticsProps) {
  const t = useT()
  const { months, authors, labels } = statistics
  const valueHeader = t("dashboard.posts.count")
  const noPosts = t("dashboard.posts.none", { smart_count: months.length })
  const hasPosts = months.some(({ posts }) => posts > 0)
  return (
    <Card data-testid="post-statistics">
      <CardHeader>
        <CardTitle>
          <h2>{t("dashboard.posts.title")}</h2>
        </CardTitle>
        <CardDescription>
          {hasPosts
            ? t("dashboard.posts.window", { smart_count: months.length })
            : noPosts}
        </CardDescription>
      </CardHeader>
      {hasPosts ? (
        <CardContent className="@container">
          <div className="grid gap-x-10 gap-y-6 @xl:grid-cols-2 @4xl:grid-cols-3">
            <BarTable
              title={t("dashboard.posts.by_month")}
              rowHeader={t("dashboard.posts.month")}
              valueHeader={valueHeader}
              rows={months.map(({ month, posts }) => ({
                key: month,
                name: yearMonthName(t, monthOf(month)),
                value: posts,
              }))}
              empty={noPosts}
            />
            <BarTable
              title={t("dashboard.posts.by_author")}
              rowHeader={t("resources.posts.fields.author_name")}
              valueHeader={valueHeader}
              rows={rankingRows(authors)}
              empty={noPosts}
              note={
                authors.others === 0
                  ? undefined
                  : t("dashboard.posts.other_authors", {
                      smart_count: authors.others,
                    })
              }
            />
            <BarTable
              title={t("dashboard.posts.by_label")}
              rowHeader={t("dashboard.posts.label")}
              valueHeader={valueHeader}
              rows={rankingRows(labels)}
              empty={t("dashboard.posts.no_labels")}
              note={
                labels.others === 0
                  ? undefined
                  : t("dashboard.posts.other_labels", {
                      smart_count: labels.others,
                    })
              }
            />
          </div>
        </CardContent>
      ) : null}
    </Card>
  )
}
