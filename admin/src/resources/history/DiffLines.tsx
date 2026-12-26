/**
 * The rows of a comparison on the screen (editor.md §12.3, "Diff"): every
 * part of them is a React text node, whatever it says. What went is struck
 * through behind a minus sign, what came is underlined behind a plus sign,
 * and a screen reader hears a word for each, so no change is told by its
 * colour alone.
 */
import { useMemo, useState } from "react"

import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"
import { firstRows, type DiffRow } from "@/rich-text/compare/diff-rows"
import type { DiffPart } from "@/rich-text/compare/text-diff"

/** The props of {@link DiffLines}. */
export interface DiffLinesProps {
  /** The rows (`diffRows`). */
  readonly rows: readonly DiffRow[]
  /** Whether they are source text, in a font whose letters have one width. */
  readonly isSource: boolean
}

/**
 * The first rows, and a button for more of them (`firstRows`).
 *
 * @param props - see {@link DiffLinesProps}. Give another comparison another
 *   `key`, so that it starts with its first rows.
 * @returns the rows.
 */
export function DiffLines({ rows, isSource }: DiffLinesProps) {
  const t = useT()
  const [steps, setSteps] = useState(1)
  const { shown, left } = useMemo(() => firstRows(rows, steps), [rows, steps])
  return (
    <div className="space-y-2">
      <div
        className={cn(
          "rounded-md border border-border p-3 text-sm",
          isSource && "font-mono"
        )}
      >
        {shown.map(({ parts, unchanged }, place) =>
          parts === undefined ? (
            <p
              key={place}
              className="my-1 border-y border-dashed border-border py-1 font-sans text-muted-foreground"
            >
              {t("history.body.unchanged", { smart_count: unchanged })}
            </p>
          ) : (
            // As high as a line also when it is empty.
            <p
              key={place}
              className="min-h-[1lh] wrap-anywhere whitespace-pre-wrap"
            >
              {parts.map((part, index) => (
                <Part key={index} part={part} />
              ))}
            </p>
          )
        )}
      </div>
      {left > 0 ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => setSteps(steps + 1)}
        >
          {t("history.body.more", { count: left })}
        </Button>
      ) : null}
    </div>
  )
}

/** How a changed part looks and what it is called. */
const CHANGES = {
  removed: {
    Element: "del",
    sign: "−",
    word: "history.body.removed",
    className:
      "bg-red-100 text-red-950 line-through dark:bg-red-950 dark:text-red-100",
  },
  added: {
    Element: "ins",
    sign: "+",
    word: "history.body.added",
    className:
      "bg-green-100 text-green-950 underline dark:bg-green-950 dark:text-green-100",
  },
} as const

/**
 * One part of a row.
 *
 * @param props - `part`: the part.
 * @returns its text; for a changed one with its sign and its word.
 */
function Part({ part: { op, text } }: { readonly part: DiffPart }) {
  const t = useT()
  if (op === "same") {
    return text
  }
  const { Element, sign, word, className } = CHANGES[op]
  return (
    <Element className={cn("rounded-xs px-0.5", className)}>
      {/* `inline-block` keeps the line of the text off the sign. */}
      <span aria-hidden className="mr-0.5 inline-block font-semibold">
        {sign}
      </span>
      <span className="sr-only">{t(word)} </span>
      {text}
    </Element>
  )
}
