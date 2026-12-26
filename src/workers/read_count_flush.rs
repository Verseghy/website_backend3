//! Writing the public read counts from memory to the database (ADR 0019 §6,
//! public-api.md §15, parity NEW-13): every [`FLUSH_INTERVAL`] while the server
//! runs, and once more at its end.
//!
//! Not a worker of the job queue. The counts live in the memory of the process
//! that answers the requests, so no other process could write them, and a job
//! a minute would cost more than the write. It is a loop beside the two servers
//! of `App::serve`, in the same task (`crate::app::serve_until`), never
//! `tokio::spawn` (ADR 0008 "Enforcement", ADR 0016 §3): it starts and ends
//! with the server. A process that serves nothing (the worker alone, a task, a
//! `db` command) has no loop, and nothing to write.
//!
//! **It never holds up or ends the server.** The loop awaits the database, and
//! while it does the servers go on. A flush has the limits of [`FLUSH_LIMITS`]
//! and takes one connection of the pool: with none free it gives up after a
//! second, behind the requests that waited before it, and with one it keeps it
//! for the few milliseconds of one statement, and for the statement's own limit
//! at worst. The readiness probe and the requests have the other connections. A
//! failed flush is a line in the log and a number in `/metrics`, never an error
//! of the server, and so is one that panics.
//!
//! **At the end.** The servers stop first: `serve_until` tells the loop to stop
//! only when both have answered their open requests, so the last flush has
//! their reads too. A flush that is running then ends by itself, and the last
//! one follows. Together they take at most twice [`FlushLimits::whole`], 8
//! seconds, when the database hangs. On a database that is read-only or gone
//! they take no longer than the refusal, or the second for a connection. After
//! them `App::serve` waits up to 5 seconds for the log lines. These 13 seconds
//! at worst leave more than half of the 30 seconds that the kubelet gives a pod
//! by default to the open requests before them and to a running job after them,
//! for which Loco waits. What the last flush could not write is lost,
//! which the log says. A process that is killed loses the same: at most the
//! reads since its last flush that succeeded, one interval while the database
//! takes writes (ADR 0019 §6).
//!
//! **What the log says.** A database that is away fails a flush a minute, for
//! as long as it is away, and the counts just wait. So a failure is logged when
//! its cause is another than that of the flush before it, and the next flush
//! that succeeds says how many had failed. Every failure counts in
//! `backend3_read_count_flush_failures_total`, and the last flush always logs
//! its failure, because that one loses reads. The lines name the cause by its
//! kind and SQLSTATE, as `controllers::error` does, and never a record.

use std::{panic::AssertUnwindSafe, time::Duration};

use futures_util::FutureExt as _;
use prometheus_client::{metrics::counter::Counter, registry::Registry};
use sea_orm::DatabaseConnection;

use crate::{
    domain::database_failure::Sqlstate,
    models::public_read_counts::{FlushFailure, FlushLimits, Flushed, NotWritten, ReadCounts},
};

/// The time between two flushes (ADR 0019 §6), counted from the end of one to
/// the start of the next. A constant and not a setting: the ADR decides it, and
/// no environment needs another.
pub const FLUSH_INTERVAL: Duration = Duration::from_secs(60);

/// The limits of a flush of the running server. A normal flush is one batch,
/// whose statement PostgreSQL ends before the flush gives up, so that the
/// connection is free again by then. When a longer flush is cut off within a
/// later batch, its connection is free again at that statement's limit. 1,000
/// rows, the most that one statement writes, take a fraction of a second.
pub const FLUSH_LIMITS: FlushLimits = FlushLimits {
    connection: Duration::from_secs(1),
    statement: Duration::from_secs(2),
    whole: Duration::from_secs(4),
};

/// The metric `backend3_read_count_flush_failures_total`. Clones share the
/// count.
#[derive(Debug, Clone, Default)]
pub struct FlushFailures(Counter);

impl FlushFailures {
    /// Registers the metric on `registry` and returns its handle.
    ///
    /// - `registry`: the application's registry, still being built in
    ///   `App::after_context`.
    #[must_use]
    pub fn register(registry: &mut Registry) -> Self {
        let failures = Self::default();
        registry.register(
            "backend3_read_count_flush_failures",
            "Flushes of the public read counts that did not write everything; the counts wait \
             in memory and the next flush adds them",
            failures.0.clone(),
        );
        failures
    }
}

/// Why a flush failed, for the log: two equal causes in a row are one line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cause {
    /// The flush returned a failure.
    Failed(FlushFailure),
    /// The flush panicked, which is a bug; the panic has its own line.
    Panicked,
}

impl Cause {
    /// The name of the kind of failure in the log line. A log search matches
    /// on it, so a name never changes.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Failed(FlushFailure::NoConnection) => "no_connection",
            Self::Failed(FlushFailure::TooSlow) => "too_slow",
            Self::Failed(FlushFailure::Database(failure)) => failure.kind.name(),
            Self::Panicked => "panic",
        }
    }

    /// The SQLSTATE of a refusal by the server.
    fn sqlstate(&self) -> Option<&str> {
        match self {
            Self::Failed(FlushFailure::Database(failure)) => {
                failure.sqlstate.as_ref().map(Sqlstate::as_str)
            }
            _ => None,
        }
    }
}

/// The failures since the last flush that succeeded.
#[derive(Debug, Default)]
struct Trouble {
    /// How many flushes in a row have failed.
    failures: u64,
    /// The cause of the last of them.
    cause: Option<Cause>,
}

/// The loop that writes the read counts (the module documentation).
#[derive(Debug)]
pub struct ReadCountFlush {
    db: DatabaseConnection,
    counts: ReadCounts,
    failures: FlushFailures,
    interval: Duration,
    limits: FlushLimits,
}

impl ReadCountFlush {
    /// The loop over `counts`.
    ///
    /// - `db`: the application's pool.
    /// - `counts`: the counts that the requests add to.
    /// - `failures`: the metric of the failed flushes.
    /// - `interval`: the time between two flushes: [`FLUSH_INTERVAL`], or less
    ///   in a test.
    /// - `limits`: how long a flush may take: [`FLUSH_LIMITS`], or others in a
    ///   test.
    #[must_use]
    pub const fn new(
        db: DatabaseConnection,
        counts: ReadCounts,
        failures: FlushFailures,
        interval: Duration,
        limits: FlushLimits,
    ) -> Self {
        Self {
            db,
            counts,
            failures,
            interval,
            limits,
        }
    }

    /// Flushes every interval until `stop` resolves, and then once more.
    ///
    /// - `stop`: resolves when no request is being answered any more.
    ///
    /// It returns within twice the limit of a flush after `stop`. A flush that
    /// is running when `stop` resolves is not cut off: dropping it halfway
    /// through its commit is the one case in which reads count twice.
    pub async fn run_until(self, stop: impl Future<Output = ()>) {
        let mut stop = std::pin::pin!(stop);
        let mut trouble = Trouble::default();
        // `timeout` as the clock of the loop: it ends early only by `stop`.
        while tokio::time::timeout(self.interval, &mut stop)
            .await
            .is_err()
        {
            self.flush(&mut trouble, false).await;
        }
        self.flush(&mut trouble, true).await;
    }

    /// One flush, with its log line and its count in the metric.
    ///
    /// - `trouble`: the failures before it.
    /// - `last`: whether the process ends after it, so that what it cannot
    ///   write is lost.
    async fn flush(&self, trouble: &mut Trouble, last: bool) {
        let (cause, reads) = match outcome(self.counts.flush(&self.db, self.limits)).await {
            Ok(flushed) => return written(flushed, &std::mem::take(trouble)),
            Err(failed) => failed,
        };
        self.failures.0.inc();
        trouble.failures += 1;
        if last {
            tracing::warn!(
                error.kind = cause.kind(),
                error.sqlstate = cause.sqlstate(),
                reads,
                "the last public read counts of this process could not be written and are lost"
            );
        } else if trouble.cause.as_ref() != Some(&cause) {
            tracing::warn!(
                error.kind = cause.kind(),
                error.sqlstate = cause.sqlstate(),
                reads,
                "the public read counts could not be written; they wait in memory for the next \
                 flush, and the same failure is not logged again"
            );
        }
        trouble.cause = Some(cause);
    }
}

/// What came of `flush`: what it wrote, or the cause of its failure and, when
/// it could tell, how many reads wait. A panic is a failure like any other,
/// because it would otherwise end the server, whose task the loop shares.
async fn outcome(
    flush: impl Future<Output = Result<Flushed, NotWritten>>,
) -> Result<Flushed, (Cause, Option<i64>)> {
    // Unwind safe: `ReadCounts::flush` puts its counts back when it unwinds,
    // and a transaction that was cut off is rolled back before its connection
    // is used again.
    match AssertUnwindSafe(flush).catch_unwind().await {
        Ok(Ok(flushed)) => Ok(flushed),
        Ok(Err(NotWritten { failure, reads })) => Err((Cause::Failed(failure), Some(reads))),
        Err(_) => Err((Cause::Panicked, None)),
    }
}

/// Logs what a flush that succeeded has to say: nothing, but after failures
/// or when reads were left out.
///
/// - `flushed`: what it wrote.
/// - `before`: the failures before it.
fn written(flushed: Flushed, before: &Trouble) {
    if before.failures > 0 {
        tracing::info!(
            failures = before.failures,
            reads = flushed.reads,
            "the public read counts are written again, with those that waited"
        );
    }
    if flushed.left_out > 0 {
        tracing::warn!(
            reads = flushed.left_out,
            "public reads were left out of the counts, because too many records and days were \
             waiting in memory"
        );
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::DatabaseConnection;
    use tokio::sync::oneshot;

    use super::*;
    use crate::domain::{
        database_failure::{DatabaseFailure, FailureKind},
        read_count::Resource,
    };

    // The loop against PostgreSQL, its log lines among it, is in
    // tests/workers/read_count_flush.rs.

    #[test]
    fn a_cause_has_a_stable_name_and_a_server_s_code() {
        let refused = |code| {
            Cause::Failed(FlushFailure::Database(DatabaseFailure::reported(
                Some(code),
                None,
                Some("public_read_counts"),
                None,
            )))
        };
        let names = [
            (Cause::Failed(FlushFailure::NoConnection), "no_connection"),
            (Cause::Failed(FlushFailure::TooSlow), "too_slow"),
            (Cause::Panicked, "panic"),
            (
                Cause::Failed(FlushFailure::Database(DatabaseFailure::unreported(
                    FailureKind::Connection,
                ))),
                "connection",
            ),
        ];
        for (cause, name) in names {
            assert_eq!((cause.kind(), cause.sqlstate()), (name, None));
        }
        let read_only = refused("25006");
        assert_eq!(read_only.kind(), "server_error");
        assert_eq!(read_only.sqlstate(), Some("25006"));
        assert_ne!(read_only, refused("42P01"), "another code, another cause");
    }

    #[test]
    fn the_end_of_the_server_stays_within_the_grace_period_of_a_pod() {
        // Two flushes and the 5 seconds of the log (`App::serve`) leave more
        // than half of the 30 seconds to the open requests and Loco's queue.
        let end = 2 * FLUSH_LIMITS.whole + Duration::from_secs(5);
        assert!(end <= Duration::from_secs(15), "{end:?}");
        assert!(FLUSH_LIMITS.connection + FLUSH_LIMITS.statement < FLUSH_LIMITS.whole);
        assert!(FLUSH_LIMITS.whole < FLUSH_INTERVAL);
    }

    #[tokio::test]
    async fn a_flush_that_panics_is_a_failed_flush() {
        let panics = async { panic!("a panic of this test, on purpose") };
        assert_eq!(outcome(panics).await, Err((Cause::Panicked, None)));

        let failure = FlushFailure::TooSlow;
        let failed = async {
            Err(NotWritten {
                failure: failure.clone(),
                reads: 3,
            })
        };
        assert_eq!(
            outcome(failed).await,
            Err((Cause::Failed(failure.clone()), Some(3)))
        );
        let flushed = Flushed {
            keys: 1,
            reads: 2,
            left_out: 0,
        };
        assert_eq!(outcome(async { Ok(flushed) }).await, Ok(flushed));
    }

    #[tokio::test]
    async fn the_loop_goes_on_after_failures_and_flushes_once_more_at_its_end() {
        // A Sea-ORM connection to nothing: every statement fails.
        let counts = ReadCounts::default();
        let now = "2027-01-15T12:00:00Z".parse().expect("an instant");
        counts.count_read(now, Resource::Post, 1);
        let failures = FlushFailures::default();
        let flush = ReadCountFlush::new(
            DatabaseConnection::default(),
            counts,
            failures.clone(),
            Duration::from_millis(1),
            FLUSH_LIMITS,
        );
        let (stop, stopped) = oneshot::channel::<()>();
        let ((), ()) = tokio::join!(
            flush.run_until(async {
                let _ = stopped.await;
            }),
            async {
                while failures.0.get() < 3 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                stop.send(()).expect("the loop still runs");
            }
        );
        assert!(failures.0.get() >= 4, "the last flush failed too");
    }
}
