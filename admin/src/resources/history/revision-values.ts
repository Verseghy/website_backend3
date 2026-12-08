/**
 * The pure part of „Visszaállítás erre a változatra” (ADR 0011 §4, "Revert"):
 * what a revision puts into the edit form.
 */
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"

/** What a revision puts into the edit form. */
export interface RevisionValues {
  /**
   * The value of each field that the server sent. Rich text is not sent: such
   * an input keeps what it holds.
   */
  readonly values: ReadonlyMap<string, unknown>
  /** The fields that lost an item which no longer exists. */
  readonly droppedFrom: readonly string[]
}

/**
 * Reads the form values of a revision. An id whose row was permanently
 * deleted since is dropped, because the server could not store it: it goes
 * from a list, whose order stays, and a field with only that id is emptied.
 *
 * @param fields - the revision's fields.
 * @returns the values and the fields that lost an id.
 */
export function revisionValues(
  fields: readonly RevisionFieldResponse[]
): RevisionValues {
  return {
    values: new Map(
      fields.map(({ name, value, purged_ids }) => {
        if (purged_ids.length === 0) {
          return [name, value]
        }
        const purged = new Set<unknown>(purged_ids)
        return [
          name,
          Array.isArray(value) ? value.filter((id) => !purged.has(id)) : null,
        ]
      })
    ),
    droppedFrom: fields
      .filter(({ purged_ids }) => purged_ids.length > 0)
      .map(({ name }) => name),
  }
}
