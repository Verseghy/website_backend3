/**
 * The dashboard, „Irányítópult”: the admin's landing page (ADR 0019 §6;
 * parity NEW-12, NAV-02).
 *
 * It greets every account and shows the sections that the server's answer has
 * (`./dashboard-handlers.ts`). First come the two that wait for somebody's
 * work, the drafts and the weekdays without a menu; then what was published
 * and what of it is read; then who edited; and last what the uploaded files
 * take, which is about the server.
 * The server decides by the account's permissions what is in the answer, so
 * this page asks for none of them. An account that may see no section keeps
 * the greeting, which points to the menu. A later section is one more optional
 * member of the answer and one more card here.
 *
 * The greeting does not wait for the figures, and a failed read leaves it in
 * place: the page has no other work than to be the way into the admin.
 *
 * The figures come from the server's cache and may be a few minutes old, which
 * the line under them says; the uploaded files, measured once a day, stand
 * below that line and say themselves when that was. react-query
 * reads them whenever the page opens and again when the window regains focus
 * (its defaults, which `src/main.tsx` keeps). When such a later read fails, the
 * figures read before stay, with the failure above them.
 */
import { useQuery } from "@tanstack/react-query"
import { RefreshCw } from "lucide-react"
import { useDataProvider, useTranslate } from "ra-core"

import type { DashboardResponse } from "@/bindings/DashboardResponse"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"
import { rejectionValues } from "@/resources/notify-rejection"

import { CanteenCoverage } from "./CanteenCoverage"
import { DASHBOARD } from "./dashboard-handlers"
import { EditsPerUser } from "./EditsPerUser"
import { MediaStorage } from "./MediaStorage"
import { MostRead } from "./MostRead"
import { PostStatistics } from "./PostStatistics"
import { WaitingDrafts } from "./WaitingDrafts"

/**
 * The sections that the account may see.
 *
 * @param props.dashboard - the server's answer.
 * @returns a card for each section, with the line on the age of the figures
 *   under those that the server counts at most every few minutes; nothing for
 *   an account that may see none.
 */
function Sections({ dashboard }: { readonly dashboard: DashboardResponse }) {
  const t = useT()
  // Every section but the last is counted within a few minutes.
  const { media_storage: storage, ...counted } = dashboard
  const {
    waiting_drafts: drafts,
    canteen_coverage: coverage,
    post_statistics: statistics,
    most_read_posts: posts,
    most_read_pages: pages,
    edits_per_user: edits,
  } = counted
  return (
    <>
      {drafts === undefined ? null : <WaitingDrafts drafts={drafts} />}
      {coverage === undefined ? null : <CanteenCoverage coverage={coverage} />}
      {statistics === undefined ? null : (
        <PostStatistics statistics={statistics} />
      )}
      {posts === undefined ? null : <MostRead kind="posts" records={posts} />}
      {pages === undefined ? null : <MostRead kind="pages" records={pages} />}
      {edits === undefined ? null : <EditsPerUser edits={edits} />}
      {Object.keys(counted).length === 0 ? null : (
        <p className="text-sm text-muted-foreground">{t("dashboard.age")}</p>
      )}
      {/* After that line, which is not about it: its figures are a day old. */}
      {storage === undefined ? null : <MediaStorage storage={storage} />}
    </>
  )
}

/**
 * The figures: read when the page opens and when the window regains focus.
 *
 * @returns the sections, with the failure of a later read above them; before
 *   the first answer the loading line, or the failure alone. A failure has
 *   „Frissítés”, which reads again.
 */
function Figures() {
  const t = useT()
  const translate = useTranslate()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const { data, error, isFetching, refetch } = useQuery({
    queryKey: [DASHBOARD, "getDashboard"],
    queryFn: async ({ signal }) => {
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider): no section, until the sign-in page
      // replaces this one.
      const { data } = await dataProvider.getDashboard(DASHBOARD, { signal })
      return data
    },
    // As ra-core's lists: never sent again by itself, and without a network
    // it fails at once.
    retry: false,
    networkMode: "always",
  })
  const failure =
    error === null ? null : (
      <div role="alert" className="flex flex-col items-start gap-2 text-sm">
        <p>{translate(error.message, rejectionValues(error))}</p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          // Beside figures read before, the failure stays until the next
          // answer: only the button shows that a read is on its way.
          disabled={isFetching}
          onClick={() => void refetch()}
        >
          <RefreshCw aria-hidden />
          {t("ra.action.refresh")}
        </Button>
      </div>
    )
  if (data === undefined) {
    return (
      failure ?? (
        <p className="text-sm text-muted-foreground">
          {t("ra.message.loading")}
        </p>
      )
    )
  }
  return (
    <>
      {failure}
      <Sections dashboard={data} />
    </>
  )
}

/** The admin's landing page. */
export function Dashboard() {
  const t = useT()
  return (
    <div className="flex flex-col gap-4 py-4" data-testid="dashboard">
      <Card>
        <CardHeader>
          <CardTitle>
            <h1>{t("dashboard.welcome")}</h1>
          </CardTitle>
        </CardHeader>
        <CardContent>
          <p>{t("dashboard.intro")}</p>
        </CardContent>
      </Card>
      <Figures />
    </div>
  )
}
