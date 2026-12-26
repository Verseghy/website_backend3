//! The generated `public_read_counts` entity and the counter behind it: the
//! public reads per day, post and page (ADR 0019 §6, public-api.md §15,
//! parity NEW-13).
//!
//! [`ReadCounts`] is the process's counts in memory. A counted read is one
//! increment there ([`ReadCounts::count_read`]), and [`ReadCounts::flush`]
//! adds what has gathered to the table. `crate::domain::read_count` has the
//! rule of what is counted, the day of a read and the bound of the memory;
//! `crate::controllers::v1::read_count` counts, and
//! `crate::workers::read_count_flush` flushes, every minute and at the end of
//! the server.
//!
//! **What a read costs.** The conversion of the instant to its Budapest day,
//! one lock of a mutex, a search in a sorted map and an addition: 0.2 to 0.3
//! microseconds together, measured in an optimised build with 615 keys and
//! with a full map, whatever the database does. The lock is never held across
//! an `await` or during a statement. A flush moves the whole
//! map out under it, which takes as long as one count, and writes from what it
//! took. Only a flush that failed holds it longer, to add its counts to the
//! newer ones: the smaller of the two maps is added to the larger, which takes
//! a few milliseconds when both are full and usually microseconds. Nothing
//! that runs under the lock can panic, and a poisoned lock is used all the
//! same: what it protects is numbers, which are whole after every step, and a
//! public answer must never fail on them.
//!
//! **One additive statement.** A flush writes at most [`BATCH_KEYS`] rows with
//! one `INSERT ... ON CONFLICT ... DO UPDATE SET reads = reads +
//! excluded.reads`, so any number of processes add to the same row, in any
//! order, and none reads before it writes. PostgreSQL locks the rows in the
//! order in which the statement reaches them, so every process inserts them
//! in the order of the primary key and two of them never wait for each other
//! in a circle. A normal minute is one batch. Only after a long time without
//! the database are there more, and then each batch is a transaction of its
//! own, so that a slow server takes the backlog in parts rather than timing
//! out on it as a whole, again and again.
//!
//! **A flush never loses counts.** What a batch did not write goes back into
//! memory, also when the flush is dropped or panics halfway (`Taken`). In one
//! case the counts may then be added twice: when the connection breaks, or the
//! time runs out, after PostgreSQL committed the batch and before its answer
//! arrived. Nobody can tell that from a commit that never happened. The
//! counts go back in both cases, because the failures that wrote nothing (a
//! database that is away, read-only or locked) are the usual ones and last for
//! minutes, while the other needs a break in the milliseconds of one commit.
//! It adds one interval of one process to a number that is no exact count to
//! begin with: the website fetches a post twice for most views and crawlers
//! count (public-api.md §15, "Meaning").
//!
//! **What reads the table** is the dashboard alone ([`most_read`], ADR 0019
//! §6). A row outlives its record, so that read starts from the records that
//! the public website shows and finds their counts, and a counted id without
//! such a record never reaches it.

use std::{
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{DateTime, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, DbErr, FromQueryResult, IntoSimpleExpr,
    JoinType, Order, QueryFilter, QueryOrder, QuerySelect, Select, Statement, TransactionTrait,
    entity::prelude::*,
};
use tokio::time::{Instant, timeout, timeout_at};

pub use super::_entities::public_read_counts::{ActiveModel, Column, Entity, Model};
use crate::{
    domain::{
        dashboard::{
            LARGEST_READS, MOST_READ_ROWS, MostRead, RecordReads,
            days::{LastDays, ReadPeriods},
        },
        database_failure::{DatabaseFailure, FailureKind},
        read_count::{MAX_KEYS, PendingReads, ReadDay, ReadKey, Resource},
    },
    models::{database_failure, list_page},
};

/// The `public_read_counts` entity, under the name Loco's generated models
/// use.
pub type PublicReadCounts = Entity;

/// No save hooks: [`ReadCounts::flush`] is the one writer of the rows, with
/// SQL of its own.
impl ActiveModelBehavior for ActiveModel {}

/// How many rows one statement writes at most: more than a day's published
/// posts and pages, so that a normal flush is one statement.
pub const BATCH_KEYS: usize = 1_000;

/// Adds a batch, whose columns are the four arrays. The rows are inserted in
/// the order of the primary key, whatever plan PostgreSQL picks for the
/// arrays (the module documentation says why).
const ADD: &str = "INSERT INTO public_read_counts AS counts (day, resource, resource_id, reads) \
     SELECT day, resource, resource_id, reads \
     FROM unnest($1::timestamptz[], $2::text[], $3::bigint[], $4::bigint[]) \
     AS batch (day, resource, resource_id, reads) \
     ORDER BY day, resource, resource_id \
     ON CONFLICT (day, resource, resource_id) \
     DO UPDATE SET reads = counts.reads + excluded.reads";

/// How long a flush may take, so that it neither keeps a connection from the
/// requests for long nor holds up the end of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlushLimits {
    /// How long a batch waits for a connection of the pool, with the `BEGIN`
    /// of its transaction.
    pub connection: Duration,
    /// How long PostgreSQL runs a batch's statement, its waits for locks
    /// included, before it cancels it (`statement_timeout`), in whole
    /// milliseconds, at least one.
    ///
    /// The limits on this side do not free a connection by themselves: when
    /// a query is dropped, sqlx keeps its connection until the server has
    /// answered (`models::job_queue::jobs_by_status`).
    pub statement: Duration,
    /// How long the whole flush takes, over all of its batches.
    pub whole: Duration,
}

/// What a flush wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flushed {
    /// How many rows it added to: records on a day.
    pub keys: usize,
    /// How many reads it added.
    pub reads: i64,
    /// How many reads were left out since the last flush that succeeded,
    /// because the memory was full (`domain::read_count::MAX_KEYS`).
    pub left_out: i64,
}

/// Why a flush stopped. Two values are equal when a log reader would call
/// them the same cause.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlushFailure {
    /// No connection within [`FlushLimits::connection`]: all of the pool's are
    /// in use, or the database cannot be reached.
    #[error("no database connection in time")]
    NoConnection,
    /// The flush reached [`FlushLimits::whole`].
    #[error("the database did not finish in time")]
    TooSlow,
    /// The database refused a statement, or the connection failed.
    #[error("{0}")]
    Database(DatabaseFailure),
}

/// A flush that did not write everything. What is left is back in memory.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reads} public reads were not written: {failure}")]
pub struct NotWritten {
    /// Why.
    pub failure: FlushFailure,
    /// How many reads went back into memory.
    pub reads: i64,
}

/// The public reads that this process counted and has not written yet.
/// Clones share the counts. `App::after_context` stores one in the shared
/// store.
#[derive(Debug, Clone)]
pub struct ReadCounts(Arc<Mutex<PendingReads>>);

impl Default for ReadCounts {
    /// No reads, with room for [`MAX_KEYS`] keys.
    fn default() -> Self {
        Self::with_room(MAX_KEYS)
    }
}

impl ReadCounts {
    /// No reads, with room for `room` keys.
    ///
    /// - `room`: how many keys wait at most, a key being one record on one
    ///   day. The application takes [`MAX_KEYS`] ([`Self::default`]).
    #[must_use]
    pub fn with_room(room: usize) -> Self {
        Self(Arc::new(Mutex::new(PendingReads::new(room))))
    }

    /// Counts one read. It cannot fail, waits for no I/O and writes nothing
    /// to the database.
    ///
    /// - `now`: the instant of the read, from the application's clock. Its
    ///   Budapest day is the day that the read belongs to, whenever it is
    ///   written.
    /// - `resource`: the kind of the record, as
    ///   `domain::read_count::counted` gave it.
    /// - `id`: the record's id.
    pub fn count_read(&self, now: DateTime<Utc>, resource: Resource, id: i64) {
        // Before the lock: the conversion needs nothing that it protects.
        let day = ReadDay::of(now);
        let mut pending = self.lock();
        match day {
            Ok(day) => pending.count(ReadKey { day, resource, id }),
            // A clock past 2099. The flush says how many reads it left out.
            Err(_) => pending.leave_out(),
        }
    }

    /// Adds every waiting count to `public_read_counts`, batch by batch, and
    /// puts back what it could not write. Without a waiting count it asks for
    /// no connection.
    ///
    /// - `db`: the application's pool. Each batch takes one connection and
    ///   gives it back after its transaction.
    /// - `limits`: how long it may take.
    ///
    /// # Errors
    ///
    /// [`NotWritten`] at the first batch that fails. The batches before it
    /// are written, and the rest of the counts waits for the next flush.
    pub async fn flush(
        &self,
        db: &DatabaseConnection,
        limits: FlushLimits,
    ) -> Result<Flushed, NotWritten> {
        let deadline = Instant::now() + limits.whole;
        let mut taken = self.take();
        let mut flushed = Flushed::default();
        loop {
            let batch = taken.reads.batch(BATCH_KEYS);
            if batch.is_empty() {
                break;
            }
            let written = timeout_at(deadline, add(db, &batch, limits)).await;
            if let Err(failure) = written.unwrap_or(Err(FlushFailure::TooSlow)) {
                // `taken` puts the counts back when it is dropped here.
                return Err(NotWritten {
                    failure,
                    reads: taken.reads.reads(),
                });
            }
            taken.reads.written(&batch);
            flushed.keys += batch.len();
            flushed.reads = batch
                .iter()
                .fold(flushed.reads, |sum, (_, reads)| sum.saturating_add(*reads));
        }
        // Reported now, so it does not go back.
        flushed.left_out = mem::replace(&mut taken.reads, PendingReads::new(0)).left_out();
        Ok(flushed)
    }

    /// Moves the counts out of the memory, into a guard that puts them back.
    fn take(&self) -> Taken<'_> {
        Taken {
            reads: self.lock().take(),
            counts: self,
        }
    }

    /// The counts, whether or not a thread panicked while it held the lock.
    fn lock(&self) -> MutexGuard<'_, PendingReads> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The counts that a flush took and has not written. Dropping it puts them
/// back, so an error, a panic and a flush that is dropped halfway all lose
/// nothing.
struct Taken<'a> {
    counts: &'a ReadCounts,
    reads: PendingReads,
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        if !self.reads.is_empty() {
            let reads = mem::replace(&mut self.reads, PendingReads::new(0));
            self.counts.lock().put_back(reads);
        }
    }
}

/// Adds one batch in a transaction of its own.
///
/// - `db`: the application's pool.
/// - `batch`: at most [`BATCH_KEYS`] counts, sorted by their keys.
/// - `limits`: the limits of the connection and of the statement.
///
/// # Errors
///
/// [`FlushFailure`]; the batch is then rolled back, but for the unknown
/// outcome of a commit whose answer got lost (the module documentation).
async fn add(
    db: &DatabaseConnection,
    batch: &[(ReadKey, i64)],
    limits: FlushLimits,
) -> Result<(), FlushFailure> {
    let transaction = timeout(limits.connection, db.begin())
        .await
        .map_err(|_| FlushFailure::NoConnection)?
        .map_err(|error| failed(&error))?;
    // `SET` takes no bind parameters; the value is an integer made here. 0
    // would turn the limit off, so the smallest is 1.
    let millis = limits.statement.as_millis().clamp(1, i32::MAX as u128);
    let run = async {
        transaction
            .execute_unprepared(&format!("SET LOCAL statement_timeout = {millis}"))
            .await?;
        transaction.execute_raw(statement(batch)).await?;
        transaction.commit().await
    };
    // On an error the transaction is dropped, which queues its rollback.
    run.await.map_err(|error| failed(&error))
}

/// The statement [`ADD`] with the columns of `batch`.
fn statement(batch: &[(ReadKey, i64)]) -> Statement {
    let days: Vec<DateTime<Utc>> = batch.iter().map(|(key, _)| key.day.midnight()).collect();
    let resources: Vec<String> = batch
        .iter()
        .map(|(key, _)| key.resource.name().to_owned())
        .collect();
    let ids: Vec<i64> = batch.iter().map(|(key, _)| key.id).collect();
    let reads: Vec<i64> = batch.iter().map(|(_, reads)| *reads).collect();
    Statement::from_sql_and_values(
        DbBackend::Postgres,
        ADD,
        [days.into(), resources.into(), ids.into(), reads.into()],
    )
}

/// What `error` was, without the server's report (ADR 0023 §9, "Logs").
fn failed(error: &DbErr) -> FlushFailure {
    FlushFailure::Database(
        database_failure::in_chain(error)
            .unwrap_or_else(|| DatabaseFailure::unreported(FailureKind::Orm)),
    )
}

/// How often a record was read on the counted days, for the order: `numeric`, so it
/// has no bound.
const READS_SQL: &str = "SUM(public_read_counts.reads)";

/// The same as the answer shows it: at most `$1`, which is
/// [`LARGEST_READS`], and so always a `bigint`.
const SHOWN_READS_SQL: &str = "LEAST(SUM(public_read_counts.reads), $1)::bigint";

/// The records that `visible` selects and that the public API was asked for
/// most in the periods (ADR 0019 §6, public-api.md §15), those with the most
/// reads first: then by title in the Hungarian alphabet (ADR 0020 §4), then by
/// id, so that a tie always has the same order.
///
/// - `db`: the pool; the two periods are read in one snapshot, so that no
///   record has more reads in the shorter one than in the longer one.
/// - `resource`: the kind of the records, as the counter names it.
/// - `visible`: the records that the public website shows now, such as
///   `posts::Model::find_live_visible()`. A count of any other id is left out,
///   whether its record is a draft, hidden, in the trash or gone, and the next
///   record takes its place.
/// - `id`: the id column of the records' table.
/// - `title`: its title column.
/// - `periods`: the days to add up, from the app clock's "now".
///
/// A record without a read in a period is not in its list. The primary key
/// begins with the day, so a period is one range of the index.
///
/// # Errors
///
/// A database error.
pub async fn most_read<E>(
    db: &DatabaseConnection,
    resource: Resource,
    visible: Select<E>,
    id: E::Column,
    title: E::Column,
    periods: ReadPeriods,
) -> ModelResult<MostRead>
where
    E: EntityTrait,
{
    let txn = list_page::begin_snapshot(db).await?;
    let short = ranking(&txn, resource, visible.clone(), id, title, periods.short).await?;
    let long = ranking(&txn, resource, visible, id, title, periods.long).await?;
    // A read-only transaction has nothing to keep; the commit ends it.
    txn.commit().await?;
    Ok(MostRead { short, long })
}

/// The list of one period of [`most_read`].
///
/// - `db`: the snapshot to read in.
/// - `resource`, `visible`, `id`, `title`: as for [`most_read`].
/// - `days`: the days to add up.
async fn ranking<C, E>(
    db: &C,
    resource: Resource,
    visible: Select<E>,
    id: E::Column,
    title: E::Column,
    days: LastDays,
) -> ModelResult<Vec<RecordReads>>
where
    C: ConnectionTrait,
    E: EntityTrait,
{
    let counts = E::belongs_to(Entity).from(id).to(Column::ResourceId).into();
    let rows = visible
        .join(JoinType::InnerJoin, counts)
        .filter(Column::Resource.eq(resource.name()))
        .filter(Column::Day.gte(days.from()))
        .filter(Column::Day.lt(days.until()))
        .select_only()
        .column_as(id, "id")
        .column_as(title, "title")
        .expr_as(
            Expr::cust_with_values(SHOWN_READS_SQL, [LARGEST_READS]),
            "reads",
        )
        .group_by(id)
        .group_by(title)
        .order_by(Expr::cust(READS_SQL), Order::Desc)
        .order_by(
            Expr::cust_with_expr("$1 COLLATE hu_icu", title.into_simple_expr()),
            Order::Asc,
        )
        .order_by_asc(id)
        .limit(MOST_READ_ROWS)
        .into_model::<ReadsRow>()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| RecordReads {
            id: row.id,
            title: row.title,
            reads: row.reads,
        })
        .collect())
}

/// One record of a [`ranking`] as the database groups it.
#[derive(Debug, FromQueryResult)]
struct ReadsRow {
    /// The record's id.
    id: i64,
    /// Its title.
    title: String,
    /// Its reads, at most [`LARGEST_READS`].
    reads: i64,
}

#[cfg(test)]
mod tests {
    use std::{panic, thread};

    use super::*;

    // What needs a database, the statement and the limits among it, is in
    // tests/models/public_read_counts.rs.

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("an instant")
    }

    /// The counts as (resource, id, reads), in the order of the keys.
    fn waiting(counts: &ReadCounts) -> Vec<(&'static str, i64, i64)> {
        let pending = counts.lock();
        pending
            .batch(usize::MAX)
            .into_iter()
            .map(|(key, reads)| (key.resource.name(), key.id, reads))
            .collect()
    }

    #[test]
    fn clones_count_together_from_many_threads() {
        let counts = ReadCounts::default();
        let now = instant("2027-01-15T12:00:00Z");
        thread::scope(|scope| {
            for thread in 0..8 {
                let counts = counts.clone();
                scope.spawn(move || {
                    for _ in 0..500 {
                        counts.count_read(now, Resource::Post, 7);
                        counts.count_read(now, Resource::Page, thread);
                    }
                });
            }
        });
        let mut expected: Vec<_> = (0..8).map(|id| ("page", id, 500)).collect();
        expected.push(("post", 7, 4000));
        assert_eq!(waiting(&counts), expected);
    }

    #[test]
    fn what_a_flush_took_comes_back_when_it_is_dropped_and_adds_up() {
        let counts = ReadCounts::default();
        let now = instant("2027-01-15T12:00:00Z");
        counts.count_read(now, Resource::Post, 1);
        counts.count_read(now, Resource::Post, 1);
        counts.count_read(now, Resource::Post, 2);
        let mut taken = counts.take();
        assert_eq!(waiting(&counts), [], "a read waits for no flush");
        counts.count_read(now, Resource::Post, 1);
        // One key was written before the flush failed.
        let batch = taken.reads.batch(1);
        taken.reads.written(&batch);
        counts.count_read(now, Resource::Post, 2);
        drop(taken);
        assert_eq!(waiting(&counts), [("post", 1, 1), ("post", 2, 2)]);
    }

    #[test]
    fn a_poisoned_lock_counts_on() {
        let counts = ReadCounts::default();
        let now = instant("2027-01-15T12:00:00Z");
        counts.count_read(now, Resource::Post, 1);
        let poisoned = panic::catch_unwind(panic::AssertUnwindSafe(|| {
            let _lock = counts.lock();
            panic!("a panic of this test, on purpose");
        }));
        assert!(poisoned.is_err() && counts.0.is_poisoned());
        counts.count_read(now, Resource::Post, 1);
        assert_eq!(waiting(&counts), [("post", 1, 2)]);
    }

    #[test]
    fn a_read_without_a_day_is_left_out_and_not_lost_from_sight() {
        let counts = ReadCounts::default();
        counts.count_read(instant("2100-06-01T12:00:00Z"), Resource::Post, 1);
        assert_eq!(waiting(&counts), []);
        assert_eq!(counts.lock().left_out(), 1);
    }

    #[test]
    fn a_failure_names_its_cause_and_nothing_of_the_rows() {
        let refused =
            FlushFailure::Database(DatabaseFailure::reported(Some("25006"), None, None, None));
        assert_eq!(
            NotWritten {
                failure: refused,
                reads: 12
            }
            .to_string(),
            "12 public reads were not written: server_error (SQLSTATE 25006)"
        );
        assert_eq!(
            failed(&DbErr::Custom("a text that no log line gets".to_owned())),
            FlushFailure::Database(DatabaseFailure::unreported(FailureKind::Orm))
        );
    }
}
