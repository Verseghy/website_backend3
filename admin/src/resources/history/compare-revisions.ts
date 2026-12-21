/**
 * The pure parts of the history panel's comparison (ADR 0011 §8): which two
 * revisions are compared, and the rows of the before/after table.
 */
import isEqual from "lodash/isEqual"

import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"

/** The numbers of two revisions to compare; `before` is the lower one. */
export interface RevisionPair {
  /** The older revision. */
  readonly before: number
  /** The newer revision. */
  readonly after: number
}

/** What is compared of a revision's field. */
export type ComparedField = Pick<
  RevisionFieldResponse,
  "name" | "value" | "refusal"
>

/** One row of the before/after table. */
export interface FieldChange {
  /** The field's name. */
  readonly name: string
  /** Its value in the older revision; `undefined` when it had no such field. */
  readonly before: unknown
  /** Its value in the newer revision; `undefined` when it has no such field. */
  readonly after: unknown
  /**
   * Why the server refused the older revision's stored body of the field,
   * which it sent as `""`; `undefined` when it did not.
   */
  readonly beforeRefusal: ContentRefusal | undefined
  /** The same for the newer revision. */
  readonly afterRefusal: ContentRefusal | undefined
  /** Whether the two values, or their refusals, differ. */
  readonly changed: boolean
}

/**
 * The pair that the panel compares until the editor picks another: the
 * newest revision with the one before it.
 *
 * @param numbers - the loaded revision numbers, newest first.
 * @returns the pair, or `undefined` when there are fewer than two.
 */
export function latestPair(
  numbers: readonly number[]
): RevisionPair | undefined {
  const [after, before] = numbers
  return after === undefined || before === undefined
    ? undefined
    : { before, after }
}

/**
 * Compares the fields of two revisions.
 *
 * @param before - the older revision's fields, in the form's order.
 * @param after - the newer revision's fields, in the form's order.
 * @returns one row per field: the newer revision's in its order, then those
 *   that only the older one has. A list counts as changed when its order
 *   does, and a body that the server refused as changed from an empty one
 *   or one refused for another reason, although both are sent as `""`
 *   (research: DECISIONS R70 (D327)).
 */
export function compareFields(
  before: readonly ComparedField[],
  after: readonly ComparedField[]
): FieldChange[] {
  const old = new Map(before.map((field) => [field.name, field]))
  const current = new Map(after.map((field) => [field.name, field]))
  return [...new Set([...current.keys(), ...old.keys()])].map((name) => {
    const was = old.get(name)
    const is = current.get(name)
    return {
      name,
      before: was?.value,
      after: is?.value,
      beforeRefusal: was?.refusal,
      afterRefusal: is?.refusal,
      changed: !isEqual(was?.value, is?.value) || was?.refusal !== is?.refusal,
    }
  })
}

/** The words of {@link fieldText}. */
export interface ValueWords {
  /** For `true`. */
  readonly yes: string
  /** For `false`. */
  readonly no: string
}

/**
 * Writes a field's value as plain text, for a React text node.
 *
 * @param value - any JSON value, or `undefined` for a missing field.
 * @param words - the Hungarian words for a boolean.
 * @returns the text: a string as it is, a list's items separated by commas,
 *   an object as JSON, and `""` for nothing (`null`, a missing field, an
 *   empty list).
 */
export function fieldText(value: unknown, words: ValueWords): string {
  if (value === null || value === undefined) {
    return ""
  }
  if (typeof value === "string") {
    return value
  }
  if (typeof value === "boolean") {
    return value ? words.yes : words.no
  }
  if (Array.isArray(value)) {
    return value.map((item) => fieldText(item, words)).join(", ")
  }
  return JSON.stringify(value)
}
