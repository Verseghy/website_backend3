/**
 * The canteen's week view, „Heti étlap” (ADR 0018 §4.2; parity NEW-11): the
 * list screen of the `canteen_weeks` resource, a custom page that shows one
 * ISO week of canteen days at a time, with a week picker whose buttons step
 * one week back and forth.
 *
 * The week is in the address, `/admin/canteen_weeks/<isoYear>/<isoWeek>`, so
 * a reload, a bookmark and the Back button keep it (ADR 0004). The screen's
 * own address opens the week after today's by the server's clock in Budapest
 * (`getDefaults`, ADR 0010 point 7), never the browser's, because menus are
 * entered about a week ahead, and replaces itself with that week's address.
 * The `<Resource>` has only `list`, whose route matches every address below
 * it: the screen routes the week's address itself, as the tree screens route
 * their forms (`src/components/tree/TreeWithDetails.tsx`).
 *
 * A week comes whole from `getCanteenWeek`
 * (`./canteen-week-handlers.ts`), read again whenever the page shows it, so
 * a day saved on the single-day form shows when the editor comes back. The
 * picker's label is the server's ISO year and number with the week's Monday
 * and Friday (`./week-label.ts`), and its buttons lead to the weeks that the
 * server names before and after it: none before 0001-W01 and none after
 * 2099-W52, the last week whose days can be stored (ADR 0041 §2). A week
 * that the server refuses, such as 2027-W53, which does not exist, shows its
 * Hungarian message with a link to the opening week; a failed read, with
 * „Frissítés” besides. A failed read of the opening week itself offers only
 * „Frissítés”, since the link would lead to the address it is on. An account
 * that may save the week (`edit` on `canteen_weeks`) gets its rows as the
 * week editor (`./CanteenWeekEditor.tsx`, ADR 0018 §4.4), any other the
 * read-only grid (`./CanteenWeekGrid.tsx`). A day that is saved, deleted or
 * brought back while the week is still on its way makes the page read it
 * again, so that the week is shown with it. The week is not read again
 * while it is shown, since the editor's form holds what was typed over the
 * week that it was filled with: a save puts its answer in its place, and a
 * save refused for a week that changed meanwhile reads it again.
 *
 * Who sees it: an account that may list `canteen_weeks`, `edit canteens`
 * (ADR 0018 §4.8). Before the access map says yes nothing is read; a no
 * leads to the access-denied page, as ra-core's list pages do.
 */
import { useQuery } from "@tanstack/react-query"
import { ChevronLeft, ChevronRight, RefreshCw } from "lucide-react"
import {
  LinkBase,
  Translate,
  useAuthenticated,
  useBasename,
  useCanAccess,
  useCreatePath,
  useDataProvider,
  useGetResourceLabel,
  useHasDashboard,
  useRequireAccess,
  useTranslate,
} from "ra-core"
import type { ReactNode } from "react"
import { Navigate, Route, Routes, useParams } from "react-router-dom"

import type { CanteenWeekRef } from "@/bindings/CanteenWeekRef"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbPage,
} from "@/components/admin/breadcrumb"
import { Button, buttonVariants } from "@/components/ui/button"
import { madeOf } from "@/data-provider/admin-query-client"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { errorCodeKey } from "@/api/error-envelope"
import { useT } from "@/i18n/keys"
import { CANTEEN_DAYS_RESOURCE } from "@/resources/canteen-days/canteen-day-handlers"
import { rejectionValues } from "@/resources/notify-rejection"

import { CANTEEN_WEEKS_RESOURCE } from "./canteen-week-handlers"
import {
  canteenWeekQueryKey,
  OPENING_WEEK_QUERY_KEY,
} from "./canteen-week-query"
import { CanteenWeekEditor } from "./CanteenWeekEditor"
import { CanteenWeekGrid } from "./CanteenWeekGrid"
import { formatWeekLabel, readWeekPath, weekPath } from "./week-label"

/**
 * The address of a week of the screen.
 *
 * @returns a function from a week to its whole path, the basename included.
 */
function useWeekAddress(): (week: CanteenWeekRef) => string {
  const createPath = useCreatePath()
  const list = createPath({ resource: CANTEEN_WEEKS_RESOURCE, type: "list" })
  return (week) => `${list}/${weekPath(week.iso_year, week.iso_week)}`
}

/**
 * A read that failed or was refused: its Hungarian message, the link to the
 * opening week where it leads elsewhere, and „Frissítés” for a read that may
 * go through when it is sent again.
 *
 * @param props.error - the rejection; `undefined` for an address that names
 *   no week, which is answered as the server would answer it.
 * @param props.retry - sends the read again; none for a refusal.
 * @param props.leadsToOpening - whether it links the opening week. Not on
 *   the screen's own address, whose read of the opening week is the one that
 *   failed: the link would lead to that same address, which react-router
 *   replaces with itself, so the screen would stay mounted with its failed
 *   read and nothing would change. „Frissítés” is the way on there.
 * @returns the alert.
 */
function Failure({
  error,
  retry,
  leadsToOpening,
}: {
  readonly error: Error | undefined
  readonly retry?: () => void
  readonly leadsToOpening: boolean
}) {
  const t = useT()
  const translate = useTranslate()
  const createPath = useCreatePath()
  const message =
    error === undefined
      ? t(errorCodeKey("not_found"))
      : translate(error.message, rejectionValues(error))
  return (
    <div role="alert" className="flex flex-col items-start gap-2">
      <p className="text-sm">{message}</p>
      <div className="flex flex-wrap gap-2">
        {retry === undefined ? null : (
          <Button type="button" variant="outline" size="sm" onClick={retry}>
            <RefreshCw aria-hidden />
            {t("ra.action.refresh")}
          </Button>
        )}
        {leadsToOpening ? (
          <LinkBase
            to={createPath({ resource: CANTEEN_WEEKS_RESOURCE, type: "list" })}
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            {t("canteen.week.opening")}
          </LinkBase>
        ) : null}
      </div>
    </div>
  )
}

/**
 * Whether a rejection is the server's refusal, which the same request would
 * get again: a `4xx` answer.
 *
 * @param error - the rejection.
 * @returns `true` for a refusal, `false` for a failure that a retry may cure.
 */
function isRefusal(error: Error): boolean {
  const status = (error as { status?: unknown }).status
  return typeof status === "number" && status >= 400 && status < 500
}

/**
 * The screen's own address: asks the server for the opening week and
 * replaces the address with that week's.
 *
 * @returns the redirect once the week is known, the loading line before,
 *   and the failure if it could not be read.
 */
function OpeningWeek() {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const address = useWeekAddress()
  const { data, error, refetch } = useQuery({
    queryKey: OPENING_WEEK_QUERY_KEY,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getDefaults(CANTEEN_WEEKS_RESOURCE, {
        signal,
      })
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider); the sign-in page replaces the screen.
      return (data as Partial<typeof data>).week ?? null
    },
    // Asked each time the screen's own address opens: today moves on.
    gcTime: 0,
    // ra-core's lists never retry; without a network it fails at once.
    retry: false,
    networkMode: "always",
  })
  if (error !== null) {
    return (
      <Failure
        error={error}
        retry={() => void refetch()}
        leadsToOpening={false}
      />
    )
  }
  if (data === undefined || data === null) {
    return <p className="text-muted-foreground">{t("ra.message.loading")}</p>
  }
  return <Navigate to={address(data)} replace />
}

/**
 * One of the picker's two buttons: a link to the week before or after, or
 * a disabled button where there is none.
 *
 * @param props.week - the week it leads to, or `null` for none.
 * @param props.label - its text, which its tooltip repeats.
 * @param props.children - its icon and text.
 * @returns the link or the disabled button.
 */
function StepButton({
  week,
  label,
  children,
}: {
  readonly week: CanteenWeekRef | null
  readonly label: string
  readonly children: ReactNode
}) {
  const address = useWeekAddress()
  if (week === null) {
    return (
      <Button type="button" variant="outline" size="sm" disabled>
        {children}
      </Button>
    )
  }
  return (
    <LinkBase
      to={address(week)}
      title={label}
      className={buttonVariants({ variant: "outline", size: "sm" })}
    >
      {children}
    </LinkBase>
  )
}

/**
 * The week's rows: the editor for an account that may save the week, the
 * read-only grid for one that may only list it, and the loading line while
 * the access map has not answered.
 *
 * @param props.week - the week, as the server answered it.
 * @param props.label - the week's label, which names the weekdays' table.
 * @returns the editor or the grid.
 */
function WeekGrid({
  week,
  label,
}: {
  readonly week: CanteenWeekResponse
  readonly label: string
}) {
  const t = useT()
  const { canAccess, isPending } = useCanAccess({
    action: "edit",
    resource: CANTEEN_WEEKS_RESOURCE,
  })
  if (isPending) {
    return <p className="text-muted-foreground">{t("ra.message.loading")}</p>
  }
  return canAccess === true ? (
    <CanteenWeekEditor week={week} label={label} />
  ) : (
    <CanteenWeekGrid week={week} label={label} />
  )
}

/**
 * The week of the address: the picker and the grid.
 *
 * @returns the week once it is read, the loading line before, and the
 *   failure when the address names no week or the read failed.
 */
function WeekView() {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const params = useParams()
  const week = readWeekPath(params.isoYear, params.isoWeek)
  const { data, error, refetch } = useQuery({
    queryKey: canteenWeekQueryKey(week?.isoYear ?? 0, week?.isoWeek ?? 0),
    queryFn: async ({ signal }) => {
      if (week === undefined) {
        return null
      }
      const { data } = await dataProvider.getCanteenWeek(
        CANTEEN_WEEKS_RESOURCE,
        { ...week, signal }
      )
      // A refusal that signed the user out arrives as `{ data: {} }`.
      return Array.isArray(data.weekdays) ? data : null
    },
    enabled: week !== undefined,
    // Its key names the weeks, and what is written are the days.
    meta: madeOf(CANTEEN_DAYS_RESOURCE),
    // Read again whenever the week is shown, so that a day saved on its
    // form meanwhile shows; never kept once it is left.
    gcTime: 0,
    // Not read again while it is shown: the week editor's form would go on
    // with the older week, whose versions the next save states. Only the
    // editor puts another week into its form: a save's answer, and the
    // reading after a refused save.
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    retry: false,
    networkMode: "always",
  })
  if (week === undefined) {
    return <Failure error={undefined} leadsToOpening />
  }
  if (error !== null) {
    return (
      <Failure
        error={error}
        retry={isRefusal(error) ? undefined : () => void refetch()}
        leadsToOpening
      />
    )
  }
  if (data === undefined || data === null) {
    return <p className="text-muted-foreground">{t("ra.message.loading")}</p>
  }
  const [monday] = data.weekdays
  const friday = data.weekdays[data.weekdays.length - 1]
  const label = formatWeekLabel(t, {
    isoYear: data.iso_year,
    isoWeek: data.iso_week,
    monday: monday?.date ?? "",
    friday: friday?.date ?? "",
  })
  return (
    <div className="flex flex-col gap-4">
      <nav
        aria-label={t("canteen.week.picker")}
        className="flex flex-wrap items-center gap-2"
      >
        <StepButton week={data.previous} label={t("canteen.week.previous")}>
          <ChevronLeft aria-hidden />
          {t("canteen.week.previous")}
        </StepButton>
        <h3
          className="min-w-64 text-center text-lg font-semibold"
          aria-live="polite"
        >
          {label}
        </h3>
        <StepButton week={data.next} label={t("canteen.week.next")}>
          {t("canteen.week.next")}
          <ChevronRight aria-hidden />
        </StepButton>
      </nav>
      <WeekGrid
        key={`${String(data.iso_year)}-${String(data.iso_week)}`}
        week={data}
        label={label}
      />
    </div>
  )
}

/**
 * The screen once its access is known: the header with the breadcrumb and
 * the title over the week of the address.
 *
 * @returns the page.
 */
function CanteenWeekScreen() {
  const getResourceLabel = useGetResourceLabel()
  const hasDashboard = useHasDashboard()
  const basename = useBasename()
  const title = getResourceLabel(CANTEEN_WEEKS_RESOURCE, 1)
  return (
    <>
      <Breadcrumb>
        {hasDashboard ? (
          <BreadcrumbItem>
            <LinkBase to={`${basename}/`}>
              <Translate i18nKey="ra.page.dashboard" />
            </LinkBase>
          </BreadcrumbItem>
        ) : null}
        <BreadcrumbPage>{title}</BreadcrumbPage>
      </Breadcrumb>
      <h2 className="my-2 text-2xl font-bold tracking-tight">{title}</h2>
      <Routes>
        <Route index element={<OpeningWeek />} />
        <Route path=":isoYear/:isoWeek" element={<WeekView />} />
        <Route
          path="*"
          element={<Failure error={undefined} leadsToOpening />}
        />
      </Routes>
    </>
  )
}

/**
 * The list screen of the `canteen_weeks` resource.
 *
 * @returns the page, once the account may list the resource; nothing
 *   before, and nothing while a no or a failed question leads away.
 */
export function CanteenWeekPage() {
  const { isPending: isPendingAuthenticated } = useAuthenticated()
  const question = {
    action: "list",
    resource: CANTEEN_WEEKS_RESOURCE,
    enabled: !isPendingAuthenticated,
  }
  // Leads to the access-denied page on a no and to the authentication-error
  // page on a failure, as ra-core's list pages do.
  const { isPending: isPendingAccess } = useRequireAccess(question)
  // The same question, answered from ra-core's cache, for the answer itself,
  // which useRequireAccess does not return: the screen, and its reads, wait
  // for a yes rather than run until that redirect.
  const { canAccess } = useCanAccess(question)
  if (isPendingAuthenticated || isPendingAccess || canAccess !== true) {
    return null
  }
  return <CanteenWeekScreen />
}
