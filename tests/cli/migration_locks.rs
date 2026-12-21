//! `db migrate` waits at most `settings.migrations.lock_timeout_ms` for each
//! lock that a migration asks for (ADR 0079), through the built
//! `backend3-cli`, run as production's migrate Job runs it.
//!
//! Each test starts from a database of its own on which the migrations
//! before [`EVENTS`] are applied, as on a production database before a
//! deployment that brings that migration. [`EVENTS`] adds three foreign keys
//! that point at `users`, for which it asks for a `SHARE ROW EXCLUSIVE` lock
//! on `users`. The first test holds `users` in a session of its own, as an
//! open transaction that wrote it holds it: the migration gives up within
//! its bound, a writer that queued behind it gets through, the command exits
//! with 1 and names the migration, its lock, its table and the bound, the
//! migration is rolled back and not recorded, and the next `db migrate`
//! applies it once the holder has ended. The second shows that a session
//! whose locks conflict with none of the migrations' changes nothing.
//!
//! The waits for a lock request race the command and the writer that they
//! watch, so that one that ends before it is seen fails with its own
//! message, as in `queue_table.rs`.

use std::time::{Duration, Instant};

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait};
use tokio::time::timeout;

use super::queue_table::{
    SET_UP, assert_all_migrations_applied, connect, count, run_in_production, stderr_of, succeeded,
};
use crate::support::{CliRun, LockRequest, time_limit, wait_for_lock_request, with_empty_database};

/// The migration that the tests leave pending. It locks `users` to add its
/// foreign keys.
const EVENTS: &str = "m20261211_030000_events";

/// The bound of the migrations' wait for a lock in config/production.yaml
/// (`settings.migrations.lock_timeout_ms`, ADR 0079), which
/// `tests/boot/config_files.rs` pins.
pub(super) const BOUND: Duration = Duration::from_secs(2);

/// What the command's exit, or a writer's turn, may take beyond [`BOUND`] on
/// a loaded machine.
pub(super) const SLACK: Duration = Duration::from_secs(10);

/// How long a writer that queued behind the migration may take on CI's
/// runners to get its lock once the migration has given up: the end of the
/// migration's statement, the lock passed on and the reply.
pub(super) const ANSWER: Duration = Duration::from_secs(1);

/// The start of the command's error.
const GAVE_UP: &str = "Error: the migration m20261211_030000_events waited 2000 ms \
                       (settings.migrations.lock_timeout_ms) for a lock in vain and gave up (";

/// Applies the migrations before `migration` to the database of `url`, as on
/// a production database before the deployment that brings it, on a
/// connection that is closed before the command runs, and returns how many
/// it applied.
///
/// - `url`: the test's own database, empty or migrated part of the way.
/// - `migration`: the name of a migration of the [`Migrator`], which stays
///   pending with every one after it.
pub(super) async fn migrate_before(url: &str, migration: &str) -> i64 {
    let index = Migrator::migrations()
        .iter()
        .position(|candidate| candidate.name() == migration)
        .unwrap_or_else(|| panic!("{migration} is a migration of the Migrator"));
    let db = connect(url).await;
    Migrator::up(&db, Some(u32::try_from(index).expect("a count")))
        .await
        .unwrap_or_else(|error| panic!("apply the migrations before {migration}: {error}"));
    db.close().await.expect("close");
    i64::try_from(index).expect("a count")
}

/// What a migration on `users` could change: its columns with their types,
/// and every constraint that points at it or belongs to it.
async fn users_shape(db: &DatabaseConnection) -> Vec<String> {
    let sql = "SELECT format('%s %s', attname, format_type(atttypid, atttypmod)) \
               FROM pg_attribute WHERE attrelid = 'users'::regclass AND attnum > 0 \
               AND NOT attisdropped \
               UNION ALL \
               SELECT format('%s on %s', conname, conrelid::regclass) FROM pg_constraint \
               WHERE confrelid = 'users'::regclass OR conrelid = 'users'::regclass \
               ORDER BY 1";
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index(0).expect("a text"))
        .collect()
}

/// The process id of the session of `db`.
async fn pid(db: &impl ConnectionTrait) -> i32 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        "SELECT pg_backend_pid()",
    ))
    .await
    .expect("read the process id")
    .expect("one row")
    .try_get_by_index(0)
    .expect("a process id")
}

/// Asserts that `run` is a `db migrate` whose migration [`EVENTS`] gave up
/// on its lock: what its error names and says, and that it set up no queue
/// table, which happens only after migrations that all went through.
///
/// - `run`: the command's outcome.
/// - `holder_pid`: the process id of the session that held `users`.
fn assert_gave_up(run: &CliRun, holder_pid: i32) {
    assert!(run.stderr.starts_with(GAVE_UP), "{}", run.stderr);
    for part in [
        "canceling statement due to lock timeout".to_owned(),
        format!(
            "It waited for ShareRowExclusiveLock on the table users, which the session with pid \
             {holder_pid} held: "
        ),
        "(ADR 0079)".to_owned(),
        "Its transaction rolled back: the database is as it was before this migration, which \
         seaql_migrations does not record, and the migrations before it stay applied"
            .to_owned(),
        "Run `db migrate` again once that session has ended".to_owned(),
    ] {
        assert!(run.stderr.contains(&part), "{part}: {}", run.stderr);
    }
    assert!(!run.stdout.contains(SET_UP), "{}", run.stdout);
}

/// Asserts that nothing of [`EVENTS`] is left in the database of `db`, and
/// that the migrations before it stay applied.
///
/// - `db`: a connection to the test's database.
/// - `applied`: how many migrations were applied before the command ran.
/// - `shape`: [`users_shape`] before the command ran.
async fn assert_rolled_back(db: &DatabaseConnection, applied: i64, shape: &[String]) {
    assert_eq!(
        count(db, "SELECT count(*) FROM seaql_migrations").await,
        applied
    );
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM seaql_migrations WHERE version = 'm20261211_030000_events'"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM pg_tables WHERE schemaname = 'public' AND tablename = 'events'"
        )
        .await,
        0
    );
    assert_eq!(users_shape(db).await, shape);
}

#[tokio::test]
async fn a_migration_held_up_by_a_writer_gives_up_in_time_and_rolls_back() {
    with_empty_database(|url| async move {
        let applied = migrate_before(&url, EVENTS).await;
        let db = connect(&url).await;
        let shape = users_shape(&db).await;

        // A session that wrote `users` and keeps its transaction open for
        // the whole run of the command.
        let holder = connect(&url).await;
        let held = holder.begin().await.expect("begin");
        held.execute_unprepared("LOCK TABLE users IN ROW EXCLUSIVE MODE")
            .await
            .expect("hold users");
        let holder_pid = pid(&held).await;

        let started = Instant::now();
        let migrate_url = url.clone();
        let mut migrate = tokio::task::spawn_blocking(move || {
            run_in_production(&migrate_url, &["db", "migrate"])
        });
        tokio::select! {
            () = wait_for_lock_request(
                &db,
                LockRequest::Table { table: "users", mode: "ShareRowExclusiveLock" },
            ) => {}
            run = &mut migrate => panic!(
                "`db migrate` ended before its migration was seen waiting for users: {}",
                stderr_of(run)
            ),
        }
        let asked = Instant::now();

        // Then a writer of `users` comes in. Its lock conflicts with the
        // migration's request, not with the holder's lock, so it waits
        // behind the migration, and gets through once the migration has
        // given up.
        let writer = connect(&url).await;
        let writing = writer.begin().await.expect("begin");
        let mut write = Box::pin(async {
            writing
                .execute_unprepared("LOCK TABLE users IN ROW EXCLUSIVE MODE")
                .await
                .map(|_| Instant::now())
        });
        tokio::select! {
            () = wait_for_lock_request(
                &db,
                LockRequest::Table { table: "users", mode: "RowExclusiveLock" },
            ) => {}
            written = &mut write => panic!(
                "the writer got its lock before it was seen waiting behind the migration: \
                 {written:?}"
            ),
            run = &mut migrate => panic!(
                "`db migrate` ended before the writer was seen waiting behind it: {}",
                stderr_of(run)
            ),
        }
        // Without the bound, the writer would wait as long as the holder.
        let written = timeout(time_limit(BOUND + SLACK), write)
            .await
            .expect("the writer gets its lock within the bound")
            .expect("the writer's lock");
        // The migration's wait began before `asked`, so the writer, which
        // waited behind it, gets through within the bound after it, give or
        // take the moment that the hand-over takes.
        let waited = written.duration_since(asked);
        assert!(waited <= BOUND + time_limit(ANSWER), "{waited:?}");

        let run = migrate.await.expect("the command ran");
        let took = started.elapsed();
        let exited = asked.elapsed();
        assert_eq!(run.status.code(), Some(1), "{}", run.stderr);
        assert!(took >= BOUND, "{took:?}");
        assert!(exited <= time_limit(BOUND + SLACK), "{exited:?}");
        assert_gave_up(&run, holder_pid);
        assert_rolled_back(&db, applied, &shape).await;

        // Once the holder and the writer have ended, the next `db migrate`
        // applies it and the rest, and sets up the queue's table.
        writing
            .rollback()
            .await
            .expect("end the writer's transaction");
        writer.close().await.expect("close the writer");
        held.rollback().await.expect("end the holder's transaction");
        holder.close().await.expect("close the holder");
        let log = succeeded(
            &run_in_production(&url, &["db", "migrate"]),
            "db migrate again",
        );
        assert!(log.contains(SET_UP), "{log}");
        assert_all_migrations_applied(&db).await;
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM pg_constraint WHERE conrelid = 'events'::regclass \
                 AND confrelid = 'users'::regclass"
            )
            .await,
            3
        );

        db.close().await.expect("close");
    })
    .await;
}

#[tokio::test]
async fn a_session_whose_locks_conflict_with_no_migration_changes_nothing() {
    with_empty_database(|url| async move {
        migrate_before(&url, EVENTS).await;
        let db = connect(&url).await;
        // A session that read the migrations' own table, as an operator's
        // `db status` does, and keeps its transaction open. No migration
        // changes that table, and the record of a migration is a row of it.
        let reader = connect(&url).await;
        let read = reader.begin().await.expect("begin");
        read.execute_unprepared("SELECT count(*) FROM seaql_migrations")
            .await
            .expect("read the migrations");

        let log = succeeded(&run_in_production(&url, &["db", "migrate"]), "db migrate");
        assert!(log.contains(SET_UP), "{log}");
        assert_all_migrations_applied(&db).await;

        read.rollback().await.expect("end the reader's transaction");
        reader.close().await.expect("close the reader");
        db.close().await.expect("close");
    })
    .await;
}
