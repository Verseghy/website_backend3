/**
 * The checks of one stored body (editor.md §13.4, data-migration.md §7.1 N9).
 *
 * `J` loads a body into the site's editor and saves it. For a body `x` as the
 * database holds it:
 *
 * | Check | What must hold |
 * |---|---|
 * | `bytes` | `J(x)` is `x`, byte for byte. The one exception is the empty body, for which the editor stores {@link EMPTY_BODY_SAVED} |
 * | `stable` | `J(J(x))` is `J(x)`, although the editor held another body before |
 * | `style_facts` | `x` and `J(x)` have the same style facts, each as often ({@link styleFacts}) |
 * | `inventory` | the editor's loss guard names nothing that `x` holds and `J(x)` does not, but for {@link EXPECTED_LOSSES} |
 *
 * `bytes` is the strict one: a body that passes it cannot fail `style_facts`
 * or `inventory`. **A body that fails it must be looked at in the record,
 * whatever else it passes.** The two others only point at a cause:
 * `style_facts` at a style that is written less or more often or with another
 * value, `inventory` at a kind of element, attribute or style of which the
 * loss guard finds fewer. Neither sees a lost text or paragraph, another link
 * address, picture or alternative text, or a lost mark while another of its
 * kind is left. So `bytes` alone may be a harmless other spelling, and it may
 * be any of these.
 *
 * `stable` is of its own: for a body that passes `bytes` it loads the same
 * text a second time, over itself instead of over the body before it, so a
 * load that depends on what the editor showed fails it.
 *
 * No rule of content-v1 or of the editor stands here. The style reader is the
 * schema's own (`style-decls.ts`), the inventory is the loss guard's
 * (`loss-guard.ts`), and both read `policy.json`.
 */
import { factLabel, legacyLoss } from "@/rich-text/loss-guard"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { readStoredDeclarations } from "@/rich-text/style-decls"

/** The checks that compare what the editor makes of a body, in report order. */
export const BODY_CHECKS = [
  "bytes",
  "stable",
  "style_facts",
  "inventory",
] as const

/** One of {@link BODY_CHECKS}. */
export type BodyCheck = (typeof BODY_CHECKS)[number]

/**
 * What the editor stores for the empty body: a document is never empty, so
 * it has one empty paragraph. The empty body itself stays as it is until its
 * editor saves a change (data-migration.md §7.1, N9, "The round trip has one
 * exception").
 */
export const EMPTY_BODY_SAVED = "<p></p>"

/**
 * What a load may lose of a stored body, by the loss guard's names
 * (`factLabel`: `<iframe>`, `img[title]`, `td[style] padding`). The list is
 * the committed expectation of editor.md §13.4, and it is empty: the importer
 * and the server store only what the editor keeps. An entry would let every
 * save of such a body lose that fact, so it needs its reason beside it.
 */
export const EXPECTED_LOSSES: readonly string[] = []

/** How often each style fact occurs, by the fact. */
export type StyleFacts = ReadonlyMap<string, number>

/**
 * The style facts of a body: one for each declaration that content-v1 stores,
 * `<tag> <property>: <value>`, with the value in the one stored spelling. So
 * two spellings of one colour are one fact. A declaration that content-v1
 * does not store is no fact here; the inventory names it.
 *
 * @param html - the body.
 * @param document - a DOM document; the body is parsed in an inert one made
 *   from it, where nothing loads or runs.
 * @returns how often each fact occurs.
 */
export function styleFacts(html: string, document: Document): StyleFacts {
  const container = document.implementation
    .createHTMLDocument("")
    .createElement("div")
  container.innerHTML = html
  const facts = new Map<string, number>()
  for (const element of container.querySelectorAll("[style]")) {
    const tag = element.localName
    const style = element.getAttribute("style")
    for (const [property, value] of readStoredDeclarations(
      CONTENT_V1_POLICY,
      tag,
      style
    )) {
      const fact = `${tag} ${property}: ${value}`
      facts.set(fact, (facts.get(fact) ?? 0) + 1)
    }
  }
  return facts
}

/**
 * Whether two bodies have the same style facts, each as often.
 *
 * @param a - the facts of one.
 * @param b - the facts of the other.
 */
function sameFacts(a: StyleFacts, b: StyleFacts): boolean {
  return (
    a.size === b.size && [...a].every(([fact, count]) => b.get(fact) === count)
  )
}

/**
 * The checks that a body fails.
 *
 * @param body - the stored body.
 * @param J - loads a body into the editor and saves it
 *   (`src/rich-text/headless-editor.ts`).
 * @param document - a DOM document for the parses.
 * @param expectedLosses - what a load may lose; {@link EXPECTED_LOSSES} but
 *   in a test.
 * @returns their names, in the order of {@link BODY_CHECKS}; empty for a body
 *   that passes.
 * @throws whatever the editor or the DOM throws. Its text may quote the body,
 *   so a caller never shows it.
 */
export function failedChecks(
  body: string,
  J: (html: string) => string,
  document: Document,
  expectedLosses: readonly string[] = EXPECTED_LOSSES
): BodyCheck[] {
  const once = J(body)
  const twice = J(once)
  const failed: Record<BodyCheck, boolean> = {
    bytes: once !== (body === "" ? EMPTY_BODY_SAVED : body),
    stable: twice !== once,
    style_facts: !sameFacts(
      styleFacts(body, document),
      styleFacts(once, document)
    ),
    inventory: legacyLoss(body, once, document).some(
      (fact) => !expectedLosses.includes(factLabel(fact))
    ),
  }
  return BODY_CHECKS.filter((check) => failed[check])
}
