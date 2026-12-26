/**
 * The lines in which the history panel shows a comparison (editor.md §12.3,
 * "Diff"): each with its parts, and the long stretches between two changes as
 * a count of lines. Still plain text, for React text nodes.
 */
import type { DiffPart } from "./text-diff"

/** A part of a line. */
export interface RowPart extends DiffPart {
  /**
   * Set when the text is not the body's: it is signs for white space, or for
   * a line's end, that went or came. The body may have the same letters, as
   * in „20 °C”, so the text alone does not tell.
   */
  readonly isSign?: true
}

/** One line of the comparison, or what stands for unchanged ones. */
export type DiffRow =
  | {
      /**
       * The line's parts without its end; none for an empty line. A part
       * that is only white space, and changed, is written with
       * {@link visibleSpace}'s signs, and so is a line's end that changed
       * while the line did not ({@link RowPart.isSign}).
       */
      readonly parts: readonly RowPart[]
      readonly unchanged?: never
    }
  | {
      /** How many unchanged lines are left out here, two at least. */
      readonly unchanged: number
      readonly parts?: never
    }

/** How many unchanged lines stand before and after each change. */
export const CONTEXT_LINES = 2

/**
 * How much of a comparison is shown at once, in letters. A body may have
 * thousands of lines, a line thousands of changed words, and a line may be a
 * megabyte long; the browser needs seconds to lay out any of these.
 */
export const LETTERS_AT_ONCE = 60_000

/** A part is a few elements, which cost as much as this many letters. */
const LETTERS_PER_PART = 50

/** The sign of a line's end, as word processors show it. */
const LINE_END = "¶"

/**
 * Writes white space with the signs of a word processor, so that a change of
 * nothing else can be seen: `·` for a space, `°` for one that does not break.
 * There is no tab among them, which HTML shows as a space (`body-lines.ts`).
 * The panel explains the signs (`history.body.signs`).
 *
 * @param text - white space.
 * @returns as many signs.
 */
function visibleSpace(text: string): string {
  return text.replace(/\s/g, (space) => (space === "\u00a0" ? "°" : "·"))
}

/** A line while it is put together. */
interface Line {
  readonly parts: RowPart[]
  isChanged: boolean
}

/**
 * Cuts a comparison into lines.
 *
 * @param parts - the comparison's parts.
 * @returns the lines. One that stands in both texts but ends in only one of
 *   them is cut there too, with the sign of the end that went or came.
 */
function linesOf(parts: readonly DiffPart[]): readonly Line[] {
  const lines: Line[] = []
  let line: Line = { parts: [], isChanged: false }
  for (const { op, text } of parts) {
    const isChange = op !== "same"
    for (const [place, piece] of text.split("\n").entries()) {
      if (place > 0) {
        // The line before this piece ends here, in the texts that `op` says.
        // A line that went or came as a whole needs no sign for its end.
        const isWhole =
          line.parts.length > 0 && line.parts.every((part) => part.op === op)
        if (isChange && !isWhole) {
          line.parts.push({ op, text: LINE_END, isSign: true })
        }
        line.isChanged ||= isChange
        lines.push(line)
        line = { parts: [], isChanged: false }
      }
      if (piece !== "") {
        line.isChanged ||= isChange
        line.parts.push(
          isChange && piece.trim() === ""
            ? { op, text: visibleSpace(piece), isSign: true }
            : { op, text: piece }
        )
      }
    }
  }
  return line.parts.length === 0 ? lines : [...lines, line]
}

/**
 * Makes the rows of a comparison.
 *
 * @param parts - the comparison's parts.
 * @returns every line that changed, {@link CONTEXT_LINES} unchanged ones on
 *   either side of it, and the number of the others between them. A single
 *   line is never counted instead of shown. No row for two equal texts.
 */
export function diffRows(parts: readonly DiffPart[]): readonly DiffRow[] {
  const lines = linesOf(parts)
  const near = new Set<number>()
  for (const [place, { isChanged }] of lines.entries()) {
    if (isChanged) {
      for (let step = -CONTEXT_LINES; step <= CONTEXT_LINES; step += 1) {
        near.add(place + step)
      }
    }
  }
  if (near.size === 0) {
    return []
  }
  const rows: DiffRow[] = []
  let left: Line[] = []
  const endGap = () => {
    if (left.length === 1) {
      rows.push({ parts: left[0].parts })
    } else if (left.length > 1) {
      rows.push({ unchanged: left.length })
    }
    left = []
  }
  for (const [place, line] of lines.entries()) {
    if (near.has(place)) {
      endGap()
      rows.push({ parts: line.parts })
    } else {
      left.push(line)
    }
  }
  endGap()
  return rows
}

/**
 * Whether a comparison has signs in it that a reader could take for text of
 * the body.
 *
 * @param rows - the rows of {@link diffRows}.
 * @returns whether any part of them is one ({@link RowPart.isSign}).
 */
export function hasSigns(rows: readonly DiffRow[]): boolean {
  return rows.some(({ parts }) => parts?.some(({ isSign }) => isSign))
}

/**
 * Takes the first rows of a comparison, as many as a number of steps shows.
 *
 * @param rows - the rows of {@link diffRows}.
 * @param steps - how many steps, each of about {@link LETTERS_AT_ONCE}.
 * @returns the rows, the last of which may be the beginning of a long one, and
 *   how many are `left`: not shown, or not to their end.
 */
export function firstRows(
  rows: readonly DiffRow[],
  steps: number
): { readonly shown: readonly DiffRow[]; readonly left: number } {
  const shown: DiffRow[] = []
  let room = steps * LETTERS_AT_ONCE
  for (const [place, row] of rows.entries()) {
    if (room <= 0) {
      return { shown, left: rows.length - place }
    }
    const parts: RowPart[] = []
    for (const part of row.parts ?? []) {
      room -= LETTERS_PER_PART
      if (room <= 0) {
        break
      }
      parts.push({ ...part, text: part.text.slice(0, room) })
      room -= part.text.length
    }
    const isCut =
      row.parts !== undefined &&
      (parts.length < row.parts.length ||
        parts.at(-1)?.text.length !== row.parts.at(-1)?.text.length)
    shown.push(isCut ? { parts } : row)
    if (isCut) {
      return { shown, left: rows.length - place }
    }
    room -= LETTERS_PER_PART
  }
  return { shown, left: 0 }
}
