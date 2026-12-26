/**
 * The history panel, „Előzmények”, under the form of every edit page
 * (parity NEW-06, NEW-07; ADR 0011 §8): the record's revisions with their
 * number, time, author and reason, a before/after table of any two of them,
 * and the record's activity entries, among them where a menu item's move to
 * another parent took it (`./ParentChangeText.tsx`, ADR 0098).
 *
 * `ResourceEdit` renders it, so a screen does nothing for it. It shows only
 * to an account whose access map offers `history` on the resource, which is
 * also what the server asks for.
 *
 * - It starts closed and asks the server nothing until it is opened. An
 *   address that names a revision, such as a link of the activity log, opens
 *   it on what that revision changed (`./linked-revision.ts`). Once opened it
 *   stays open when the page goes to a record that was read before
 *   ({@link KeepHistoryOpen}).
 * - It sits outside the form, so its buttons and radio buttons never count
 *   as an edit and never save. „Visszaállítás erre a változatra”, on every
 *   revision but the newest, only fills the form (`./LoadedRevision.tsx`); it
 *   shows to an account that may edit the record (ADR 0007). It is closed
 *   while the form is, after the press of a save that leads away
 *   (`../SaveOnce.tsx`).
 * - Every value of the table is a React text node: a snapshot's text is never
 *   parsed as HTML in the admin's page (ADR 0011 §4). A rich-text field comes
 *   as the server's sanitised display copy (`docs/design/editor.md` §12.4) and
 *   stands under the table, wider than it: the two versions as a public site
 *   shows them, each in a frame in which nothing is allowed, or compared as
 *   text or as HTML source (§12.3; `./RichTextComparison.tsx`).
 * - The body that the old admin had stored, of an `import_original` revision,
 *   is only offered as a file, by a link that says that nobody checked it
 *   (§12.3).
 * - Another pair is announced to a screen reader, with the fields that
 *   changed.
 * - A rich-text body that the server refused comes as `""` with the reason
 *   beside it, and the comparison says so in the frame's place, with the body
 *   editor's words for the reason; the revisions' list holds no fields, so
 *   the mark is where a revision's fields are shown. „Visszaállítás erre a
 *   változatra” of such a revision asks first, and loads nothing unless the
 *   editor confirms ("Mark it and warn before a revert", research:
 *   DECISIONS R70 (D327)). That answer is the warning before the save: the
 *   edit page keeps it, and the body editor does not ask about the loaded
 *   `""` again until it reads the stored body anew (`useConfirmedRefusal`).
 * - A changed row says so in words, not in colour alone.
 */
import { ChevronDown, ChevronRight, Download, RotateCcw } from "lucide-react"
import {
  useCanAccess,
  useRecordContext,
  useResourceContext,
  useTranslate,
  useTranslateLabel,
} from "ra-core"
import {
  createContext,
  use,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
} from "react"
import { useSearchParams } from "react-router-dom"

import { RecordAccessGate } from "@/auth/access-buttons"
import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"
import { Confirm } from "@/components/admin/confirm"
import { REFUSAL_REASONS } from "@/components/site-rich-text/refusal-reasons"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table"
import type { ListedRevision } from "@/data-provider/history-methods"
import { formatDay, formatInstant, formatWallTimeInput } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import { ActorName } from "@/resources/ActorName"
import { COLLEAGUES_RESOURCE } from "@/resources/colleagues/colleague-handlers"
import { DISHES_RESOURCE } from "@/resources/dishes/dish-handlers"
import { MENU_ITEMS_RESOURCE } from "@/resources/menu-items/menu-item-handlers"
import { NOTICES_RESOURCE } from "@/resources/notices/notice-handlers"
import { PAGES_RESOURCE } from "@/resources/pages/page-handlers"
import { POSTS_RESOURCE } from "@/resources/posts/post-handlers"
import { phoneTexts } from "@/resources/site-settings/phone-texts"
import { SITE_SETTINGS_RESOURCE } from "@/resources/site-settings/site-settings-handlers"
import { useIsFormClosed } from "@/resources/SaveOnce"
import { USERS_RESOURCE } from "@/resources/users/user-handlers"
import type { PublicPage } from "@/rich-text/preview/preview-document"

import {
  compareFields,
  fieldText,
  latestPair,
  type RevisionPair,
} from "./compare-revisions"
import {
  useActivity,
  useLoadRevision,
  useRevisionFields,
  useRevisions,
  type HistoryList,
  type HistoryRecord,
  type LoadRevisionState,
  type RefusedRevision,
} from "./history-queries"
import { linkedPair } from "./linked-revision"
import { ParentChangeText } from "./ParentChangeText"
import { RefusedCopy } from "./RefusedCopy"
import { RichTextComparison } from "./RichTextComparison"

/** The snapshot field that holds a day, `YYYY-MM-DD`. */
const DAY_FIELD = "date"

/**
 * The snapshot fields that hold a Europe/Budapest wall time,
 * `YYYY-MM-DD HH:MM:SS`, which the server converts from the stored instant
 * (ADR 0010, `RevisionSnapshot::WALL_TIME_FIELDS`): an event's start and end
 * and a notice's end of the visibility (ADR 0097 §3, which amends ADR 0010's
 * "Wire formats" for it; research: DECISIONS R62 (D279)). They are shown as
 * the forms show them, with the seconds when they are not zero, so that two
 * revisions that differ only in a legacy second do not read the same.
 */
const WALL_TIME_FIELDS: ReadonlySet<string> = new Set([
  "starts_at",
  "ends_at",
  "visible_until",
])

/**
 * The snapshot fields that hold English identifiers, a list of them or one,
 * with the enum that `hu.ts` names them in (ADR 0021 §6), by resource: an
 * account's roles and extra permissions, a menu item's kind, a dish's
 * course, a notice's priority and a colleague's category. The map goes by
 * the resource and the field's name, because two resources may give one
 * name to different fields: a colleague's `roles` is free text, which no
 * enum names. An identifier that the enum does not name is shown as stored.
 */
const IDENTIFIER_FIELDS: ReadonlyMap<
  string,
  ReadonlyMap<string, string>
> = new Map([
  [
    USERS_RESOURCE,
    new Map([
      ["roles", "role"],
      ["extra_permissions", "permission"],
    ]),
  ],
  [MENU_ITEMS_RESOURCE, new Map([["kind", "menu_item_kind"]])],
  [DISHES_RESOURCE, new Map([["course", "dish_course"]])],
  [NOTICES_RESOURCE, new Map([["priority", "notice_priority"]])],
  [COLLEAGUES_RESOURCE, new Map([["category", "colleague_category"]])],
])

/**
 * The snapshot fields of a shape of their own, with the function that makes
 * them the texts of {@link fieldText}, by resource: so far the site
 * settings' phones, each as its number with its label, of which `fieldText`
 * would write the JSON.
 */
const FIELD_TEXTS: ReadonlyMap<
  string,
  ReadonlyMap<string, (value: unknown) => unknown>
> = new Map([[SITE_SETTINGS_RESOURCE, new Map([["phones", phoneTexts]])]])

/**
 * The snapshot fields that hold a rich-text body, with the page of a public
 * site that it stands on, by resource: `RevisionSnapshot::RICH_TEXT_FIELDS`
 * of the server. One that is missing here stands in the table, as the HTML
 * text of its display copy.
 */
const RICH_TEXT_FIELDS: ReadonlyMap<
  string,
  ReadonlyMap<string, PublicPage>
> = new Map<string, ReadonlyMap<string, PublicPage>>([
  [POSTS_RESOURCE, new Map([["content", "post"]])],
  [PAGES_RESOURCE, new Map([["content", "page"]])],
])

/**
 * The width of what is read line by line. Only the versions of a body, which
 * stand beside each other, take the whole panel.
 */
const READABLE = "max-w-4xl"

/** A cell whose text may be long. */
const WRAPPED = "wrap-anywhere whitespace-pre-wrap"

/** The question's title before a refused revision is loaded. */
const REFUSED_TITLE = "history.revert.refused.title" satisfies MessageKey

/** The question's text before a refused revision is loaded. */
const REFUSED_BODY = "history.revert.refused.body" satisfies MessageKey

/** The question's button that loads a refused revision. */
const REFUSED_CONFIRM = "history.revert.refused.confirm" satisfies MessageKey

/**
 * A table whose columns do not fit a narrow window. Its texts wrap, and in a
 * panel narrower than Tailwind's `2xl` container each row becomes a few lines
 * of its cells, so that nothing is cut off. The column headers are for screen
 * readers only then, and a cell that needs its header shows its `data-label`.
 */
const STACKED = [
  "[&_td]:whitespace-normal",
  "@max-2xl:block @max-2xl:[&_thead]:sr-only @max-2xl:[&_tbody]:block",
  "@max-2xl:[&_tr]:flex @max-2xl:[&_tr]:flex-wrap @max-2xl:[&_tr]:items-center",
  "@max-2xl:[&_td]:py-1 @max-2xl:[&_td:empty]:hidden",
  "@max-2xl:[&_td[data-label]]:before:mr-1",
  "@max-2xl:[&_td[data-label]]:before:content-[attr(data-label)_':']",
].join(" ")

/** Whether the page's last panel was open, and what notes it. */
type KeptOpen = readonly [boolean, (open: boolean) => void]

/** What {@link KeepHistoryOpen} keeps; nothing without one. */
const KeptOpenContext = createContext<KeptOpen>([false, () => undefined])

/**
 * Keeps an open panel open when the edit page puts another in its place at
 * once: that of a record which was read before, or that of the form which a
 * save opened anew (`ResourceEdit` mounts a page for each).
 *
 * @param props - `children`: the edit page.
 * @returns the page.
 */
export function KeepHistoryOpen({
  children,
}: {
  readonly children: ReactNode
}) {
  const kept = useState(false)
  return <KeptOpenContext value={kept}>{children}</KeptOpenContext>
}

/**
 * The panel of the surrounding edit page's record.
 *
 * @returns the panel; nothing for an account without the resource's
 *   `history`.
 */
export function HistoryPanel() {
  return (
    <RecordAccessGate action="history">
      <RecordHistory />
    </RecordAccessGate>
  )
}

/**
 * The panel's heading, which opens and closes it, and what it opens.
 *
 * @returns the panel, or nothing outside an edit page.
 */
function RecordHistory() {
  const t = useT()
  const resource = useResourceContext()
  const id = useRecordContext()?.id
  const [search] = useSearchParams()
  const linked = linkedPair(search)
  // Only at first: a save that stays on the page drops the revision from the
  // address, and the panel stays as it is.
  const [keptOpen, keepOpen] = use(KeptOpenContext)
  const [open, setOpen] = useState(keptOpen || linked !== undefined)
  // The panel in this one's place has read it by the time this one ends. After
  // a pause without a panel, while the next record is read, it starts closed.
  useEffect(() => {
    keepOpen(open)
    return () => {
      keepOpen(false)
    }
  }, [keepOpen, open])
  const content = useId()
  if (resource === undefined || id === undefined) {
    return null
  }
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <section className="@container mt-8">
      <h3>
        <Button
          type="button"
          variant="ghost"
          aria-expanded={open}
          aria-controls={content}
          onClick={() => setOpen(!open)}
        >
          <Chevron aria-hidden />
          {t("history.title")}
        </Button>
      </h3>
      <div id={content} hidden={!open} className="mt-2 space-y-6">
        {open ? (
          // The key drops the picked revisions with the record that they
          // belong to, also in a page that keeps this component.
          <div key={`${resource}/${id}`} className="space-y-6">
            <Revisions record={{ resource, id }} linked={linked} />
            <Activity record={{ resource, id }} />
          </div>
        ) : null}
      </div>
    </section>
  )
}

/**
 * A time in Europe/Budapest.
 *
 * @param props - `instant`: the instant as the API sends it.
 * @returns the time.
 */
function Time({ instant }: { readonly instant: string }) {
  return <time dateTime={instant}>{formatInstant(instant)}</time>
}

/**
 * The notice of a request that failed, with a button that asks again.
 *
 * @param props - `retry`: asks again.
 * @returns the notice.
 */
function Failure({ retry }: { readonly retry: () => void }) {
  const t = useT()
  return (
    <div role="alert" className="flex flex-wrap items-center gap-2 text-sm">
      {t("history.failed")}
      <Button type="button" variant="outline" size="sm" onClick={retry}>
        {t("ra.action.refresh")}
      </Button>
    </div>
  )
}

/**
 * What stands under a list: a failure, or the button for older rows.
 *
 * @param props - `list`: the list; `label`: the button's `hu.ts` key.
 * @returns the notice, the button or nothing.
 */
function ListEnd<Row>({
  list,
  label,
}: {
  readonly list: HistoryList<Row>
  readonly label: MessageKey
}) {
  const t = useT()
  if (list.failed) {
    return <Failure retry={list.retry} />
  }
  return list.hasOlder ? (
    <Button
      type="button"
      variant="outline"
      size="sm"
      disabled={list.loading}
      onClick={list.loadOlder}
    >
      {t(label)}
    </Button>
  ) : null
}

/**
 * The revisions, the choice of two of them and their comparison.
 *
 * @param props - `record`: the record; `linked`: the pair that the address
 *   names, which counts as picked.
 * @returns the part of the panel.
 */
function Revisions({
  record,
  linked,
}: {
  readonly record: HistoryRecord
  readonly linked: RevisionPair | undefined
}) {
  const t = useT()
  const heading = useId()
  const list = useRevisions(record)
  const revert = useLoadRevision(record)
  // Until the editor picks, the pair follows the newest revision, so a save
  // shows what it changed.
  const [picked, setPicked] = useState(linked)
  const { rows } = list
  const numbers = (rows ?? []).map(({ revision_no }) => revision_no)
  // An address can name a revision that the record does not have.
  const pair =
    picked !== undefined && picked.after <= Math.max(0, ...numbers)
      ? picked
      : latestPair(numbers)
  return (
    <section aria-labelledby={heading} className="space-y-3">
      <h4 id={heading} className="font-semibold">
        {t("history.revisions")}
      </h4>
      {rows === undefined ? null : rows.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t("history.no_revisions")}
        </p>
      ) : (
        <div className={READABLE}>
          <RevisionTable
            record={record}
            labelledBy={heading}
            revisions={rows}
            pair={pair}
            onPick={setPicked}
            revert={revert}
          />
        </div>
      )}
      <RefusedRevisionQuestion
        asking={revert.asking}
        onConfirm={revert.confirm}
        onCancel={revert.cancel}
      />
      <ListEnd list={list} label="history.older_revisions" />
      {pair !== undefined ? (
        <Comparison
          record={record}
          pair={pair}
          revisions={rows ?? []}
          inView={linked !== undefined && pair === picked}
        />
      ) : rows?.length === 1 ? (
        <p className="text-sm text-muted-foreground">{t("history.only_one")}</p>
      ) : null}
    </section>
  )
}

/** Props of the internal {@link RevisionTable}. */
interface RevisionTableProps {
  /** The record. */
  readonly record: HistoryRecord
  /** The id of the table's heading. */
  readonly labelledBy: string
  /** The loaded revisions, newest first. */
  readonly revisions: readonly ListedRevision[]
  /** The compared pair; `undefined` when there is nothing to compare. */
  readonly pair: RevisionPair | undefined
  /** Called with the pair that the editor picked. */
  readonly onPick: (pair: RevisionPair) => void
  /** Loads a revision into the form (`useLoadRevision`). */
  readonly revert: LoadRevisionState
}

/**
 * The list of revisions with the two radio columns that pick a pair, and the
 * buttons that load one into the form. A radio button that would put the newer
 * revision first is disabled.
 *
 * @param props - see {@link RevisionTableProps}.
 * @returns the table.
 */
function RevisionTable({
  record,
  labelledBy,
  revisions,
  pair,
  onPick,
  revert,
}: RevisionTableProps) {
  const t = useT()
  // Native radio buttons: the two groups share the rows, and a Base UI
  // group is one element around its own buttons.
  const group = useId()
  const { canAccess } = useCanAccess({
    action: "edit",
    resource: record.resource,
    record: useRecordContext(),
  })
  const { load, isPending } = revert
  const isFormClosed = useIsFormClosed()
  // The newest revision is what the record holds already.
  const canRevert = canAccess === true && revisions.length > 1
  return (
    <Table aria-labelledby={labelledBy} className={STACKED}>
      <TableHeader>
        <TableRow>
          {pair === undefined ? null : (
            <>
              <TableHead>{t("history.compare.before")}</TableHead>
              <TableHead>{t("history.compare.after")}</TableHead>
            </>
          )}
          <TableHead>{t("history.columns.revision")}</TableHead>
          <TableHead>{t("history.columns.time")}</TableHead>
          <TableHead>{t("history.columns.actor")}</TableHead>
          <TableHead>{t("history.columns.reason")}</TableHead>
          {canRevert ? (
            <TableHead>{t("history.columns.action")}</TableHead>
          ) : null}
        </TableRow>
      </TableHeader>
      <TableBody>
        {revisions.map(
          ({ revision_no, created_at, actor, reason, originalHref }, index) => (
            <TableRow key={revision_no}>
              {pair === undefined ? null : (
                <>
                  <TableCell data-label={t("history.compare.before")}>
                    <input
                      type="radio"
                      name={`${group}-before`}
                      aria-label={t("history.compare.pick_before", {
                        number: revision_no,
                      })}
                      checked={revision_no === pair.before}
                      disabled={revision_no >= pair.after}
                      onChange={() => onPick({ ...pair, before: revision_no })}
                    />
                  </TableCell>
                  <TableCell data-label={t("history.compare.after")}>
                    <input
                      type="radio"
                      name={`${group}-after`}
                      aria-label={t("history.compare.pick_after", {
                        number: revision_no,
                      })}
                      checked={revision_no === pair.after}
                      disabled={revision_no <= pair.before}
                      onChange={() => onPick({ ...pair, after: revision_no })}
                    />
                  </TableCell>
                </>
              )}
              <TableCell>
                {t("history.revision", { number: revision_no })}
              </TableCell>
              <TableCell>
                <Time instant={created_at} />
              </TableCell>
              <TableCell>
                <ActorName actor={actor} />
              </TableCell>
              <TableCell>
                {t(`history.reason.${reason}`)}
                {originalHref === undefined ? null : (
                  <OriginalLink href={originalHref} number={revision_no} />
                )}
              </TableCell>
              {canRevert ? (
                <TableCell>
                  {index === 0 ? null : (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      aria-label={t("history.revert.action_for", {
                        number: revision_no,
                      })}
                      disabled={isPending || isFormClosed}
                      onClick={() => load(revision_no)}
                    >
                      {t("history.revert.action")}
                    </Button>
                  )}
                </TableCell>
              ) : null}
            </TableRow>
          )
        )}
      </TableBody>
    </Table>
  )
}

/**
 * The link that downloads the body as the old admin had stored it.
 *
 * @param props - `href`: the address of the file; `number`: the revision's
 *   number.
 * @returns the link.
 */
function OriginalLink({
  href,
  number,
}: {
  readonly href: string
  readonly number: number
}) {
  const t = useT()
  return (
    <a
      href={href}
      // The server names the file. Without `download` the browser would open
      // an error answer, such as that of a session that ended, in place of
      // the page, with what was typed into its form.
      download
      aria-label={t("history.original.download_for", { number })}
      className="mt-1 flex items-center gap-1 underline underline-offset-4"
    >
      <Download aria-hidden className="size-4 shrink-0" />
      {t("history.original.download")}
    </a>
  )
}

/** Props of the internal {@link RefusedRevisionQuestion}. */
interface RefusedRevisionQuestionProps {
  /** The revision that waits for the answer; `undefined` while none does. */
  readonly asking: RefusedRevision | undefined
  /** Loads the revision. */
  readonly onConfirm: () => void
  /** Loads nothing: the form stays as it is. */
  readonly onCancel: () => void
}

/**
 * The question before „Visszaállítás erre a változatra” loads a revision
 * whose rich-text body the server refused, and so sent as `""`: the
 * revision's number and the reasons, in the body editor's words
 * (`editor.refused.*`), and that a save would put the empty body in place
 * of the current one (research: DECISIONS R70 (D327)). Closing it in any
 * way but its button loads nothing.
 *
 * @param props - see {@link RefusedRevisionQuestionProps}.
 * @returns the dialog, open while a revision waits.
 */
function RefusedRevisionQuestion({
  asking,
  onConfirm,
  onCancel,
}: RefusedRevisionQuestionProps) {
  const t = useT()
  // The texts of the last revision asked about stay while the dialog
  // closes, so that its closing animation shows no bare placeholder.
  const [shown, setShown] = useState(asking)
  if (asking !== undefined && asking !== shown) {
    setShown(asking)
  }
  return (
    <Confirm
      isOpen={asking !== undefined}
      title={REFUSED_TITLE}
      titleTranslateOptions={{ number: shown?.revision.revision_no }}
      content={REFUSED_BODY}
      contentTranslateOptions={{
        reasons: (shown?.reasons ?? [])
          .map((reason) => t(REFUSAL_REASONS[reason]))
          .join(", "),
      }}
      confirm={REFUSED_CONFIRM}
      confirmColor="warning"
      ConfirmIcon={RotateCcw}
      onClose={onCancel}
      onConfirm={onConfirm}
    />
  )
}

/** Props of the internal {@link Comparison}. */
interface ComparisonProps {
  /** The record. */
  readonly record: HistoryRecord
  /** The two revisions. */
  readonly pair: RevisionPair
  /** The loaded revisions, of which a linked pair need not be. */
  readonly revisions: readonly ListedRevision[]
  /** Whether a link led here, so that the table is scrolled into view. */
  readonly inView: boolean
}

/** Two revisions whose fields are both there. */
interface LoadedPair {
  /** Their numbers. */
  readonly pair: RevisionPair
  /** The older one's fields. */
  readonly before: readonly RevisionFieldResponse[]
  /** The newer one's fields. */
  readonly after: readonly RevisionFieldResponse[]
}

/**
 * The comparison of two revisions: the before/after table of every field that
 * the server sends, the changed ones marked, and under it the rich-text ones.
 *
 * @param props - see {@link ComparisonProps}.
 * @returns the comparison. While a newly picked revision loads, the last pair's
 *   stays, under its own numbers, so that the page does not jump; nothing
 *   before the first pair is there.
 */
function Comparison({ record, pair, revisions, inView }: ComparisonProps) {
  const t = useT()
  const translateLabel = useTranslateLabel()
  const heading = useId()
  const before = useRevisionFields(record, pair.before)
  const after = useRevisionFields(record, pair.after)
  const [shown, setShown] = useState<LoadedPair>()
  if (
    before.data !== undefined &&
    after.data !== undefined &&
    (shown?.pair.before !== pair.before || shown.pair.after !== pair.after)
  ) {
    setShown({ pair, before: before.data, after: after.data })
  }
  const section = useRef<HTMLElement>(null)
  const scrolled = useRef(!inView)
  const isShown = shown !== undefined
  useEffect(() => {
    // Once: another pick must not move the page.
    if (isShown && !scrolled.current) {
      scrolled.current = true
      section.current?.scrollIntoView({ block: "center" })
    }
  }, [isShown])
  const failed = [before, after].filter(({ isError }) => isError)
  if (failed.length > 0) {
    return (
      <Failure retry={() => failed.forEach((query) => void query.refetch())} />
    )
  }
  if (shown === undefined) {
    return null
  }
  const rows = compareFields(shown.before, shown.after)
  const richText = RICH_TEXT_FIELDS.get(record.resource)
  const labelOf = (source: string) =>
    translateLabel({ source, resource: record.resource }) as string
  const changed = rows.filter((row) => row.changed)
  const hasOriginal = (number: number) =>
    revisions.some(
      ({ revision_no, originalHref }) =>
        revision_no === number && originalHref !== undefined
    )
  return (
    <section ref={section} aria-labelledby={heading} className="space-y-3">
      <h4 id={heading} className="font-semibold">
        {t("history.compare.title")}
      </h4>
      {/* The two radio buttons that lead here are far above it. */}
      <p role="status" className="sr-only">
        {t(
          changed.length === 0
            ? "history.compare.shown_same"
            : "history.compare.shown",
          {
            ...shown.pair,
            fields: changed.map(({ name }) => labelOf(name)).join(", "),
          }
        )}
      </p>
      {changed.length > 0 ? null : (
        <p className="text-sm text-muted-foreground">
          {t("history.compare.same")}
        </p>
      )}
      <div className={READABLE}>
        <Table aria-labelledby={heading}>
          <TableHeader>
            <TableRow>
              <TableHead>{t("history.columns.field")}</TableHead>
              <TableHead>
                {t("history.compare.pick_before", {
                  number: shown.pair.before,
                })}
              </TableHead>
              <TableHead>
                {t("history.compare.pick_after", { number: shown.pair.after })}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows
              .filter(({ name }) => !richText?.has(name))
              .map((row) => (
                <TableRow key={row.name} className="align-top">
                  <TableHead scope="row">
                    {labelOf(row.name)}
                    {row.changed ? (
                      <Badge className="ml-2">
                        {t("history.compare.changed")}
                      </Badge>
                    ) : null}
                  </TableHead>
                  <ValueCell
                    resource={record.resource}
                    name={row.name}
                    value={row.before}
                    refusal={row.beforeRefusal}
                  />
                  <ValueCell
                    resource={record.resource}
                    name={row.name}
                    value={row.after}
                    refusal={row.afterRefusal}
                  />
                </TableRow>
              ))}
          </TableBody>
        </Table>
      </div>
      {rows.map((row) => {
        const publicPage = richText?.get(row.name)
        return publicPage === undefined ? null : (
          <RichTextComparison
            key={row.name}
            label={labelOf(row.name)}
            publicPage={publicPage}
            changed={row.changed}
            before={{
              number: shown.pair.before,
              value: row.before,
              refusal: row.beforeRefusal,
              hasOriginal: hasOriginal(shown.pair.before),
            }}
            after={{
              number: shown.pair.after,
              value: row.after,
              refusal: row.afterRefusal,
              hasOriginal: hasOriginal(shown.pair.after),
            }}
          />
        )
      })}
    </section>
  )
}

/**
 * A field's value in the before/after table, as text.
 *
 * @param props - `resource`: the record's resource; `name`: the field's
 *   name; `value`: the value; `refusal`: why the server refused the stored
 *   rich-text body that it sent as `value`, `""`, if it did. Only a field
 *   that {@link RICH_TEXT_FIELDS} does not name comes here with one.
 * @returns the cell; a refused body says so with the reason, an empty value
 *   is named as such, a day has the Hungarian form (ADR 0021 §5), and a
 *   role, a permission, a menu item's kind, a dish's course, a notice's
 *   priority or a colleague's category its Hungarian name, and the site
 *   settings' phones are each a number with its label. One that this build
 *   does not know any more stays as stored.
 */
function ValueCell({
  resource,
  name,
  value,
  refusal,
}: {
  readonly resource: string
  readonly name: string
  readonly value: unknown
  readonly refusal: ContentRefusal | undefined
}) {
  const t = useT()
  const translate = useTranslate()
  const names = IDENTIFIER_FIELDS.get(resource)?.get(name)
  const texts = FIELD_TEXTS.get(resource)?.get(name)
  if (refusal !== undefined) {
    return (
      <TableCell className={WRAPPED}>
        <RefusedCopy reason={refusal} />
      </TableCell>
    )
  }
  let shown = value
  // By the field's name: a title may be the text of a day, and is shown as
  // it was written.
  if (name === DAY_FIELD && typeof value === "string") {
    shown = formatDay(value)
  } else if (WALL_TIME_FIELDS.has(name) && typeof value === "string") {
    shown = formatWallTimeInput(value)
  } else if (names !== undefined && Array.isArray(value)) {
    shown = value.map((id) =>
      translate(`enums.${names}.${id}`, { _: String(id) })
    )
  } else if (names !== undefined && typeof value === "string") {
    shown = translate(`enums.${names}.${value}`, { _: value })
  } else if (texts !== undefined) {
    shown = texts(value)
  }
  const text = fieldText(shown, {
    yes: t("ra.boolean.true"),
    no: t("ra.boolean.false"),
  })
  return (
    <TableCell className={WRAPPED}>
      {text === "" ? (
        <em className="text-muted-foreground">{t("history.compare.empty")}</em>
      ) : (
        text
      )}
    </TableCell>
  )
}

/**
 * The record's activity entries.
 *
 * @param props - `record`: the record.
 * @returns the part of the panel.
 */
function Activity({ record }: { readonly record: HistoryRecord }) {
  const t = useT()
  const translateLabel = useTranslateLabel()
  const heading = useId()
  const list = useActivity(record)
  const { rows } = list
  return (
    <section aria-labelledby={heading} className="space-y-3">
      <h4 id={heading} className="font-semibold">
        {t("activity.title")}
      </h4>
      {rows === undefined ? null : rows.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("activity.none")}</p>
      ) : (
        <div className={READABLE}>
          <Table aria-labelledby={heading} className={STACKED}>
            <TableHeader>
              <TableRow>
                <TableHead>{t("history.columns.time")}</TableHead>
                <TableHead>{t("history.columns.actor")}</TableHead>
                <TableHead>{t("history.columns.action")}</TableHead>
                <TableHead>{t("history.columns.changed")}</TableHead>
                <TableHead>{t("history.columns.revision")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map((entry) => (
                <TableRow key={entry.id}>
                  <TableCell>
                    <Time instant={entry.occurred_at} />
                  </TableCell>
                  <TableCell>
                    <ActorName actor={entry.actor} />
                  </TableCell>
                  <TableCell>{t(`activity.action.${entry.action}`)}</TableCell>
                  <TableCell data-label={t("history.columns.changed")}>
                    {/* A menu item's move to another parent says where it
                      went; it changes no field (ADR 0098). */}
                    {entry.parent_change === null ? (
                      entry.changed_fields
                        .map((source) =>
                          translateLabel({ source, resource: record.resource })
                        )
                        .join(", ")
                    ) : (
                      <ParentChangeText change={entry.parent_change} />
                    )}
                  </TableCell>
                  <TableCell>
                    {entry.revision_no === null
                      ? null
                      : t("history.revision", { number: entry.revision_no })}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
      <ListEnd list={list} label="activity.older" />
    </section>
  )
}
