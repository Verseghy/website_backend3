import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  CONTEXT_LINES,
  diffRows,
  firstRows,
  hasSigns,
  LETTERS_AT_ONCE,
  type DiffRow,
} from "./diff-rows"
import { diffLines, diffWords, type DiffPart } from "./text-diff"

/** Rows, written down: a gap as its number, a line as in `text-diff.test.ts`. */
const written = (rows: readonly DiffRow[]) =>
  rows.map((row) =>
    row.parts === undefined
      ? row.unchanged
      : row.parts
          .map(({ op, text }) =>
            op === "same"
              ? text
              : op === "removed"
                ? `[-${text}-]`
                : `{+${text}+}`
          )
          .join("")
  )

/** Numbered lines, from `from` to `to`. */
const lines = (from: number, to: number) =>
  Array.from(
    { length: to - from + 1 },
    (_, index) => `${String(from + index)}. sor\n`
  ).join("")

describe("diffRows", () => {
  it("shows a changed line between its neighbours, and counts the others", () => {
    const { parts } = diffWords(
      `${lines(1, 9)}régi szó\n${lines(11, 30)}`,
      `${lines(1, 9)}új szó\n${lines(11, 30)}`
    )
    expect(written(diffRows(parts))).toEqual([
      7,
      "8. sor",
      "9. sor",
      "[-régi-]{+új+} szó",
      "11. sor",
      "12. sor",
      18,
    ])
    expect(CONTEXT_LINES).toBe(2)
  })

  it("shows a single unchanged line rather than its count", () => {
    const { parts } = diffWords(`a\n${lines(1, 5)}b\n`, `c\n${lines(1, 5)}d\n`)
    expect(written(diffRows(parts))).toEqual([
      "[-a-]{+c+}",
      "1. sor",
      "2. sor",
      "3. sor",
      "4. sor",
      "5. sor",
      "[-b-]{+d+}",
    ])
  })

  it("has no row for two equal texts, and for none", () => {
    expect(diffRows(diffWords(lines(1, 9), lines(1, 9)).parts)).toEqual([])
    expect(diffRows([])).toEqual([])
  })

  it.each([
    ["whole lines without a sign", "a\n", "a\nb\nc\n", ["a", "{+b+}", "{+c+}"]],
    ["an empty line that came", "a\nb\n", "a\n\nb\n", ["a", "{+¶+}", "b"]],
    ["a line that was cut in two", "a b\n", "a\nb\n", ["a[-·-]{+¶+}", "b"]],
    ["two lines that became one", "a\nb\n", "a b\n", ["a[-¶-]", "{+·+}b"]],
    ["a space that does not break", "a b\n", "a\u00a0b\n", ["a[-·-]{+°+}b"]],
  ])("marks %s", (_name, before, after, rows) => {
    expect(written(diffRows(diffWords(before, after).parts))).toEqual(rows)
  })

  it("shows every changed letter and leaves out only unchanged lines", () => {
    const texts = fc
      .array(fc.constantFrom("a", "b", "c", " ", "\n", "\n\n"), {
        maxLength: 60,
      })
      .map((pieces) => pieces.join(""))
    const letters = (parts: readonly DiffPart[], op: string) =>
      parts
        .filter((part) => part.op === op)
        .map(({ text }) => text.replace(/[\s·¶]/g, ""))
        .join("")
    fc.assert(
      fc.property(
        texts,
        texts,
        fc.constantFrom(diffWords, diffLines),
        (before, after, compare) => {
          const { parts } = compare(before, after)
          const rows = diffRows(parts)
          const shown = rows.flatMap((row) => row.parts ?? [])
          expect(letters(shown, "removed")).toBe(letters(parts, "removed"))
          expect(letters(shown, "added")).toBe(letters(parts, "added"))
          expect(rows.length === 0).toBe(before === after)
          for (const [place, row] of rows.entries()) {
            expect(row.unchanged ?? 2).toBeGreaterThan(1)
            expect(
              row.unchanged !== undefined &&
                rows[place + 1]?.unchanged !== undefined
            ).toBe(false)
          }
        }
      ),
      { numRuns: 500 }
    )
  })
})

describe("hasSigns", () => {
  it.each([
    ["a space that does not break", "a b\n", "a\u00a0b\n", ["·", "°"]],
    ["a line that was cut in two", "a b\n", "a\nb\n", ["·", "¶"]],
    ["no sign for whole lines", "a\n", "a\nb\n", []],
    ["no sign for the same letters of the body", "20 C\n", "20 °C ·\n", []],
    ["no sign for equal texts", "20 °C\n", "20 °C\n", []],
  ])("finds %s", (_name, before, after, signs) => {
    const rows = diffRows(diffWords(before, after).parts)
    const marked = rows
      .flatMap(({ parts }) => parts ?? [])
      .filter(({ isSign }) => isSign)
    expect(marked.map(({ text }) => text)).toEqual(signs)
    expect(hasSigns(rows)).toBe(signs.length > 0)
  })

  it("finds one also in a long line that is shown up to its middle", () => {
    const sign = { op: "added", text: "·", isSign: true } as const
    const word = { op: "same", text: "a".repeat(LETTERS_AT_ONCE) } as const
    const { shown, left } = firstRows([{ parts: [sign, word] }], 1)
    expect(left).toBe(1)
    expect(shown[0].parts?.[0]).toEqual(sign)
    expect(hasSigns(shown)).toBe(true)
  })
})

describe("firstRows", () => {
  /** A row of so many parts of so many letters each. */
  const row = (parts: number, letters: number): DiffRow => ({
    parts: Array.from({ length: parts }, () => ({
      op: "added",
      text: "a".repeat(letters),
    })),
  })

  it("shows a short comparison whole", () => {
    const rows = [row(2, 10), { unchanged: 9 }, { parts: [] }, row(1, 10)]
    expect(firstRows(rows, 1)).toEqual({ shown: rows, left: 0 })
    expect(firstRows([], 1)).toEqual({ shown: [], left: 0 })
  })

  it.each([
    ["many lines", Array.from({ length: 9_000 }, () => row(1, 10))],
    ["lines of many letters", Array.from({ length: 200 }, () => row(1, 1_000))],
    ["a line of many parts", [row(1, 10), row(9_000, 10), row(1, 10)]],
    ["a long line", [row(1, 10), row(1, LETTERS_AT_ONCE * 2.5), row(1, 10)]],
    ["many empty lines", Array.from({ length: 9_000 }, () => ({ parts: [] }))],
  ])("shows %s step by step, up to the end", (_name, rows) => {
    const lettersOf = (some: readonly DiffRow[]) =>
      some.flatMap(({ parts }) => parts ?? []).map(({ text }) => text)
    const all = lettersOf(rows).join("")
    let last = -1
    for (let steps = 1; ; steps += 1) {
      const { shown, left } = firstRows(rows, steps)
      const letters = lettersOf(shown)
      // Always the beginning, more of it in each step, within the limit.
      expect(all.startsWith(letters.join(""))).toBe(true)
      expect(letters.join("").length + shown.length).toBeGreaterThan(last)
      last = letters.join("").length + shown.length
      expect(letters.join("").length).toBeLessThanOrEqual(
        steps * LETTERS_AT_ONCE
      )
      expect(letters.length).toBeLessThan((steps * LETTERS_AT_ONCE) / 50)
      if (left === 0) {
        expect(shown).toEqual(rows)
        expect(steps).toBeGreaterThan(1)
        break
      }
      expect(shown.length + left).toBeGreaterThanOrEqual(rows.length)
    }
  })
})
