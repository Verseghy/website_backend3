/**
 * The pure rules of the dashboard's bars (`./BarTable.tsx`).
 */

/** One bar: what it is about, and the number that it stands for. */
export interface BarRow {
  /** What tells the row apart in its table, such as a record's id or a month. */
  readonly key: string | number
  /** The row's name, as the reader sees it. */
  readonly name: string
  /** The number, 0 or more: the bar's length, and by itself what stands
   * beside it. */
  readonly value: number
  /** What stands beside the bar in place of the number, such as a size. */
  readonly text?: string
  /** What the table's third column says of the row, if it has one. */
  readonly detail?: string
  /** The address that the row's name opens, such as the record's edit page. */
  readonly to?: string
}

/**
 * The length of each row's bar, so that the longest is the whole width and
 * every other is in proportion to it, from zero: a bar that began elsewhere
 * would exaggerate the differences.
 *
 * @param rows - the rows of one table.
 * @returns the lengths in percent of the whole width, from 0 to 100, in the
 *   rows' order; all 0 when every number is 0.
 */
export function barLengths(rows: readonly BarRow[]): number[] {
  const most = Math.max(0, ...rows.map(({ value }) => value))
  return rows.map(({ value }) => (most === 0 ? 0 : (value / most) * 100))
}
