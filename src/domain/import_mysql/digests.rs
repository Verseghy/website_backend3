//! V4, the digests (docs/design/data-migration.md §10), the pure part: what
//! the import expected every table to hold, against what it reads back from
//! the table once the rows are written; and the digests that the report
//! keeps of the rows, by which two runs are compared (§11.2, V12, cutover.md
//! §7 G3).
//!
//! Why: V1 to V3 count the rows and their ids, so a step that wrote every
//! row with the wrong value in one column would pass them. V4 compares the
//! values, column by column: a column copied verbatim from the legacy row is
//! expected to hold the source's values ([`ColumnSource::Source`]), and a
//! column that the import computes (a pure transform's output, or the
//! constant that data-migration.md §6 gives every row) is expected to hold
//! that value ([`ColumnSource::Transform`]). The table writer
//! (`tasks::import_mysql::writer`) reads the written rows back and calls
//! [`verify_digests`], which fails the run at once, like V1 to V3, naming the
//! table, the columns that differ and the first rows that differ there.
//!
//! **Every table and every column, and none can be forgotten.** A step says
//! once, in a [`DigestedTable`], which columns its table has, where each
//! one's expected values come from and whether the report may list the rows.
//! The writer takes no row without its expected cells ([`ExpectedRow`]) and
//! refuses a [`DigestedTable`] that does not name exactly the columns and the
//! key of the target table ([`DigestedTable::check_columns`]), so a step
//! that forgets V4 does not compile, and one that forgets a column, or a
//! migration that adds one, fails the first run, also over an empty source.
//!
//! **What a digest covers.** A cell is hashed as a tag of the value's kind
//! and the value in a form of fixed length or with its length in front
//! ([`DigestValue`]), so that no two different values give the same bytes. An
//! instant is hashed as UTC to the microsecond, which is what PostgreSQL's
//! `timestamptz` keeps, and a JSON value as `serde_json` writes it compactly.
//! A column's digest goes over the key and the cell of every row in key
//! order. A row's digest goes over the table's name and every column's name
//! and cell. Only the 32 bytes of a cell are kept, never the value, so the
//! check of a table of bodies holds no second copy of them.
//! [`DIGEST_FORMAT`] numbers this recipe.
//!
//! **Values of the run itself** ([`RunValue`]) are the only ones that two
//! runs over the same dump may store differently: a random public id, a new
//! preview token, a tag made with the deployment's key, and the run's
//! `snapshot_at`. [`RUN_COLUMNS`] is the closed list of them, which
//! data-migration.md §11.2 repeats, and a step can mark no other cell as one.
//! V4 compares them like every other cell with what the step made, but no
//! digest of the report covers them: a column's digest leaves them out and
//! counts them, and a row's digest holds the value's name in their place. So
//! the report's digests depend only on the source and the resolution file.
//!
//! **What the digests give away.** A digest of one short value can be turned
//! back by trying every name, address or date, so the report holds no digest
//! of a single value: a column's digest covers all rows of the table at
//! once, and a row's digest all columns of the row at once
//! ([`RowDetail::Listed`]). That is enough for the tables whose rows the live
//! site shows, or whose rows hold a long text or a random token
//! (data-migration.md §11.3 names the few rows that hold less). It is not
//! for the accounts ([`RowDetail::Sealed`]): a name and an address can be
//! tried, and a grant or a role has a handful of possible rows. Their tables
//! give the report neither a row's nor a column's digest, only V4's outcome,
//! and [`sealed_digest`] gives one digest over the three tables together,
//! which nobody can try values against without the password hashes that it
//! covers, each with its random salt.
//!
//! No message and no report shows a value: only table and column names,
//! ids, counts and SHA-256 digests (§11.3).

use std::{collections::BTreeMap, fmt};

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::{resolutions::FileDigest, tables::CheckOutcome};

/// How many differing rows a failed column names; the rest are counted.
const SHOWN_ROWS: usize = 10;

/// The version of the recipe by which cells, columns and rows are hashed
/// (the module documentation). The report records it, and two reports of
/// different versions cannot be compared. It goes up with every change of
/// the recipe; the test `the_recipe_is_pinned_by_its_version` fails on a
/// change without it.
pub const DIGEST_FORMAT: u32 = 1;

/// The tag of a value of the run in a row's digest. No [`DigestValue`] has
/// it.
const RUN_VALUE_TAG: u8 = 255;

/// The SHA-256 of one cell, a column or a row.
type Sha = [u8; 32];

/// Feeds `bytes` to `hasher` with their length in front.
fn hash_with_length(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_be_bytes());
    hasher.update(bytes);
}

/// One value of a cell, as V4 hashes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DigestValue {
    /// SQL NULL.
    Null,
    /// A text, byte for byte.
    Text(String),
    /// An integer of any width, such as an id.
    Integer(i64),
    /// A flag.
    Flag(bool),
    /// An instant.
    Instant(DateTime<Utc>),
    /// A JSON value, such as a post's gallery.
    Json(Value),
    /// Bytes, such as an encrypted secret.
    Bytes(Vec<u8>),
}

impl DigestValue {
    /// `Text` of `text`.
    ///
    /// - `text`: the text.
    #[must_use]
    pub fn text(text: &str) -> Self {
        Self::Text(text.to_owned())
    }

    /// `Text`, or `Null` for `None`.
    ///
    /// - `text`: the text, `None` for NULL.
    #[must_use]
    pub fn optional_text(text: Option<&str>) -> Self {
        text.map_or(Self::Null, Self::text)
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

    /// The SHA-256 of the value with its kind and its length.
    fn digest(&self) -> Sha {
        let mut hasher = Sha256::new();
        let with_length = |hasher: &mut Sha256, tag: u8, bytes: &[u8]| {
            hasher.update([tag]);
            hash_with_length(hasher, bytes);
        };
        match self {
            Self::Null => hasher.update([0]),
            Self::Text(text) => with_length(&mut hasher, 1, text.as_bytes()),
            Self::Integer(value) => {
                hasher.update([2]);
                hasher.update(value.to_be_bytes());
            }
            Self::Flag(flag) => hasher.update([3, u8::from(*flag)]),
            Self::Instant(instant) => with_length(
                &mut hasher,
                4,
                instant
                    .to_rfc3339_opts(SecondsFormat::Micros, true)
                    .as_bytes(),
            ),
            // A `Value` always serialises: its maps have string keys.
            Self::Json(value) => with_length(&mut hasher, 5, value.to_string().as_bytes()),
            Self::Bytes(bytes) => with_length(&mut hasher, 6, bytes),
        }
        hasher.finalize().into()
    }
}

/// Where the expected values of a column come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnSource {
    /// The column is copied verbatim: the legacy row's values.
    Source,
    /// The import computes the column: a pure transform's output, or the
    /// constant that data-migration.md §6 gives every row, such as the NULL
    /// of `deleted_at`.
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

impl DigestColumn {
    /// A column that V4 compares with the legacy row's value.
    ///
    /// - `name`: the target column.
    #[must_use]
    pub const fn source(name: &'static str) -> Self {
        Self {
            name,
            source: ColumnSource::Source,
        }
    }

    /// A column that V4 compares with the value that the import computes.
    ///
    /// - `name`: the target column.
    #[must_use]
    pub const fn transform(name: &'static str) -> Self {
        Self {
            name,
            source: ColumnSource::Transform,
        }
    }
}

/// What the report may show of a table's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowDetail {
    /// The digests of every column and of every row, each row by its key.
    /// Only for a table whose whole row nobody can gain from by trying
    /// values: the live site shows it, or it holds a long text or a random
    /// value (the module documentation).
    Listed,
    /// V4's outcome only, and on a failure the columns and the keys: no
    /// digest of a row or a column.
    Sealed,
}

/// How V4 compares one target table: every column of it, where each one's
/// expected values come from, and what the report may show. Each table step
/// has one per table, a constant beside its transforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DigestedTable {
    /// The target table.
    pub table: &'static str,
    /// The columns of its primary key.
    pub key: &'static [&'static str],
    /// Every column of the table, in the order in which each row lists its
    /// cells.
    pub columns: &'static [DigestColumn],
    /// What the report may show of the rows.
    pub detail: RowDetail,
}

/// A [`DigestedTable`] does not name what the target table has: a mistake of
/// the import's code, not of the data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the import step of `{table}` does not compare the table as it is (V4, data-migration.md \
     §10): {}. Name every column of the table once in the step's DigestedTable, with the cells \
     of each row in the same order",
    .problems.join("; ")
)]
pub struct ColumnsMismatch {
    /// The target table.
    pub table: &'static str,
    /// One part per difference.
    pub problems: Vec<String>,
}

impl DigestedTable {
    /// Checks that this names exactly what the target table has, so that V4
    /// leaves no column out and every row has its key.
    ///
    /// - `table`: the target table that the step writes.
    /// - `key`: the columns of its primary key, in any order.
    /// - `columns`: every column of it, in any order.
    ///
    /// # Errors
    ///
    /// [`ColumnsMismatch`], with the columns that are missing, unknown or
    /// named twice, and another table or key.
    pub fn check_columns(
        &self,
        table: &'static str,
        key: &[&str],
        columns: &[&str],
    ) -> Result<(), ColumnsMismatch> {
        let mut problems = Vec::new();
        if self.table != table {
            problems.push(format!("it describes `{}`", self.table));
        }
        let sorted = |names: &[&str]| {
            let mut names: Vec<String> = names.iter().map(ToString::to_string).collect();
            names.sort_unstable();
            names
        };
        if sorted(self.key) != sorted(key) {
            problems.push(format!("the key is {}", key.join(", ")));
        }
        let named: Vec<&str> = self.columns.iter().map(|column| column.name).collect();
        for column in columns {
            match named.iter().filter(|name| *name == column).count() {
                1 => {}
                0 => problems.push(format!("the column `{column}` is missing")),
                _ => problems.push(format!("the column `{column}` is named twice")),
            }
        }
        for name in named {
            if !columns.contains(&name) {
                problems.push(format!("the table has no column `{name}`"));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(ColumnsMismatch { table, problems })
        }
    }

    /// The key of a row with `cells`, or `None` when a key column is not
    /// among the columns.
    fn key_of(&self, cells: &[Cell]) -> Option<RowId> {
        self.key
            .iter()
            .map(|&column| {
                let index = self.columns.iter().position(|named| named.name == column)?;
                Some((column, cells.get(index)?.key_part()))
            })
            .collect::<Option<Vec<_>>>()
            .map(RowId)
    }
}

/// A value that belongs to the run and not to the dump: two runs over the
/// same dump may store it differently (data-migration.md §11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RunValue {
    /// An account's public id, a random UUID.
    AccountPid,
    /// The random preview token of a post that had none. A token that the
    /// legacy row holds is compared like every other value.
    NewPreviewToken,
    /// The integrity tag of a body, made with the deployment's own key (ADR
    /// 0013 §6), which staging and production do not share.
    ContentMac,
    /// When a revision or an activity entry of the import was written, by
    /// PostgreSQL's clock.
    HistoryTime,
    /// The run's `snapshot_at`, where the legacy row has no timestamp of its
    /// own (§5.2). It is an argument, so two runs over the same dump store
    /// the same one, but the cut-over's run and its rehearsal do not.
    SnapshotAt,
}

impl RunValue {
    /// Every kind of value of a run.
    pub const ALL: [Self; 5] = [
        Self::AccountPid,
        Self::NewPreviewToken,
        Self::ContentMac,
        Self::HistoryTime,
        Self::SnapshotAt,
    ];

    /// The kind's name in the report and in a row's digest, which never
    /// changes: another name gives every such row another digest.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AccountPid => "account_pid",
            Self::NewPreviewToken => "new_preview_token",
            Self::ContentMac => "content_mac",
            Self::HistoryTime => "history_time",
            Self::SnapshotAt => "snapshot_at",
        }
    }

    /// What the value is, for a person who reads a comparison of two runs.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::AccountPid => "the random public id of an account",
            Self::NewPreviewToken => "the new random preview token of a post that had none",
            Self::ContentMac => "the integrity tag, made with the deployment's own key",
            Self::HistoryTime => "when the import wrote the entry",
            Self::SnapshotAt => "the run's snapshot_at, for a timestamp that the legacy row lacks",
        }
    }

    /// The bytes that stand for the value in a row's digest.
    fn digest(self) -> Sha {
        let mut hasher = Sha256::new();
        hasher.update([RUN_VALUE_TAG]);
        hash_with_length(&mut hasher, self.as_str().as_bytes());
        hasher.finalize().into()
    }
}

/// A column that may hold a value of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunColumn {
    /// The target table.
    pub table: &'static str,
    /// The column.
    pub column: &'static str,
    /// What it may hold.
    pub value: RunValue,
}

/// Shorthand for the list below.
const fn run_column(table: &'static str, column: &'static str, value: RunValue) -> RunColumn {
    RunColumn {
        table,
        column,
        value,
    }
}

/// Every column of the target in which two runs over the same dump may
/// differ, with what makes them differ: the only accepted differences of V12.
/// data-migration.md §11.2 has the same list, which
/// `tests/domain/import_run_values.rs` compares with this one.
///
/// A step cannot mark a cell of another column as a value of the run
/// ([`ExpectedRows::insert`] refuses it), and
/// `tests/tasks/import_determinism.rs` imports one source into two fresh
/// databases and fails on any other column that differs. So a new generated
/// value needs a line here and in §11.2.
pub const RUN_COLUMNS: [RunColumn; 17] = [
    run_column("users", "pid", RunValue::AccountPid),
    run_column("posts", "preview_token", RunValue::NewPreviewToken),
    run_column("posts", "content_mac", RunValue::ContentMac),
    run_column("pages", "content_mac", RunValue::ContentMac),
    run_column("revisions", "created_at", RunValue::HistoryTime),
    run_column("activity_log", "occurred_at", RunValue::HistoryTime),
    // The entry of a table names the run's instant (§5.4).
    run_column("activity_log", "details", RunValue::SnapshotAt),
    run_column("users", "created_at", RunValue::SnapshotAt),
    run_column("users", "updated_at", RunValue::SnapshotAt),
    run_column("authors", "created_at", RunValue::SnapshotAt),
    run_column("authors", "updated_at", RunValue::SnapshotAt),
    run_column("labels", "created_at", RunValue::SnapshotAt),
    run_column("labels", "updated_at", RunValue::SnapshotAt),
    run_column("colleagues", "created_at", RunValue::SnapshotAt),
    run_column("colleagues", "updated_at", RunValue::SnapshotAt),
    run_column("menu_items", "created_at", RunValue::SnapshotAt),
    run_column("menu_items", "updated_at", RunValue::SnapshotAt),
];

/// What the import expects one cell to hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpectedCell {
    /// This value, which every run over the same dump stores.
    Value(DigestValue),
    /// This value, which belongs to the run: V4 compares it, and the digests
    /// of the report leave it out (data-migration.md §11.2, [`RUN_COLUMNS`]).
    Run(RunValue, DigestValue),
}

impl ExpectedCell {
    /// The run's `snapshot_at`, for a timestamp that the legacy row does not
    /// have (data-migration.md §5.2).
    ///
    /// - `snapshot_at`: the run's argument.
    #[must_use]
    pub const fn snapshot_at(snapshot_at: DateTime<Utc>) -> Self {
        Self::Run(RunValue::SnapshotAt, DigestValue::Instant(snapshot_at))
    }

    /// The four audit columns that every imported row leaves NULL
    /// (data-migration.md §5.4): `created_by`, `updated_by`, `deleted_at` and
    /// `deleted_by`, in this order.
    #[must_use]
    pub const fn unset_audit() -> [Self; 4] {
        [const { Self::Value(DigestValue::Null) }; 4]
    }
}

impl From<DigestValue> for ExpectedCell {
    fn from(value: DigestValue) -> Self {
        Self::Value(value)
    }
}

/// One cell, kept as its digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    digest: Sha,
    /// The value of an integer cell: the row's key is made of them.
    integer: Option<i64>,
    /// Whether the cell holds a value of the run.
    run: Option<RunValue>,
}

impl Cell {
    fn new(value: &DigestValue, run: Option<RunValue>) -> Self {
        Self {
            digest: value.digest(),
            integer: match value {
                DigestValue::Integer(value) => Some(*value),
                _ => None,
            },
            run,
        }
    }

    /// The cell as part of a row's key.
    fn key_part(&self) -> KeyPart {
        self.integer
            .map_or(KeyPart::Unnamed(self.digest), KeyPart::Id)
    }

    /// What stands for the cell in a row's digest.
    fn reported(&self) -> Sha {
        self.run.map_or(self.digest, RunValue::digest)
    }
}

/// The cells that the import expects one row to hold, kept as digests, in
/// the order of its [`DigestedTable::columns`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedRow(Vec<Cell>);

impl From<Vec<ExpectedCell>> for ExpectedRow {
    /// Hashes `cells`, one per column in their order, and drops their values.
    fn from(cells: Vec<ExpectedCell>) -> Self {
        Self(
            cells
                .into_iter()
                .map(|cell| match cell {
                    ExpectedCell::Value(value) => Cell::new(&value, None),
                    ExpectedCell::Run(run, value) => Cell::new(&value, Some(run)),
                })
                .collect(),
        )
    }
}

/// One column's part of a row's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum KeyPart {
    /// An id.
    Id(i64),
    /// The digest of a value that is no id: it tells two rows apart, and no
    /// message shows it.
    Unnamed(Sha),
}

/// The primary key of a target row, in the order of
/// [`DigestedTable::key`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowId(Vec<(&'static str, KeyPart)>);

impl RowId {
    /// The ids of the key in order, `None` for a part that is no id.
    pub fn ids(&self) -> impl Iterator<Item = Option<i64>> + '_ {
        self.0.iter().map(|(_, part)| match part {
            KeyPart::Id(id) => Some(*id),
            KeyPart::Unnamed(_) => None,
        })
    }
}

impl fmt::Display for RowId {
    /// `id 5`; `post_id 3, label_id 12`; without the parts that are no id,
    /// because a message names no value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut separator = "";
        for (column, part) in &self.0 {
            if let KeyPart::Id(id) = part {
                write!(f, "{separator}{column} {id}")?;
                separator = ", ";
            }
        }
        if separator.is_empty() {
            f.write_str("a row without an id")?;
        }
        Ok(())
    }
}

/// A mistake of the step or of the read-back: a defect of the import's code,
/// not of the data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DigestRowError {
    /// A row has another number of cells than the table has columns.
    #[error("a V4 row of `{table}` has {cells} cells, but {columns} columns are compared")]
    CellCount {
        /// The table.
        table: &'static str,
        /// How many cells the row has.
        cells: usize,
        /// How many columns are compared.
        columns: usize,
    },
    /// A key column is not among the compared columns.
    #[error("the V4 columns of `{table}` lack a column of its key")]
    NoKey {
        /// The table.
        table: &'static str,
    },
    /// A row of a table whose rows the report lists has a key with a value
    /// that is no id, which the report could not name.
    #[error(
        "the key of a V4 row of `{table}` holds a value that is no id, so the report cannot list \
         the table's rows: seal the table (RowDetail::Sealed)"
    )]
    KeyIsNoId {
        /// The table.
        table: &'static str,
    },
    /// Two rows have the same key.
    #[error("the V4 rows of `{table}` hold {row} twice")]
    Repeated {
        /// The table.
        table: &'static str,
        /// The key.
        row: RowId,
    },
    /// A cell is marked as a value of the run in a column that
    /// [`RUN_COLUMNS`] does not list with it.
    #[error(
        "the V4 row {row} of `{table}` holds the run's value `{}` in `{column}`, which \
         data-migration.md §11.2 does not list: add it there and to RUN_COLUMNS \
         (src/domain/import_mysql/digests.rs), or make the value from the source",
        .value.as_str()
    )]
    NotARunColumn {
        /// The table.
        table: &'static str,
        /// The key.
        row: RowId,
        /// The column.
        column: &'static str,
        /// The kind of value.
        value: RunValue,
    },
}

/// Adds `cells` to `rows` under the key that they hold.
fn insert_row(
    table: &'static DigestedTable,
    rows: &mut BTreeMap<RowId, Vec<Cell>>,
    cells: Vec<Cell>,
) -> Result<(), DigestRowError> {
    if cells.len() != table.columns.len() {
        return Err(DigestRowError::CellCount {
            table: table.table,
            cells: cells.len(),
            columns: table.columns.len(),
        });
    }
    let row = table
        .key_of(&cells)
        .ok_or(DigestRowError::NoKey { table: table.table })?;
    if table.detail == RowDetail::Listed && row.ids().any(|id| id.is_none()) {
        return Err(DigestRowError::KeyIsNoId { table: table.table });
    }
    if rows.contains_key(&row) {
        return Err(DigestRowError::Repeated {
            table: table.table,
            row,
        });
    }
    rows.insert(row, cells);
    Ok(())
}

/// The cells that the import expects a table to hold, by key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedRows {
    table: &'static DigestedTable,
    rows: BTreeMap<RowId, Vec<Cell>>,
}

impl ExpectedRows {
    /// No rows yet, for `table`.
    ///
    /// - `table`: the compared table.
    #[must_use]
    pub const fn new(table: &'static DigestedTable) -> Self {
        Self {
            table,
            rows: BTreeMap::new(),
        }
    }

    /// The compared table.
    #[must_use]
    pub const fn table(&self) -> &'static DigestedTable {
        self.table
    }

    /// Adds a row that was written. Its key comes from its cells.
    ///
    /// - `row`: one cell per compared column, in their order.
    ///
    /// # Errors
    ///
    /// [`DigestRowError`] for another number of cells, a key that is there
    /// already, or a value of the run in a column that [`RUN_COLUMNS`] does
    /// not list.
    pub fn insert(&mut self, row: ExpectedRow) -> Result<(), DigestRowError> {
        let ExpectedRow(cells) = row;
        for (column, cell) in self.table.columns.iter().zip(&cells) {
            let Some(value) = cell.run else { continue };
            let listed = RUN_COLUMNS.contains(&RunColumn {
                table: self.table.table,
                column: column.name,
                value,
            });
            if !listed {
                return Err(DigestRowError::NotARunColumn {
                    table: self.table.table,
                    row: self.table.key_of(&cells).unwrap_or(RowId(Vec::new())),
                    column: column.name,
                    value,
                });
            }
        }
        insert_row(self.table, &mut self.rows, cells)
    }
}

/// The values read back from a table, by key, kept as digests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundRows {
    table: &'static DigestedTable,
    rows: BTreeMap<RowId, Vec<Cell>>,
}

impl FoundRows {
    /// No rows yet, for `table`.
    ///
    /// - `table`: the compared table.
    #[must_use]
    pub const fn new(table: &'static DigestedTable) -> Self {
        Self {
            table,
            rows: BTreeMap::new(),
        }
    }

    /// Adds a row that was read back. Its key comes from its values.
    ///
    /// - `values`: one value per compared column, in their order.
    ///
    /// # Errors
    ///
    /// [`DigestRowError`] for another number of values, or a key that is
    /// there already.
    pub fn insert(&mut self, values: &[DigestValue]) -> Result<(), DigestRowError> {
        let cells = values.iter().map(|value| Cell::new(value, None)).collect();
        insert_row(self.table, &mut self.rows, cells)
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
    /// How many cells hold a value of the run, which the digests leave out;
    /// V4 has compared them all the same.
    pub generated: usize,
    /// What kind of value those cells hold.
    pub run_value: Option<RunValue>,
    /// The digest of the expected values.
    pub expected: FileDigest,
    /// The digest of the values read back, over the same rows and without
    /// the same cells of the run.
    pub found: FileDigest,
    /// The first [`SHOWN_ROWS`] rows whose values differ, or that only one
    /// side has; empty when the column passed.
    pub differing: Vec<RowId>,
    /// How many rows differ in all.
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

    /// The rows that differ, as a message lists them: `id 2; id 5`, then a
    /// count of the rest, `id 2; id 5 and 3 more`; `none` for a column that
    /// passed.
    #[must_use]
    pub fn differing_text(&self) -> String {
        if self.differing.is_empty() {
            return "none".to_owned();
        }
        let rows: Vec<String> = self.differing.iter().map(ToString::to_string).collect();
        let shown = rows.join("; ");
        match self.differing_rows.saturating_sub(self.differing.len()) {
            0 => shown,
            more => format!("{shown} and {more} more"),
        }
    }
}

/// V4's outcome for one table, and the digest of each of its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDigests {
    /// Every column of the table, in the order the step listed them; empty
    /// until the check has run.
    pub columns: Vec<ColumnDigest>,
    /// What the report may show of the rows.
    pub detail: RowDetail,
    /// The table's key, for the report.
    key: &'static [&'static str],
    /// The digest of every row; empty unless the check passed. Private, so
    /// that a reader asks [`Self::listed_rows`], which honours `detail`.
    rows: BTreeMap<RowId, FileDigest>,
}

impl TableDigests {
    /// The digests of a table that V4 has not run on yet.
    #[must_use]
    pub const fn not_run() -> Self {
        Self {
            columns: Vec::new(),
            detail: RowDetail::Sealed,
            key: &[],
            rows: BTreeMap::new(),
        }
    }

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

    /// The columns of the table's key, in the order of [`RowId::ids`]; empty
    /// until the check has run.
    #[must_use]
    pub const fn key(&self) -> &'static [&'static str] {
        self.key
    }

    /// The digest of every row by its key, for a table whose rows the report
    /// may list ([`RowDetail::Listed`]) and whose check passed; `None`
    /// otherwise.
    #[must_use]
    pub fn listed_rows(&self) -> Option<&BTreeMap<RowId, FileDigest>> {
        (self.detail == RowDetail::Listed && self.outcome() == CheckOutcome::Passed)
            .then_some(&self.rows)
    }
}

/// One digest over every row of several tables together, for the tables
/// whose rows the report may not list ([`RowDetail::Sealed`]): two runs that
/// stored the same rows give the same one, and a difference names no row.
///
/// - `tables`: the tables' digests, in a fixed order. For the accounts:
///   `users`, whose password hashes keep anybody from trying values against
///   the digest, then `user_roles` and `user_permissions`, which alone could
///   be tried (the module documentation).
///
/// `None` unless V4 passed for every table.
#[must_use]
pub fn sealed_digest(tables: &[&TableDigests]) -> Option<FileDigest> {
    let mut hasher = Sha256::new();
    for table in tables {
        if table.outcome() != CheckOutcome::Passed {
            return None;
        }
        hasher.update(u64::try_from(table.rows.len()).ok()?.to_be_bytes());
        for FileDigest(row) in table.rows.values() {
            hasher.update(row);
        }
    }
    Some(FileDigest(hasher.finalize().into()))
}

/// V4 failed for a table: the message names the table, every differing
/// column and its first differing rows, never a value.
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

/// Runs V4 on one table: compares every cell of `expected` with the same
/// cell of `found`, and makes the digests of the report.
///
/// - `expected`: what the import expected the written rows to hold.
/// - `found`: what was read back from the table, every row of it.
///
/// A row that only one side has differs in every column. V1 and V2 have
/// failed on it before for a table with ids, and only this names it for a
/// join table.
///
/// # Errors
///
/// [`DigestFailure`], with every column's outcome, when a column differs.
pub fn verify_digests(
    expected: &ExpectedRows,
    found: &FoundRows,
) -> Result<TableDigests, DigestFailure> {
    let table = expected.table;
    let columns: Vec<ColumnDigest> = table
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| column_digest(*column, index, expected, found))
        .collect();
    let mut digests = TableDigests {
        columns,
        detail: table.detail,
        key: table.key,
        rows: BTreeMap::new(),
    };
    let lines: Vec<String> = digests
        .columns
        .iter()
        .filter(|column| column.outcome() == CheckOutcome::Failed)
        .map(|column| {
            format!(
                "column `{}` holds other values than the import computed from the {} ({})",
                column.column,
                column.source.as_str(),
                column.differing_text()
            )
        })
        .collect();
    if lines.is_empty() {
        // Both sides are equal, so the expected cells, which know the values
        // of the run, stand for the stored ones.
        digests.rows = expected
            .rows
            .iter()
            .map(|(row, cells)| (row.clone(), row_digest(table, cells)))
            .collect();
        Ok(digests)
    } else {
        Err(DigestFailure {
            table: table.table,
            digests,
            lines,
        })
    }
}

/// The digest of a row with `cells`: the table, then every column's name and
/// cell, with the name of a run's value in the place of the value.
fn row_digest(table: &DigestedTable, cells: &[Cell]) -> FileDigest {
    let mut hasher = Sha256::new();
    hash_with_length(&mut hasher, table.table.as_bytes());
    for (column, cell) in table.columns.iter().zip(cells) {
        hash_with_length(&mut hasher, column.name.as_bytes());
        hasher.update(cell.reported());
    }
    FileDigest(hasher.finalize().into())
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
    let (mut rows, mut generated, mut run_value) = (0, 0, None);
    let mut differing = Vec::new();
    for (row, cells) in &expected.rows {
        let cell = cells[index];
        let stored = found.rows.get(row).map(|cells| cells[index]);
        if cell.run.is_some() {
            generated += 1;
            run_value = cell.run;
        } else {
            rows += 1;
            hash_cell(&mut expected_hasher, row, &cell);
            if let Some(stored) = stored {
                hash_cell(&mut found_hasher, row, &stored);
            }
        }
        if stored.map(|stored| stored.digest) != Some(cell.digest) {
            differing.push(row.clone());
        }
    }
    // The rows that only the table has.
    for (row, cells) in &found.rows {
        if !expected.rows.contains_key(row) {
            hash_cell(&mut found_hasher, row, &cells[index]);
            differing.push(row.clone());
        }
    }
    differing.sort_unstable();
    let differing_rows = differing.len();
    differing.truncate(SHOWN_ROWS);
    ColumnDigest {
        column: column.name,
        source: column.source,
        rows,
        generated,
        run_value,
        expected: FileDigest(expected_hasher.finalize().into()),
        found: FileDigest(found_hasher.finalize().into()),
        differing,
        differing_rows,
    }
}

/// Feeds the cell `cell` of the row `row` to `hasher`.
fn hash_cell(hasher: &mut Sha256, row: &RowId, cell: &Cell) {
    for (_, part) in &row.0 {
        match part {
            KeyPart::Id(id) => hasher.update(DigestValue::Integer(*id).digest()),
            KeyPart::Unnamed(digest) => hasher.update(digest),
        }
    }
    hasher.update(cell.digest);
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

/// What the tests of the table steps share.
#[cfg(test)]
pub(super) mod testing {
    use super::{DigestedTable, ExpectedCell, ExpectedRows};

    /// The cells of one row by their columns, as a step hands them over: one
    /// for each column of `table`, and no value of the run in a column that
    /// data-migration.md §11.2 does not list, both of which
    /// [`ExpectedRows::insert`] checks. An entity's last four are the audit
    /// columns of §5.4; they must be NULL, and are left out here.
    ///
    /// - `table`: how the step compares its table.
    /// - `cells`: the row's cells.
    pub(crate) fn row_by_column(
        table: &'static DigestedTable,
        cells: Vec<ExpectedCell>,
    ) -> Vec<(&'static str, ExpectedCell)> {
        let accepted = ExpectedRows::new(table).insert(cells.clone().into());
        assert_eq!(accepted, Ok(()));
        let mut row: Vec<_> = table
            .columns
            .iter()
            .map(|column| column.name)
            .zip(cells)
            .collect();
        if table
            .columns
            .iter()
            .any(|column| column.name == "deleted_by")
        {
            let audit = row.split_off(row.len() - 4);
            let names = ["created_by", "updated_by", "deleted_at", "deleted_by"];
            let unset: Vec<_> = names.into_iter().zip(ExpectedCell::unset_audit()).collect();
            assert_eq!(audit, unset);
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    /// A made-up shape of `posts`, with a real column of [`RUN_COLUMNS`].
    const POSTS: DigestedTable = DigestedTable {
        table: "posts",
        key: &["id"],
        columns: &[
            DigestColumn::source("id"),
            DigestColumn::source("title"),
            DigestColumn::transform("images"),
            DigestColumn::source("preview_token"),
        ],
        detail: RowDetail::Listed,
    };

    /// A join table with a column beside its key.
    const LINKS: DigestedTable = DigestedTable {
        table: "canteen_day_dishes",
        key: &["canteen_day_id", "dish_id"],
        columns: &[
            DigestColumn::source("canteen_day_id"),
            DigestColumn::source("dish_id"),
            DigestColumn::transform("position"),
        ],
        detail: RowDetail::Listed,
    };

    /// A table whose key holds a text and whose rows are sealed.
    const GRANTS: DigestedTable = DigestedTable {
        table: "user_permissions",
        key: &["user_id", "permission"],
        columns: &[
            DigestColumn::source("user_id"),
            DigestColumn::source("permission"),
        ],
        detail: RowDetail::Sealed,
    };

    /// [`GRANTS`] with its rows listed, which a text in the key forbids.
    const LISTED_GRANTS: DigestedTable = DigestedTable {
        detail: RowDetail::Listed,
        ..GRANTS
    };

    /// [`POSTS`] with a key that is not among its columns.
    const NO_KEY: DigestedTable = DigestedTable {
        key: &["pid"],
        ..POSTS
    };

    /// [`POSTS`] with a column named twice, one unknown and two missing.
    const TWICE: DigestedTable = DigestedTable {
        columns: &[
            DigestColumn::source("id"),
            DigestColumn::source("title"),
            DigestColumn::source("title"),
            DigestColumn::source("subtitle"),
        ],
        ..POSTS
    };

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    /// The values of the made-up post `id`.
    fn post(id: i64) -> Vec<DigestValue> {
        vec![
            DigestValue::Integer(id),
            DigestValue::Text(format!("cím {id}")),
            DigestValue::Json(json!([format!("{id:032x}.jpg")])),
            DigestValue::Text(format!("token {id}")),
        ]
    }

    /// The cells of `values`, all of the source.
    fn cells(values: Vec<DigestValue>) -> Vec<ExpectedCell> {
        values.into_iter().map(ExpectedCell::Value).collect()
    }

    fn expected(ids: &[i64]) -> ExpectedRows {
        let mut rows = ExpectedRows::new(&POSTS);
        for id in ids {
            rows.insert(cells(post(*id)).into()).expect("a row");
        }
        rows
    }

    /// The rows `ids` read back, each with what `change` makes of it.
    fn found_with(ids: &[i64], change: impl Fn(i64, &mut Vec<DigestValue>)) -> FoundRows {
        let mut rows = FoundRows::new(&POSTS);
        for id in ids {
            let mut values = post(*id);
            change(*id, &mut values);
            rows.insert(&values).expect("a row");
        }
        rows
    }

    fn found(ids: &[i64]) -> FoundRows {
        found_with(ids, |_, _| {})
    }

    /// The column `name` of `digests`.
    fn column<'a>(digests: &'a TableDigests, name: &str) -> &'a ColumnDigest {
        digests
            .columns
            .iter()
            .find(|column| column.column == name)
            .expect("a compared column")
    }

    /// The listed rows of `digests` as `(key, digest)` texts.
    fn listed(digests: &TableDigests) -> Vec<(String, String)> {
        digests
            .listed_rows()
            .expect("listed")
            .iter()
            .map(|(row, digest)| (row.to_string(), digest.to_string()))
            .collect()
    }

    #[test]
    fn equal_rows_pass_with_digests_that_do_not_depend_on_the_order_of_reading() {
        let digests =
            verify_digests(&expected(&[3, 1, 2]), &found(&[2, 3, 1])).expect("equal values");
        assert_eq!(digests.outcome(), CheckOutcome::Passed);
        assert_eq!(digests.columns.len(), POSTS.columns.len());
        for column in &digests.columns {
            assert_eq!(column.expected, column.found);
            assert_eq!((column.rows, column.generated), (3, 0));
            assert_eq!(
                (column.run_value, column.differing_text()),
                (None, "none".into())
            );
        }
        assert_eq!(
            column(&digests, "title").to_string(),
            "title (source, 3 rows): passed"
        );
        assert_eq!(
            column(&digests, "images").to_string(),
            "images (transform, 3 rows): passed"
        );
        assert_eq!(digests.key(), ["id"]);
        let rows = listed(&digests);
        assert_eq!(
            rows.iter().map(|(row, _)| row.as_str()).collect::<Vec<_>>(),
            ["id 1", "id 2", "id 3"]
        );
        // Another row set gives other column digests, and the same digests of
        // the rows that both have.
        let other = verify_digests(&expected(&[1, 2]), &found(&[1, 2])).expect("equal");
        assert_ne!(
            column(&other, "title").expected,
            column(&digests, "title").expected
        );
        assert_eq!(listed(&other), rows[..2]);
    }

    #[test]
    fn a_differing_column_names_its_first_rows_and_never_a_value() {
        let ids: Vec<i64> = (1..=14).collect();
        // Row 15 only the table has; row 14 only the import expected.
        let read = found_with(&(1..=13).chain([15]).collect::<Vec<_>>(), |id, values| {
            if id == 2 || id == 5 {
                values[1] = DigestValue::text("titok");
            }
        });
        let failure = verify_digests(&expected(&ids), &read).expect_err("a differing column");
        let message = failure.to_string();
        assert!(
            message.starts_with(
                "refusing to import: V4 failed for `posts`: column `id` holds other values than \
                 the import computed from the source (id 14; id 15); column `title` holds other \
                 values than the import computed from the source (id 2; id 5; id 14; id 15); \
                 column `images` holds other values than the import computed from the transform \
                 (id 14; id 15)"
            ),
            "{message}"
        );
        assert!(message.ends_with(" (data-migration.md §10)"), "{message}");
        assert!(!message.contains("titok"), "{message}");
        assert_eq!(failure.digests.outcome(), CheckOutcome::Failed);
        assert_eq!(column(&failure.digests, "title").differing_rows, 4);
        // A failed table lists no row: its digests describe no import.
        assert_eq!(failure.digests.listed_rows(), None);
    }

    #[test]
    fn a_long_list_of_differing_rows_is_cut_and_counted() {
        let ids: Vec<i64> = (1..=25).collect();
        let failure = verify_digests(&expected(&ids), &FoundRows::new(&POSTS)).expect_err("empty");
        assert!(
            failure.lines[0].ends_with("; id 9; id 10 and 15 more)"),
            "{}",
            failure.lines[0]
        );
        assert_eq!(failure.digests.columns[0].differing.len(), SHOWN_ROWS);
    }

    /// The row of post 1 whose preview token the run made, stored as `token`.
    fn new_token_row(token: &str) -> (ExpectedRows, FoundRows) {
        let mut cells = cells(post(1));
        cells[3] = ExpectedCell::Run(RunValue::NewPreviewToken, DigestValue::text(token));
        let mut rows = ExpectedRows::new(&POSTS);
        rows.insert(cells.into()).expect("a row");
        let read = found_with(&[1], |_, values| values[3] = DigestValue::text(token));
        (rows, read)
    }

    #[test]
    fn a_value_of_the_run_is_compared_but_no_digest_covers_it() {
        let (first, first_read) = new_token_row("első futás");
        let (second, second_read) = new_token_row("második futás");
        let one = verify_digests(&first, &first_read).expect("passes");
        let two = verify_digests(&second, &second_read).expect("passes");
        assert_eq!(one, two, "two runs report the same");
        let token = column(&one, "preview_token");
        assert_eq!(
            (token.rows, token.generated, token.run_value),
            (0, 1, Some(RunValue::NewPreviewToken))
        );
        // Stored as something else than the run made, it fails.
        let failure = verify_digests(&first, &second_read).expect_err("another token");
        assert_eq!(
            failure.lines,
            [
                "column `preview_token` holds other values than the import computed from the source \
              (id 1)"
            ]
        );
        // A row whose token comes from the source is another row than one
        // whose token the run made.
        let kept = verify_digests(&expected(&[1]), &found(&[1])).expect("passes");
        assert_ne!(listed(&kept), listed(&one));
    }

    #[test]
    fn a_value_of_the_run_is_refused_in_a_column_that_the_list_does_not_name() {
        for (index, name, value) in [
            // No run makes a title.
            (1, "title", RunValue::NewPreviewToken),
            // The token column is listed, but not with this value.
            (3, "preview_token", RunValue::SnapshotAt),
        ] {
            let mut cells = cells(post(7));
            cells[index] = ExpectedCell::Run(value, DigestValue::text("titok"));
            let error = ExpectedRows::new(&POSTS)
                .insert(cells.into())
                .expect_err("not listed");
            assert_eq!(
                error.to_string(),
                format!(
                    "the V4 row id 7 of `posts` holds the run's value `{}` in `{name}`, which \
                     data-migration.md §11.2 does not list: add it there and to RUN_COLUMNS \
                     (src/domain/import_mysql/digests.rs), or make the value from the source",
                    value.as_str()
                )
            );
        }
    }

    #[test]
    fn the_list_of_the_runs_columns_names_every_kind_and_no_column_twice() {
        for value in RunValue::ALL {
            assert!(
                RUN_COLUMNS.iter().any(|column| column.value == value),
                "{value:?}"
            );
            assert_eq!(
                RunValue::ALL
                    .iter()
                    .filter(|other| other.as_str() == value.as_str())
                    .count(),
                1,
                "{value:?}"
            );
        }
        for column in RUN_COLUMNS {
            let same = RUN_COLUMNS
                .iter()
                .filter(|other| (other.table, other.column) == (column.table, column.column))
                .count();
            assert_eq!(same, 1, "{column:?}");
        }
    }

    #[test]
    fn every_value_of_the_run_has_a_name_and_a_description_of_its_own() {
        for (index, value) in RunValue::ALL.into_iter().enumerate() {
            assert!(!value.describe().is_empty(), "{value:?}");
            for other in &RunValue::ALL[..index] {
                assert_ne!(value.as_str(), other.as_str());
                assert_ne!(value.describe(), other.describe());
            }
        }
    }

    #[test]
    fn a_step_that_builds_its_rows_wrongly_is_told_so() {
        let mut rows = ExpectedRows::new(&POSTS);
        assert_eq!(
            rows.insert(vec![ExpectedCell::Value(DigestValue::Integer(1))].into())
                .expect_err("one cell")
                .to_string(),
            "a V4 row of `posts` has 1 cells, but 4 columns are compared"
        );
        rows.insert(cells(post(1)).into()).expect("a row");
        assert_eq!(
            rows.insert(cells(post(1)).into())
                .expect_err("twice")
                .to_string(),
            "the V4 rows of `posts` hold id 1 twice"
        );
        let mut read = found(&[1]);
        assert_eq!(
            read.insert(&post(1)).expect_err("twice").to_string(),
            "the V4 rows of `posts` hold id 1 twice"
        );
        assert_eq!(
            FoundRows::new(&LISTED_GRANTS)
                .insert(&[DigestValue::Integer(5), DigestValue::text("edit posts")])
                .expect_err("a text in the key")
                .to_string(),
            "the key of a V4 row of `user_permissions` holds a value that is no id, so the report \
             cannot list the table's rows: seal the table (RowDetail::Sealed)"
        );
        assert_eq!(
            FoundRows::new(&NO_KEY)
                .insert(&post(1))
                .expect_err("no key")
                .to_string(),
            "the V4 columns of `posts` lack a column of its key"
        );
        assert_eq!(TableDigests::not_run().outcome(), CheckOutcome::NotRun);
        assert_eq!(TableDigests::not_run().listed_rows(), None);
    }

    #[test]
    fn a_table_is_compared_only_with_all_of_its_columns() {
        assert_eq!(
            POSTS.check_columns(
                "posts",
                &["id"],
                &["title", "images", "id", "preview_token"]
            ),
            Ok(())
        );
        assert_eq!(
            LINKS.check_columns(
                "canteen_day_dishes",
                &["dish_id", "canteen_day_id"],
                &["canteen_day_id", "dish_id", "position"]
            ),
            Ok(())
        );
        let error = TWICE
            .check_columns("pages", &["id", "slug"], &["id", "title", "slug"])
            .expect_err("four mistakes");
        assert_eq!(
            error.to_string(),
            "the import step of `pages` does not compare the table as it is (V4, \
             data-migration.md §10): it describes `posts`; the key is id, slug; the column `title` \
             is named twice; the column `slug` is missing; the table has no column `subtitle`. \
             Name every column of the table once in the step's DigestedTable, with the cells of \
             each row in the same order"
        );
    }

    #[test]
    fn a_join_table_is_compared_by_its_composite_key() {
        let link = |day, dish, position| {
            vec![
                DigestValue::Integer(day),
                DigestValue::Integer(dish),
                DigestValue::Integer(position),
            ]
        };
        let mut rows = ExpectedRows::new(&LINKS);
        let mut read = FoundRows::new(&LINKS);
        for (day, dish, position) in [(3, 12, 0), (3, 9, 1), (4, 9, 0)] {
            rows.insert(cells(link(day, dish, position)).into())
                .expect("a row");
            // The positions of day 4's only dish differ.
            let stored = if day == 4 { 1 } else { position };
            read.insert(&link(day, dish, stored)).expect("a row");
        }
        let failure = verify_digests(&rows, &read).expect_err("another position");
        assert_eq!(
            failure.lines,
            [
                "column `position` holds other values than the import computed from the transform \
              (canteen_day_id 4, dish_id 9)"
            ]
        );
        let ids: Vec<Vec<Option<i64>>> = rows.rows.keys().map(|row| row.ids().collect()).collect();
        assert_eq!(
            ids,
            [[Some(3), Some(9)], [Some(3), Some(12)], [Some(4), Some(9)]]
        );
    }

    /// The grants of made-up accounts, passed.
    fn grants(rows: &[(i64, &str)]) -> TableDigests {
        let mut expected = ExpectedRows::new(&GRANTS);
        let mut found = FoundRows::new(&GRANTS);
        for (user, permission) in rows {
            let values = vec![DigestValue::Integer(*user), DigestValue::text(permission)];
            found.insert(&values).expect("a row");
            expected.insert(cells(values).into()).expect("a row");
        }
        verify_digests(&expected, &found).expect("equal")
    }

    #[test]
    fn a_sealed_table_lists_no_row_and_a_message_shows_no_text_of_its_key() {
        let digests = grants(&[(5, "edit posts"), (5, "edit users"), (6, "edit posts")]);
        assert_eq!(digests.outcome(), CheckOutcome::Passed);
        assert_eq!(digests.listed_rows(), None);
        let mut expected = ExpectedRows::new(&GRANTS);
        expected
            .insert(
                cells(vec![
                    DigestValue::Integer(5),
                    DigestValue::text("edit posts"),
                ])
                .into(),
            )
            .expect("a row");
        let failure =
            verify_digests(&expected, &FoundRows::new(&GRANTS)).expect_err("a missing row");
        assert!(failure.lines[0].ends_with("(user_id 5)"), "{failure}");
        assert!(!failure.to_string().contains("edit posts"), "{failure}");
        assert_eq!(
            RowId(vec![("permission", KeyPart::Unnamed([0; 32]))]).to_string(),
            "a row without an id"
        );
    }

    #[test]
    fn the_sealed_digest_covers_every_row_of_every_table_and_needs_them_to_pass() {
        let one = grants(&[(5, "edit posts")]);
        let two = grants(&[(5, "edit users")]);
        let digest = sealed_digest(&[&one, &two]).expect("passed");
        assert_eq!(sealed_digest(&[&one, &two]), Some(digest));
        for other in [
            vec![&two, &one],
            vec![&one, &one],
            vec![&one],
            vec![&grants(&[]), &one, &two],
        ] {
            assert_ne!(sealed_digest(&other), Some(digest));
        }
        // A row that moves from one table to the next changes it too.
        assert_ne!(
            sealed_digest(&[&grants(&[(5, "a"), (6, "b")]), &grants(&[])]),
            sealed_digest(&[&grants(&[(5, "a")]), &grants(&[(6, "b")])])
        );
        assert_eq!(sealed_digest(&[&one, &TableDigests::not_run()]), None);
    }

    #[test]
    fn values_of_different_kinds_or_lengths_never_hash_alike() {
        let values = [
            DigestValue::Null,
            DigestValue::Text(String::new()),
            DigestValue::text("1"),
            DigestValue::text("[]"),
            DigestValue::Integer(0),
            DigestValue::Integer(1),
            DigestValue::Flag(false),
            DigestValue::Flag(true),
            DigestValue::Instant(instant("2026-10-23T17:01:02Z")),
            DigestValue::Instant(instant("2026-10-23T17:01:02.000001Z")),
            DigestValue::text("2026-10-23T17:01:02.000000Z"),
            DigestValue::Json(json!([])),
            DigestValue::Json(json!(null)),
            DigestValue::Bytes(Vec::new()),
            DigestValue::Bytes(b"[]".to_vec()),
        ];
        let runs = RunValue::ALL.map(RunValue::digest);
        let mut digests: Vec<Sha> = values.iter().map(DigestValue::digest).collect();
        digests.extend(runs);
        let count = digests.len();
        digests.sort_unstable();
        digests.dedup();
        assert_eq!(digests.len(), count);

        assert_eq!(DigestValue::optional_text(None), DigestValue::Null);
        assert_eq!(
            DigestValue::optional_text(Some("a")),
            DigestValue::text("a")
        );
        assert_eq!(DigestValue::optional_integer(None), DigestValue::Null);
        assert_eq!(
            DigestValue::optional_integer(Some(4)),
            DigestValue::Integer(4)
        );
        assert_eq!(DigestValue::optional_instant(None), DigestValue::Null);
        let at = instant("2026-10-23T17:01:02Z");
        assert_eq!(
            DigestValue::optional_instant(Some(at)),
            DigestValue::Instant(at)
        );
        assert_eq!(
            ExpectedCell::unset_audit(),
            [const { ExpectedCell::Value(DigestValue::Null) }; 4]
        );
        assert_eq!(
            (
                ColumnSource::Source.as_str(),
                ColumnSource::Transform.as_str()
            ),
            ("source", "transform")
        );
    }

    /// The recipe of [`DIGEST_FORMAT`]: a change of any of these digests
    /// makes the reports before and after it differ in every row, so it goes
    /// with a new [`DIGEST_FORMAT`], which tells a comparison to refuse the
    /// pair instead.
    #[test]
    fn the_recipe_is_pinned_by_its_version() {
        assert_eq!(DIGEST_FORMAT, 1);
        let (rows, read) = new_token_row("a token of this run");
        let digests = verify_digests(&rows, &read).expect("passes");
        assert_eq!(
            listed(&digests),
            [(
                "id 1".to_owned(),
                "bd4ffccc5472e4a2a91d695d07b1b8cac224fa89517f97e4b6a8dea8ad8280c1".to_owned()
            )]
        );
        assert_eq!(
            column(&digests, "title").expected.to_string(),
            "9b32c2bc99714f94ea496bc6bf9cfcc0949e74f5706f519b61cfaa7cce537fcd"
        );
        assert_eq!(
            sealed_digest(&[&grants(&[(5, "edit posts")])])
                .expect("passed")
                .to_string(),
            "17f1566a53b509929c75f889207f7fb129c392396829acb62db7328e5d1535e4"
        );
    }

    proptest! {
        /// A column passes exactly when the table holds the expected value in
        /// every row, a change of one cell shows in that column alone, and
        /// the digests of the rows depend only on the expected rows.
        #[test]
        fn a_column_passes_exactly_when_every_value_is_the_expected_one(
            ids in proptest::collection::btree_set(1i64..60, 0..12),
            changed in 1i64..60,
        ) {
            let ids: Vec<i64> = ids.into_iter().collect();
            let read = found_with(&ids, |id, values| {
                if id == changed {
                    values[1] = DigestValue::text("más");
                }
            });
            let digests = match verify_digests(&expected(&ids), &read) {
                Ok(digests) => {
                    prop_assert!(!ids.contains(&changed));
                    digests
                }
                Err(failure) => {
                    prop_assert!(ids.contains(&changed));
                    failure.digests
                }
            };
            for column in &digests.columns {
                let differs = column.column == "title" && ids.contains(&changed);
                prop_assert_eq!(column.outcome() == CheckOutcome::Failed, differs);
                if differs {
                    prop_assert_eq!(column.differing_text(), format!("id {changed}"));
                }
            }
            let alone = verify_digests(&expected(&ids), &found(&ids)).expect("equal");
            prop_assert_eq!(
                column(&digests, "title").expected,
                column(&alone, "title").expected
            );
        }

        /// Two rows have the same digest exactly when every cell is equal.
        #[test]
        fn a_row_digest_changes_with_every_cell(
            title in ".{0,12}",
            other in ".{0,12}",
            id in 1i64..5,
            other_id in 1i64..5,
        ) {
            let digest_of = |id: i64, title: &str| {
                let mut rows = ExpectedRows::new(&POSTS);
                let mut values = post(1);
                values[0] = DigestValue::Integer(id);
                values[1] = DigestValue::text(title);
                let mut read = FoundRows::new(&POSTS);
                read.insert(&values).expect("a row");
                rows.insert(cells(values).into()).expect("a row");
                listed(&verify_digests(&rows, &read).expect("equal")).remove(0).1
            };
            prop_assert_eq!(
                digest_of(id, &title) == digest_of(other_id, &other),
                id == other_id && title == other
            );
        }
    }
}
