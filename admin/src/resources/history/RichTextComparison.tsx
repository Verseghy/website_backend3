/**
 * Two versions of a rich-text body in the history panel (editor.md §12.3):
 * beside each other as a public site shows them, or compared as text or as
 * HTML source.
 *
 * - **What is shown** is the server's display copy of each version, never the
 *   stored bytes (editor.md §12.4). Even so nothing of it is put into the
 *   admin's page: a version stands in a frame of its own, in which nothing is
 *   allowed (`RevisionFrame.tsx`), and the comparison is made of React text
 *   nodes (`./DiffLines.tsx`).
 * - **How it is shown** is up to the same renderers and the same buttons as in
 *   the body editor's preview (editor.md §12.1). It begins with the phone's
 *   window, because two desktop windows do not fit beside each other; the
 *   phone's is as narrow as its half of the panel.
 * - **The comparison** is made when its view is opened, not before: the text
 *   by words, the source by lines, each with a limit to its work, and the
 *   panel says when that was reached (`text-diff.ts`).
 * - A version with nothing to show says why in the frame's place: the server
 *   refused it, it has no body, or its body is empty. Two equal copies are
 *   shown once, and there is nothing to compare.
 * - **The old admin's original** of an imported body is shown as the import
 *   changes it, so its copy looks like the import's own version. A line says
 *   so, or the panel would claim that the two are the same and that the
 *   original is what is shown.
 */
import { useId, useMemo, useState } from "react"

import type { ContentRefusal } from "@/bindings/ContentRefusal"
import { ChoiceButtons } from "@/components/ChoiceButtons"
import {
  RENDERERS,
  SITES,
  VIEWPORTS,
  type PreviewSite,
} from "@/components/site-rich-text/preview-sites"
import { PreviewChoices } from "@/components/site-rich-text/PreviewChoices"
import { Badge } from "@/components/ui/badge"
import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"
import {
  bodySource,
  bodyText,
  isBlankBody,
} from "@/rich-text/compare/body-lines"
import { diffRows, hasSigns } from "@/rich-text/compare/diff-rows"
import { diffLines, diffWords } from "@/rich-text/compare/text-diff"
import {
  revisionDocument,
  type PublicPage,
} from "@/rich-text/preview/preview-document"
import { RevisionFrame } from "@/rich-text/preview/RevisionFrame"

import { DiffLines } from "./DiffLines"
import { RefusedCopy } from "./RefusedCopy"

/** One version of the body, as the revision endpoint sends it. */
export interface BodyVersion {
  /** The revision's number. */
  readonly number: number
  /** The display copy; not a text when the version has no body. */
  readonly value: unknown
  /** Why the server refused the stored body, which it then sends as `""`. */
  readonly refusal: ContentRefusal | undefined
  /**
   * Whether the revision's row offers the body as the old admin had stored it
   * (`ListedRevision.originalHref`), of which `value` is a changed copy. Not
   * set either while that row is not loaded; the line about it is missing
   * then.
   */
  readonly hasOriginal?: boolean
}

/** The props of {@link RichTextComparison}. */
export interface RichTextComparisonProps {
  /** The field's label, translated. */
  readonly label: string
  /** The page of a public site that the body stands on. */
  readonly publicPage: PublicPage
  /** Whether the two versions differ (`compareFields`). */
  readonly changed: boolean
  /** The older version. */
  readonly before: BodyVersion
  /** The newer version. */
  readonly after: BodyVersion
}

/** What there is to show of a version, and what is compared of it. */
type Side =
  | { readonly kind: "refused"; readonly reason: ContentRefusal }
  | {
      /** No body, a body that shows nothing, or one that shows something. */
      readonly kind: "missing" | "empty" | "body"
      /** The display copy, `""` for no body. */
      readonly html: string
    }

/** The three views of two versions that differ. */
const VIEWS = ["rendered", "text", "source"] as const

/** One of {@link VIEWS}. */
type View = (typeof VIEWS)[number]

/**
 * Reads what there is to show of a version.
 *
 * @param version - the version.
 * @param host - the admin's own document, for the parser of its window.
 * @returns see {@link Side}. A body of empty paragraphs is an empty one.
 */
function readSide(
  { value, refusal }: Pick<BodyVersion, "value" | "refusal">,
  host: Document
): Side {
  if (refusal !== undefined) {
    return { kind: "refused", reason: refusal }
  }
  if (typeof value !== "string") {
    return { kind: "missing", html: "" }
  }
  return { kind: isBlankBody(value, host) ? "empty" : "body", html: value }
}

/**
 * The two versions of a rich-text field, with the choice of the view.
 *
 * @param props - see {@link RichTextComparisonProps}. The choices are this
 *   component's own state, so they stay while other versions are picked.
 * @returns the field's part of the comparison.
 */
export function RichTextComparison({
  label,
  publicPage,
  changed,
  before,
  after,
}: RichTextComparisonProps) {
  const t = useT()
  const heading = useId()
  const [view, setView] = useState<View>("rendered")
  const [site, setSite] = useState<PreviewSite>(SITES[0])
  const [phone, setPhone] = useState(true)
  const was = useSide(before)
  const is = useSide(after)
  const hasFrame = was.kind === "body" || is.kind === "body"
  // Two versions that were refused for one reason need not be equal.
  const isSame = !changed && was.kind !== "refused"
  // Also of an empty copy: the original may hold what the import took out.
  const converted = [
    { side: was, version: before },
    { side: is, version: after },
  ].filter(
    ({ side: { kind }, version }) =>
      version.hasOriginal === true && (kind === "body" || kind === "empty")
  )
  const comparison =
    changed && hasFrame && was.kind !== "refused" && is.kind !== "refused"
      ? { was: was.html, is: is.html }
      : undefined
  return (
    <section aria-labelledby={heading} className="space-y-3">
      <h5 id={heading} className="text-sm font-medium">
        {label}
        {changed ? (
          <Badge className="ml-2">{t("history.compare.changed")}</Badge>
        ) : null}
      </h5>
      {isSame ? (
        <p className="text-sm text-muted-foreground">
          {t("history.body.same")}
        </p>
      ) : null}
      {converted.map(({ version: { number } }) => (
        <p key={number} className="text-sm text-muted-foreground">
          {t("history.body.converted", { number })}
        </p>
      ))}
      {comparison === undefined ? null : (
        <ChoiceButtons
          label={t("history.body.views")}
          choices={VIEWS.map((value) => ({
            value,
            label: t(`history.body.${value}`),
          }))}
          chosen={view}
          onChoose={setView}
        />
      )}
      {comparison !== undefined && view !== "rendered" ? (
        <BodyDiff
          // Another comparison starts with its own first rows.
          key={`${before.number}-${after.number}-${view}`}
          isSource={view === "source"}
          before={comparison.was}
          after={comparison.is}
        />
      ) : (
        <>
          {hasFrame ? (
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <PreviewChoices
                site={site}
                onSiteChange={setSite}
                phone={phone}
                onPhoneChange={setPhone}
                isPhoneFluid
              />
              <p className="px-1.5 text-sm text-muted-foreground">
                {t("history.body.inert")}
              </p>
            </div>
          ) : null}
          <div className={cn("grid gap-4", !isSame && "@3xl:grid-cols-2")}>
            {[
              ...(isSame
                ? []
                : [
                    {
                      side: was,
                      number: before.number,
                      title: t("history.compare.pick_before", {
                        number: before.number,
                      }),
                    },
                  ]),
              {
                side: is,
                number: after.number,
                title: isSame
                  ? t("history.body.both", {
                      before: before.number,
                      after: after.number,
                    })
                  : t("history.compare.pick_after", { number: after.number }),
              },
            ].map(({ side, number, title }) => (
              <div key={number} className="min-w-0 space-y-1">
                <p className="text-sm">{title}</p>
                <Version
                  side={side}
                  publicPage={publicPage}
                  site={site}
                  phone={phone}
                  title={t("history.body.frame", {
                    field: label,
                    number,
                    site: t(`editor.preview.${site}`),
                  })}
                />
              </div>
            ))}
          </div>
        </>
      )}
    </section>
  )
}

/**
 * Reads a version once, however often the component renders.
 *
 * @param version - the version.
 * @returns what there is to show of it.
 */
function useSide({ value, refusal }: BodyVersion): Side {
  return useMemo(() => readSide({ value, refusal }, document), [value, refusal])
}

/** The props of {@link Version}. */
interface VersionProps {
  /** What there is to show. */
  readonly side: Side
  /** The page of a public site that the body stands on. */
  readonly publicPage: PublicPage
  /** The site that shows it. */
  readonly site: PreviewSite
  /** Whether it is shown as on a phone. */
  readonly phone: boolean
  /** What a screen reader calls the frame, translated. */
  readonly title: string
}

/**
 * One version as a public site shows it.
 *
 * @param props - see {@link VersionProps}.
 * @returns the frame, or a line that says why there is none.
 */
function Version({ side, publicPage, site, phone, title }: VersionProps) {
  const t = useT()
  const html = side.kind === "body" ? side.html : undefined
  const srcDoc = useMemo(() => {
    if (html === undefined) {
      return undefined
    }
    try {
      return revisionDocument(RENDERERS[site][publicPage], html, document)
    } catch {
      // The live site's step fails on some bodies, which it cannot show
      // either (editor.md §12.1). Here it would take the edit page down, with
      // what was typed into the form above.
      return undefined
    }
  }, [html, publicPage, site])
  if (side.kind === "refused") {
    return (
      <p className="text-sm">
        <RefusedCopy reason={side.reason} />
      </p>
    )
  }
  if (srcDoc === undefined) {
    return (
      <p className="text-sm text-muted-foreground italic">
        {t(
          side.kind === "body"
            ? "history.body.failed"
            : `history.body.${side.kind}`
        )}
      </p>
    )
  }
  return (
    <RevisionFrame
      srcDoc={srcDoc}
      viewport={phone ? VIEWPORTS.phone : VIEWPORTS.desktop}
      isFluid={phone}
      title={title}
    />
  )
}

/** The props of {@link BodyDiff}. */
interface BodyDiffProps {
  /** Whether the HTML source is compared, by lines, or the text, by words. */
  readonly isSource: boolean
  /** The older body's HTML. */
  readonly before: string
  /** The newer body's HTML. */
  readonly after: string
}

/**
 * What went and what came between two bodies.
 *
 * @param props - see {@link BodyDiffProps}.
 * @returns the changed lines among their neighbours, with a line above them
 *   that explains how a change is marked; or a line that says why there are
 *   none.
 */
function BodyDiff({ isSource, before, after }: BodyDiffProps) {
  const t = useT()
  const { nothing, isLinesOnly, rows } = useMemo(() => {
    const [write, compare] = isSource
      ? [bodySource, diffLines]
      : [bodyText, diffWords]
    const was = write(before, document)
    const is = write(after, document)
    if (was === undefined || is === undefined) {
      return { nothing: "too_long", isLinesOnly: false, rows: [] } as const
    }
    const { level, parts } = compare(was, is)
    const rows = diffRows(parts)
    return {
      nothing:
        level === "none"
          ? "not_compared"
          : rows.length > 0
            ? undefined
            : isSource
              ? "source_same"
              : "text_same",
      isLinesOnly: !isSource && level === "lines",
      rows,
    } as const
  }, [isSource, before, after])
  if (nothing !== undefined) {
    return (
      <p className="text-sm text-muted-foreground">
        {t(`history.body.${nothing}`)}
      </p>
    )
  }
  return (
    <div className="max-w-4xl space-y-2">
      <p className="text-sm text-muted-foreground">
        {[
          t("history.body.legend"),
          ...(hasSigns(rows) ? [t("history.body.signs")] : []),
          ...(isLinesOnly ? [t("history.body.lines_only")] : []),
        ].join(" ")}
      </p>
      <DiffLines rows={rows} isSource={isSource} />
    </div>
  )
}
