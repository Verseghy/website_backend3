/**
 * The comparison of two texts in the history panel (editor.md §12.3, "Diff"):
 * which lines and which words went and came, as plain text. Nothing here
 * knows HTML; the caller shows the parts as React text nodes.
 *
 * It is backend3's own because the work must have a limit that does not
 * depend on the clock: a body may be megabytes long, and the shortest list of
 * changes costs the number of the texts' parts times the number of the
 * changes. The algorithm is the greedy one of E. W. Myers, "An O(ND)
 * Difference Algorithm and Its Variations" (Algorithmica 1, 1986). Three
 * things keep it cheap:
 *
 * - it looks at the lines first, and at the words only inside the lines that
 *   changed;
 * - a line or a word that only one of the texts has cannot be in both, so it
 *   is set aside before the search, which finds the same answer without it.
 *   A text that was written anew costs next to nothing;
 * - every step is counted against a {@link WorkBudget}. When it is used up
 *   the comparison stops at whole lines, or gives up, and says so
 *   ({@link TextDiff.level}). The same two texts always end the same way, on
 *   a slow computer too.
 */

/** What became of a part of a text. */
export type DiffOp = "same" | "removed" | "added"

/** A stretch of text that is in both texts, or only in one. */
export interface DiffPart {
  /** `removed`: only the older text has it; `added`: only the newer one. */
  readonly op: DiffOp
  /** The stretch, never empty. */
  readonly text: string
}

/** The comparison of two texts. */
export interface TextDiff {
  /**
   * How far it went: `words` compared everything; `lines` left some changed
   * lines whole, because their words would have cost too much; `none` found
   * even the lines too much, and has no parts.
   */
  readonly level: "words" | "lines" | "none"
  /**
   * The parts in order. Those that are the same or removed are together the
   * older text, and those that are the same or added the newer one.
   */
  readonly parts: readonly DiffPart[]
}

/**
 * The steps that the lines, and again the words, of one comparison may cost.
 * A step is a place that the search looks at, or a letter that is cut into
 * words. In one piece of text this many allow about 3,100 changes among the
 * words that both versions have. Measured in Chromium, Firefox and WebKit on a
 * busy machine, on texts made to cost the most and on bodies of up to 1.9 MB,
 * a comparison that uses them up took 1.2 seconds at the longest.
 */
export const DIFF_STEPS = 5_000_000

/** What it costs to cut a letter into words, beside a step of the search. */
const STEPS_PER_LETTER = 4

/** Counts the steps of a comparison against a limit. */
export class WorkBudget {
  private left: number

  /**
   * @param steps - how many there are.
   */
  constructor(steps: number) {
    this.left = steps
  }

  /**
   * Takes steps.
   *
   * @param steps - how many.
   * @returns whether there were as many left. If not, none is taken: a later,
   *   smaller piece of the text may still be compared.
   */
  spend(steps: number): boolean {
    if (steps > this.left) {
      return false
    }
    this.left -= steps
    return true
  }
}

/**
 * A line or a word with the space after it. Two of them are the same when
 * their texts are; what stands after them is compared on its own, so that a
 * space does not count as a word that both texts have everywhere.
 */
interface Token {
  readonly text: string
  /** The line's end, or the white space after the word. */
  readonly after: string
}

/**
 * Finds the tokens that a shortest list of changes keeps.
 *
 * @param before - the older text's tokens.
 * @param after - the newer text's tokens.
 * @param budget - what the search may cost.
 * @returns the kept pairs in order, each the place of a token in `before` and
 *   its place in `after`; `undefined` when the budget is too small.
 */
function keptTokens(
  before: readonly Token[],
  after: readonly Token[],
  budget: WorkBudget
): readonly (readonly [number, number])[] | undefined {
  const ids = new Map<string, number>()
  for (const { text } of before) {
    if (!ids.has(text)) {
      ids.set(text, ids.size)
    }
  }
  const newTexts = new Set(after.map(({ text }) => text))
  // The places of the tokens whose text the other side has too.
  const oldPlaces = placesOf(before, (text) => newTexts.has(text))
  const newPlaces = placesOf(after, (text) => ids.has(text))
  const a = Int32Array.from(oldPlaces, (place) => ids.get(before[place].text)!)
  const b = Int32Array.from(newPlaces, (place) => ids.get(after[place].text)!)
  return keptNumbers(a, b, budget)?.map(([x, y]) => [
    oldPlaces[x],
    newPlaces[y],
  ])
}

/**
 * Lists the places of some tokens.
 *
 * @param tokens - the tokens.
 * @param isWanted - whether one with this text is listed.
 * @returns the places.
 */
function placesOf(
  tokens: readonly Token[],
  isWanted: (text: string) => boolean
): readonly number[] {
  return tokens.flatMap(({ text }, place) => (isWanted(text) ? [place] : []))
}

/**
 * Finds where a path of {@link keptNumbers} begins on its diagonal, before it
 * follows the tokens that are equal: one step on from the better of the two
 * neighbours that the row before it has.
 *
 * @param last - the row before; `undefined` for the first one.
 * @param index - the place of the path in its own row.
 * @returns how far along the older side it begins.
 */
function startOf(last: Int32Array | undefined, index: number): number {
  if (last === undefined) {
    return 0
  }
  if (index === 0) {
    return last[0]
  }
  return index === last.length
    ? last[index - 1] + 1
    : Math.max(last[index], last[index - 1] + 1)
}

/**
 * Myers' search. After `changes` changes, a path is on one of
 * `changes + 1` diagonals; the row of that number holds how far along the
 * older side the furthest path on each diagonal has come. The rows lead back
 * from the end to the kept pairs.
 *
 * @param a - the older side, a number for each token.
 * @param b - the newer side.
 * @param budget - what the search may cost.
 * @returns the kept pairs in order; `undefined` when the budget is too small.
 */
function keptNumbers(
  a: Int32Array,
  b: Int32Array,
  budget: WorkBudget
): (readonly [number, number])[] | undefined {
  const rows: Int32Array[] = []
  for (let changes = 0; ; changes += 1) {
    const row = new Int32Array(changes + 1)
    const last = rows.at(-1)
    rows.push(row)
    for (let index = 0; index <= changes; index += 1) {
      const diagonal = 2 * index - changes
      const from = startOf(last, index)
      const end = Math.min(a.length, b.length + diagonal)
      let x = from
      while (x < end && a[x] === b[x - diagonal]) {
        x += 1
      }
      row[index] = x
      if (x >= a.length && x - diagonal >= b.length) {
        return pairsOf(rows, index)
      }
      if (!budget.spend(x - from + 1)) {
        return undefined
      }
    }
  }
}

/**
 * Follows the rows of {@link keptNumbers} back to the beginning.
 *
 * @param rows - the rows.
 * @param last - where in the last row the search ended.
 * @returns the kept pairs in order.
 */
function pairsOf(
  rows: readonly Int32Array[],
  last: number
): (readonly [number, number])[] {
  const pairs: (readonly [number, number])[] = []
  let index = last
  for (let changes = rows.length - 1; changes >= 0; changes -= 1) {
    const diagonal = 2 * index - changes
    const from = startOf(rows[changes - 1], index)
    for (let x = rows[changes][index] - 1; x >= from; x -= 1) {
      pairs.push([x, x - diagonal])
    }
    // From the neighbour on the right a token came; from the left one went.
    if (from !== rows[changes - 1]?.[index]) {
      index -= 1
    }
  }
  return pairs.reverse()
}

/**
 * Joins neighbours of one kind, and puts what was removed at a place before
 * what was added there.
 *
 * @param parts - the parts in order; empty ones are dropped.
 * @returns the same two texts in as few parts as they need.
 */
function joined(parts: Iterable<DiffPart>): readonly DiffPart[] {
  const result: DiffPart[] = []
  let removed = ""
  let added = ""
  let same = ""
  const endChange = () => {
    if (removed !== "") {
      result.push({ op: "removed", text: removed })
    }
    if (added !== "") {
      result.push({ op: "added", text: added })
    }
    removed = ""
    added = ""
  }
  const endSame = () => {
    if (same !== "") {
      result.push({ op: "same", text: same })
    }
    same = ""
  }
  for (const { op, text } of parts) {
    if (text === "") {
      continue
    }
    if (op === "same") {
      endChange()
      same += text
    } else {
      endSame()
      if (op === "removed") {
        removed += text
      } else {
        added += text
      }
    }
  }
  endChange()
  endSame()
  return result
}

/**
 * Measures the end that two runs of white space share.
 *
 * @param one - white space.
 * @param other - white space.
 * @returns how many characters it has.
 */
function sharedEnd(one: string, other: string): number {
  const most = Math.min(one.length, other.length)
  let shared = 0
  while (shared < most && one.at(-1 - shared) === other.at(-1 - shared)) {
    shared += 1
  }
  return shared
}

/**
 * Measures the white space that two texts both end with.
 *
 * @param one - a text.
 * @param other - another.
 * @returns how many characters it has; none for two texts of which one has
 *   several lines. Those stay whole lines, or the first of the new ones would
 *   stand on the line of the last old one.
 */
function sharedSpace(one: string, other: string): number {
  const spaceAfter = (text: string) => text.slice(text.trimEnd().length)
  const shared = sharedEnd(spaceAfter(one), spaceAfter(other))
  const isOneLine = [one, other].every(
    (text) => !text.slice(0, text.length - shared).includes("\n")
  )
  return isOneLine ? shared : 0
}

/**
 * Takes the white space that both sides of a change end with out of the
 * change: a word that was replaced did not change the space after it.
 *
 * @param parts - joined parts.
 * @returns the parts, joined again.
 */
function withoutSharedSpace(parts: readonly DiffPart[]): readonly DiffPart[] {
  const result: DiffPart[] = []
  for (const [place, { op, text }] of parts.entries()) {
    if (op !== "added" || parts[place - 1]?.op !== "removed") {
      result.push({ op, text })
      continue
    }
    const { text: removed } = result.pop()!
    const shared = sharedSpace(removed, text)
    result.push(
      { op: "removed", text: removed.slice(0, removed.length - shared) },
      { op, text: text.slice(0, text.length - shared) },
      { op: "same", text: text.slice(text.length - shared) }
    )
  }
  return joined(result)
}

/**
 * Compares two lists of tokens.
 *
 * @param before - the older text's.
 * @param after - the newer text's.
 * @param budget - what it may cost.
 * @returns the parts; `undefined` when the budget is too small.
 */
function diffTokens(
  before: readonly Token[],
  after: readonly Token[],
  budget: WorkBudget
): readonly DiffPart[] | undefined {
  const kept = keptTokens(before, after, budget)
  if (kept === undefined) {
    return undefined
  }
  const parts: DiffPart[] = []
  const pushAll = (
    op: DiffOp,
    tokens: readonly Token[],
    from: number,
    to: number
  ) => {
    for (const token of tokens.slice(from, to)) {
      parts.push({ op, text: token.text + token.after })
    }
  }
  let x = 0
  let y = 0
  for (const [keptX, keptY] of kept) {
    pushAll("removed", before, x, keptX)
    pushAll("added", after, y, keptY)
    const { text, after: was } = before[keptX]
    const { after: is } = after[keptY]
    // A line that ends in both texts still ends when the space before its end
    // went, and with it the lines after it.
    const shared = sharedEnd(was, is)
    parts.push(
      { op: "same", text },
      { op: "removed", text: was.slice(0, was.length - shared) },
      { op: "added", text: is.slice(0, is.length - shared) },
      { op: "same", text: was.slice(was.length - shared) }
    )
    x = keptX + 1
    y = keptY + 1
  }
  pushAll("removed", before, x, before.length)
  pushAll("added", after, y, after.length)
  return joined(parts)
}

/**
 * Cuts a text into lines.
 *
 * @param text - the text.
 * @returns the lines, each with its end; none for the empty text.
 */
function linesOf(text: string): readonly Token[] {
  const lines = text.split("\n")
  // What stands after the last line's end is a line only if it is something.
  const rest = lines.pop()!
  const ended = lines.map((line) => ({ text: line, after: "\n" }))
  return rest === "" ? ended : [...ended, { text: rest, after: "" }]
}

/**
 * Cuts a text into words and signs.
 *
 * @param text - the text.
 * @returns the words, runs of letters and digits, and every other sign by
 *   itself, each with the white space after it; white space at the start of
 *   the text stands after an empty word.
 */
function wordsOf(text: string): readonly Token[] {
  return Array.from(
    text.matchAll(/([\p{L}\p{M}\p{N}]+|[^\s\p{L}\p{M}\p{N}]|^)(\s*)/gu),
    ([, word, after]) => ({ text: word, after })
  )
}

/**
 * Compares two texts line by line.
 *
 * @param before - the older text.
 * @param after - the newer text.
 * @param steps - what it may cost, by default {@link DIFF_STEPS}.
 * @returns the parts, of whole lines each; `level` is `lines`, or `none` when
 *   the comparison would cost more.
 */
export function diffLines(
  before: string,
  after: string,
  steps: number = DIFF_STEPS
): TextDiff {
  const parts = diffTokens(
    linesOf(before),
    linesOf(after),
    new WorkBudget(steps)
  )
  return parts === undefined
    ? { level: "none", parts: [] }
    : { level: "lines", parts }
}

/**
 * Chooses which lines are compared with which, word by word.
 *
 * @param removed - the lines that went at one place.
 * @param added - the lines that came there.
 * @returns the pairs of texts. Where as many lines came as went, each stands
 *   with the one in its place: a change that touched every paragraph then
 *   costs a little for each, and is read paragraph by paragraph. Otherwise
 *   all of them are one pair, so that a paragraph can be cut in two or
 *   joined.
 */
function pairedLines(
  removed: string,
  added: string
): readonly (readonly [string, string])[] {
  const old = linesOf(removed)
  const current = linesOf(added)
  const whole = ({ text, after }: Token) => text + after
  return old.length === current.length
    ? old.map((line, place) => [whole(line), whole(current[place])])
    : [[removed, added]]
}

/**
 * Compares two texts line by line, and the lines that changed word by word.
 *
 * @param before - the older text.
 * @param after - the newer text.
 * @param steps - what the lines may cost, and what the words of all changed
 *   lines may cost together, by default {@link DIFF_STEPS}.
 * @returns the comparison.
 */
export function diffWords(
  before: string,
  after: string,
  steps: number = DIFF_STEPS
): TextDiff {
  const lines = diffLines(before, after, steps)
  if (lines.level === "none") {
    return lines
  }
  const budget = new WorkBudget(steps)
  let level: TextDiff["level"] = "words"
  const parts: DiffPart[] = []
  for (const [place, part] of lines.parts.entries()) {
    const next = lines.parts[place + 1]
    if (part.op === "removed" && next?.op === "added") {
      for (const [was, is] of pairedLines(part.text, next.text)) {
        const words = budget.spend(STEPS_PER_LETTER * (was.length + is.length))
          ? diffTokens(wordsOf(was), wordsOf(is), budget)
          : undefined
        if (words === undefined) {
          level = "lines"
          parts.push({ op: "removed", text: was }, { op: "added", text: is })
        } else {
          // Not spread into one call, which takes only so many arguments.
          for (const word of withoutSharedSpace(words)) {
            parts.push(word)
          }
        }
      }
    } else if (
      part.op !== "added" ||
      lines.parts[place - 1]?.op !== "removed"
    ) {
      // The lines that came where others went were compared with those.
      parts.push(part)
    }
  }
  return { level, parts: joined(parts) }
}
