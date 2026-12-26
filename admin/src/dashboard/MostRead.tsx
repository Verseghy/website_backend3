/**
 * The dashboard's cards of the most-read posts and of the most-read pages (ADR
 * 0019 §6; public-api.md §15; parity NEW-12, NEW-13): the ten that the public
 * API was asked for most in the last 7 and in the last 30 days, each as a table
 * of bars (`./BarTable.tsx`) whose names open the record's edit page.
 *
 * **The numbers are „API-olvasások”, never visitors.** The website may ask
 * twice for one view, and search engines ask as well, so a number says something
 * only beside another one, which is what the bars show and a sentence says.
 *
 * The server sends the posts to an account that may edit posts, and the pages
 * to one that may edit pages, and names only what the website shows now, so
 * every link here opens for whoever sees it.
 */
import { useCreatePath } from "ra-core"

import type { MostReadResponse } from "@/bindings/MostReadResponse"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { useT } from "@/i18n/keys"
import { formatCount } from "@/resources/media/media-format"
import { PAGES_RESOURCE } from "@/resources/pages/page-handlers"
import { POSTS_RESOURCE } from "@/resources/posts/post-handlers"

import { BarTable } from "./BarTable"

/** How many days each list is about, as the binding names it. */
const PERIODS = [
  { days: 7, list: "last_7_days" },
  { days: 30, list: "last_30_days" },
] as const satisfies readonly {
  readonly days: number
  readonly list: keyof MostReadResponse
}[]

/** What a card says of its kind of record. */
const KINDS = {
  posts: {
    testId: "most-read-posts",
    resource: POSTS_RESOURCE,
    title: "dashboard.reads.posts",
    rowHeader: "dashboard.reads.post",
  },
  pages: {
    testId: "most-read-pages",
    resource: PAGES_RESOURCE,
    title: "dashboard.reads.pages",
    rowHeader: "dashboard.reads.page",
  },
} as const

/** Props of {@link MostRead}. */
export interface MostReadProps {
  /** Which records the card is about. */
  readonly kind: keyof typeof KINDS
  /** The section, as the server answered it. */
  readonly records: MostReadResponse
}

/**
 * The card of the most-read posts, or of the most-read pages.
 *
 * @param props - see {@link MostReadProps}.
 * @returns the card with its two tables, side by side where they fit, or with
 *   a sentence instead of them when nothing was read in the longer period, and
 *   so nothing in the shorter one.
 */
export function MostRead({ kind, records }: MostReadProps) {
  const t = useT()
  const createPath = useCreatePath()
  const { testId, resource, title, rowHeader } = KINDS[kind]
  const none = (days: number) =>
    t("dashboard.reads.none", { smart_count: days })
  const hasReads = records.last_30_days.length > 0
  return (
    <Card data-testid={testId}>
      <CardHeader>
        <CardTitle>
          <h2>{t(title)}</h2>
        </CardTitle>
        <CardDescription>
          {hasReads ? t("dashboard.reads.meaning") : none(30)}
        </CardDescription>
      </CardHeader>
      {hasReads ? (
        <CardContent className="@container">
          <div className="grid gap-x-10 gap-y-6 @xl:grid-cols-2">
            {PERIODS.map(({ days, list }) => (
              <BarTable
                key={list}
                title={t("dashboard.last_days", { smart_count: days })}
                rowHeader={t(rowHeader)}
                valueHeader={t("dashboard.reads.count")}
                rows={records[list].map((record) => ({
                  key: record.id,
                  name: record.title,
                  value: record.reads,
                  text: formatCount(record.reads),
                  to: createPath({ resource, type: "edit", id: record.id }),
                }))}
                empty={none(days)}
              />
            ))}
          </div>
        </CardContent>
      ) : null}
    </Card>
  )
}
