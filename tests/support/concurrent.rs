//! Helpers for model tests that run two saves at the same time, on one
//! record or on one value that a unique index guards (ADR 0011 §4; the
//! write contract, recipe 12 of the project skill).
//!
//! Such a test needs more sessions than the test configuration's pool
//! holds (two), so it opens a pool of its own ([`with_second_pool`]). And
//! it must not decide the order of the two saves with a timer: the first
//! save is committed or rolled back only once the database shows the
//! second one waiting for its lock ([`until_one_waits`],
//! [`commit_once_one_waits`]), so the test checks what happens to a save
//! that really waited, on a slow machine too. A save that meets several
//! other transactions in turn, such as a made slug that two of them take
//! one after the other, waits for each by its session
//! ([`until_blocked_by`], [`backend_pid`]). A save that must see what
//! another committed meanwhile runs where the sessions start under a
//! stricter isolation level than PostgreSQL's default, to show that it sets
//! its own ([`default_isolation_level`], [`isolation_level`]). A transaction
//! that must outlive the server's timeouts runs under a short one, until that
//! has ended an ordinary transaction ([`database_default`],
//! [`idle_until_the_server_ends_it`]).

use std::{future::Future, panic::AssertUnwindSafe, time::Duration};

use futures_util::FutureExt;
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DatabaseTransaction, DbBackend,
    DbErr, RuntimeErr, SqlxError, Statement, TransactionTrait as _,
};

use super::{staged::ATTEMPTS, time_limit};

/// Runs `test` with a pool of its own on the test's database, with room for
/// `connections` sessions at once (the test configuration's pool has two),
/// and closes that pool afterwards, also when `test` panics: `with_app`
/// can drop the test's database only once no session is left on it.
///
/// - `uri`: the test's database, `ctx.config.database.uri`.
/// - `connections`: the pool's size.
/// - `test`: the test body; it gets the pool.
pub async fn with_second_pool<F, Fut>(uri: &str, connections: u32, test: F)
where
    F: FnOnce(DatabaseConnection) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut options = ConnectOptions::new(uri.to_owned());
    options.max_connections(connections);
    // Boxed, so that the callers' futures stay below clippy's `large_futures`.
    Box::pin(with_pool(options, test)).await;
}

/// [`with_second_pool`] with other options of the pool than its size.
///
/// - `options`: the test's database and the options.
/// - `test`: the test body; it gets the pool.
pub async fn with_pool<F, Fut>(mut options: ConnectOptions, test: F)
where
    F: FnOnce(DatabaseConnection) -> Fut,
    Fut: Future<Output = ()>,
{
    options.min_connections(1).sqlx_logging(false);
    let pool = open(&options).await;
    let outcome = AssertUnwindSafe(test(pool.clone())).catch_unwind().await;
    pool.close().await.expect("close the second pool");
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// Opens a pool of `options` with its first connection, up to [`ATTEMPTS`]
/// times.
///
/// The pool waits its acquire timeout for that connection too. A test of what a
/// request answers while the pool has no free connection keeps that time short,
/// and a busy machine can need longer to connect: this says nothing about the
/// request, so the pool is opened again.
///
/// - `options`: the test's database and the options.
///
/// # Panics
///
/// When the database refuses the connection, or when no attempt was in time.
async fn open(options: &ConnectOptions) -> DatabaseConnection {
    for _ in 1..ATTEMPTS {
        match Database::connect(options.clone()).await {
            Err(DbErr::Conn(RuntimeErr::SqlxError(error)))
                if matches!(*error, SqlxError::PoolTimedOut) => {}
            opened => return opened.expect("open a second pool"),
        }
    }
    Database::connect(options.clone())
        .await
        .expect("open a second pool")
}

/// How many sessions of the test's database wait for another
/// transaction's row lock or its uncommitted row: a save of a locked row,
/// and an insert or update that meets an uncommitted entry of a unique
/// index, both wait on the other transaction's id (`transactionid`) or on
/// the row (`tuple`).
///
/// - `db`: a connection to the test's database, outside the pool whose
///   sessions take part.
async fn row_lock_waiters(db: &DatabaseConnection) -> i64 {
    let sql = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
               AND wait_event_type = 'Lock' AND wait_event IN ('transactionid', 'tuple')";
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect(sql)
}

/// Polls until one session of the test's database waits for another
/// transaction's lock; panics after about five seconds.
///
/// - `db`: a connection to the test's database for the poll, outside the
///   pool whose sessions take part.
pub async fn until_one_waits(db: &DatabaseConnection) {
    until_waiting(db, 1).await;
}

/// [`until_one_waits`] for `sessions` sessions at once.
pub async fn until_waiting(db: &DatabaseConnection, sessions: i64) {
    for _ in 0..500 {
        if row_lock_waiters(db).await == sessions {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{sessions} sessions never waited for the first transaction's lock at once");
}

/// Polls until one session of the test's database waits for a row lock,
/// then commits `first`, the transaction it waits for; panics after about
/// five seconds.
///
/// - `db`: a connection to the test's database for the poll, outside the
///   pool whose sessions take part.
/// - `first`: the transaction that holds the lock.
pub async fn commit_once_one_waits(db: &DatabaseConnection, first: DatabaseTransaction) {
    until_one_waits(db).await;
    first.commit().await.expect("commit the first transaction");
}

/// Polls until a session of the test's database waits for the lock of the
/// session `blocker`; panics after about five seconds (times the time limit
/// factor). Unlike [`until_one_waits`], it tells which transaction a save
/// waits for, so a test can end several in turn, each once the save meets it
/// (a made slug that two other saves take, one after the other).
///
/// - `db`: a connection to the test's database, outside the sessions that
///   take part.
/// - `blocker`: the backend process id of the session that holds the lock
///   ([`backend_pid`]).
pub async fn until_blocked_by(db: &DatabaseConnection, blocker: i32) {
    let sql = format!(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
         AND {blocker} = ANY (pg_blocking_pids(pid))"
    );
    let deadline = tokio::time::Instant::now() + time_limit(Duration::from_secs(5));
    while tokio::time::Instant::now() < deadline {
        let waiting: i64 = db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
            .await
            .expect("poll")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no session ever waited for session {blocker}");
}

/// The backend process id of the session of `txn`, for
/// [`until_blocked_by`].
///
/// - `txn`: an open transaction.
pub async fn backend_pid(txn: &DatabaseTransaction) -> i32 {
    txn.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        "SELECT pg_backend_pid()",
    ))
    .await
    .expect("the pid")
    .expect("one row")
    .try_get_by_index(0)
    .expect("an int")
}

/// Makes `level` the default isolation level of every session that opens on
/// the test's database from now on (`ALTER DATABASE ... SET
/// default_transaction_isolation`), as a setting of the server, the database
/// or the role may in production. A pool that opens afterwards
/// ([`with_second_pool`]) starts under it; the sessions that are open keep
/// their level. The setting goes with the test's database, which `with_app`
/// drops.
///
/// - `db`: a connection to the test's database.
/// - `level`: the level as PostgreSQL spells it, such as `repeatable read`.
pub async fn default_isolation_level(db: &DatabaseConnection, level: &str) {
    database_default(db, "default_transaction_isolation", level).await;
}

/// Sets `setting` to `value` for every session that opens on the test's
/// database from now on (`ALTER DATABASE ... SET`), as an operator may on the
/// production database. A pool that opens afterwards ([`with_second_pool`])
/// starts under it, and so does any session that an older pool opens later;
/// the sessions that are open keep what they have. The setting goes with the
/// test's database, which `with_app` drops.
///
/// - `db`: a connection to the test's database.
/// - `setting`: the setting's name.
/// - `value`: its value, as PostgreSQL spells it.
pub async fn database_default(db: &DatabaseConnection, setting: &str, value: &str) {
    // `ALTER DATABASE` takes no bind parameters, so the server quotes them.
    let format = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT format('ALTER DATABASE %I SET %I = %L', current_database(), $1, $2)",
        [setting.into(), value.into()],
    );
    let alter: String = db
        .query_one_raw(format)
        .await
        .expect("quote the statement")
        .expect("one row")
        .try_get_by_index(0)
        .expect("text");
    db.execute_unprepared(&alter)
        .await
        .unwrap_or_else(|error| panic!("{alter}: {error}"));
}

/// Opens an ordinary transaction on `pool` and leaves it idle until the
/// server has ended its session, as the timeout default under test does
/// ([`database_default`]). A transaction that was opened before it and is
/// still there afterwards is not under that default. A time limit fails the
/// test if the default never applied.
///
/// - `pool`: a pool that was opened after the default was set.
/// - `observer`: a connection outside `pool`, which watches
///   `pg_stat_activity`.
pub async fn idle_until_the_server_ends_it(
    pool: &DatabaseConnection,
    observer: &DatabaseConnection,
) {
    let control = pool.begin().await.expect("open a control transaction");
    let pid = backend_pid(&control).await;
    let ended = tokio::time::timeout(time_limit(Duration::from_secs(30)), async {
        while is_connected(observer, pid).await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    ended
        .await
        .expect("the default ends an ordinary idle transaction");
    // The session is gone; the pool discards its connection.
    drop(control);
}

/// Whether the session `pid` still exists.
///
/// - `db`: a connection of another session.
/// - `pid`: the session's backend process id ([`backend_pid`]).
async fn is_connected(db: &DatabaseConnection, pid: i32) -> bool {
    db.query_one_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE pid = $1)",
        [pid.into()],
    ))
    .await
    .expect("read pg_stat_activity")
    .expect("one row")
    .try_get_by_index(0)
    .expect("a boolean")
}

/// The isolation level of `txn`, as PostgreSQL spells it (`read committed`).
///
/// - `txn`: an open transaction.
pub async fn isolation_level(txn: &DatabaseTransaction) -> String {
    txn.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        "SELECT current_setting('transaction_isolation')",
    ))
    .await
    .expect("the isolation level")
    .expect("one row")
    .try_get_by_index(0)
    .expect("text")
}
