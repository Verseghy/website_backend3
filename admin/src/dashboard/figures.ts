/**
 * The pure rules of the dashboard's bars (`./BarTable.tsx`).
 */

/** One bar: what it counts, and how many posts that is. */
export interface BarRow {
  /** What tells the row apart in its table: a record's id, or a month. */
  readonly key: string | number
  /** The row's name, as the reader sees it. */
  readonly name: string
  /** How many posts it has. */
  readonly posts: number
}

/**
 * The length of each row's bar, so that the longest is the whole width and
 * every other is in proportion to it, from zero: a bar that began elsewhere
 * would exaggerate the differences.
 *
 * @param rows - the rows of one table.
 * @returns the lengths in percent of the whole width, from 0 to 100, in the
 *   rows' order; all 0 when no row has a post.
 */
export function barLengths(rows: readonly BarRow[]): number[] {
  const most = Math.max(0, ...rows.map(({ posts }) => posts))
  return rows.map(({ posts }) => (most === 0 ? 0 : (posts / most) * 100))
}
