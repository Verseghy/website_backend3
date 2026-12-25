/**
 * Which row of a list input is which, from one render to the next: the keys
 * that `ListRows.tsx` gives React. That module says why they are needed.
 */

/** A row of the list as it was rendered. */
export interface KeptRow {
  /** The id that react-hook-form gave the row. */
  readonly id: string
  /** The React key that the row was rendered with, and keeps. */
  readonly key: string
}

/**
 * Gives the rows of a list their keys.
 *
 * @param before - the rows as they were rendered last, none at first.
 * @param ids - the ids that react-hook-form gives the rows now, no two the
 *   same.
 * @returns the rows in the order of `ids`, no two with the same key. While at
 *   least one id is known, a row with a known id keeps its key, wherever it is
 *   now, and one with another id is new: its id is its key. With no known id
 *   the list was set as a whole: each row takes the key of the one that was at
 *   its place, and one behind the last of those is new. `before` itself when
 *   nothing changed.
 */
export function keepRows(
  before: readonly KeptRow[],
  ids: readonly string[]
): readonly KeptRow[] {
  if (
    before.length === ids.length &&
    before.every(({ id }, index) => id === ids[index])
  ) {
    return before
  }
  const keys = new Map(before.map(({ id, key }) => [id, key]))
  const isSetAsWhole = !ids.some((id) => keys.has(id))
  return ids.map((id, index) => ({
    id,
    key: (isSetAsWhole ? before[index]?.key : keys.get(id)) ?? id,
  }))
}
