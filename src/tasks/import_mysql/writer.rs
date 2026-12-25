//! Writes the target tables of the import (docs/design/data-migration.md
//! §4.2, §4.3, §5.1, §5.4, §10). Every table step builds its rows with pure
//! functions and hands them over as an [`EntityTable`]; [`TableWriter::write`]
//! does the rest, in the import's one transaction and always in this order:
//!
//! 1. the rows, in bulk inserts that carry every value explicitly. A bulk
//!    insert runs no model save hook, so no hook can replace a preserved
//!    timestamp, and a column the step left unset is refused: the database's
//!    default (`CURRENT_TIMESTAMP`, say) would otherwise fill it in;
//! 2. an `import` revision per row, with the entity's revision snapshot type,
//!    and in front of it an `import_original` one for a row whose step hands
//!    over what the source held before the normaliser rewrote a rich-text
//!    field ([`EntityTable::add_rewritten`]; §5.4)
//!    (`models::revisions::append_imported`);
//! 3. the table's one `import` activity entry;
//! 4. the identity sequence, above every id that MySQL issued. A row that a
//!    resolution creates ([`EntityTable::create`], D2's generic author) is
//!    written and recorded like the others, under the first id that the
//!    sequence would give after the legacy rows ([`TableWriter::new_row_id`],
//!    §5.1), so the sequence goes on after it;
//! 5. the checks V1, V2 and V3, on what is read back from the table. V1 and
//!    V2 compare it with what the source session read of the legacy table
//!    (the [`SourceRows`] that the step takes from the session's rows and
//!    hands over in [`EntityTable::new`]), minus and plus the deltas that §10
//!    documents for the table, never with the rows that the step added: a
//!    row that a step loses on its way fails both;
//! 6. V7, for a table with a column of the file-owner registry
//!    (`domain::owned_files::FILE_OWNERS`): every file that a written row
//!    names exists below `storage_root`;
//! 7. V4, for every table: every column of the rows read back
//!    ([`super::read_back`]) holds what the step expected of it from the
//!    legacy row (`domain::import_mysql::digests`);
//! 8. V11, for a table whose step hands over a [`TimesPlan`]: every compared
//!    time of the rows read back gives back the legacy value: an event's
//!    start and end, a canteen day's date, a post's date after D1 and D5 and
//!    the days' audit values before the run's cut-off their Budapest wall
//!    time to the second, the other times their UTC instant
//!    (`domain::import_mysql::times`). One pass over the table serves both
//!    checks, and both have an outcome when one fails.
//!
//! A join table goes through [`TableWriter::write_links`] as a [`JoinTable`].
//! It has no id and no history of its own (its rows are in their parent's
//! snapshot, §5.4), so the writer does only steps 1 and 3 and checks V1 and
//! V4.
//!
//! **What a step hands over for V4**, and why it cannot be forgotten:
//!
//! - one [`DigestedTable`] per table, a constant beside the step's pure
//!   transforms, which names every column of the table, the primary key and
//!   what the report may show of the rows. [`EntityTable::new`] and
//!   [`JoinTable::new`] take it, and the writer refuses one that lacks a
//!   column of the entity or names one that it does not have, also when the
//!   table gets no row;
//! - with every row its [`ExpectedRow`], the cells that the step computes
//!   from the legacy row, one per column in the same order
//!   ([`EntityRow::expected`], [`JoinRow::expected`]). They come from the
//!   legacy row and the pure transforms, never from the active model: a
//!   mistake in the active model is what the check is there to find;
//! - a cell that two runs over the same dump may store differently as
//!   `ExpectedCell::Run`, with a line in `digests::RUN_COLUMNS` and in
//!   data-migration.md §11.2.
//!
//! **A missing file does not stop the writer.** V1 to V4 fail at once,
//! because their failure is a mistake of the import. A missing file is a fact
//! about the volume, so it goes into the table's report, and the run fails in
//! both modes after its last table (`ReportParts::conclude`), which names
//! every missing file of every table.
//!
//! **A row that a rule of the target refuses** (a constraint, or a rule that
//! the step checked) stops `apply`, and a dry run leaves it out and goes
//! on (ADR 0047 §2). PostgreSQL says which constraint refused a bulk insert,
//! but not which of its rows, and it aborts the transaction. So every batch
//! runs in a savepoint, and a batch that fails is written again row by row,
//! each in a savepoint of its own, which finds every refused row and its
//! rule. A step whose rows refer to each other hands them over parents first.
//! A row that refers to one that a dry run left out is refused in its turn, by
//! its foreign key, and listed as well.
//!
//! **The sequence is restarted, not set with `setval`**: `setval` is not
//! undone by a rollback, so a dry run or a refused import would leave the
//! target's next id moved. `ALTER SEQUENCE ... RESTART` is transactional.
//!
//! The decisions and messages are pure (`domain::import_mysql::tables`). The
//! raw SQL is here because it serves only the import (ADR 0008 rule 5).

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
    path::Path,
};

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, EntityName,
    EntityTrait, IdenStatic, Iterable, PaginatorTrait, RuntimeErr, SqlxPostgresError, Statement,
    TransactionTrait,
};

use super::{
    files,
    read_back::{TimesOf, read_back},
};
use crate::{
    domain::{
        activity::{Action, Actor},
        import_mysql::{
            defects::DefectId,
            digests::{DigestedTable, ExpectedRow, ExpectedRows, verify_digests},
            files::{FileProblem, MissingFile, TableFiles, stored_files},
            options::Mode,
            resolutions::FileDigest,
            source_session::SourceFacts,
            source_tables::SourceTable,
            tables::{
                CheckOutcome, ExemptedRow, ImportEntry, JoinDrops, ResolvedIds, RowRefusal,
                SourceRows, TableReport, TableState, TargetRule, import_entry_details, next_id,
                verify_links, verify_table,
            },
            times::{ExpectedTimes, verify_times},
            values::RowKey,
        },
        owned_files::{FILE_OWNERS, FileOwner, snapshot_owners},
        revision::{RevisionSnapshot, snapshot_object},
    },
    models::{
        activity_log::{self, EntityRef, Entry},
        revisions::{self, ImportedRecord},
    },
};

/// How many rows one `INSERT` writes. PostgreSQL takes at most 65,535 bound
/// values in a statement, so a table may have up to 131 columns.
pub const BATCH_ROWS: usize = 500;

/// One row for an entity table: the active model and the state its `import`
/// revision records.
#[derive(Debug, Clone)]
pub struct EntityRow<A, S> {
    /// The legacy id, which the row keeps.
    pub id: NonZeroU32,
    /// The row, with every column set.
    pub row: A,
    /// The row's revision snapshot.
    pub snapshot: S,
    /// What V4 expects the table to hold for the row, computed from the
    /// legacy row: one cell per column of the table's [`DigestedTable`].
    pub expected: ExpectedRow,
}

/// What a table step hands the writer: what the source session read of its
/// legacy table, and what became of every row.
///
/// Every legacy row is added ([`Self::add`]), refused ([`Self::refuse`]) or
/// dropped by a resolution ([`Self::drop_row`], [`Self::merge_row`]), and a
/// resolution may create a row beside them ([`Self::create`]). The
/// writer's checks V1 and V2 compare the target with the session's read,
/// apart from all of them: a row that the step neither added nor refused nor
/// dropped by a delta that data-migration.md §10 documents for the table
/// (`domain::import_mysql::tables::DOCUMENTED_DROPS`) fails both.
#[derive(Debug, Clone)]
pub struct EntityTable<A, S> {
    read: SourceRows,
    digests: &'static DigestedTable,
    rows: Vec<EntityRow<A, S>>,
    /// The state before the normaliser, by the id of a row it rewrote.
    originals: BTreeMap<i64, S>,
    refused: Vec<(NonZeroU32, TargetRule)>,
    dropped: BTreeMap<i64, DefectId>,
    merged: BTreeMap<i64, i64>,
    created: BTreeMap<i64, DefectId>,
    /// The added rows that are exempted from a save-time rule
    /// (data-migration.md §4.3). The report lists those that are written.
    pub exempted: Vec<ExemptedRow>,
    /// The ids that each resolution changed, for the activity entry.
    pub resolved: ResolvedIds,
}

impl<A, S> EntityTable<A, S> {
    /// A table without rows.
    ///
    /// - `read`: what the source session read of the legacy table, whose
    ///   `AUTO_INCREMENT` the target's sequence continues: the step takes it
    ///   from the session's rows ([`Decoded::read`]), never from the rows it
    ///   adds, because V1 and V2 compare the target with it.
    /// - `digests`: how V4 compares the target table: every column of it.
    #[must_use]
    pub const fn new(read: SourceRows, digests: &'static DigestedTable) -> Self {
        Self {
            read,
            digests,
            rows: Vec::new(),
            originals: BTreeMap::new(),
            refused: Vec::new(),
            dropped: BTreeMap::new(),
            merged: BTreeMap::new(),
            created: BTreeMap::new(),
            exempted: Vec::new(),
            resolved: ResolvedIds::new(),
        }
    }

    /// Adds a row to write.
    ///
    /// - `row`: the row; rows are written in the order they are added.
    pub fn add(&mut self, row: EntityRow<A, S>) {
        self.rows.push(row);
    }

    /// Adds a row that no legacy row stands behind, because a resolution
    /// creates it (D2's generic author), and records it as resolved by that
    /// defect. V1 and V2 expect it only when data-migration.md §10 documents a
    /// row created by `by` for the table (`DOCUMENTED_CREATIONS`); otherwise
    /// they fail.
    ///
    /// - `row`: the row, under the id that [`TableWriter::new_row_id`] gives
    ///   for the table. Written after the rows added so far.
    /// - `by`: the defect whose resolution creates it.
    pub fn create(&mut self, row: EntityRow<A, S>, by: DefectId) {
        let id = i64::from(row.id.get());
        self.created.insert(id, by);
        self.resolved.entry(by).or_default().insert(id);
        self.add(row);
    }

    /// Adds a row whose rich text the normaliser rewrote: its history starts
    /// with an `import_original` revision, which holds the source's bytes,
    /// before its `import` one (data-migration.md §5.4, decision 19).
    ///
    /// - `row`: the row, as [`Self::add`] takes it.
    /// - `original`: the row's snapshot with the rich text as the source
    ///   holds it. Every other field equals `row.snapshot`'s, so that the
    ///   history shows one change between the two revisions.
    pub fn add_rewritten(&mut self, row: EntityRow<A, S>, original: S) {
        self.originals.insert(row.id.get().into(), original);
        self.add(row);
    }

    /// Records that a rule of the target refuses a legacy row before the
    /// database sees it: a field rule of `src/domain/`, or a NULL for a
    /// `NOT NULL` column ([`TargetRule::not_null`]).
    ///
    /// - `id`: the legacy row.
    /// - `rule`: the rule it breaks.
    pub fn refuse(&mut self, id: NonZeroU32, rule: TargetRule) {
        self.refused.push((id, rule));
    }

    /// Whether the step refused a row ([`Self::refuse`]), so that `apply`
    /// stops before it writes the table.
    #[must_use]
    pub const fn has_refused(&self) -> bool {
        !self.refused.is_empty()
    }

    /// Records that a resolution drops a legacy row (D6), which is therefore
    /// not written. V1 and V2 take it off the rows that the session read only
    /// when data-migration.md §10 documents a drop by `by` for the table
    /// (`DOCUMENTED_DROPS`); otherwise they still expect it, and fail.
    ///
    /// - `id`: the legacy row.
    /// - `by`: the defect whose resolution drops it.
    pub fn drop_row(&mut self, id: NonZeroU32, by: DefectId) {
        self.dropped.insert(id.get().into(), by);
    }

    /// Records that a resolution merges a legacy row into another row of the
    /// table (D8): it is dropped by D8 ([`Self::drop_row`]), and the report
    /// names the row that is kept instead.
    ///
    /// - `id`: the legacy row.
    /// - `into`: the id of the kept row, which the step hands over itself.
    pub fn merge_row(&mut self, id: NonZeroU32, into: i64) {
        self.drop_row(id, DefectId::D8);
        self.merged.insert(id.get().into(), into);
    }
}

/// What a table step imports from its legacy table: the rows, decoded, and
/// what the source session read of the table (data-migration.md §10).
///
/// The step's `decode` builds both from the rows that the session read under
/// its lock, `read` straight from those rows and apart from `rows`, so that
/// nothing the step does with its rows changes what V1 and V2 compare the
/// target with. The step hands `read` to [`EntityTable::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded<T> {
    /// What the session read of the legacy table: its row count and ids.
    pub read: SourceRows,
    /// The decoded rows, in the shape the step works on.
    pub rows: T,
}

/// V11 for an entity table (data-migration.md §10): the legacy value of
/// every compared time of the rows that the step added, and how a row read
/// back gives the stored instants of the same columns.
#[derive(Debug, Clone)]
pub struct TimesPlan<M> {
    /// The legacy values of every row the step added. The writer drops those
    /// of the rows that a dry run left out.
    pub expected: ExpectedTimes,
    /// The id and the stored instants of a row read back, in the order of
    /// `expected`'s columns. A plain function, so that the read-back takes
    /// nothing from the step's own values.
    pub found: TimesOf<M>,
}

/// One row for a join table.
#[derive(Debug, Clone)]
pub struct JoinRow<A> {
    /// The key of the legacy row, which a refusal names.
    pub key: RowKey,
    /// The row, with every column set.
    pub row: A,
    /// What V4 expects the table to hold for the row, computed from the
    /// legacy row: one cell per column of the table's [`DigestedTable`].
    pub expected: ExpectedRow,
}

/// What a table step hands the writer for a join table: every legacy row is
/// added ([`Self::add`]), left out by a rule of data-migration.md §6
/// ([`Self::leave_out`]) or dropped with its parent by a resolution
/// ([`Self::drop_rows`]).
///
/// A join row has no id, so the drops are counted ([`JoinDrops`]). V1 takes
/// off the rows left out, and of the dropped ones only those of a defect
/// whose drop data-migration.md §10 documents for the table
/// (`domain::import_mysql::tables::DOCUMENTED_LINK_DROPS`): any other drop
/// is still expected, so it fails V1, by the name of its defect.
#[derive(Debug, Clone)]
pub struct JoinTable<A> {
    source: SourceTable,
    source_rows: usize,
    digests: &'static DigestedTable,
    rows: Vec<JoinRow<A>>,
    dropped: JoinDrops,
}

impl<A> JoinTable<A> {
    /// A table without rows.
    ///
    /// - `source`: the legacy table.
    /// - `source_rows`: how many rows it has, for V1.
    /// - `digests`: how V4 compares the target table: every column of it.
    #[must_use]
    pub fn new(source: SourceTable, source_rows: usize, digests: &'static DigestedTable) -> Self {
        Self {
            source,
            source_rows,
            digests,
            rows: Vec::new(),
            dropped: JoinDrops::default(),
        }
    }

    /// Adds a row to write.
    ///
    /// - `row`: the row; rows are written in the order they are added.
    pub fn add(&mut self, row: JoinRow<A>) {
        self.rows.push(row);
    }

    /// Records that a rule of data-migration.md §6 leaves legacy rows out,
    /// such as the role assignment of a deleted account (§6.14). No defect
    /// drops them, so V1 takes them off as they are.
    ///
    /// - `count`: how many.
    pub const fn leave_out(&mut self, count: usize) {
        self.dropped.left_out += count;
    }

    /// Records that a resolution drops legacy rows of the table with the
    /// rows they link: D8's pairs that collapse once a merged label's posts
    /// are re-pointed (`post_labels`), D6's links of the days that it drops
    /// (`canteen_day_dishes`). V1 takes them off only when data-migration.md
    /// §10 documents a drop by `by` for the table; otherwise it still
    /// expects them, and fails, naming `by`.
    ///
    /// - `count`: how many; nothing is recorded for none.
    /// - `by`: the defect whose resolution drops them.
    pub fn drop_rows(&mut self, count: usize, by: DefectId) {
        if count > 0 {
            *self.dropped.by_defect.entry(by).or_default() += count;
        }
    }
}

/// A row of either kind of table, as the bulk insert sees it.
trait InsertRow {
    /// The target table's active model.
    type Row: ActiveModelTrait + Clone + Send + Sync;

    /// The key of the legacy row.
    fn key(&self) -> RowKey;

    /// The row to insert.
    fn row(&self) -> &Self::Row;
}

impl<A, S> InsertRow for EntityRow<A, S>
where
    A: ActiveModelTrait + Clone + Send + Sync,
{
    type Row = A;

    fn key(&self) -> RowKey {
        RowKey::id(self.id.get().into())
    }

    fn row(&self) -> &A {
        &self.row
    }
}

impl<A> InsertRow for JoinRow<A>
where
    A: ActiveModelTrait + Clone + Send + Sync,
{
    type Row = A;

    fn key(&self) -> RowKey {
        self.key.clone()
    }

    fn row(&self) -> &A {
        &self.row
    }
}

/// Writes tables in the import's transaction.
#[derive(Clone, Copy)]
pub struct TableWriter<'a> {
    /// The import's transaction.
    pub txn: &'a DatabaseTransaction,
    /// The run's mode: `apply` stops at the first refused row, a dry run
    /// collects them.
    pub mode: Mode,
    /// The run's `snapshot_at`.
    pub snapshot_at: DateTime<Utc>,
    /// The SHA-256 of the resolution file that the run validated.
    pub resolutions: FileDigest,
    /// What the source session established: the `AUTO_INCREMENT` values.
    pub source: &'a SourceFacts,
    /// The run's `storage_root`, where V7 looks for the files that the rows
    /// name.
    pub storage_root: &'a Path,
}

impl TableWriter<'_> {
    /// The id of a row that a resolution creates in an entity table
    /// ([`EntityTable::create`]): the one that the table's identity sequence
    /// gives first once the legacy rows are written, which MySQL never issued
    /// (data-migration.md §5.1). Known before the table is written, so that
    /// the row, its revision and the rows that refer to it can name it.
    ///
    /// - `read`: what the source session read of the legacy table.
    /// - `target`: the target table, for the message.
    ///
    /// # Errors
    ///
    /// A legacy table without an `AUTO_INCREMENT`, or one whose ids reach the
    /// end of the legacy range, after which the import has no id to give.
    pub fn new_row_id(&self, read: &SourceRows, target: &'static str) -> Result<NonZeroU32> {
        let (next, _) = self.next_id_after(read, None, target)?;
        u32::try_from(next)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or_else(|| {
                Error::Message(format!(
                    "refusing to import: `{target}` needs a row that the legacy table does not \
                     have, and its next id, {next}, is above the greatest legacy id \
                     (data-migration.md §5.1)"
                ))
            })
    }

    /// The id that the identity sequence of `target` gives next once the
    /// table is written, above every id that MySQL issued (data-migration.md
    /// §5.1), with the legacy table's `AUTO_INCREMENT`.
    ///
    /// - `read`: what the source session read of the legacy table: every id
    ///   counts, the dropped ones included.
    /// - `created`: the greatest id of a row that a resolution creates.
    /// - `target`: the target table, for the messages.
    fn next_id_after(
        &self,
        read: &SourceRows,
        created: Option<i64>,
        target: &'static str,
    ) -> Result<(i64, u64)> {
        let source = read.table();
        let auto_increment = self.source.auto_increment_of(source).ok_or_else(|| {
            Error::Message(format!(
                "refusing to import: the source reports no AUTO_INCREMENT for `{}`, so the ids \
                 that MySQL issued cannot be kept from being issued again (data-migration.md §5.1)",
                source.name()
            ))
        })?;
        let greatest = read.ids().last().copied().max(created);
        let next = next_id(greatest, auto_increment).ok_or_else(|| {
            Error::Message(format!(
                "refusing to import: the next id of `{target}` after the ids and the \
                 AUTO_INCREMENT ({auto_increment}) of `{}` does not fit a bigint \
                 (data-migration.md §5.1)",
                source.name()
            ))
        })?;
        Ok((next, auto_increment))
    }

    /// Writes `table` into the target table of its revision snapshot type
    /// and checks it, as the module documentation says.
    ///
    /// - `table`: what became of every legacy row.
    /// - `times`: for V11, the legacy values of the added rows, and how a row
    ///   read back gives its stored instants. `None` says that the step's
    ///   times are not compared with the source: a step states it, so that
    ///   leaving V11 out is a choice and not an oversight.
    /// - `reports`: the run's table reports, which gain this table's, also
    ///   when it fails.
    ///
    /// # Errors
    ///
    /// In `apply`, the first row that a rule of the target refuses, naming
    /// the table, the row and the rule. In both modes: a column that the step
    /// left unset or does not compare, a legacy table without an
    /// `AUTO_INCREMENT`, a failed check (V1, V2, V3, V4, V11), which names the
    /// columns and the first rows that differ and never a value, a registered
    /// file column that the snapshot type lacks, and any other failed
    /// statement. When V4 and V11 both fail, the error is V4's, and the
    /// report has both outcomes. A file that V7 misses is no error here: the
    /// run fails on it at its end.
    pub async fn write<A, S>(
        &self,
        table: EntityTable<A, S>,
        times: Option<TimesPlan<<A::Entity as EntityTrait>::Model>>,
        reports: &mut Vec<TableReport>,
    ) -> Result<()>
    where
        A: ActiveModelTrait + Clone + Send + Sync,
        S: RevisionSnapshot + Send + Sync,
    {
        let mut report = TableReport::new(S::ENTITY_TYPE, table.read.table(), table.read.rows());
        // Not run until V1 to V3 have passed.
        report.times = times.as_ref().map(|_| CheckOutcome::NotRun);
        // On the heap, as the values' checks below: every step's future holds
        // these, and the run's holds the steps'.
        let result = match Box::pin(self.write_table(table, &mut report)).await {
            Ok(written) => Box::pin(self.check_values::<A>(written, times, &mut report)).await,
            Err(error) => Err(error),
        };
        reports.push(report);
        result
    }

    /// Writes the join table `table` into the table of its active model, with
    /// its activity entry, and checks V1 and V4, as the module documentation says.
    ///
    /// - `table`: what became of every legacy row. The tables that it joins
    ///   are written first.
    /// - `reports`: the run's table reports, which gain this table's, also
    ///   when it fails.
    ///
    /// # Errors
    ///
    /// In `apply`, the first row that a rule of the target refuses, naming
    /// the table, the row and the rule. In both modes: a column that the step
    /// left unset or does not compare, a failed V1 or V4 and any other failed
    /// statement.
    pub async fn write_links<A>(
        &self,
        table: JoinTable<A>,
        reports: &mut Vec<TableReport>,
    ) -> Result<()>
    where
        A: ActiveModelTrait + Clone + Send + Sync,
        <A::Entity as EntityTrait>::Model: Send + Sync,
    {
        let target = A::Entity::default().table_name();
        let mut report = TableReport::join(
            target,
            table.source,
            table.source_rows,
            table.dropped.clone(),
        );
        let result = Box::pin(self.write_join_table(table, &mut report)).await;
        reports.push(report);
        result
    }

    /// [`Self::write_links`], filling `report` as it goes.
    async fn write_join_table<A>(&self, table: JoinTable<A>, report: &mut TableReport) -> Result<()>
    where
        A: ActiveModelTrait + Clone + Send + Sync,
        <A::Entity as EntityTrait>::Model: Send + Sync,
    {
        check_columns_are_compared::<A::Entity>(table.digests, report.table)?;
        let mut left_out = BTreeSet::new();
        for (batch, rows) in table.rows.chunks(BATCH_ROWS).enumerate() {
            for index in self.insert_batch(report.table, rows, report).await? {
                left_out.insert(batch * BATCH_ROWS + index);
            }
        }
        report.rows = table.rows.len() - left_out.len();
        self.record_entry(report, &ResolvedIds::new()).await?;
        let found = A::Entity::find().count(self.txn).await?;
        match verify_links(report, usize::try_from(found).map_err(Error::wrap)?) {
            Ok(checks) => report.checks = checks,
            Err(failure) => {
                report.checks = failure.checks;
                return Err(Error::msg(failure));
            }
        }
        let mut expected = ExpectedRows::new(table.digests);
        for (index, row) in table.rows.into_iter().enumerate() {
            if !left_out.contains(&index) {
                expected.insert(row.expected).map_err(Error::msg)?;
            }
        }
        let written = Written {
            expected,
            left_out: BTreeSet::new(),
        };
        self.check_values::<A>(written, None, report).await
    }

    /// Writes the one `import` activity entry of the table of `report`, from
    /// its row counts (data-migration.md §5.4).
    async fn record_entry(&self, report: &TableReport, resolved: &ResolvedIds) -> Result<()> {
        let details = import_entry_details(&ImportEntry {
            source: report.source,
            source_rows: report.source_rows,
            rows: report.rows,
            snapshot_at: self.snapshot_at,
            resolutions: self.resolutions,
            resolved,
        });
        activity_log::record(
            self.txn,
            Actor::Import,
            Entry {
                entity: Some(EntityRef::table(report.table)),
                details: Some(details),
                ..Entry::new(Action::Import)
            },
        )
        .await?;
        Ok(())
    }

    /// [`Self::write`] without the checks of the stored values, V4 and V11,
    /// filling `report` as it goes, and returning what those checks compare
    /// the table with. The rows are dropped when it returns, before the
    /// read-back takes memory of its own.
    async fn write_table<A, S>(
        &self,
        table: EntityTable<A, S>,
        report: &mut TableReport,
    ) -> Result<Written>
    where
        A: ActiveModelTrait + Clone + Send + Sync,
        S: RevisionSnapshot + Send + Sync,
    {
        let EntityTable {
            read,
            digests,
            rows,
            originals,
            refused,
            dropped,
            merged,
            created,
            mut exempted,
            resolved,
        } = table;
        let target = S::ENTITY_TYPE;
        check_columns_are_compared::<A::Entity>(digests, target)?;
        let owners = snapshot_owners(FILE_OWNERS, target, S::FIELDS).map_err(Error::msg)?;
        report.files = (!owners.is_empty()).then(TableFiles::default);
        report.dropped = dropped.keys().copied().collect();
        report.merged = merged;
        let mut left_out = BTreeSet::new();
        for (id, rule) in refused {
            let id = id.get().into();
            self.refuse_row(target, RowKey::id(id), rule, report)?;
            left_out.insert(id);
        }

        for batch in rows.chunks(BATCH_ROWS) {
            for index in self.insert_batch(target, batch, report).await? {
                left_out.insert(batch[index].id.get().into());
            }
        }
        let written: Vec<(i64, &S)> = rows
            .iter()
            .map(|row| (i64::from(row.id.get()), &row.snapshot))
            .filter(|(id, _)| !left_out.contains(id))
            .collect();
        report.rows = written.len();
        report.created = created
            .iter()
            .filter(|(id, _)| !left_out.contains(id))
            .map(|(id, defect)| (*id, *defect))
            .collect();
        // Only now, because the database may have refused an exempted row.
        let refused_keys: BTreeSet<&RowKey> = report.refused.iter().map(|row| &row.key).collect();
        exempted.retain(|row| !refused_keys.contains(&row.key));
        report.exempted = exempted;
        let records: Vec<ImportedRecord<'_, S>> = written
            .iter()
            .map(|&(id, snapshot)| ImportedRecord {
                entity_id: id,
                original: originals.get(&id),
                imported: snapshot,
            })
            .collect();
        for batch in records.chunks(BATCH_ROWS) {
            revisions::append_imported(self.txn, batch).await?;
        }

        self.record_entry(report, &resolved).await?;

        let (next, auto_increment) =
            self.next_id_after(&read, created.keys().next_back().copied(), target)?;
        let sequence = restart_sequence(self.txn, target, next).await?;
        let read_back = next_of(self.txn, &sequence).await?;
        report.next_id = Some(read_back);

        let checked = verify_table(&TableState {
            table: target,
            source: &read,
            dropped: &dropped,
            created: &created,
            refused: &left_out,
            auto_increment,
            target_ids: &target_ids(self.txn, target).await?,
            next_id: read_back,
        });
        match checked {
            Ok(checks) => report.checks = checks,
            Err(failure) => {
                report.checks = failure.checks;
                return Err(Error::msg(failure));
            }
        }
        if !owners.is_empty() {
            report.files = Some(self.check_files(&owners, &written)?);
        }
        let mut expected = ExpectedRows::new(digests);
        for row in rows {
            if !left_out.contains(&row.id.get().into()) {
                expected.insert(row.expected).map_err(Error::msg)?;
            }
        }
        Ok(Written { expected, left_out })
    }

    /// V4, and V11 for a table with `times`: reads every row of the table
    /// back once and compares it with what the step expected and with the
    /// legacy times. Both checks run before either fails the table, so the
    /// report has the outcome of each.
    ///
    /// - `written`: what V4 expects of the written rows, and the rows that
    ///   were not written.
    /// - `times`: the legacy times of every row that the step added.
    /// - `report`: the table's report, which gains the outcomes.
    async fn check_values<A>(
        &self,
        written: Written,
        times: Option<TimesPlan<<A::Entity as EntityTrait>::Model>>,
        report: &mut TableReport,
    ) -> Result<()>
    where
        A: ActiveModelTrait,
    {
        let Written { expected, left_out } = written;
        let (found, instants) = read_back::<A::Entity>(
            self.txn,
            expected.table(),
            times.as_ref().map(|plan| plan.found),
        )
        .await?;
        let digests = verify_digests(&expected, &found);
        let times = times.map(|TimesPlan { mut expected, .. }| {
            expected.retain(|id| !left_out.contains(&id));
            verify_times(report.table, &expected, &instants)
        });
        if let Some(times) = &times {
            report.times = Some(
                times
                    .as_ref()
                    .map_or(CheckOutcome::Failed, |passed| *passed),
            );
        }
        match digests {
            Ok(digests) => report.digests = digests,
            Err(failure) => {
                report.digests = failure.digests.clone();
                return Err(Error::msg(failure));
            }
        }
        times.transpose().map_err(Error::msg)?;
        Ok(())
    }

    /// V7: looks up every file that the `written` rows name in the columns
    /// `owners`. The look-ups block the thread, as the path checks before the
    /// run do: the task's process serves nothing else.
    fn check_files<S: RevisionSnapshot>(
        &self,
        owners: &[FileOwner],
        written: &[(i64, &S)],
    ) -> Result<TableFiles> {
        let mut checked = 0;
        let mut missing = Vec::new();
        for (id, snapshot) in written {
            let snapshot = snapshot_object(*snapshot).map_err(Error::msg)?;
            for file in stored_files(owners, &snapshot) {
                checked += 1;
                let found = file
                    .path
                    .map_err(FileProblem::NoFileName)
                    .and_then(|path| files::look_up(self.storage_root, &path));
                if let Err(problem) = found {
                    missing.push(MissingFile {
                        key: RowKey::id(*id),
                        owner: file.owner,
                        problem,
                    });
                }
            }
        }
        Ok(TableFiles::new(checked, missing))
    }

    /// Records the refusal of row `key` of `table` by `rule` in `report`, and
    /// stops an `apply` run there.
    fn refuse_row(
        &self,
        table: &'static str,
        key: RowKey,
        rule: TargetRule,
        report: &mut TableReport,
    ) -> Result<()> {
        let refusal = RowRefusal { table, key, rule };
        let stop = match self.mode {
            Mode::Apply => Err(Error::Message(refusal.stop_message())),
            Mode::DryRun => Ok(()),
        };
        report.refused.push(refusal);
        stop
    }

    /// Inserts `batch` into `table`, row by row when the batch as a whole
    /// fails, and returns the positions in `batch` of the rows that a dry run
    /// left out.
    async fn insert_batch<R>(
        &self,
        table: &'static str,
        batch: &[R],
        report: &mut TableReport,
    ) -> Result<Vec<usize>>
    where
        R: InsertRow + Sync,
    {
        for row in batch {
            check_every_column_is_set(table, &row.key(), row.row())?;
        }
        let rows: Vec<R::Row> = batch.iter().map(|row| row.row().clone()).collect();
        if insert_in_savepoint(self.txn, rows).await?.is_none() {
            return Ok(Vec::new());
        }
        // Some row of the batch is refused: find every one.
        let mut left_out = Vec::new();
        for (index, row) in batch.iter().enumerate() {
            let Some(error) = insert_in_savepoint(self.txn, vec![row.row().clone()]).await? else {
                continue;
            };
            let key = row.key();
            let Some(rule) = refusing_rule(&error) else {
                // Not a rule of the target: the statement itself failed, so
                // no mode goes on.
                return Err(Error::Message(format!(
                    "writing `{table}` {key} failed: {error}"
                )));
            };
            self.refuse_row(table, key, rule, report)?;
            left_out.push(index);
        }
        Ok(left_out)
    }
}

/// What the checks of the stored values compare a written table with.
struct Written {
    /// What V4 expects the table to hold: the cells of every row that was
    /// written.
    expected: ExpectedRows,
    /// The ids of the legacy rows that were not written, refused by the step
    /// or left out by a dry run, which V11 does not expect either. A join
    /// table, which has no times, has none here.
    left_out: BTreeSet<i64>,
}

/// Refuses a step whose [`DigestedTable`] does not name exactly the columns
/// and the key of the target table, before anything is written: V4 would
/// leave a column out without a word, such as one that a migration added
/// after the step was written.
fn check_columns_are_compared<E: EntityTrait>(
    digests: &DigestedTable,
    table: &'static str,
) -> Result<()> {
    let key: Vec<&str> = E::PrimaryKey::iter()
        .map(|column| column.as_str())
        .collect();
    let columns: Vec<&str> = E::Column::iter().map(|column| column.as_str()).collect();
    digests
        .check_columns(table, &key, &columns)
        .map_err(Error::msg)
}

/// Refuses a row with a column that the step did not set, which the
/// database's default would fill in (data-migration.md §4.3).
fn check_every_column_is_set<A: ActiveModelTrait>(
    table: &'static str,
    key: &RowKey,
    row: &A,
) -> Result<()> {
    match <A::Entity as EntityTrait>::Column::iter().find(|column| row.is_not_set(*column)) {
        None => Ok(()),
        Some(column) => Err(Error::Message(format!(
            "the import step of `{table}` leaves the column `{}` of {key} unset: set every \
             column explicitly, NULL included (data-migration.md §4.3)",
            column.as_str()
        ))),
    }
}

/// Inserts `rows` in a savepoint of `txn`. A failed insert is rolled back to
/// the savepoint, which leaves `txn` usable, and its error is returned as
/// `Some`.
///
/// # Errors
///
/// The savepoint cannot be made, released or rolled back to: the connection
/// is gone.
async fn insert_in_savepoint<A>(txn: &DatabaseTransaction, rows: Vec<A>) -> Result<Option<DbErr>>
where
    A: ActiveModelTrait + Send + Sync,
{
    // A transaction begun on a transaction is a savepoint.
    let savepoint = txn.begin().await?;
    match A::Entity::insert_many(rows)
        .exec_without_returning(&savepoint)
        .await
    {
        Ok(_) => {
            savepoint.commit().await?;
            Ok(None)
        }
        Err(error) => {
            if let Err(rollback) = savepoint.rollback().await {
                // The insert's error is the one to fix.
                tracing::error!(%rollback, "the failed insert's savepoint could not be rolled back");
                return Err(error.into());
            }
            Ok(Some(error))
        }
    }
}

/// The rule of the target behind `error`, or `None` when it is no constraint
/// refusal. Only names are taken from it: PostgreSQL's detail line quotes the
/// refused row.
fn refusing_rule(error: &DbErr) -> Option<TargetRule> {
    let (DbErr::Exec(RuntimeErr::SqlxError(error)) | DbErr::Query(RuntimeErr::SqlxError(error))) =
        error
    else {
        return None;
    };
    let error = error
        .as_database_error()?
        .try_downcast_ref::<SqlxPostgresError>()?;
    TargetRule::from_sqlstate(error.code(), error.constraint(), error.column())
}

/// Makes the identity sequence of `table`'s `id` give `next` next, and
/// returns the sequence's name, quoted where it needs it. Undone when `txn`
/// rolls back.
async fn restart_sequence(
    txn: &DatabaseTransaction,
    table: &'static str,
    next: i64,
) -> Result<String> {
    let sequence = sequence_of(txn, table).await?;
    // DDL takes no bound values; the name is the server's own, quoted, and
    // the value a number.
    txn.execute_unprepared(&format!("ALTER SEQUENCE {sequence} RESTART WITH {next}"))
        .await?;
    Ok(sequence)
}

/// The id that the identity sequence of `table`'s `id` gives next, read
/// without taking it, for V3 of a table that the import does not write.
///
/// - `txn`: the import's transaction.
/// - `table`: the target table.
///
/// # Errors
///
/// A table without such a sequence, and a failed read.
pub async fn next_sequence_id(txn: &DatabaseTransaction, table: &'static str) -> Result<i64> {
    next_of(txn, &sequence_of(txn, table).await?).await
}

/// The name of the identity sequence of `table`'s `id`, quoted where it needs
/// it.
async fn sequence_of(txn: &DatabaseTransaction, table: &'static str) -> Result<String> {
    let sequence: Option<String> = txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_get_serial_sequence($1, 'id')",
            [table.into()],
        ))
        .await?
        .ok_or_else(|| Error::string("pg_get_serial_sequence returned no row"))?
        .try_get_by_index(0)?;
    sequence.ok_or_else(|| {
        Error::Message(format!(
            "refusing to import: `{table}`.`id` has no identity sequence (data-migration.md §5.1)"
        ))
    })
}

/// The value that `sequence` gives next, read without taking it.
async fn next_of(txn: &DatabaseTransaction, sequence: &str) -> Result<i64> {
    Ok(txn
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT last_value + CASE WHEN is_called THEN 1 ELSE 0 END FROM {sequence}"),
        ))
        .await?
        .ok_or_else(|| Error::string("the read of an identity sequence returned no row"))?
        .try_get_by_index(0)?)
}

/// The ids of every row of `table`, in order.
async fn target_ids(txn: &DatabaseTransaction, table: &'static str) -> Result<Vec<i64>> {
    txn.query_all_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT id FROM \"{table}\" ORDER BY id"),
    ))
    .await?
    .iter()
    .map(|row| Ok(row.try_get_by_index(0)?))
    .collect()
}
