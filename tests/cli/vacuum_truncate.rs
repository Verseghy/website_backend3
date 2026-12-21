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
//!   writer that comes in meanwhile inserts at once instead of queueing
//!   behind it. The migration gives up after the bound, rolls back and is
//!   applied by the next `db migrate`. A real autovacuum that is not one
//!   against wraparound gives way sooner: PostgreSQL cancels it once a lock
//!   request has waited for it for `deadlock_timeout`.
//!
//! The waits for a lock request race the command that they watch, so that
//! one that ends before it is seen fails with its own message, as in
//! `migration_locks.rs`.

use std::time::Instant;

use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};
use tokio::time::timeout;

use super::{
    migration_locks::{ANSWER, BOUND, SLACK, migrate_before},
    queue_table::{
        SET_UP, assert_all_migrations_applied, connect, count, run_in_production, stderr_of,
        succeeded,
    },
};
use crate::support::{
    LockRequest,
    concurrent::backend_pid,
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

#[tokio::test]
async fn a_vacuum_holds_the_migration_up_for_its_bound_while_writers_go_on() {
    with_empty_database(|url| async move {
        let applied = migrate_before(&url, MIGRATION).await;
        let db = connect(&url).await;

        // A session that holds `activity_log` as a vacuum does, for the
        // whole run of the command.
        let holder = connect(&url).await;
        let held = holder.begin().await.expect("begin");
        run(
            &held,
            "LOCK TABLE activity_log IN SHARE UPDATE EXCLUSIVE MODE",
        )
        .await;
        let holder_pid = backend_pid(&held).await;

        let started = Instant::now();
        let migrate_url = url.clone();
        let mut migrate = tokio::task::spawn_blocking(move || {
            run_in_production(&migrate_url, &["db", "migrate"])
        });
        tokio::select! {
            () = wait_for_lock_request(
                &db,
                LockRequest::Table { table: "activity_log", mode: "ShareUpdateExclusiveLock" },
            ) => {}
            run = &mut migrate => panic!(
                "`db migrate` ended before its migration was seen waiting for activity_log: {}",
                stderr_of(run)
            ),
        }
        let asked = Instant::now();

        // A writer that comes in while the migration waits: its lock
        // conflicts neither with the vacuum's nor with the migration's
        // request, so it inserts and commits at once.
        let writer = connect(&url).await;
        let write = async {
            let inserted = Instant::now();
            run(&writer, &insert_rows("activity_log", 1, 1)).await;
            inserted.elapsed()
        };
        tokio::select! {
            took = timeout(time_limit(ANSWER), write) => {
                let took = took.expect("the writer inserts without waiting for the migration");
                assert!(took < BOUND, "{took:?}");
            }
            run = &mut migrate => panic!(
                "`db migrate` ended before the writer had inserted: {}",
                stderr_of(run)
            ),
        }
        writer.close().await.expect("close the writer");

        let run = migrate.await.expect("the command ran");
        let took = started.elapsed();
        let exited = asked.elapsed();
        assert_eq!(run.status.code(), Some(1), "{}", run.stderr);
        assert!(took >= BOUND, "{took:?}");
        assert!(exited <= time_limit(BOUND + SLACK), "{exited:?}");
        let gave_up = format!(
            "Error: the migration {MIGRATION} waited 2000 ms \
             (settings.migrations.lock_timeout_ms) for a lock in vain and gave up ("
        );
        assert!(run.stderr.starts_with(&gave_up), "{}", run.stderr);
        let lock = format!(
            "It waited for ShareUpdateExclusiveLock on the table activity_log, which the \
             session with pid {holder_pid} held: "
        );
        assert!(run.stderr.contains(&lock), "{}", run.stderr);
        assert!(!run.stdout.contains(SET_UP), "{}", run.stdout);

        // Rolled back: not recorded, and no table has the parameters.
        assert_eq!(
            count(&db, "SELECT count(*) FROM seaql_migrations").await,
            applied
        );
        assert_eq!(
            vacuum_truncate_options(&db, &NO_TRUNCATE_TABLES).await,
            without_options()
        );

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
