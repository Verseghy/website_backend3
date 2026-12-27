//! `workers::migration_locks`: the bound on the lock wait of the migrations
//! that `db migrate` applies, and the error of a migration that gave up
//! (ADR 0079). `tests/cli/migration_locks.rs` runs the command through the
//! built binary.
//!
//! Each test that needs a database starts from an empty one of its own
//! (`with_empty_database`), migrated as far as it needs. The tests of the
//! watch hold a table in a session of their own, as an open transaction that
//! wrote it holds it, and make a session of the migrator's pool ask for a
//! lock that conflicts with it, as a migration that adds a foreign key does.
//!
//! PostgreSQL counts the bound down also while the test's process gets no
//! turn, so no test takes it for granted that `pg_locks` is read within it.
//! Where the bound does not matter, the wait lasts until the holder ends, and
//! races what the test does meanwhile, so that a request that does not wait
//! fails with its own message. Where the bound ends the wait, the test stages
//! it again when the watch was too late to see it (`crate::support::staged`).

use std::{
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use backend3::{
    app::with_migrator_uri,
    domain::migration_locks::{
        LockWait, MigrationLockTimeout, migrator_application_name, migrator_uri,
    },
    workers::migration_locks::{first_pending, waiting_lock, watch},
};
use loco_rs::{
    Error,
    config::{Config, QueueConfig},
    environment::Environment,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{
    ConnectionTrait, Database, DatabaseConnection, DatabaseTransaction, DbBackend, Statement,
    TransactionTrait,
};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    cli::migration_locks::check_lock_seen,
    support::{
        LockRequest, load_committed_config, staged::stage, time_limit, wait_for_lock_request,
        with_empty_database,
    },
};

/// The migration that the tests leave pending, the first of
/// [`Migrator::migrations`] after a partial run.
const EVENTS: &str = "m20261211_030000_events";

/// The table that the tests hold, which no migration knows.
const TABLE: &str = "lock_probe";

/// The bound of the migrator's sessions in the tests, the committed one: the
/// watch reads `pg_locks` within it unless the machine is very busy.
const BOUND_MS: u64 = 2000;

/// A bound that no committed configuration has, so that a migrator's pool
/// that waits it can have taken it from its configuration only.
const OWN_BOUND_MS: u64 = 500;

/// The process id in the name of the migrator's sessions in the tests: any
/// number, since the tests build the URIs themselves.
const PROCESS: u32 = 4242;

/// What a command may take beyond its bound on a loaded machine.
const SLACK: Duration = Duration::from_secs(10);

/// The bound of the tests, checked.
fn bound() -> MigrationLockTimeout {
    MigrationLockTimeout::new(BOUND_MS).expect("a bound in range")
}

/// The URI of the migrator's pool on the database of `url`, with the bound
/// of the tests and the name of [`PROCESS`].
fn migrator_url(url: &str) -> String {
    migrator_uri(url, bound(), PROCESS).expect("a URL").uri
}

/// `url` with one more query parameter.
fn with_parameter(url: &str, name: &str, value: &str) -> String {
    let mut url = url::Url::parse(url).expect("a URL");
    url.query_pairs_mut().append_pair(name, value);
    url.into()
}

/// Connects to the database of `url`.
async fn connect(url: &str) -> DatabaseConnection {
    Database::connect(url)
        .await
        .expect("connect to the test's database")
}

/// The connection of the watch, as `run` opens it: with the migrator's URI,
/// so as the same role and with the same name, which the watch leaves out
/// for its own session. [`watch`] closes it. Boxed, as `run` boxes it: the
/// connect future is large.
///
/// - `url`: the migrator's URI.
fn watcher(url: &str) -> Pin<Box<impl Future<Output = Option<DatabaseConnection>> + '_>> {
    Box::pin(async move { Some(connect(url).await) })
}

/// The text in the first column of `sql`'s one row.
async fn text(db: &impl ConnectionTrait, sql: &str) -> String {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("a text")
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

/// Applies the migrations before [`EVENTS`] to the database of `url`, on a
/// connection that is closed again.
async fn migrate_before_events(url: &str) {
    let index = Migrator::migrations()
        .iter()
        .position(|migration| migration.name() == EVENTS)
        .unwrap_or_else(|| panic!("{EVENTS} is a migration of the Migrator"));
    let db = connect(url).await;
    Migrator::up(&db, Some(u32::try_from(index).expect("a count")))
        .await
        .expect("apply the migrations before the events");
    db.close().await.expect("close");
}

/// Creates [`TABLE`] and holds it in a transaction of a session of its own,
/// as an open transaction that wrote it holds it (`ROW EXCLUSIVE`), and
/// returns that session, the transaction and its process id.
async fn hold_the_table(url: &str) -> (DatabaseConnection, DatabaseTransaction, i32) {
    let holder = connect(url).await;
    holder
        .execute_unprepared(&format!("CREATE TABLE {TABLE} (id integer PRIMARY KEY)"))
        .await
        .expect("create the table");
    let held = holder.begin().await.expect("begin");
    held.execute_unprepared(&format!("LOCK TABLE {TABLE} IN ROW EXCLUSIVE MODE"))
        .await
        .expect("hold the table");
    let holder_pid = pid(&held).await;
    (holder, held, holder_pid)
}

/// Asks for the lock that a migration takes to add a foreign key that points
/// at [`TABLE`], `SHARE ROW EXCLUSIVE`, in a transaction on `db`, as Loco's
/// `db migrate` asks for it, and commits.
///
/// - `db`: a connection of the migrator's pool.
async fn add_a_foreign_key(db: &DatabaseConnection) -> loco_rs::Result<()> {
    let txn = db.begin().await?;
    txn.execute_unprepared(&format!("LOCK TABLE {TABLE} IN SHARE ROW EXCLUSIVE MODE"))
        .await?;
    txn.commit().await?;
    Ok(())
}

/// Asks for the same lock as [`add_a_foreign_key`] without waiting for it
/// (`NOWAIT`): PostgreSQL refuses it at once with `lock_not_available`, the
/// error of a wait that ran out, while no wait ever shows in `pg_locks`.
///
/// - `db`: a connection of the migrator's pool.
async fn ask_without_waiting(db: &DatabaseConnection) -> loco_rs::Result<()> {
    let txn = db.begin().await?;
    txn.execute_unprepared(&format!(
        "LOCK TABLE {TABLE} IN SHARE ROW EXCLUSIVE MODE NOWAIT"
    ))
    .await?;
    txn.commit().await?;
    Ok(())
}

/// The wait that the watch should report for the migrator's request.
fn expected_wait(holder_pid: i32) -> LockWait {
    LockWait {
        locktype: "relation".to_owned(),
        mode: "ShareRowExclusiveLock".to_owned(),
        relation: Some(TABLE.to_owned()),
        relkind: Some("r".to_owned()),
        blockers: vec![holder_pid],
    }
}

/// Writes `value` into `settings.migrations.lock_timeout_ms` of `config`, as
/// a configuration file would set it.
///
/// - `config`: the configuration to change.
/// - `value`: the value of the key, checked only when it is read.
fn set_bound(config: &mut Config, value: Value) {
    config.settings.as_mut().expect("a settings section")["migrations"]["lock_timeout_ms"] = value;
}

#[test]
fn every_migration_runs_in_a_transaction_of_its_own() {
    // What a migration that gave up leaves behind rests on this
    // (ADR 0079): sea-orm-migration runs a migration in a transaction of its
    // own on PostgreSQL unless it says otherwise. A decision on online
    // schema changes (ADR 0079 §5) may allow exceptions; this is the test to
    // change then.
    let without: Vec<String> = Migrator::migrations()
        .iter()
        .filter(|migration| migration.use_transaction() == Some(false))
        .map(|migration| migration.name().to_owned())
        .collect();
    assert_eq!(without, Vec::<String>::new());
}

#[tokio::test]
async fn only_the_migrator_s_pool_gets_the_bound_of_its_configuration_and_its_name() {
    with_empty_database(|url| async move {
        // Production's way to run jobs, on the test's database: the queue's
        // pool has a URI of its own. The database URI names its sessions,
        // as one that the server shares could.
        let mut config: Config = load_committed_config(&Environment::Development);
        config.database.uri = with_parameter(&url, "application_name", "server");
        let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
            panic!("a Postgres queue, got {:?}", config.queue);
        };
        queue.uri.clone_from(&url);

        // A bound that no committed configuration has: a pool that waits it
        // can have taken it from the configuration only.
        set_bound(&mut config, json!(OWN_BOUND_MS));
        let bounded = with_migrator_uri(config.clone(), PROCESS).expect("a URL");
        let migrator = connect(&bounded.database.uri).await;
        assert_eq!(text(&migrator, "SHOW lock_timeout").await, "500ms");
        assert_eq!(text(&migrator, "SHOW statement_timeout").await, "0");
        // The migrator's own name, in place of the URI's.
        assert_eq!(
            text(&migrator, "SHOW application_name").await,
            migrator_application_name(PROCESS)
        );
        migrator.close().await.expect("close");

        // The queue's pool keeps its URI, and no bound (ADR 0076).
        let Some(QueueConfig::Postgres(queue)) = &bounded.queue else {
            panic!("a Postgres queue");
        };
        assert_eq!(queue.uri, url);
        let queue = connect(&queue.uri).await;
        assert_eq!(text(&queue, "SHOW lock_timeout").await, "0");
        queue.close().await.expect("close");

        // A bound that PostgreSQL would read as none is refused, naming the
        // key.
        let mut unbounded = config.clone();
        set_bound(&mut unbounded, json!(0));
        let error = with_migrator_uri(unbounded, PROCESS)
            .expect_err("no bound")
            .to_string();
        assert!(
            error.contains(
                "invalid configuration at `settings.migrations.lock_timeout_ms`: is 0; set a \
                 whole number of milliseconds from 100 to 10000"
            ),
            "{error}"
        );

        // A URI that is not a URL is refused without its text.
        let mut broken = config;
        broken.database.uri = "postgres://loco:secret@[::1/db".to_owned();
        let error = with_migrator_uri(broken, PROCESS)
            .expect_err("not a URL")
            .to_string();
        assert!(error.contains("database.uri"), "{error}");
        assert!(!error.contains("secret"), "{error}");
    })
    .await;
}

#[tokio::test]
async fn the_first_pending_migration_is_read_without_writing() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        // No `seaql_migrations` yet: every migration is pending, and the
        // read does not create the table.
        let first = Migrator::migrations()
            .first()
            .map(|migration| migration.name().to_owned());
        assert_eq!(first_pending(&db).await.expect("read"), first);
        assert_eq!(
            text(
                &db,
                "SELECT coalesce(to_regclass('seaql_migrations')::text, 'none')"
            )
            .await,
            "none"
        );

        migrate_before_events(&url).await;
        assert_eq!(
            first_pending(&db).await.expect("read").as_deref(),
            Some(EVENTS)
        );

        Migrator::up(&db, None).await.expect("apply the rest");
        assert_eq!(first_pending(&db).await.expect("read"), None);
        db.close().await.expect("close");
    })
    .await;
}

#[tokio::test]
async fn the_watch_sees_a_migrator_s_wait_and_who_holds_it() {
    with_empty_database(|url| async move {
        let (holder, held, holder_pid) = hold_the_table(&url).await;
        let db = connect(&url).await;
        let name = migrator_application_name(PROCESS);
        // A session of the migrator, without its bound: the wait lasts until
        // the holder ends, however long the reads below take.
        let migrator = connect(&with_parameter(&url, "application_name", &name)).await;
        // The watch connects as the migrator does, with its name, and leaves
        // its own session out.
        let watcher = connect(&migrator_url(&url)).await;
        assert_eq!(waiting_lock(&watcher, &name).await.expect("read"), None);

        let mut request = Box::pin(add_a_foreign_key(&migrator));
        let reads = async {
            let asked = LockRequest::Table {
                table: TABLE,
                mode: "ShareRowExclusiveLock",
            };
            wait_for_lock_request(&db, asked).await;
            let seen = waiting_lock(&watcher, &name).await.expect("read");
            assert_eq!(seen.map(|seen| seen.wait), Some(expected_wait(holder_pid)));
            // The sessions of another `db migrate`, and of anything else, are
            // not watched.
            for other in [
                migrator_application_name(PROCESS + 1),
                "another application".to_owned(),
            ] {
                assert_eq!(
                    waiting_lock(&watcher, &other).await.expect("read"),
                    None,
                    "{other}"
                );
            }
        };
        tokio::select! {
            () = reads => {}
            outcome = &mut request => panic!("the request does not wait: {outcome:?}"),
        }

        // Once the request has its lock, nothing waits.
        held.rollback().await.expect("end the holder's transaction");
        request.await.expect("the request goes through");
        assert_eq!(waiting_lock(&watcher, &name).await.expect("read"), None);
        for connection in [holder, db, migrator, watcher] {
            connection.close().await.expect("close");
        }
    })
    .await;
}

#[tokio::test]
async fn a_migration_that_gave_up_is_named_with_its_lock_and_its_table() {
    with_empty_database(|url| async move {
        migrate_before_events(&url).await;
        let (holder, held, holder_pid) = hold_the_table(&url).await;
        let name = migrator_application_name(PROCESS);
        let migrator = connect(&migrator_url(&url)).await;

        stage(async || {
            let error = timeout(
                time_limit(Duration::from_millis(BOUND_MS) + SLACK),
                watch(
                    watcher(&migrator_url(&url)),
                    &name,
                    bound(),
                    add_a_foreign_key(&migrator),
                ),
            )
            .await
            .expect("the command gives up within its bound")
            .expect_err("the command gave up")
            .to_string();
            // What the error says also when the watch saw nothing.
            for part in [
                " waited 2000 ms (settings.migrations.lock_timeout_ms) for a lock in vain and \
                 gave up (",
                "canceling statement due to lock timeout",
                "(ADR 0079)",
            ] {
                assert!(error.contains(part), "{part}: {error}");
            }
            // The watch may also be too late to connect, and then it cannot
            // read the migration's name either. A watch that misses the lock
            // in only some runs is staged again as well: which reads count,
            // and whose holders, is tested without a clock in
            // `domain::migration_locks`.
            check_lock_seen(&error)?;
            assert!(
                error.starts_with(&format!("the migration {EVENTS} waited ")),
                "{error}"
            );
            let lock = format!(
                "It waited for ShareRowExclusiveLock on the table {TABLE}, which the session \
                 with pid {holder_pid} held: "
            );
            assert!(error.contains(&lock), "{error}");
            Ok(())
        })
        .await;

        // Without the watch, the bound holds all the same, and the error
        // says what it could not see.
        let error = watch(async { None }, &name, bound(), add_a_foreign_key(&migrator))
            .await
            .expect_err("the command gave up")
            .to_string();
        assert!(
            error.starts_with(
                "the first pending migration (`db status` lists it) waited 2000 ms \
                 (settings.migrations.lock_timeout_ms) for a lock in vain"
            ),
            "{error}"
        );
        assert!(
            error.contains("The lock that it waited for was not seen"),
            "{error}"
        );

        // Once the holder has ended, the command goes through.
        held.rollback().await.expect("end the holder's transaction");
        watch(
            watcher(&migrator_url(&url)),
            &name,
            bound(),
            add_a_foreign_key(&migrator),
        )
        .await
        .expect("the command goes through");
        for connection in [holder, migrator] {
            connection.close().await.expect("close");
        }
    })
    .await;
}

/// A schema whose `pg_blocking_pids` knows the holders at its first call and
/// none at every later one. A read of the watch gets that answer when the
/// wait ends between PostgreSQL's list of the locks, which still has it, and
/// its question who holds them, a moment that no test can hit on purpose.
/// The sequence `probe.reads` counts the calls.
const HOLDERS_SEEN_ONCE: &str = "CREATE SCHEMA probe; CREATE SEQUENCE probe.reads; \
     CREATE FUNCTION probe.pg_blocking_pids(integer) RETURNS integer[] LANGUAGE sql VOLATILE \
     RETURN CASE WHEN nextval('probe.reads') = 1 THEN pg_catalog.pg_blocking_pids($1) \
     ELSE '{}'::integer[] END";

/// Polls until `sql`, which gives one boolean, is true.
///
/// - `db`: a connection to the test's database, outside the sessions that
///   `sql` asks about.
async fn until(db: &DatabaseConnection, sql: &str) {
    while text(db, &format!("SELECT ({sql})::text")).await != "true" {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_last_read_without_the_holder_does_not_forget_who_held_the_lock() {
    // Nothing here depends on how long anything takes: the wait lasts until
    // the holder ends, the watch connects once the wait shows, and the
    // command fails once the watch has read the wait without its holder.
    with_empty_database(|url| async move {
        let (holder, held, holder_pid) = hold_the_table(&url).await;
        let db = connect(&url).await;
        db.execute_unprepared(HOLDERS_SEEN_ONCE)
            .await
            .expect("create the probe");
        let name = migrator_application_name(PROCESS);
        // The migrator's sessions, without their bound.
        let migrator = connect(&with_parameter(&url, "application_name", &name)).await;
        let refused = connect(&migrator_url(&url)).await;
        // The watch asks the probe instead of PostgreSQL's own function.
        let watcher_url = with_parameter(
            &migrator_url(&url),
            "options",
            "-c search_path=probe,pg_catalog,public",
        );

        let mut request = Box::pin(add_a_foreign_key(&migrator));
        let command = async {
            tokio::select! {
                // The third read began, so the watch has taken in the second.
                () = until(&db, "SELECT is_called AND last_value >= 3 FROM probe.reads") => {}
                outcome = &mut request => panic!("the request does not wait: {outcome:?}"),
            }
            ask_without_waiting(&refused).await
        };
        let connect_once_it_waits = Box::pin(async {
            let waits = "SELECT count(*) = 1 FROM pg_locks WHERE NOT granted \
                 AND waitstart IS NOT NULL AND relation = 'lock_probe'::regclass \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())";
            until(&db, waits).await;
            Some(connect(&watcher_url).await)
        });
        let longest = MigrationLockTimeout::new(10_000).expect("a bound in range");
        let error = timeout(
            time_limit(Duration::from_secs(60)),
            watch(connect_once_it_waits, &name, longest, command),
        )
        .await
        .expect("the watch reads the wait three times")
        .expect_err("the command was refused")
        .to_string();
        assert!(
            error.contains(&format!(
                "It waited for ShareRowExclusiveLock on the table {TABLE}, which the session \
                 with pid {holder_pid} held: "
            )),
            "{error}"
        );

        held.rollback().await.expect("end the holder's transaction");
        request.await.expect("the request goes through");
        for connection in [holder, db, migrator, refused] {
            connection.close().await.expect("close");
        }
    })
    .await;
}

#[tokio::test]
async fn a_wait_seen_longer_ago_than_the_bound_is_not_named() {
    // ADR 0079 §3: the wait that ends in `lock_not_available` lasted the
    // whole bound, so a wait last seen longer ago than the bound before the
    // failure was another one, and the error names none rather than a wrong
    // one. The test before this one shows that the watch sees such a wait.
    with_empty_database(|url| async move {
        let (holder, held, holder_pid) = hold_the_table(&url).await;
        let name = migrator_application_name(PROCESS);
        let migrator = connect(&migrator_url(&url)).await;
        let bound_time = Duration::from_millis(BOUND_MS);

        let command = async {
            // A wait that the watch sees, and that gives up after the
            // bound; the command goes on.
            let first = add_a_foreign_key(&migrator).await;
            assert!(first.is_err(), "{first:?}");
            // Then longer than the bound with no wait at all ...
            tokio::time::sleep(bound_time + Duration::from_millis(500)).await;
            // ... and a refusal that no wait came before.
            ask_without_waiting(&migrator).await
        };
        let error = timeout(
            time_limit(2 * bound_time + SLACK),
            watch(watcher(&migrator_url(&url)), &name, bound(), command),
        )
        .await
        .expect("the command ends within its waits")
        .expect_err("the command gave up")
        .to_string();
        assert!(
            error.contains("The lock that it waited for was not seen"),
            "{error}"
        );
        assert!(!error.contains(&format!("pid {holder_pid}")), "{error}");

        held.rollback().await.expect("end the holder's transaction");
        for connection in [holder, migrator] {
            connection.close().await.expect("close");
        }
    })
    .await;
}

#[tokio::test]
async fn the_watch_connects_only_once_the_command_has_had_its_first_turn() {
    // Loco's CLI reads its arguments at its first turn, and clap ends the
    // process there for `--help` or a refused argument: such a command must
    // not connect for the watch (ADR 0079 §3).
    let connected = AtomicBool::new(false);
    let connect = async {
        connected.store(true, Ordering::SeqCst);
        None
    };
    watch(connect, "x", bound(), async { Ok(()) })
        .await
        .expect("the command's own success");
    assert!(!connected.load(Ordering::SeqCst));

    // A command that waits lets the watch connect meanwhile.
    let connect = async {
        connected.store(true, Ordering::SeqCst);
        None
    };
    watch(connect, "x", bound(), async {
        tokio::task::yield_now().await;
        Ok(())
    })
    .await
    .expect("the command's own success");
    assert!(connected.load(Ordering::SeqCst));
}

#[tokio::test]
async fn any_other_outcome_of_the_command_stays_its_own() {
    with_empty_database(|url| async move {
        let name = migrator_application_name(PROCESS);
        let refused = watch(watcher(&migrator_url(&url)), &name, bound(), async {
            // A turn, so that the watch starts to connect.
            tokio::task::yield_now().await;
            Err(Error::string("refused for another reason"))
        })
        .await
        .expect_err("the command's own error");
        assert_eq!(refused.to_string(), "refused for another reason");
        let failed = watch(async { None }, &name, bound(), async {
            Err(Error::string("failed without a watch"))
        })
        .await
        .expect_err("the command's own error");
        assert_eq!(failed.to_string(), "failed without a watch");
        watch(watcher(&migrator_url(&url)), &name, bound(), async {
            tokio::task::yield_now().await;
            Ok(())
        })
        .await
        .expect("the command's own success");
    })
    .await;
}
