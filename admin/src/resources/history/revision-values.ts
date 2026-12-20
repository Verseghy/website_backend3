/**
 * The pure part of „Visszaállítás erre a változatra” (ADR 0011 §4, "Revert",
 * as ADR 0063 amends it): what a revision puts into the edit form, and which
 * of the fields that the form keeps it would have changed.
 */
import isEqual from "lodash/isEqual"

import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"

/** What a revision puts into the edit form. */
export interface RevisionValues {
  /**
   * The value of each field that the server sent, without the fields that the
   * form keeps. A rich-text field comes as the server's sanitised display
   * copy (`docs/design/editor.md` §12.4), as any other value.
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
 * @param kept - the names of the fields that the form keeps as they are
 *   (`keepOnRevert` of `ResourceForm`, ADR 0063): they get no value, and so
 *   lose no id either. Names that the revision does not have change nothing.
 * @returns the values and the fields that lost an id.
 */
export function revisionValues(
  fields: readonly RevisionFieldResponse[],
  kept: readonly string[] = []
): RevisionValues {
  const loaded = fields.filter(({ name }) => !kept.includes(name))
  return {
    values: new Map(
      loaded.map(({ name, value, purged_ids }) => {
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
    droppedFrom: loaded
      .filter(({ purged_ids }) => purged_ids.length > 0)
      .map(({ name }) => name),
  }
}

/**
 * The kept fields whose value in the revision is not the one in the form.
 * The notice names them: an editor who restores a version may expect them
 * back as well, and they are changed only on purpose (ADR 0063).
 *
 * @param fields - the revision's fields.
 * @param kept - the names of the fields that the form keeps as they are.
 * @param current - the form's values now, of the kept fields at least: the
 *   stored record's, or what the editor has set.
 * @returns their names, in the order of `kept`, the form's; none when the
 *   form keeps no field, the revision has none of them, or every kept one
 *   agrees.
 */
export function keptChanges(
  fields: readonly RevisionFieldResponse[],
  kept: readonly string[],
  current: Readonly<Record<string, unknown>>
): readonly string[] {
  return kept.filter((name) => {
    const field = fields.find((candidate) => candidate.name === name)
    return field !== undefined && !isEqual(field.value, current[name])
  })
}
