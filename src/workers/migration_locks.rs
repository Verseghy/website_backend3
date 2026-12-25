//! The bound on the lock wait of the migrations that `backend3-cli db migrate`
//! applies, and the error of a migration that waited in vain (ADR 0079).
//!
//! **Where the bound goes.** Loco runs `db migrate` in the command's own
//! process: it loads the configuration through `Hooks::load_config`, builds
//! the database pool from `database.uri` and applies every pending migration
//! on that pool (loco-rs 1.4.0 `src/cli.rs`, `src/boot.rs` `create_context`
//! and `run_db`, `src/db/migrate.rs`). [`run`] marks the process first
//! (`app::bound_migrations`), so that `App::load_config` hands that URI on
//! with `lock_timeout` in libpq's `options` parameter
//! (`app::with_migrator_uri`, `domain::migration_locks::migrator_uri`). Every
//! session of that one pool then waits at most
//! `settings.migrations.lock_timeout_ms` for each lock that it asks for. The
//! queue's pool, built from `queue.uri`, never gets it, nor does a server's
//! or a task's pool, because their processes are never marked.
//!
//! **What a migration that gave up leaves behind.** sea-orm-migration 2.0.4
//! runs each pending migration on PostgreSQL in a transaction of its own,
//! with the row that records it in `seaql_migrations`
//! (`src/migrator/exec.rs`, `exec_up_with`: `begin`, the migration's `up`,
//! the insert of its record, `commit`), unless the migration turns that off
//! with `use_transaction`, which no migration of backend3 does
//! (`tests/workers/migration_locks.rs` holds that, until a decision on
//! online schema changes, ADR 0079 §5). So when a statement of a
//! migration gives up on a lock, PostgreSQL rolls the whole migration back:
//! the database is as it was before that migration, `seaql_migrations` does
//! not record it, and the migrations before it stay applied. The next
//! `db migrate`, such as production's migrate Job when it tries again,
//! applies it.
//!
//! **The error.** PostgreSQL answers a statement that waited longer than its
//! `lock_timeout` with `lock_not_available` (SQLSTATE `55P03`, "canceling
//! statement due to lock timeout") and names neither the lock nor the
//! session that held it. So while Loco runs the command, [`run`] watches
//! `pg_locks` on a connection of its own for a lock that a session of the
//! migrator's pool asks for and does not get ([`waiting_lock`]; the
//! migrator's sessions are the ones with its `application_name`, which holds
//! the process id of `db migrate` and so belongs to no other session,
//! `domain::migration_locks::migrator_application_name`), and when
//! the command fails with `lock_not_available`, it turns Loco's error into
//! one that names the migration ([`first_pending`]), the lock, its table and
//! the sessions that held it, the bound and its key, what the failure left
//! behind and what to do (`domain::migration_locks::gave_up_message`). A run
//! that does not fail that way keeps Loco's own outcome. The last read of a
//! wait can come too late to see who held the lock; the error then names the
//! sessions that an earlier read of the same wait saw
//! (`domain::migration_locks::SeenWait::after`).
//!
//! The watch is a read of `pg_locks`, `pg_stat_activity` and `pg_class` every
//! [`POLL`], which takes no lock that a migration could wait for. It
//! connects only once Loco's CLI has read the arguments, so that
//! `db migrate --help` never connects ([`run`]). When it cannot connect, the
//! command runs all the same, bounded, and its error then says that the
//! lock was not seen.

use std::{
    future::Future,
    sync::OnceLock,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use loco_rs::{
    Error, Result,
    app::Hooks,
    config::{Config, Database as DatabaseConfig},
    environment::Environment,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{
    ConnectOptions, Database, DatabaseConnection, DbBackend, FromQueryResult, Statement,
};

use crate::{
    app::{App, bound_migrations},
    domain::migration_locks::{
        LockWait, MigrationLockTimeout, SeenWait, application_name_of, blocking_pids,
        gave_up_message, seen_in_time,
    },
    settings::Settings,
    workers::queue_table::gave_up_waiting,
};

/// How often the watch reads `pg_locks` while the migrations run: often
/// enough that the last read before a migration gives up is well within its
/// bound (at least 100 ms), and rare enough to cost the server nothing.
pub const POLL: Duration = Duration::from_millis(50);

/// The lock that a session named `$1` of this database asks for and does not
/// get, other than the watch's own: the session, since when it waits, the
/// lock's kind and mode, the relation and its kind when it is a relation or
/// row lock, and the sessions that block it, none when the wait ended after
/// PostgreSQL had listed it (`domain::migration_locks::SeenWait::after`).
/// The lowest process id first, so that one session's wait is reported
/// while it lasts.
const WAITING_LOCK: &str = "SELECT l.pid, l.waitstart, l.locktype, l.mode, \
     l.relation::regclass::text AS relation, c.relkind::text AS relkind, \
     array_to_string(pg_blocking_pids(l.pid), ',') AS blockers \
     FROM pg_locks l \
     JOIN pg_stat_activity a ON a.pid = l.pid \
     LEFT JOIN pg_class c ON c.oid = l.relation \
     WHERE NOT l.granted AND a.application_name = $1 AND a.datname = current_database() \
     AND l.pid <> pg_backend_pid() \
     ORDER BY l.pid LIMIT 1";

/// One row of [`WAITING_LOCK`].
#[derive(Debug, FromQueryResult)]
struct WaitingLockRow {
    /// `pg_locks.pid`.
    pid: i32,
    /// `pg_locks.waitstart`.
    waitstart: Option<DateTime<Utc>>,
    /// `pg_locks.locktype`.
    locktype: String,
    /// `pg_locks.mode`.
    mode: String,
    /// The relation's name, as `regclass` writes it.
    relation: Option<String>,
    /// `pg_class.relkind` of the relation.
    relkind: Option<String>,
    /// The process ids of `pg_blocking_pids`, separated by commas.
    blockers: Option<String>,
}

impl From<WaitingLockRow> for SeenWait {
    fn from(row: WaitingLockRow) -> Self {
        Self {
            pid: row.pid,
            since: row.waitstart,
            wait: LockWait {
                locktype: row.locktype,
                mode: row.mode,
                relation: row.relation,
                relkind: row.relkind,
                blockers: blocking_pids(row.blockers.as_deref().unwrap_or_default()),
            },
        }
    }
}

/// Runs `command`, Loco's `db migrate`, with the bound of ADR 0079 on the
/// lock wait of every migration, and turns a migration's
/// `lock_not_available` into an error that names it, its lock and its
/// table.
///
/// It marks the process for `App::load_config` before `command` starts, so
/// `command` must load its configuration through that hook, as Loco's CLI
/// does. Then it loads the same configuration itself, for the bound and the
/// name of the migrator's sessions: a read of the configuration files and
/// the boot checks, which connect nowhere. The watch's one connection
/// ([`watch`]) opens only once `command` has had its first turn, and closes
/// before this function returns.
///
/// That order matters for the arguments: `src/bin/main.rs` picks this path
/// from the arguments before clap has read them (`cli_guard::db_migrate`),
/// and Loco's CLI parses them at the start of its first turn (loco-rs 1.4.0
/// `src/cli.rs`, `main`: `Cli::parse()`), where clap ends the process for
/// `db migrate --help` or an argument that it refuses. So such a command
/// never connects for the watch. With a database that cannot be reached, the
/// watch's connection and Loco's are tried at the same time, and the command
/// fails with Loco's error after one connect timeout.
///
/// - `environment`: the environment in which Loco runs the command, as
///   `src/bin/main.rs` resolves it.
/// - `command`: the future of Loco's CLI, not yet polled.
///
/// # Errors
///
/// - [`watch`]'s error when a migration gave up on a lock.
/// - Loco's own error when the command failed otherwise, its refusal of the
///   configuration included: when this function cannot load the
///   configuration, it runs `command` without the watch and leaves the
///   refusal to Loco, which loads the same configuration.
pub async fn run<F>(environment: &Environment, command: F) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    bound_migrations();
    let Some((config, bound)) = bounded_config(environment).await else {
        return command.await;
    };
    let Some(application_name) = application_name_of(&config.database.uri) else {
        return command.await;
    };
    // Without the watch, the bound holds all the same; only the error names
    // less. Boxed: the connect future is large, and `watch` keeps it beside
    // Loco's CLI until the command has had its first turn.
    let connect = Box::pin(async { connect_watcher(&config.database).await.ok() });
    watch(connect, &application_name, bound, command).await
}

/// The configuration of `environment` as `App::load_config` hands it to
/// Loco in this process, with the migrator's URI, and its bound; `None`
/// when it is refused, which Loco then reports.
///
/// - `environment`: the command's environment.
async fn bounded_config(environment: &Environment) -> Option<(Config, MigrationLockTimeout)> {
    let config = App::load_config(environment).await.ok()?;
    let settings = Settings::from_section(config.settings.as_ref()).ok()?;
    Some((config, settings.migrations.lock_timeout_ms))
}

/// Opens the watch's one connection to the database of `database.uri`,
/// with the pool settings that matter for one connection.
///
/// - `database`: the `database` section, whose URI is the migrator's.
async fn connect_watcher(database: &DatabaseConfig) -> Result<DatabaseConnection> {
    let mut options = ConnectOptions::new(database.uri.clone());
    options
        .max_connections(1)
        .min_connections(0)
        .connect_timeout(Duration::from_millis(database.connect_timeout))
        .sqlx_logging(false);
    Ok(Database::connect(options).await?)
}

/// Runs `command` while it reads, every [`POLL`], which lock a session
/// named `application_name` waits for, and turns a `lock_not_available`
/// of `command` into the error of a migration that waited in vain.
///
/// `command` has the first turn, and every turn after it before the reads
/// (`tokio::select!` with `biased`): `connect` starts only once `command`
/// waits for the first time, so a command that ends at its first turn never
/// connects (see [`run`]). Both then run in this task, taking turns at every
/// await, and the reads end with the command. A read that the end
/// interrupts leaves its connection as it is, and this function closes it
/// before it returns.
///
/// The lock that it names is the last one seen within `bound` before the
/// command failed (`domain::migration_locks::seen_in_time`): the wait that
/// ended in the failure lasted the whole bound, so the watch saw it then,
/// and a wait seen earlier was another one. The sessions that it names as the
/// holders are those that the last read of that wait which saw any saw
/// (`domain::migration_locks::SeenWait::after`). The migration that it names is
/// the first that `seaql_migrations` does not record ([`first_pending`]),
/// because sea-orm-migration applies them in order and records each with
/// its own commit.
///
/// - `connect`: opens a connection to the migrator's database for the reads
///   of `pg_locks` and `seaql_migrations`; `None` runs `command` without
///   them, and the error then names neither the migration nor the lock.
/// - `application_name`: the name of the migrator's sessions, which no
///   other session has (`domain::migration_locks::migrator_application_name`).
/// - `bound`: the bound of the migrator's sessions, for the error and the
///   choice of the lock seen.
/// - `command`: the future that applies the migrations.
///
/// # Errors
///
/// - An [`Error::Message`] that names the migration, the lock and its
///   table, the sessions that held it, the bound and its key, when
///   `command` failed with `lock_not_available`.
/// - `command`'s own error otherwise.
pub async fn watch<C, F>(
    connect: C,
    application_name: &str,
    bound: MigrationLockTimeout,
    command: F,
) -> Result<()>
where
    C: Future<Output = Option<DatabaseConnection>>,
    F: Future<Output = Result<()>>,
{
    // Filled by the reads once they have connected, and read after the
    // command, when the reads have ended.
    let watcher: OnceLock<DatabaseConnection> = OnceLock::new();
    let mut last_seen: Option<(SeenWait, Instant)> = None;
    let outcome = {
        let reads = async {
            let Some(db) = connect.await else {
                return std::future::pending().await;
            };
            let db = watcher.get_or_init(|| db);
            loop {
                if let Ok(Some(seen)) = waiting_lock(db, application_name).await {
                    let earlier = last_seen.as_ref().map(|(earlier, _)| earlier);
                    last_seen = Some((seen.after(earlier), Instant::now()));
                }
                tokio::time::sleep(POLL).await;
            }
        };
        tokio::select! {
            // The command first, at every turn: see above.
            biased;
            outcome = command => outcome,
            never = reads => never,
        }
    };
    let failed_at = Instant::now();
    let outcome = match outcome {
        Err(error) if gave_up_waiting(&error) => {
            let wait = last_seen
                .filter(|(_, read_at)| seen_in_time(failed_at.duration_since(*read_at), bound))
                .map(|(seen, _)| seen.wait);
            let migration = match watcher.get() {
                Some(db) => first_pending(db).await.ok().flatten(),
                None => None,
            };
            Err(Error::Message(gave_up_message(
                migration.as_deref(),
                wait.as_ref(),
                bound,
                &error.to_string(),
            )))
        }
        outcome => outcome,
    };
    if let Some(db) = watcher.into_inner() {
        // The command's outcome is decided; a failed close changes nothing.
        let _ = db.close().await;
    }
    outcome
}

/// The lock that a session named `application_name` of `db`'s database asks
/// for and does not get, other than `db`'s own session, or `None` while no
/// such session waits. When several wait, the one with the lowest process
/// id. A wait that ends while PostgreSQL answers can come without the
/// sessions that held it ([`SeenWait::after`]).
///
/// - `db`: a connection to the database; its own session is left out.
/// - `application_name`: the `application_name` of the sessions watched.
///
/// # Errors
///
/// The database's error when the read fails.
pub async fn waiting_lock(
    db: &DatabaseConnection,
    application_name: &str,
) -> Result<Option<SeenWait>> {
    let row = WaitingLockRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        WAITING_LOCK,
        [application_name.into()],
    ))
    .one(db)
    .await?;
    Ok(row.map(SeenWait::from))
}

/// The name of the first migration of [`Migrator`] that `seaql_migrations`
/// of `db`'s database does not record, or `None` when every one is applied.
/// It reads only, and never creates the table.
///
/// - `db`: a connection to the migrated database.
///
/// # Errors
///
/// The database's error when the read fails, for example when the database
/// records a migration that this build does not know. A database without
/// `seaql_migrations` has every migration pending.
pub async fn first_pending(db: &DatabaseConnection) -> Result<Option<String>> {
    Ok(Migrator::get_pending_migrations_read_only(db)
        .await?
        .first()
        .map(|migration| migration.name().to_owned()))
}
