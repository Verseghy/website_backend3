/**
 * A horizontal bar chart of the dashboard that is a table (ADR 0019 §6): one
 * row for each month, author, record or folder, with its number and a bar as
 * long as the number. A table may have a third column with something else about
 * each row, which no bar shows, and a row's name may be a link.
 *
 * Why no chart library: the admin has none, and a drawing would need a table
 * beside it anyway, since a screen reader cannot read a drawing. Here the
 * table is the chart. The bars are decoration, hidden from a screen reader,
 * and the number stands beside each, so nothing needs a pointer or an eye for
 * colours. All bars of a table have one colour, because they measure the same
 * thing.
 */
import { LinkBase } from "ra-core"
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
  /** Whether everybody sees the headers, for a table whose title does not say
   * what each number is; without it only a screen reader has them. */
  readonly showHeaders?: boolean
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
  showHeaders = false,
  rows,
  empty,
  note,
}: BarTableProps) {
  const titleId = useId()
  const lengths = barLengths(rows)
  const twoColumns = detailHeader === undefined
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <h3 id={titleId} className="font-medium">
        {title}
      </h3>
      {rows.length === 0 ? (
        <p className="text-muted-foreground">{empty}</p>
      ) : (
        <table aria-labelledby={titleId} className="w-full table-fixed">
          {/* The widths stand here, not on the cells: a fixed table takes them
              from its first row, which is the header's also when only a screen
              reader has it. */}
          <colgroup>
            <col className={twoColumns ? "w-1/2" : "w-[45%]"} />
            <col />
            {twoColumns ? null : <col className="w-16 sm:w-28" />}
          </colgroup>
          <thead className={showHeaders ? "text-muted-foreground" : "sr-only"}>
            <tr className="align-bottom">
              <th scope="col" className="pr-3 pb-1 text-left font-normal">
                {rowHeader}
              </th>
              <th scope="col" className="pb-1 text-right font-normal">
                {valueHeader}
              </th>
              {twoColumns ? null : (
                <th scope="col" className="pb-1 pl-3 text-right font-normal">
                  {detailHeader}
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {rows.map(({ key, name, value, text, detail, to }, index) => (
              <tr key={key}>
                <th
                  scope="row"
                  className="py-1 pr-3 text-left font-normal wrap-anywhere"
                >
                  {to === undefined ? (
                    name
                  ) : (
                    <LinkBase
                      to={to}
                      className="underline underline-offset-4 hover:no-underline"
                    >
                      {name}
                    </LinkBase>
                  )}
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
                {twoColumns ? null : (
                  <td className="py-1 pl-3 text-right text-muted-foreground tabular-nums">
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
