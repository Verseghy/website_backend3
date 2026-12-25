//! The grid of a legacy table: which spans collide or reach past the table,
//! and how many cells each row lacks (data-migration.md §7.1, N5b (3);
//! editor.md §4.3 row 5).
//!
//! The admin's editor stores only rectangular tables. On a load it narrows
//! the spans that cannot stay and pads the short rows, so a table that the
//! import stored in another shape would change on its first save, and N9
//! would fail. This module makes the same table from the spans alone;
//! `tables.rs` reads them from the body and writes the result back. The
//! editor's rules, and so these, are those of `site-table.ts`
//! (admin/src/rich-text/extensions/):
//!
//! 1. Every cell stands in the first free column of its row, as in HTML's
//!    table model.
//! 2. **A colspan that runs into a rowspan from above ends before it**
//!    (`collidingSpans`), so no two cells claim one place.
//! 3. **In a table with a short row, a span loses the columns in which no
//!    cell starts** (`unanchoredSpans`). HTML calls such a column a table
//!    model error and a browser gives it no width of its own, while the
//!    padding would fill it in every short row: one `colspan="1000"` would
//!    turn each of them into a thousand empty cells. A table without a short
//!    row keeps its spans, however wide.
//! 4. A rowspan ends with the last row.
//! 5. Every row that is still shorter than the widest one gets the cells it
//!    lacks.
//!
//! **Where the new cells stand** is the caller's: always after the row's own
//! cells, where the site leaves the gap today. prosemirror-tables, which
//! pads for the editor, puts them in front of the row in two cases (only the
//! first row is short, or the last short row follows the first one), which
//! would move the text of the row into other columns. Both results are
//! rectangular, so the editor keeps either
//! (data-migration.md §7.4, reading (a); research: DECISIONS R89 (D407)).
//!
//! **Cost.** The rules see a rowspan as one range of columns, however wide,
//! so the work grows with the cells, plus one step for each row that a cell
//! reaches from above. [`lay_out`] reports those steps, and `tables.rs`
//! bounds them. After rule 3 a padded table is at most as wide as it has
//! cells, which is the editor's own bound (`fixTablesFully` has the proof).
//! Like everything under `src/domain/`, the module is pure (ADR 0008).

/// The spans of one cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spans {
    /// The columns the cell takes, at least 1.
    pub(super) columns: usize,
    /// The rows the cell takes, at least 1.
    pub(super) rows: usize,
}

/// A cell of an earlier row that reaches into the rows below it.
#[derive(Debug, Clone, Copy)]
struct Reaching {
    /// Its first column.
    start: usize,
    /// The column after its last one.
    end: usize,
    /// The first row that it does not reach.
    until: usize,
}

/// Lays out the cells of a table and repairs their spans in place (rules 1
/// to 4 of the module documentation), and returns how many cells each row
/// lacks (rule 5), in the order of the rows.
///
/// - `rows`: the cells of each row, in order, with the spans that a browser
///   reads.
/// - `step`: called with the number of steps that a row takes to pass the
///   cells that reach it from above; an error ends the layout at once.
///
/// # Errors
///
/// Whatever `step` returns.
pub(super) fn lay_out<E>(
    rows: &mut [Vec<Spans>],
    mut step: impl FnMut(usize) -> Result<(), E>,
) -> Result<Vec<usize>, E> {
    let height = rows.len();
    let mut starts: Vec<Vec<usize>> = Vec::with_capacity(height);
    // Sorted by column, and apart from each other: rule 2 leaves no overlap.
    let mut reaching: Vec<Reaching> = Vec::new();
    for (row, cells) in rows.iter_mut().enumerate() {
        step(reaching.len())?;
        reaching.retain(|cell| cell.until > row);
        let mut own = Vec::with_capacity(cells.len());
        let mut above = reaching.iter().peekable();
        let mut column = 0;
        for spans in cells.iter_mut() {
            while let Some(cell) = above.next_if(|cell| cell.start <= column) {
                column = cell.end;
            }
            let free = above.peek().map_or(usize::MAX, |cell| cell.start - column);
            spans.columns = spans.columns.min(free);
            spans.rows = spans.rows.min(height - row);
            own.push(Reaching {
                start: column,
                end: column + spans.columns,
                until: row + spans.rows,
            });
            column += spans.columns;
        }
        starts.push(own.iter().map(|cell| cell.start).collect());
        own.retain(|cell| cell.until > row + 1);
        if !own.is_empty() {
            reaching.append(&mut own);
            // Two sorted runs: the standard sort merges them in one go.
            reaching.sort_by_key(|cell| cell.start);
        }
    }
    let lacking = short_by(rows);
    if lacking.iter().all(|&cells| cells == 0) {
        return Ok(lacking);
    }
    drop_unanchored_columns(rows, &starts);
    Ok(short_by(rows))
}

/// How many columns each row is short of the widest one, with every cell
/// counted in each row that it reaches.
///
/// - `rows`: the cells of each row, without a collision and without a
///   rowspan past the last row.
fn short_by(rows: &[Vec<Spans>]) -> Vec<usize> {
    // What starts and what ends at each row, so that a cell counts in all its
    // rows at once.
    let mut starting = vec![0_usize; rows.len()];
    let mut ending = vec![0_usize; rows.len() + 1];
    for (row, cells) in rows.iter().enumerate() {
        for spans in cells {
            starting[row] += spans.columns;
            ending[row + spans.rows] += spans.columns;
        }
    }
    let mut width = 0;
    let widths: Vec<usize> = starting
        .iter()
        .zip(&ending)
        .map(|(start, end)| {
            width = width + start - end;
            width
        })
        .collect();
    let widest = widths.iter().copied().max().unwrap_or(0);
    widths.into_iter().map(|width| widest - width).collect()
}

/// Takes the columns in which no cell starts out of every span that crosses
/// them (rule 3 of the module documentation).
///
/// - `rows`: the cells of each row.
/// - `starts`: the column in which each of them starts, in the same order.
fn drop_unanchored_columns(rows: &mut [Vec<Spans>], starts: &[Vec<usize>]) {
    let mut anchored: Vec<usize> = starts.iter().flatten().copied().collect();
    anchored.sort_unstable();
    anchored.dedup();
    for (cells, starts) in rows.iter_mut().zip(starts) {
        for (spans, &start) in cells.iter_mut().zip(starts) {
            let after = anchored.partition_point(|&column| column <= start);
            let end = anchored.partition_point(|&column| column < start + spans.columns);
            spans.columns = 1 + end - after;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::convert::Infallible;

    /// A cell that spans `columns` and `rows`.
    fn cell(columns: usize, rows: usize) -> Spans {
        Spans { columns, rows }
    }

    /// The table `rows` of (columns, rows) pairs, laid out: its cells in the
    /// same form, and the cells that each row lacks.
    fn laid_out(rows: &[&[(usize, usize)]]) -> (Vec<Vec<(usize, usize)>>, Vec<usize>) {
        let mut rows: Vec<Vec<Spans>> = rows
            .iter()
            .map(|row| row.iter().map(|&(c, r)| cell(c, r)).collect())
            .collect();
        let lacking = unbounded(&mut rows);
        let rows = rows
            .iter()
            .map(|row| row.iter().map(|s| (s.columns, s.rows)).collect())
            .collect();
        (rows, lacking)
    }

    /// [`lay_out`] without a bound on its steps.
    fn unbounded(rows: &mut [Vec<Spans>]) -> Vec<usize> {
        let Ok(lacking) = lay_out(rows, |_| Ok::<(), Infallible>(()));
        lacking
    }

    /// The columns of each row that a cell claims, one entry for each claim,
    /// with the lacking cells in the first free columns: the table that is
    /// stored.
    fn claims(rows: &[Vec<Spans>], lacking: &[usize]) -> Vec<Vec<usize>> {
        let mut grid: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
        for (row, cells) in rows.iter().enumerate() {
            let added = std::iter::repeat_n(cell(1, 1), lacking[row]);
            for spans in cells.iter().copied().chain(added) {
                // One of the first columns is free, since each claim takes
                // one at most.
                let start = (0..=grid[row].len())
                    .find(|column| !grid[row].contains(column))
                    .expect("a free column");
                for claimed in &mut grid[row..row + spans.rows] {
                    claimed.extend(start..start + spans.columns);
                }
            }
        }
        grid
    }

    #[test]
    fn a_rectangular_table_keeps_its_spans() {
        for rows in [
            &[&[(1, 1), (1, 1)][..], &[(1, 1), (1, 1)]][..],
            &[&[(2, 1)]],
            &[&[(1000, 1)]],
            &[&[(1, 2), (1, 1)], &[(1, 1)]],
            // A row that rowspans cover needs no cell.
            &[&[(1, 2), (1, 2)], &[]],
        ] {
            let (after, lacking) = laid_out(rows);
            assert_eq!(after, rows.iter().map(|r| r.to_vec()).collect::<Vec<_>>());
            assert!(lacking.iter().all(|&cells| cells == 0), "{rows:?}");
        }
    }

    #[test]
    fn a_short_row_lacks_the_cells_of_the_widest_one() {
        assert_eq!(
            laid_out(&[&[(1, 1), (1, 1), (1, 1)], &[(1, 1)], &[]]).1,
            [0, 2, 3]
        );
        // The gap may lie in front of a rowspan.
        assert_eq!(laid_out(&[&[(1, 1), (1, 1), (1, 2)], &[(1, 1)]]).1, [0, 1]);
    }

    #[test]
    fn a_colspan_ends_before_a_rowspan_from_above() {
        let (rows, lacking) = laid_out(&[&[(1, 1), (1, 2), (1, 1)], &[(3, 1)]]);
        assert_eq!(rows[1], [(1, 1)]);
        assert_eq!(lacking, [0, 1]);
        let (rows, lacking) = laid_out(&[&[(1, 1), (1, 2)], &[(2, 1)]]);
        assert_eq!((rows[1].as_slice(), lacking), (&[(1, 1)][..], vec![0, 0]));
    }

    #[test]
    fn a_span_loses_the_columns_in_which_no_cell_starts_only_beside_a_short_row() {
        assert_eq!(
            laid_out(&[&[(1000, 1)], &[(1, 1)]]),
            (vec![vec![(1, 1)], vec![(1, 1)]], vec![0, 0])
        );
        assert_eq!(
            laid_out(&[&[(1000, 1)], &[(1, 1), (1, 1)]]),
            (vec![vec![(2, 1)], vec![(1, 1), (1, 1)]], vec![0, 0])
        );
        assert_eq!(
            laid_out(&[&[(3, 1)], &[(1, 1), (2, 1)]]).0,
            [vec![(3, 1)], vec![(1, 1), (2, 1)]]
        );
    }

    #[test]
    fn a_rowspan_ends_with_the_table() {
        assert_eq!(
            laid_out(&[&[(1, 65534), (1, 1)], &[(1, 1)]]).0,
            [vec![(1, 2), (1, 1)], vec![(1, 1)]]
        );
    }

    #[test]
    fn a_table_without_cells_lacks_none() {
        assert_eq!(laid_out(&[]).1, Vec::<usize>::new());
        assert_eq!(laid_out(&[&[], &[]]).1, [0, 0]);
    }

    #[test]
    fn each_row_that_a_cell_reaches_is_one_step_and_the_bound_ends_the_layout() {
        let table = || {
            let mut rows = vec![vec![cell(1000, 100); 5]];
            rows.resize(100, Vec::new());
            rows
        };
        let mut steps = 0;
        lay_out(&mut table(), |more| {
            steps += more;
            Ok::<(), Infallible>(())
        })
        .expect("no bound");
        assert_eq!(steps, 5 * 99, "a step for each cell and row, not column");
        let mut left = 50_usize;
        let stopped = lay_out(&mut table(), |more| {
            left = left.checked_sub(more).ok_or("too many")?;
            Ok(())
        });
        assert_eq!(stopped, Err("too many"));
    }

    proptest! {
        /// Whatever the spans, every place of the stored table is claimed
        /// once, so the editor finds nothing to fix; the spans only shrink; a
        /// table that is padded is at most as wide as it has cells; and one
        /// more layout changes nothing.
        #[test]
        fn the_stored_table_is_rectangular(
            table in prop::collection::vec(
                prop::collection::vec((1_usize..6, 1_usize..6), 0..5), 0..7,
            ),
        ) {
            let before: Vec<Vec<Spans>> = table
                .iter()
                .map(|row| row.iter().map(|&(c, r)| cell(c, r)).collect())
                .collect();
            let mut rows = before.clone();
            let lacking = unbounded(&mut rows);
            let mut grid = claims(&rows, &lacking);
            for row in &mut grid {
                row.sort_unstable();
            }
            let width = grid.first().map_or(0, Vec::len);
            for row in &grid {
                prop_assert_eq!(row, &(0..width).collect::<Vec<_>>());
            }
            for (old, new) in before.iter().flatten().zip(rows.iter().flatten()) {
                prop_assert!(new.columns >= 1 && new.columns <= old.columns);
                prop_assert!(new.rows >= 1 && new.rows <= old.rows);
            }
            if lacking.iter().any(|&cells| cells > 0) {
                prop_assert!(width <= before.iter().map(Vec::len).sum::<usize>());
            }
            let mut padded = rows.clone();
            for (row, &cells) in padded.iter_mut().zip(&lacking) {
                row.extend(std::iter::repeat_n(cell(1, 1), cells));
            }
            let settled = padded.clone();
            prop_assert!(unbounded(&mut padded).iter().all(|&cells| cells == 0));
            prop_assert_eq!(padded, settled);
        }
    }
}
