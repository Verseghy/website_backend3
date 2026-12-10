//! V4, the column digests (docs/design/data-migration.md §10), the pure
//! part: what the import expected a table to hold, column by column, against
//! what it reads back from the table once the rows are written.
//!
//! Why: V1 to V3 count the rows and their ids, so a step that wrote every
//! row with the wrong value in one column would pass them. V4 compares the
//! values. For each column it hashes `(id, value)` in id order: a column
//! copied verbatim from the legacy row is expected to hold the source's
//! values ([`ColumnSource::Source`]), and a column that a pure transform
//! computes is expected to hold the transform's output
//! ([`ColumnSource::Transform`]). The table writer
//! (`tasks::import_mysql::writer`) reads the written rows back and calls
//! [`verify_digests`], which fails the run at once, like V1 to V3, naming the
//! table, the columns that differ and the first rows that differ there.
//!
//! **Generated values are left out** ([`ExpectedCell::Generated`]): the new
//! preview tokens of the drafts that had none are random, so they are
//! excluded from the digests and from the comparison (§11.2). A digest
//! therefore depends only on the source and the resolution file, and two
//! runs over the same dump give the same digests (V12).
//!
//! **What a cell is hashed as**: the row's id, then a tag of the value's
//! kind and the value in a form of fixed length or with its length in
//! front ([`DigestValue`]), so that no two different rows or values can
//! give the same bytes. An instant is hashed as UTC to the microsecond,
//! which is what PostgreSQL's `timestamptz` keeps, and a JSON value as
//! `serde_json` writes it compactly.
//!
//! No message and no report shows a value: only table and column names,
//! ids, counts and SHA-256 digests (§11.3). A digest of a column of secrets,
//! such as the legacy preview tokens, gives none of them away.

use std::{collections::BTreeMap, fmt};

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::{resolutions::FileDigest, tables::CheckOutcome};

/// How many differing ids a failed column names; the rest are counted.
const SHOWN_IDS: usize = 10;

/// One value of a cell, as V4 hashes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DigestValue {
    /// SQL NULL.
    Null,
    /// A text, byte for byte.
    Text(String),
    /// An integer, such as an id of another row.
    Integer(i64),
    /// A flag.
    Flag(bool),
    /// An instant.
    Instant(DateTime<Utc>),
    /// A JSON value, such as a post's gallery.
    Json(Value),
}

impl DigestValue {
    /// `Text`, or `Null` for `None`.
    ///
    /// - `text`: the text, `None` for NULL.
    #[must_use]
    pub fn optional_text(text: Option<&str>) -> Self {
        text.map_or(Self::Null, |text| Self::Text(text.to_owned()))
    }

    /// `Integer`, or `Null` for `None`.
    ///
    /// - `value`: the integer, `None` for NULL.
    #[must_use]
    pub fn optional_integer(value: Option<i64>) -> Self {
        value.map_or(Self::Null, Self::Integer)
    }

    /// `Instant`, or `Null` for `None`.
    ///
    /// - `value`: the instant, `None` for NULL.
    #[must_use]
    pub fn optional_instant(value: Option<DateTime<Utc>>) -> Self {
        value.map_or(Self::Null, Self::Instant)
    }

    /// Feeds the value, with its kind and its length, to `hasher`.
    fn hash_into(&self, hasher: &mut Sha256) {
        let with_length = |hasher: &mut Sha256, tag: u8, bytes: &[u8]| {
            hasher.update([tag]);
            hasher.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_be_bytes());
            hasher.update(bytes);
        };
        match self {
            Self::Null => hasher.update([0]),
            Self::Text(text) => with_length(hasher, 1, text.as_bytes()),
            Self::Integer(value) => {
                hasher.update([2]);
                hasher.update(value.to_be_bytes());
            }
            Self::Flag(flag) => hasher.update([3, u8::from(*flag)]),
            Self::Instant(instant) => with_length(
                hasher,
                4,
                instant
                    .to_rfc3339_opts(SecondsFormat::Micros, true)
                    .as_bytes(),
            ),
            // A `Value` always serialises: its maps have string keys.
            Self::Json(value) => with_length(hasher, 5, value.to_string().as_bytes()),
        }
    }
}

/// Where the expected values of a column come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnSource {
    /// The column is copied verbatim: the legacy row's values.
    Source,
    /// The column is computed by a pure transform: its output.
    Transform,
}

impl ColumnSource {
    /// The source's name in the report: `source` or `transform`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Transform => "transform",
        }
    }
}

/// A column that V4 compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DigestColumn {
    /// The target column's name.
    pub name: &'static str,
    /// Where its expected values come from.
    pub source: ColumnSource,
}

/// What the import expects one cell to hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpectedCell {
    /// This value.
    Value(DigestValue),
    /// A value that the import generated, such as a new preview token: left
    /// out of the digest and the comparison (data-migration.md §11.2).
    Generated,
}

/// A mistake of the step that builds the expected rows: a defect of the
/// import's code, not of the data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DigestRowError {
    /// A row has another number of cells than the table has columns.
    #[error("the V4 row of id {id} has {cells} cells, but {columns} columns are compared")]
    CellCount {
        /// The row's id.
        id: i64,
        /// How many cells it has.
        cells: usize,
        /// How many columns are compared.
        columns: usize,
    },
    /// Two rows have the same id.
    #[error("the V4 rows hold id {id} twice")]
    Repeated {
        /// The id.
        id: i64,
    },
}

/// The cells that the import expects a table to hold, by id, in the order of
/// the compared columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedRows {
    columns: &'static [DigestColumn],
    rows: BTreeMap<i64, Vec<ExpectedCell>>,
}

impl ExpectedRows {
    /// No rows yet, for `columns`.
    ///
    /// - `columns`: the compared columns, in the order every row lists its
    ///   cells.
    #[must_use]
    pub const fn new(columns: &'static [DigestColumn]) -> Self {
        Self {
            columns,
            rows: BTreeMap::new(),
        }
    }

    /// The compared columns.
    #[must_use]
    pub const fn columns(&self) -> &'static [DigestColumn] {
        self.columns
    }

    /// Adds the cells of row `id`.
    ///
    /// - `id`: the row's id.
    /// - `cells`: one cell per compared column, in their order.
    ///
    /// # Errors
    ///
    /// [`DigestRowError`] for another number of cells, or an id that is
    /// there already.
    pub fn insert(&mut self, id: i64, cells: Vec<ExpectedCell>) -> Result<(), DigestRowError> {
        if cells.len() != self.columns.len() {
            return Err(DigestRowError::CellCount {
                id,
                cells: cells.len(),
                columns: self.columns.len(),
            });
        }
        if self.rows.contains_key(&id) {
            return Err(DigestRowError::Repeated { id });
        }
        self.rows.insert(id, cells);
        Ok(())
    }

    /// Keeps only the rows whose id `keep` accepts: the writer drops those
    /// that a dry run left out, because a rule of the target refused them.
    ///
    /// - `keep`: whether row `id` was written.
    pub fn retain(&mut self, mut keep: impl FnMut(i64) -> bool) {
        self.rows.retain(|id, _| keep(*id));
    }

    /// How many rows there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there is no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The values read back from a table, by id, in the order of the compared
/// columns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundRows(BTreeMap<i64, Vec<DigestValue>>);

impl FoundRows {
    /// No rows yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Adds the values read back for row `id`.
    ///
    /// - `id`: the row's id.
    /// - `values`: one value per compared column, in their order.
    pub fn insert(&mut self, id: i64, values: Vec<DigestValue>) {
        self.0.insert(id, values);
    }
}

impl FromIterator<(i64, Vec<DigestValue>)> for FoundRows {
    /// The rows of `rows`; a later row with an id replaces an earlier one.
    fn from_iter<I: IntoIterator<Item = (i64, Vec<DigestValue>)>>(rows: I) -> Self {
        Self(rows.into_iter().collect())
    }
}

/// V4's outcome for one column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDigest {
    /// The column.
    pub column: &'static str,
    /// Where its expected values come from.
    pub source: ColumnSource,
    /// How many rows the expected digest covers.
    pub rows: usize,
    /// How many cells were left out as generated.
    pub generated: usize,
    /// The digest of the expected values.
    pub expected: FileDigest,
    /// The digest of the values read back, over the same rows and without
    /// the same generated cells.
    pub found: FileDigest,
    /// The first [`SHOWN_IDS`] ids whose values differ, or that only one
    /// side has; empty when the two digests are equal.
    pub differing: Vec<i64>,
    /// How many ids differ in all.
    pub differing_rows: usize,
}

impl ColumnDigest {
    /// Whether the column passed.
    #[must_use]
    pub fn outcome(&self) -> CheckOutcome {
        if self.expected == self.found && self.differing_rows == 0 {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }
}

/// V4's outcome for one table, column by column.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableDigests {
    /// Every compared column, in the order the step listed them; empty until
    /// the check has run.
    pub columns: Vec<ColumnDigest>,
}

impl TableDigests {
    /// How the check ended: not run while no column is compared, failed when
    /// one column differs, passed otherwise.
    #[must_use]
    pub fn outcome(&self) -> CheckOutcome {
        if self.columns.is_empty() {
            CheckOutcome::NotRun
        } else if self
            .columns
            .iter()
            .all(|column| column.outcome() == CheckOutcome::Passed)
        {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }
}

/// V4 failed for a table: the message names the table, every differing
/// column and its first differing ids, never a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing to import: V4 failed for `{table}`: {} (data-migration.md §10)", .lines.join("; "))]
pub struct DigestFailure {
    /// The table.
    pub table: &'static str,
    /// What the check found, which the report keeps.
    pub digests: TableDigests,
    /// One sentence per differing column.
    pub lines: Vec<String>,
}

/// Runs V4 on one table: compares the digest of every column of `expected`
/// with the digest of the same column of `found`.
///
/// - `table`: the target table, for the message.
/// - `expected`: what the import expected the written rows to hold.
/// - `found`: what was read back from the table, every row of it.
///
/// A row that only one side has differs in every column, and so does a row
/// whose values `found` lacks a column of: V2 has failed on it before, unless
/// the step's own lists disagree.
///
/// # Errors
///
/// [`DigestFailure`], with every column's outcome, when a column differs.
pub fn verify_digests(
    table: &'static str,
    expected: &ExpectedRows,
    found: &FoundRows,
) -> Result<TableDigests, DigestFailure> {
    let columns: Vec<ColumnDigest> = expected
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| column_digest(*column, index, expected, found))
        .collect();
    let digests = TableDigests { columns };
    let lines: Vec<String> = digests
        .columns
        .iter()
        .filter(|column| column.outcome() == CheckOutcome::Failed)
        .map(|column| {
            let more = column.differing_rows.saturating_sub(column.differing.len());
            let ids: Vec<String> = column.differing.iter().map(ToString::to_string).collect();
            format!(
                "column `{}` holds other values than the import computed from the {} (ids {}{})",
                column.column,
                column.source.as_str(),
                if ids.is_empty() {
                    "none".to_owned()
                } else {
                    ids.join(", ")
                },
                if more == 0 {
                    String::new()
                } else {
                    format!(" and {more} more")
                }
            )
        })
        .collect();
    if lines.is_empty() {
        Ok(digests)
    } else {
        Err(DigestFailure {
            table,
            digests,
            lines,
        })
    }
}

/// The digests of the column at `index` on both sides.
fn column_digest(
    column: DigestColumn,
    index: usize,
    expected: &ExpectedRows,
    found: &FoundRows,
) -> ColumnDigest {
    let mut expected_hasher = Sha256::new();
    let mut found_hasher = Sha256::new();
    let (mut rows, mut generated, mut differing) = (0, 0, Vec::new());
    for (id, cells) in &expected.rows {
        let found_value = found.0.get(id).and_then(|values| values.get(index));
        match &cells[index] {
            ExpectedCell::Generated => generated += 1,
            ExpectedCell::Value(value) => {
                rows += 1;
                hash_cell(&mut expected_hasher, *id, value);
                if let Some(found_value) = found_value {
                    hash_cell(&mut found_hasher, *id, found_value);
                }
                if found_value != Some(value) {
                    differing.push(*id);
                }
            }
        }
    }
    // The rows that only the table has; the generated cells of the expected
    // rows stay out on both sides.
    for (id, values) in &found.0 {
        if !expected.rows.contains_key(id) {
            if let Some(value) = values.get(index) {
                hash_cell(&mut found_hasher, *id, value);
            }
            differing.push(*id);
        }
    }
    differing.sort_unstable();
    let differing_rows = differing.len();
    differing.truncate(SHOWN_IDS);
    ColumnDigest {
        column: column.name,
        source: column.source,
        rows,
        generated,
        expected: FileDigest(expected_hasher.finalize().into()),
        found: FileDigest(found_hasher.finalize().into()),
        differing,
        differing_rows,
    }
}

/// Feeds the cell `value` of row `id` to `hasher`.
fn hash_cell(hasher: &mut Sha256, id: i64, value: &DigestValue) {
    hasher.update(id.to_be_bytes());
    value.hash_into(hasher);
}

impl fmt::Display for ColumnDigest {
    /// `title (source, 12 rows): passed`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}, {} rows): {}",
            self.column,
            self.source.as_str(),
            self.rows,
            self.outcome().as_str()
        )
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    const COLUMNS: &[DigestColumn] = &[
        DigestColumn {
            name: "title",
            source: ColumnSource::Source,
        },
        DigestColumn {
            name: "images",
            source: ColumnSource::Transform,
        },
    ];

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    fn value(id: i64) -> Vec<DigestValue> {
        vec![
            DigestValue::Text(format!("cím {id}")),
            DigestValue::Json(json!([format!("{id:032x}.jpg")])),
        ]
    }

    fn expected(ids: &[i64]) -> ExpectedRows {
        let mut rows = ExpectedRows::new(COLUMNS);
        for id in ids {
            let cells = value(*id).into_iter().map(ExpectedCell::Value).collect();
            rows.insert(*id, cells).expect("a row");
        }
        rows
    }

    fn found(ids: &[i64]) -> FoundRows {
        ids.iter().map(|id| (*id, value(*id))).collect()
    }

    #[test]
    fn equal_columns_pass_with_digests_that_do_not_depend_on_the_order_of_reading() {
        let digests = verify_digests("posts", &expected(&[3, 1, 2]), &found(&[2, 3, 1]))
            .expect("equal values");
        assert_eq!(digests.outcome(), CheckOutcome::Passed);
        assert_eq!(digests.columns.len(), 2);
        for column in &digests.columns {
            assert_eq!(column.expected, column.found);
            assert_eq!((column.rows, column.generated), (3, 0));
            assert_eq!(column.differing, Vec::<i64>::new());
        }
        assert_eq!(
            digests.columns[0].to_string(),
            "title (source, 3 rows): passed"
        );
        assert_eq!(
            digests.columns[1].to_string(),
            "images (transform, 3 rows): passed"
        );
        // Another value set gives other digests.
        let other = verify_digests("posts", &expected(&[1, 2]), &found(&[1, 2])).expect("equal");
        assert_ne!(other.columns[0].expected, digests.columns[0].expected);
    }

    #[test]
    fn a_differing_column_names_its_first_ids_and_never_a_value() {
        let mut read = found(&(1..=14).collect::<Vec<_>>());
        for id in [2, 5] {
            read.insert(
                id,
                vec![DigestValue::Text("titok".to_owned()), value(id)[1].clone()],
            );
        }
        // Row 15 only the table has; row 14 only the import expected.
        read.insert(15, value(15));
        read.0.remove(&14);
        let failure = verify_digests("posts", &expected(&(1..=14).collect::<Vec<_>>()), &read)
            .expect_err("a differing column");
        assert_eq!(
            failure.to_string(),
            "refusing to import: V4 failed for `posts`: column `title` holds other values than \
             the import computed from the source (ids 2, 5, 14, 15); column `images` holds other \
             values than the import computed from the transform (ids 14, 15) \
             (data-migration.md §10)"
        );
        assert!(!failure.to_string().contains("titok"));
        assert_eq!(failure.digests.outcome(), CheckOutcome::Failed);
        assert_eq!(failure.digests.columns[0].differing_rows, 4);
    }

    #[test]
    fn a_long_list_of_differing_ids_is_cut_and_counted() {
        let ids: Vec<i64> = (1..=25).collect();
        let empty: FoundRows = std::iter::empty().collect();
        let failure = verify_digests("posts", &expected(&ids), &empty).expect_err("no rows");
        assert!(
            failure.lines[0].ends_with("(ids 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 and 15 more)"),
            "{}",
            failure.lines[0]
        );
        assert_eq!(failure.digests.columns[0].differing.len(), SHOWN_IDS);
    }

    #[test]
    fn generated_cells_are_left_out_on_both_sides() {
        let mut rows = ExpectedRows::new(COLUMNS);
        rows.insert(
            1,
            vec![
                ExpectedCell::Generated,
                ExpectedCell::Value(value(1)[1].clone()),
            ],
        )
        .expect("a row");
        rows.insert(2, value(2).into_iter().map(ExpectedCell::Value).collect())
            .expect("a row");
        // Whatever the table holds in the generated cell.
        let mut read = found(&[1, 2]);
        read.insert(
            1,
            vec![
                DigestValue::Text("új token".to_owned()),
                value(1)[1].clone(),
            ],
        );
        let digests = verify_digests("posts", &rows, &read).expect("passes");
        assert_eq!(
            (digests.columns[0].rows, digests.columns[0].generated),
            (1, 1)
        );
        // The digest is that of row 2 alone.
        let alone = verify_digests("posts", &expected(&[2]), &found(&[2])).expect("passes");
        assert_eq!(digests.columns[0].expected, alone.columns[0].expected);
    }

    #[test]
    fn a_step_that_builds_its_rows_wrongly_is_told_so() {
        let mut rows = ExpectedRows::new(COLUMNS);
        assert_eq!(
            rows.insert(1, vec![ExpectedCell::Generated]),
            Err(DigestRowError::CellCount {
                id: 1,
                cells: 1,
                columns: 2
            })
        );
        rows.insert(1, vec![ExpectedCell::Generated; 2])
            .expect("a row");
        assert_eq!(
            rows.insert(1, vec![ExpectedCell::Generated; 2]),
            Err(DigestRowError::Repeated { id: 1 })
        );
        assert_eq!(
            DigestRowError::Repeated { id: 1 }.to_string(),
            "the V4 rows hold id 1 twice"
        );
        assert_eq!(rows.len(), 1);
        rows.retain(|id| id != 1);
        assert!(rows.is_empty());
        assert_eq!(rows.columns(), COLUMNS);
        assert_eq!(TableDigests::default().outcome(), CheckOutcome::NotRun);
    }

    #[test]
    fn values_of_different_kinds_or_lengths_never_hash_alike() {
        let hash = |values: &[DigestValue]| {
            let mut hasher = Sha256::new();
            for value in values {
                value.hash_into(&mut hasher);
            }
            hasher.finalize()
        };
        let pairs: [(&[DigestValue], &[DigestValue]); 6] = [
            (&[DigestValue::Null], &[DigestValue::Text(String::new())]),
            (&[DigestValue::Integer(1)], &[DigestValue::Flag(true)]),
            (
                &[
                    DigestValue::Text("ab".to_owned()),
                    DigestValue::Text("c".to_owned()),
                ],
                &[
                    DigestValue::Text("a".to_owned()),
                    DigestValue::Text("bc".to_owned()),
                ],
            ),
            (
                &[DigestValue::Text("[]".to_owned())],
                &[DigestValue::Json(json!([]))],
            ),
            (
                &[DigestValue::Instant(instant("2026-10-23T17:01:02Z"))],
                &[DigestValue::Instant(instant("2026-10-23T17:01:02.000001Z"))],
            ),
            (&[DigestValue::Flag(false)], &[DigestValue::Flag(true)]),
        ];
        for (left, right) in pairs {
            assert_ne!(hash(left), hash(right), "{left:?} and {right:?}");
        }
        assert_eq!(
            DigestValue::optional_text(None),
            DigestValue::optional_integer(None)
        );
        assert_eq!(
            DigestValue::optional_instant(Some(instant("2026-10-23T17:01:02Z"))),
            DigestValue::Instant(instant("2026-10-23T17:01:02Z"))
        );
        assert_eq!(
            DigestValue::optional_text(Some("a")),
            DigestValue::Text("a".to_owned())
        );
        assert_eq!(
            DigestValue::optional_integer(Some(4)),
            DigestValue::Integer(4)
        );
        assert_eq!(DigestValue::optional_instant(None), DigestValue::Null);
        assert_eq!(
            (
                ColumnSource::Source.as_str(),
                ColumnSource::Transform.as_str()
            ),
            ("source", "transform")
        );
    }

    proptest! {
        /// A column passes exactly when the table holds the expected value in
        /// every row, and the expected digest depends only on the expected
        /// rows.
        #[test]
        fn a_column_passes_exactly_when_every_value_is_the_expected_one(
            ids in proptest::collection::btree_set(1i64..60, 0..12),
            changed in proptest::option::of(1i64..60),
        ) {
            let ids: Vec<i64> = ids.into_iter().collect();
            let mut read = found(&ids);
            if let Some(id) = changed {
                read.insert(id, vec![DigestValue::Text("más".to_owned()), value(id)[1].clone()]);
            }
            let result = verify_digests("posts", &expected(&ids), &read);
            let (digests, should_fail) = match result {
                Ok(digests) => (digests, false),
                Err(failure) => (failure.digests, true),
            };
            prop_assert_eq!(should_fail, changed.is_some());
            prop_assert_eq!(
                digests.columns[0].outcome() == CheckOutcome::Failed,
                changed.is_some()
            );
            let alone = verify_digests("posts", &expected(&ids), &found(&ids)).expect("equal");
            prop_assert_eq!(digests.columns[0].expected, alone.columns[0].expected);
            prop_assert_eq!(
                digests.columns[1].outcome() == CheckOutcome::Failed,
                changed.is_some_and(|id| !ids.contains(&id))
            );
        }
    }
}
