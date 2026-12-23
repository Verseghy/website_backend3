/**
 * What the server changed in a rich-text body when it stored this page's
 * save: the counts of the drift canary (`normalized.rules`, ADR 0013 §5,
 * editor.md §7.7), on their way from the save's answer to the notice that
 * tells the editor (`src/resources/BodyChangesNotice.tsx`).
 *
 * Why it exists: the notice belongs to the save that caused it, and only the
 * save's own answer carries the counts. The record that ra-core gets has none
 * of them, for its cache and the form would keep them, and a page's callbacks
 * are the wrong place too: a button's own `onSuccess` is not called once the
 * editor has left the page, which a save of a long body gives time for. So
 * the update handler (`./content-handlers.ts`) reports the changes once, when
 * the answer arrives, and the signed-in layout listens for as long as it is
 * shown. A report that nobody listens to is dropped: after a sign-out, the
 * next account is told nothing of it. A refused save, a reading of the record
 * and the save of another tab or person report nothing.
 */
import { isCount, isRecord } from "./list-handlers"
import type { VersionedRow } from "./write-handlers"

/** How often one rule of the server changed a body. */
export interface BodyChange {
  /**
   * The rule, a `RemovalRuleName` of the server that built this admin; a
   * newer server may send one that this admin does not know yet.
   */
  readonly rule: string
  /** How many times, at least once. */
  readonly count: number
}

/** The changes that the server made in the body of one save. */
export interface BodyChanges {
  /** The ra-core resource name of the record, such as `posts`. */
  readonly resource: string
  /** The record as the save answered it, which the notice names. */
  readonly record: VersionedRow
  /**
   * The changes, in the server's order; empty when the stored body is another
   * one than was sent and no rule counted why.
   */
  readonly changes: readonly BodyChange[]
}

/**
 * Reads the counts of a drift canary.
 *
 * @param normalized - the `normalized` of a save's answer.
 * @returns the changes; an entry that is no rule with a positive count is
 *   left out, and so is everything of a `normalized` without a list: the
 *   save is stored whether or not its canary can be read.
 */
export function parseBodyChanges(normalized: unknown): readonly BodyChange[] {
  const rules: unknown = isRecord(normalized) ? normalized.rules : undefined
  return !Array.isArray(rules)
    ? []
    : rules.flatMap((entry: unknown) => {
        if (!isRecord(entry)) {
          return []
        }
        const { rule, count } = entry
        return typeof rule === "string" && isCount(count) && count > 0
          ? [{ rule, count }]
          : []
      })
}

/** Takes the changes of one save. */
export type BodyChangesListener = (changes: BodyChanges) => void

/** Who is told: the layout's notice, while it is shown. */
const listeners = new Set<BodyChangesListener>()

/**
 * Tells a listener of every save whose body the server changes from now on.
 *
 * @param listener - called once for each such save.
 * @returns a function that ends it.
 */
export function onBodyChanges(listener: BodyChangesListener): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/**
 * Tells the listeners what the server changed in the body of a stored save.
 *
 * @param changes - see {@link BodyChanges}. Only a save whose answer says that
 *   the body was changed is reported, whether or not a rule counted it.
 */
export function reportBodyChanges(changes: BodyChanges): void {
  for (const listener of listeners) {
    listener(changes)
  }
}
