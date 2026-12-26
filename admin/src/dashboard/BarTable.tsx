/**
 * A horizontal bar chart of the dashboard that is a table (ADR 0019 §6): one
 * row for each month, author, label or folder, with its number and a bar as
 * long as the number. A table may have a third column with something else about
 * each row, which no bar shows.
 *
 * Why no chart library: the admin has none, and a drawing would need a table
 * beside it anyway, since a screen reader cannot read a drawing. Here the
 * table is the chart. The bars are decoration, hidden from a screen reader,
 * and the number stands beside each, so nothing needs a pointer or an eye for
 * colours. All bars of a table have one colour, because they measure the same
 * thing.
 */
import { useId } from "react"

import { barLengths, type BarRow } from "./figures"

/** Props of {@link BarTable}. */
export interface BarTableProps {
  /** The table's title. */
  readonly title: string
  /** What the rows are, the header of the first column, for a screen reader. */
  readonly rowHeader: string
  /** What is measured, the header of the second column, for a screen reader. */
  readonly valueHeader: string
  /** The header of the third column, the rows' `detail`, for a screen reader;
   * without it the table has two columns. */
  readonly detailHeader?: string
  /** The rows, in the order to show them. */
  readonly rows: readonly BarRow[]
  /** What stands in place of the table without a row. */
  readonly empty: string
  /** A line under the table, such as how many more rows there are. */
  readonly note?: string
}

/**
 * The table of bars under its title.
 *
 * @param props - see {@link BarTableProps}.
 * @returns the title with the table, or with `empty` when it has no row.
 */
export function BarTable({
  title,
  rowHeader,
  valueHeader,
  detailHeader,
  rows,
  empty,
  note,
}: BarTableProps) {
  const titleId = useId()
  const lengths = barLengths(rows)
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <h3 id={titleId} className="font-medium">
        {title}
      </h3>
      {rows.length === 0 ? (
        <p className="text-muted-foreground">{empty}</p>
      ) : (
        <table aria-labelledby={titleId} className="w-full table-fixed">
          <thead className="sr-only">
            <tr>
              <th scope="col">{rowHeader}</th>
              <th scope="col">{valueHeader}</th>
              {detailHeader === undefined ? null : (
                <th scope="col">{detailHeader}</th>
              )}
            </tr>
          </thead>
          <tbody>
            {rows.map(({ key, name, value, text, detail }, index) => (
              <tr key={key}>
                <th
                  scope="row"
                  className="w-[45%] py-1 pr-3 text-left font-normal wrap-anywhere"
                >
                  {name}
                </th>
                <td className="py-1">
                  <div className="flex items-center gap-2">
                    <div aria-hidden className="h-3 flex-1">
                      <div
                        data-testid="bar"
                        // The forced colours of Windows drop every other
                        // background, and with it the bar.
                        className="h-full rounded-r-[4px] bg-chart-2 forced-colors:bg-[CanvasText]"
                        style={{ width: `${String(lengths[index])}%` }}
                      />
                    </div>
                    <span className="min-w-6 text-right tabular-nums">
                      {text ?? value}
                    </span>
                  </div>
                </td>
                {detailHeader === undefined ? null : (
                  <td className="w-22 py-1 pl-3 text-right text-muted-foreground tabular-nums">
                    {detail}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {note === undefined ? null : (
        <p className="text-muted-foreground">{note}</p>
      )}
    </div>
  )
}
