//! The lock of the `no_vacuum_truncate` migration
//! (`migration/src/m20261221_090000_no_vacuum_truncate.rs`) through the
//! built `backend3-cli`, run as production's migrate Job runs it, within
//! the migrations' bound (ADR 0079).
//!
//! Each test starts from a database of its own on which the migrations
//! before [`MIGRATION`] are applied, as on a production database before the
//! deployment that brings it.
//!
//! - While a writer of each of the four tables holds an open transaction
//!   that inserted a row, as an attempt that records a failed sign-in or a
//!   save holds one, `db migrate` applies the migration: its lock conflicts
//!   with no writer's, because a lock request that did would have waited for
//!   the writers, which never end before it, and given up after the bound.
//!   The writers then insert again and commit.
//! - While a session holds `activity_log` as a `VACUUM`, an `ANALYZE` or
//!   autovacuum holds it (`SHARE UPDATE EXCLUSIVE`), the migration is seen
//!   waiting for exactly that lock, so that is the lock it asks for, and a
//!   writer that comes in meanwhile has inserted while the migration still
//!   waits, instead of queueing behind it. The migration gives up after the
//!   bound, rolls back and is applied by the next `db migrate`. A real
//!   autovacuum that is not one against wraparound gives way sooner:
//!   PostgreSQL cancels it once a lock request has waited for it for
//!   `deadlock_timeout`.
//!
//! The writer has to come in while the migration waits, which on a busy
//! machine it may not: the test then stages that again
//! (`crate::support::staged`), as in `migration_locks.rs`.

use std::time::Instant;

use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};

use super::{
    migration_locks::{BOUND, SLACK, check_lock_seen, migrate_before},
    queue_table::{
        SET_UP, assert_all_migrations_applied, connect, count, run_in_production, succeeded,
    },
};
use crate::support::{
    CliRun, LockRequest,
    concurrent::backend_pid,
    staged::{TooLate, stage},
    time_limit,
    vacuum_truncate::{
        NO_TRUNCATE_TABLES, TableOptions, expected_options, insert_rows, vacuum_truncate_options,
    },
    wait_for_lock_request, with_empty_database,
};

/// The migration that the tests leave pending.
const MIGRATION: &str = "m20261221_090000_no_vacuum_truncate";

/// The four tables without the migration's parameters, as before it.
fn without_options() -> Vec<TableOptions> {
    expected_options()
        .into_iter()
        .map(|options| TableOptions {
            heap: None,
            toast: None,
            ..options
        })
        .collect()
}

/// Runs `sql` on `db`, failing the test with the statement on an error.
async fn run(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// One open transaction per table of [`NO_TRUNCATE_TABLES`], each on a
/// connection of its own, that inserted row 1 of its table and holds it.
async fn open_writers(url: &str) -> Vec<(&'static str, DatabaseConnection, DatabaseTransaction)> {
    let mut writers = Vec::new();
    for table in NO_TRUNCATE_TABLES {
        let connection = connect(url).await;
        let transaction = connection.begin().await.expect("begin");
        run(&transaction, &insert_rows(table, 1, 1)).await;
        writers.push((table, connection, transaction));
    }
    writers
}

#[tokio::test]
async fn the_migration_goes_through_while_a_writer_holds_each_table() {
    with_empty_database(|url| async move {
        migrate_before(&url, MIGRATION).await;
        let db = connect(&url).await;
        assert_eq!(
            vacuum_truncate_options(&db, &NO_TRUNCATE_TABLES).await,
            without_options()
        );
        let writers = open_writers(&url).await;

        let log = succeeded(&run_in_production(&url, &["db", "migrate"]), "db migrate");
        assert!(log.contains(SET_UP), "{log}");
        assert_all_migrations_applied(&db).await;
        assert_eq!(
            vacuum_truncate_options(&db, &NO_TRUNCATE_TABLES).await,
            expected_options()
        );

        // The writers kept their rows through the migration, and go on.
        for (table, connection, transaction) in writers {
            run(&transaction, &insert_rows(table, 2, 1)).await;
            transaction.commit().await.expect("commit the writer");
            connection.close().await.expect("close the writer");
            assert_eq!(
                count(&db, &format!("SELECT count(*) FROM {table}")).await,
                2,
                "{table}"
            );
        }
        db.close().await.expect("close");
    })
    .await;
}

/// Asserts that `run` is a `db migrate` whose migration [`MIGRATION`] gave up
/// on its lock on `activity_log`: its exit code, what its error names, and
/// that it set up no queue table, which happens only after migrations that
/// all went through.
///
/// - `run`: the command's outcome.
/// - `holder_pid`: the process id of the session that held `activity_log`.
///
/// Returns [`TooLate`] for [`check_lock_seen`]'s reason.
fn check_gave_up(run: &CliRun, holder_pid: i32) -> Result<(), TooLate> {
    assert_eq!(run.status.code(), Some(1), "{}", run.stderr);
    let gave_up = format!(
        "Error: the migration {MIGRATION} waited 2000 ms \
         (settings.migrations.lock_timeout_ms) for a lock in vain and gave up ("
    );
    assert!(run.stderr.starts_with(&gave_up), "{}", run.stderr);
    assert!(!run.stdout.contains(SET_UP), "{}", run.stdout);
    check_lock_seen(&run.stderr)?;
    let lock = format!(
        "It waited for ShareUpdateExclusiveLock on the table activity_log, which the session \
         with pid {holder_pid} held: "
    );
    assert!(run.stderr.contains(&lock), "{}", run.stderr);
    Ok(())
}

/// Runs `db migrate` while the session `holder_pid` holds `activity_log` as a
/// vacuum does, and lets `writer` insert into the table while the migration
/// waits for it. The writer's lock conflicts neither with the vacuum's nor
/// with the migration's request, so it waits for neither.
///
/// Asserts what holds however late the writer comes in: the command waits at
/// least the bound, gives up, exits and says why.
///
/// - `url`: the test's database, on which [`MIGRATION`] is pending.
/// - `db`: a connection to it, outside the sessions that take part.
/// - `writer`: the writer's connection. Each call leaves one more row of it
///   in `activity_log`.
/// - `holder_pid`: the process id of the session that holds `activity_log`.
///
/// Returns [`TooLate`] when the migration had given up before the writer had
/// inserted, which a writer that has to wait for the migration sees in every
/// attempt, or for [`check_gave_up`]'s reason.
async fn migrate_with_a_writer_beside(
    url: &str,
    db: &DatabaseConnection,
    writer: &DatabaseConnection,
    holder_pid: i32,
) -> Result<(), TooLate> {
    let started = Instant::now();
    let migrate_url = url.to_owned();
    let mut migrate =
        tokio::task::spawn_blocking(move || run_in_production(&migrate_url, &["db", "migrate"]));
    let check_gave_up_in_time = |run: &CliRun| {
        let took = started.elapsed();
        assert!(took >= BOUND, "{took:?}");
        check_gave_up(run, holder_pid)
    };
    let migration_waits = LockRequest::Table {
        table: "activity_log",
        mode: "ShareUpdateExclusiveLock",
    };
    tokio::select! {
        () = wait_for_lock_request(db, migration_waits) => {}
        run = &mut migrate => {
            check_gave_up_in_time(&run.expect("the command ran"))?;
            return Err(TooLate("the migration gave up before it was seen waiting".to_owned()));
        }
    }
    let asked = Instant::now();

    // A writer that waited for the migration would get through only once the
    // migration has given up. So a migration that still waits now that the
    // row is in shows that the writer did not wait for it, while the time that
    // the insert took would also grow on a busy machine.
    run(writer, &insert_rows("activity_log", 1, 1)).await;
    let gave_up_first = tokio::select! {
        () = wait_for_lock_request(db, migration_waits) => None,
        run = &mut migrate => Some(run),
    };
    let beside = gave_up_first.is_none();
    let run = match gave_up_first {
        Some(run) => run,
        None => migrate.await,
    }
    .expect("the command ran");
    let exited = asked.elapsed();
    assert!(exited <= time_limit(BOUND + SLACK), "{exited:?}");
    check_gave_up_in_time(&run)?;

    if !beside {
        return Err(TooLate(
            "the migration gave up before the writer had inserted".to_owned(),
        ));
    }
    Ok(())
}

#[tokio::test]
async fn a_vacuum_holds_the_migration_up_for_its_bound_while_writers_go_on() {
    with_empty_database(|url| async move {
        let applied = migrate_before(&url, MIGRATION).await;
        let db = connect(&url).await;

        // A session that holds `activity_log` as a vacuum does, for every
        // run of the command that the test stages.
        let holder = connect(&url).await;
        let held = holder.begin().await.expect("begin");
        run(
            &held,
            "LOCK TABLE activity_log IN SHARE UPDATE EXCLUSIVE MODE",
        )
        .await;
        let holder_pid = backend_pid(&held).await;

        // Connected before the command starts, so that it only has to ask.
        let writer = connect(&url).await;
        stage(async || {
            let outcome = migrate_with_a_writer_beside(&url, &db, &writer, holder_pid).await;
            // Rolled back: not recorded, and no table has the parameters.
            assert_eq!(
                count(&db, "SELECT count(*) FROM seaql_migrations").await,
                applied
            );
            assert_eq!(
                vacuum_truncate_options(&db, &NO_TRUNCATE_TABLES).await,
                without_options()
            );
            outcome
        })
        .await;
        writer.close().await.expect("close the writer");

        // Once the vacuum has ended, the next `db migrate` applies it.
        held.rollback().await.expect("end the holder's transaction");
        holder.close().await.expect("close the holder");
        let log = succeeded(
            &run_in_production(&url, &["db", "migrate"]),
            "db migrate again",
        );
        assert!(log.contains(SET_UP), "{log}");
        assert_all_migrations_applied(&db).await;
        assert_eq!(
            vacuum_truncate_options(&db, &NO_TRUNCATE_TABLES).await,
            expected_options()
        );
        db.close().await.expect("close");
    })
    .await;
}
