/**
 * The history panel, „Előzmények”, under the form of every edit page
 * (parity NEW-06, NEW-07; ADR 0011 §8): the record's revisions with their
 * number, time, author and reason, a before/after table of any two of them,
 * and the record's activity entries.
 *
 * `ResourceEdit` renders it, so a screen does nothing for it. It shows only
 * to an account whose access map offers `history` on the resource, which is
 * also what the server asks for.
 *
 * - It starts closed and asks the server nothing until it is opened.
 * - It sits outside the form, so its buttons and radio buttons never count
 *   as an edit and never save.
 * - Every value is a React text node: a snapshot's text is never parsed as
 *   HTML (ADR 0011 §4). The server leaves the rich-text fields out of a
 *   revision until the sanitised view of `docs/design/editor.md` §12.3
 *   exists, so the comparison speaks only of the fields it shows.
 * - A changed row says so in words, not in colour alone.
 */
import { ChevronDown, ChevronRight } from "lucide-react"
import {
  useRecordContext,
  useResourceContext,
  useTranslateLabel,
} from "ra-core"
import { useId, useState } from "react"

import { RecordAccessGate } from "@/auth/access-buttons"
import type { ActorResponse } from "@/bindings/ActorResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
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
import { formatInstant } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"

import {
  compareFields,
  fieldText,
  latestPair,
  type RevisionPair,
} from "./compare-revisions"
import {
  useActivity,
  useRevisionFields,
  useRevisions,
  type HistoryList,
  type HistoryRecord,
} from "./history-queries"

/** A cell whose text may be long. */
const WRAPPED = "wrap-anywhere whitespace-pre-wrap"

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
  const [open, setOpen] = useState(false)
  const content = useId()
  if (resource === undefined || id === undefined) {
    return null
  }
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <section className="mt-8 max-w-4xl">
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
          // The next record's page may keep this component: the key drops
          // the picked revisions with the record they belong to.
          <div key={`${resource}/${id}`} className="space-y-6">
            <Revisions record={{ resource, id }} />
            <Activity record={{ resource, id }} />
          </div>
        ) : null}
      </div>
    </section>
  )
}

/**
 * Who acted: an account's name, marked when the account is no longer in use
 * (ADR 0006 §7), or what did it without one.
 *
 * @param props - `actor`: the actor.
 * @returns the text.
 */
function Actor({ actor }: { readonly actor: ActorResponse }) {
  const t = useT()
  if (actor.kind !== "user") {
    return t(`history.actor.${actor.kind}`)
  }
  return (
    <>
      {actor.name}
      {actor.active ? null : (
        <Badge variant="secondary" className="ml-2">
          {t("history.actor.inactive")}
        </Badge>
      )}
    </>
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
 * @param props - `record`: the record.
 * @returns the part of the panel.
 */
function Revisions({ record }: { readonly record: HistoryRecord }) {
  const t = useT()
  const heading = useId()
  const list = useRevisions(record)
  // Until the editor picks, the pair follows the newest revision, so a save
  // shows what it changed.
  const [picked, setPicked] = useState<RevisionPair>()
  const { rows } = list
  const pair =
    picked ?? latestPair((rows ?? []).map(({ revision_no }) => revision_no))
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
        <RevisionTable
          labelledBy={heading}
          revisions={rows}
          pair={pair}
          onPick={setPicked}
        />
      )}
      <ListEnd list={list} label="history.older_revisions" />
      {pair !== undefined ? (
        <Comparison record={record} pair={pair} />
      ) : rows?.length === 1 ? (
        <p className="text-sm text-muted-foreground">{t("history.only_one")}</p>
      ) : null}
    </section>
  )
}

/** Props of the internal {@link RevisionTable}. */
interface RevisionTableProps {
  /** The id of the table's heading. */
  readonly labelledBy: string
  /** The loaded revisions, newest first. */
  readonly revisions: readonly RevisionResponse[]
  /** The compared pair; `undefined` when there is nothing to compare. */
  readonly pair: RevisionPair | undefined
  /** Called with the pair that the editor picked. */
  readonly onPick: (pair: RevisionPair) => void
}

/**
 * The list of revisions with the two radio columns that pick a pair. A
 * button that would put the newer revision first is disabled.
 *
 * @param props - see {@link RevisionTableProps}.
 * @returns the table.
 */
function RevisionTable({
  labelledBy,
  revisions,
  pair,
  onPick,
}: RevisionTableProps) {
  const t = useT()
  // Native radio buttons: the two groups share the rows, and a Base UI
  // group is one element around its own buttons.
  const group = useId()
  return (
    <Table aria-labelledby={labelledBy}>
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
        </TableRow>
      </TableHeader>
      <TableBody>
        {revisions.map(({ revision_no, created_at, actor, reason }) => (
          <TableRow key={revision_no}>
            {pair === undefined ? null : (
              <>
                <TableCell>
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
                <TableCell>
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
              <Actor actor={actor} />
            </TableCell>
            <TableCell>{t(`history.reason.${reason}`)}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}

/** Props of the internal {@link Comparison}. */
interface ComparisonProps {
  /** The record. */
  readonly record: HistoryRecord
  /** The two revisions. */
  readonly pair: RevisionPair
}

/**
 * The before/after table of two revisions: every field that the server
 * sends, the changed ones marked.
 *
 * @param props - see {@link ComparisonProps}.
 * @returns the table; nothing while a revision loads.
 */
function Comparison({ record, pair }: ComparisonProps) {
  const t = useT()
  const translateLabel = useTranslateLabel()
  const heading = useId()
  const before = useRevisionFields(record, pair.before)
  const after = useRevisionFields(record, pair.after)
  const failed = [before, after].filter(({ isError }) => isError)
  if (failed.length > 0) {
    return (
      <Failure retry={() => failed.forEach((query) => void query.refetch())} />
    )
  }
  if (before.data === undefined || after.data === undefined) {
    return null
  }
  const rows = compareFields(before.data, after.data)
  return (
    <section aria-labelledby={heading} className="space-y-3">
      <h4 id={heading} className="font-semibold">
        {t("history.compare.title")}
      </h4>
      {rows.some(({ changed }) => changed) ? null : (
        <p className="text-sm text-muted-foreground">
          {t("history.compare.same")}
        </p>
      )}
      <Table aria-labelledby={heading}>
        <TableHeader>
          <TableRow>
            <TableHead>{t("history.columns.field")}</TableHead>
            <TableHead>
              {t("history.compare.pick_before", { number: pair.before })}
            </TableHead>
            <TableHead>
              {t("history.compare.pick_after", { number: pair.after })}
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {rows.map((row) => (
            <TableRow key={row.name} className="align-top">
              <TableHead scope="row">
                {translateLabel({
                  source: row.name,
                  resource: record.resource,
                })}
                {row.changed ? (
                  <Badge className="ml-2">{t("history.compare.changed")}</Badge>
                ) : null}
              </TableHead>
              <ValueCell value={row.before} />
              <ValueCell value={row.after} />
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </section>
  )
}

/**
 * A field's value in the before/after table, as text.
 *
 * @param props - `value`: the value.
 * @returns the cell; an empty value is named as such.
 */
function ValueCell({ value }: { readonly value: unknown }) {
  const t = useT()
  const text = fieldText(value, {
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
        <Table aria-labelledby={heading}>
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
                  <Actor actor={entry.actor} />
                </TableCell>
                <TableCell>{t(`activity.action.${entry.action}`)}</TableCell>
                <TableCell className={WRAPPED}>
                  {entry.changed_fields
                    .map((source) =>
                      translateLabel({ source, resource: record.resource })
                    )
                    .join(", ")}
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
      )}
      <ListEnd list={list} label="activity.older" />
    </section>
  )
}
