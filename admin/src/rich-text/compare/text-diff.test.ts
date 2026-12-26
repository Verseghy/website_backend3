import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  diffLines,
  diffWords,
  WorkBudget,
  type DiffPart,
  type TextDiff,
} from "./text-diff"

/** The older text that the parts hold. */
const beforeOf = (parts: readonly DiffPart[]) =>
  parts.map(({ op, text }) => (op === "added" ? "" : text)).join("")

/** The newer text that the parts hold. */
const afterOf = (parts: readonly DiffPart[]) =>
  parts.map(({ op, text }) => (op === "removed" ? "" : text)).join("")

/** A comparison, written down: `[-removed-]`, `{+added+}`. */
const written = ({ parts }: TextDiff) =>
  parts
    .map(({ op, text }) =>
      op === "same" ? text : op === "removed" ? `[-${text}-]` : `{+${text}+}`
    )
    .join("")

/** Few words and signs, so that two texts share many; and any text. */
const texts = fc.oneof(
  fc
    .array(
      fc.constantFrom(
        "alma",
        "körte",
        "Alma",
        " ",
        "  ",
        "\u00a0",
        "\n",
        ",",
        "\u0301",
        "😀",
        "\ud83d"
      ),
      { maxLength: 40 }
    )
    .map((pieces) => pieces.join("")),
  fc.string({ unit: "binary" }),
  fc.string({ unit: "grapheme" })
)

/**
 * The length of the longest list of lines that both texts have in this order,
 * by the textbook's table.
 */
function commonLines(before: readonly string[], after: readonly string[]) {
  const table = Array.from({ length: before.length + 1 }, () =>
    Array.from({ length: after.length + 1 }, () => 0)
  )
  for (const [x, was] of before.entries()) {
    for (const [y, is] of after.entries()) {
      table[x + 1][y + 1] =
        was === is
          ? table[x][y] + 1
          : Math.max(table[x][y + 1], table[x + 1][y])
    }
  }
  return table[before.length][after.length]
}

describe("diffWords and diffLines", () => {
  it.each([
    ["words", diffWords],
    ["lines", diffLines],
  ] as const)(
    "hold both texts whole, whatever they are: %s",
    (_name, compare) => {
      fc.assert(
        fc.property(texts, texts, (before, after) => {
          const { parts } = compare(before, after)
          expect(beforeOf(parts)).toBe(before)
          expect(afterOf(parts)).toBe(after)
          // No empty part, no two of a kind in a row, and what went stands
          // before what came.
          for (const [place, { op, text }] of parts.entries()) {
            expect(text).not.toBe("")
            const last = parts[place - 1]?.op
            expect(op).not.toBe(last)
            expect([last, op]).not.toEqual(["added", "removed"])
          }
        }),
        { numRuns: 500 }
      )
    }
  )

  it("hold both texts whole also when the work is limited, or have no parts", () => {
    fc.assert(
      fc.property(texts, texts, fc.nat({ max: 60 }), (before, after, steps) => {
        const { level, parts } = diffWords(before, after, steps)
        if (level === "none") {
          expect(parts).toEqual([])
        } else {
          expect(beforeOf(parts)).toBe(before)
          expect(afterOf(parts)).toBe(after)
        }
      }),
      { numRuns: 500 }
    )
  })

  it("keep as many lines as can be kept", () => {
    const lines = fc.array(fc.constantFrom("a", "b", "c", "d"), {
      maxLength: 12,
    })
    fc.assert(
      fc.property(lines, lines, (before, after) => {
        const { parts } = diffLines(
          before.map((line) => `${line}\n`).join(""),
          after.map((line) => `${line}\n`).join("")
        )
        const kept = parts
          .filter(({ op }) => op === "same")
          .map(({ text }) => text)
          .join("")
        expect(kept.length / 2).toBe(commonLines(before, after))
      }),
      { numRuns: 500 }
    )
  })
})

describe("diffWords", () => {
  it.each([
    ["the same text", "Egy sor.\n", "Egy sor.\n", "Egy sor.\n"],
    ["nothing on either side", "", "", ""],
    ["a text from nothing", "", "Új sor.\n", "{+Új sor.\n+}"],
    ["a text to nothing", "Régi sor.\n", "", "[-Régi sor.\n-]"],
    [
      "a word, with the space after it left out",
      "A menza hétfőn zárva van.\n",
      "A menza kedden zárva van.\n",
      "A menza [-hétfőn-]{+kedden+} zárva van.\n",
    ],
    [
      "each of several lines in its place",
      "egy alma\nkét alma\n",
      "egy körte\nkét körte\n",
      "egy [-alma-]{+körte+}\nkét [-alma-]{+körte+}\n",
    ],
    [
      "a line by the one in its place, whatever the next one says",
      "a b\nc d\n",
      "c d x\ny\n",
      "[-a b-]{+c d x+}\n[-c d-]{+y+}\n",
    ],
    [
      "lines of which more came than went, the old one first",
      "egy\n",
      "három\nnégy\n",
      "[-egy\n-]{+három\nnégy\n+}",
    ],
    ["a sign that came", "alma körte\n", "alma, körte\n", "alma{+,+} körte\n"],
    [
      "two words in a row as one change",
      "régi hosszú szöveg\n",
      "új rövid szöveg\n",
      "[-régi hosszú-]{+új rövid+} szöveg\n",
    ],
    [
      "a space that became one that does not break",
      "10 óra\n",
      "10\u00a0óra\n",
      "10[- -]{+\u00a0+}óra\n",
    ],
    [
      "a paragraph that was cut in two",
      "Első. Második.\n",
      "Első.\nMásodik.\n",
      "Első.[- -]{+\n+}Második.\n",
    ],
    [
      "a space that went from the end of a line, and the line after it",
      "régi szó\u00a0\nmásik\n",
      "új szó\n",
      "[-régi-]{+új+} szó[-\u00a0-]\n[-másik\n-]",
    ],
    [
      "letters with their accents as one word",
      "árvíztűrő\n",
      "arvizturo\n",
      "[-árvíztűrő-]{+arvizturo+}\n",
    ],
    [
      "a line that moved over one that stayed",
      "egy\nkettő\n",
      "kettő\negy\n",
      "[-egy\n-]kettő\n{+egy\n+}",
    ],
  ])("marks %s", (_name, before, after, marked) => {
    const compared = diffWords(before, after)
    expect(written(compared)).toBe(marked)
    expect(compared.level).toBe("words")
  })

  it("leaves lines whole when their words cost too much, and still compares a smaller piece after them", () => {
    const words = (prefix: string) =>
      Array.from({ length: 40 }, (_, index) =>
        index % 2 === 0 ? "és" : `${prefix}${String(index)}`
      ).join(" ")
    const before = `${"és ".repeat(40)}\nközös\nrégi szó\n`
    const after = `${words("b")}\nközös\núj szó\n`
    const compared = diffWords(before, after, 100)
    expect(compared.level).toBe("lines")
    expect(written(compared)).toBe(
      `[-${"és ".repeat(40)}\n-]{+${words("b")}\n+}közös\n[-régi-]{+új+} szó\n`
    )
    expect(diffWords(before, after).level).toBe("words")
  })

  it("gives up when even the lines cost too much", () => {
    const before = "a\nb\n".repeat(50)
    const after = "b\na\na\n".repeat(50)
    expect(diffWords(before, after, 200)).toEqual({ level: "none", parts: [] })
    expect(diffLines(before, after, 200)).toEqual({ level: "none", parts: [] })
  })

  it("costs a text that was written anew next to nothing", () => {
    const lines = (prefix: string) =>
      Array.from({ length: 5_000 }, (_, line) => `${prefix}${line}\n`).join("")
    expect(diffLines(lines("a"), lines("b"), 10)).toEqual({
      level: "lines",
      parts: [
        { op: "removed", text: lines("a") },
        { op: "added", text: lines("b") },
      ],
    })
  })
})

describe("WorkBudget", () => {
  it("gives what it has, and takes nothing for a piece that is too big", () => {
    const budget = new WorkBudget(5)
    expect(budget.spend(3)).toBe(true)
    expect(budget.spend(3)).toBe(false)
    expect(budget.spend(2)).toBe(true)
    expect(budget.spend(1)).toBe(false)
    expect(budget.spend(0)).toBe(true)
  })
})
