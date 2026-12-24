/**
 * Which of the server's changes in a saved body the notice of the save names
 * (`BodyChangesNotice.tsx`; the drift canary, ADR 0013 §5, editor.md §7.7).
 *
 * The server counts by its own nineteen rules, and one body can fire many of
 * them. A person needs to know first what is gone from the text, then what may
 * look or work another way, and last what only said the default. So every rule
 * has a weight here and a phrase in `hu.ts` (`editor.changed.rules`), the
 * heavier changes are named first, and only the first few are named.
 *
 * Every change is told, the light ones too, as ADR 0013 §5 has it: the server
 * counts a new spelling of a value (`red` as `#ff0000`) under the same rule as
 * another value (`_self` as `_blank`, or the colour that wins once
 * `!important` is dropped), so the count alone never says that nothing a
 * reader sees was changed. A change that no rule counted is told without a
 * list.
 */
import type { RemovalRuleName } from "@/bindings/RemovalRuleName"
import type { BodyChange } from "@/data-provider/body-changes"

/** The most changes that the notice names. */
export const NAMED_CHANGES = 4

/**
 * What a rule's change means to a reader: `content` went (or may have), the
 * `look`, the working of a link or something that no reader sees changed, or
 * only a `default` went that the page has without it.
 */
type Weight = "content" | "look" | "default"

/** The heaviest first, as the notice names them. */
const HEAVIEST_FIRST: readonly Weight[] = ["content", "look", "default"]

/**
 * Each rule's weight. The compiler refuses a rule of the server without one,
 * as it refuses one without a phrase.
 */
const WEIGHTS = {
  element_removed: "content",
  image_src_rejected: "content",
  image_without_src_removed: "content",
  embed_src_rejected: "content",
  iframe_without_src_removed: "content",
  iframe_content_removed: "content",
  link_href_rejected: "content",
  nested_link_unwrapped: "content",
  comment_removed: "look",
  element_unwrapped: "look",
  attribute_not_allowed: "look",
  attribute_value_rejected: "look",
  style_rejected: "look",
  style_declaration_rejected: "look",
  style_outside_alphabet: "look",
  nested_sub_sup_unwrapped: "look",
  nested_font_size_removed: "look",
  value_canonicalised: "look",
  default_value_omitted: "default",
} as const satisfies Record<RemovalRuleName, Weight>

/**
 * The rules that fire together over one thing: an image or embed whose
 * address the server refuses is taken out because it has none then, and is
 * counted under both. The notice says it once, with the reason.
 */
const CONSEQUENCES: Readonly<
  Partial<Record<RemovalRuleName, RemovalRuleName>>
> = {
  image_without_src_removed: "image_src_rejected",
  iframe_without_src_removed: "embed_src_rejected",
}

/** One change that the notice names. */
export interface NamedChange {
  /** The rule, which `editor.changed.rules` has the phrase of. */
  readonly rule: RemovalRuleName
  /** How many times. */
  readonly count: number
}

/**
 * What the notice of a save says of the changes; without a `named` one and
 * `others`, the server changed the body and no rule counted how.
 */
export interface BodyChangesSummary {
  /** The changes that it names, the heaviest first. */
  readonly named: readonly NamedChange[]
  /**
   * How many more changes there were: those past {@link NAMED_CHANGES}, and
   * those of a rule that this admin does not know.
   */
  readonly others: number
}

/** Whether this admin has a weight and a phrase for a rule. */
function isKnownRule(rule: string): rule is RemovalRuleName {
  return Object.hasOwn(WEIGHTS, rule)
}

/**
 * Chooses what the notice of a save says.
 *
 * @param changes - the changes, as the server counted them.
 * @returns the summary. The changes of a rule that this admin does not know
 *   are among the others.
 */
export function summarizeBodyChanges(
  changes: readonly BodyChange[]
): BodyChangesSummary {
  const countOf = (rule: string) =>
    changes
      .filter((change) => change.rule === rule)
      .reduce((sum, { count }) => sum + count, 0)
  const known: NamedChange[] = []
  let unknown = 0
  for (const rule of new Set(changes.map((change) => change.rule))) {
    if (!isKnownRule(rule)) {
      unknown += countOf(rule)
      continue
    }
    const cause = CONSEQUENCES[rule]
    const count = countOf(rule) - (cause === undefined ? 0 : countOf(cause))
    if (count > 0) {
      known.push({ rule, count })
    }
  }
  const weight = ({ rule }: NamedChange) =>
    HEAVIEST_FIRST.indexOf(WEIGHTS[rule])
  known.sort((a, b) => weight(a) - weight(b))
  return {
    named: known.slice(0, NAMED_CHANGES),
    others: known
      .slice(NAMED_CHANGES)
      .reduce((sum, { count }) => sum + count, unknown),
  }
}
