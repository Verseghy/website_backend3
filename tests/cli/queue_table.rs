//! `db migrate` sets up Loco's job queue table, as a start does (ADR 0075),
//! through the built `backend3-cli`.
//!
//! Each test starts from a database of its own that is empty, as the nightly
//! rehearsal's recreated database is (`cutover.md` §5.2), and runs the
//! command as production's migrate Job runs it: the binary with only the
//! variables that the test gives it. A job then goes through the queue with
//! no start in between, the second `db migrate` changes nothing, and a start
//! on the table that `db migrate` set up still works. The other tests cover
//! the `-e` option (also given twice), a command other than `db migrate`, a
//! set-up that fails after the migrations, a `db migrate` that Loco fails,
//! after which nothing is set up, and a set-up that a session holding the
//! table makes give up within its bound (ADR 0076), while a running
//! server's readiness check, which waits behind it, answers within that
//! bound and the moment that its answer takes. The check has to come in while
//! the set-up waits, which on a busy machine it may not: the test then stages
//! that again (`crate::support::staged`).

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use axum::http::StatusCode;
use axum_test::TestServer;
use backend3::app::App;
use loco_rs::{
    app::{AppContext, Hooks},
    bgworker::{
        BackgroundWorker, Queue,
        pg::{JobRegistry, PgQueue, RunOpts},
    },
    boot::StartMode,
    config::{Config, QueueConfig, WorkerMode},
    environment::Environment,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait};
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, timeout};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, LockRequest, cli_content_mac_key,
    cli_jwt_secret, cli_totp_key, load_committed_config, queue_jobs, queue_table_shape, run_cli,
    staged::{TooLate, stage},
    test_server, time_limit, wait_for_lock_request, with_empty_database,
};

/// How long one command, or one job through the queue, may take: all
/// migrations on a slow machine take a while.
pub(super) const PATIENCE: Duration = Duration::from_secs(180);

/// The bound of the set-up's wait for a lock in config/production.yaml and
/// config/development.yaml (`settings.job_queue.setup_lock_timeout_ms`,
/// ADR 0076), which `tests/boot/config_files.rs` pins.
const BOUND: Duration = Duration::from_secs(2);

/// What a readiness check, or the command's exit, may take beyond [`BOUND`]
/// on a loaded machine.
const SLACK: Duration = Duration::from_secs(10);

/// How long an answer may take on CI's runners once the set-up has given up
/// on its lock: the lock passed on to the readiness check's queue ping, the
/// ping's end and the answer. A check that began to wait behind the set-up
/// after the set-up began to wait answers within [`BOUND`] and this.
const ANSWER: Duration = Duration::from_secs(1);

/// The line that the set-up logs.
pub(super) const SET_UP: &str = "set up the job queue's table pg_loco_queue, as a start does";

/// The line of a configuration without a queue.
const NO_QUEUE: &str = "this configuration runs no job queue";

/// The start of the error of a set-up that failed after `db migrate`.
const SET_UP_FAILED: &str = "Error: `db migrate` applied the migrations, but the job queue's \
                             table (pg_loco_queue) could not be set up: ";

/// Runs `backend3-cli` with `args` in the development configuration on the
/// database of `url`, which holds the Postgres queue as production does.
fn run_in_development(url: &str, args: &[&str]) -> CliRun {
    let env = [
        ("LOCO_ENV", "development"),
        ("DATABASE_URL", url),
        ("LOG_LEVEL", "info"),
    ];
    run_cli(&env, args, PATIENCE)
}

/// Runs `backend3-cli` with `args` as production's migrate Job runs it:
/// `LOCO_ENV=production` and the variables that config/production.yaml
/// requires, with keys made at run time (ADR 0034 §3).
pub(super) fn run_in_production(url: &str, args: &[&str]) -> CliRun {
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let env = [
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", url),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        ("CONTENT_MAC_KEY", content_mac_key.as_str()),
    ];
    run_cli(&env, args, PATIENCE)
}

/// Asserts that `run` succeeded, and returns its stdout, the log.
pub(super) fn succeeded(run: &CliRun, args: &str) -> String {
    assert!(
        run.status.success(),
        "{args}: {}\n{}",
        run.stderr,
        run.stdout
    );
    run.stdout.clone()
}

/// What a command that ran in a blocking task wrote to stderr, or why the
/// task ended without its outcome, for a failure message.
///
/// - `run`: what the task's handle gave.
pub(super) fn stderr_of(run: Result<CliRun, tokio::task::JoinError>) -> String {
    run.map_or_else(|error| error.to_string(), |run| run.stderr)
}

/// Connects to the database of `url`.
pub(super) async fn connect(url: &str) -> DatabaseConnection {
    sea_orm::Database::connect(url)
        .await
        .expect("connect to the test's database")
}

/// The number that the first column of `sql`'s one row holds.
pub(super) async fn count(db: &DatabaseConnection, sql: &str) -> i64 {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// Asserts that every migration is recorded as applied.
pub(super) async fn assert_all_migrations_applied(db: &DatabaseConnection) {
    let applied = count(db, "SELECT count(*) FROM seaql_migrations").await;
    let known = i64::try_from(Migrator::migrations().len()).expect("a count");
    assert_eq!(applied, known);
}

/// The arguments of the probe job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ProbeArgs {
    /// Any number, to tell that the job's own arguments arrived.
    n: u32,
}

/// The worker of the round trip, which records the arguments of every job
/// that it runs.
#[derive(Clone, Default)]
struct Probe {
    seen: Arc<Mutex<Vec<ProbeArgs>>>,
}

#[async_trait]
impl BackgroundWorker<ProbeArgs> for Probe {
    fn build(_ctx: &AppContext) -> Self {
        Self::default()
    }

    fn class_name() -> String {
        "QueueTableProbe".to_owned()
    }

    async fn perform(&self, args: ProbeArgs) -> loco_rs::Result<()> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(args);
        Ok(())
    }
}

/// Enqueues one probe job on the database of `url` and runs Loco's worker
/// loop until the job is `completed`, with Loco's Postgres queue on a pool of
/// its own and without its set-up, as no start has run. Returns the job's id.
///
/// The queue's pool is closed before this returns, and that is what keeps a
/// later `db migrate` of the same database from waiting on it. Loco's
/// `dequeue` drops its transaction without a commit when no job is due, and
/// sqlx sends that rollback only from a task that runs after the connection
/// went back to the pool. The test's runtime has one thread, and the CLI runs
/// that follow block it, so that task may not run in time: the connection
/// would stay in its transaction, holding its lock on `pg_loco_queue`, and the
/// set-up's bounded wait (ADR 0076) would give up. Closing the pool ends every
/// connection of the queue, and with it any transaction still open.
///
/// - `url`: the database's URL, for the queue's own pool.
/// - `db`: the test's connection, which only watches the jobs table.
async fn run_one_job(url: &str, db: &DatabaseConnection) -> String {
    let own = connect(url).await;
    #[allow(
        clippy::default_trait_access,
        reason = "the token is tokio-util's CancellationToken, a crate backend3 does not \
                  depend on, so its type is not named here"
    )]
    let queue = Queue::from_provider(Arc::new(PgQueue {
        pool: own.get_postgres_connection_pool().clone(),
        registry: Arc::new(tokio::sync::Mutex::new(JobRegistry::new())),
        run_opts: RunOpts {
            num_workers: 1,
            poll_interval_sec: 1,
            reaper: None,
            retention: None,
        },
        token: Default::default(),
    }));
    let probe = Probe::default();
    queue.register(probe.clone()).await.expect("register");
    let id = queue
        .enqueue(Probe::class_name(), None, ProbeArgs { n: 7 }, None, None)
        .await
        .expect("enqueue")
        .expect("an id");
    let done = vec![(id.clone(), Probe::class_name(), "completed".to_owned())];
    let completed = async {
        while queue_jobs(db).await != done {
            sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::select! {
        ended = queue.run(Vec::new()) => panic!("the worker loop ended: {ended:?}"),
        waited = timeout(time_limit(PATIENCE), completed) => {
            waited.expect("the worker runs the job in time");
        }
    }
    queue.shutdown().expect("stop the worker");
    own.close().await.expect("close the queue's own pool");
    let seen = probe
        .seen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(seen, [ProbeArgs { n: 7 }]);
    id
}

/// The test configuration on the database of `url`, with production's way
/// to run jobs (the Postgres queue of config/development.yaml, which
/// `config_files.rs` keeps like production's) and no migration at boot.
async fn started_config(url: &str) -> Config {
    let mut config = App::load_config(&Environment::Test)
        .await
        .expect("load config/test.yaml");
    url.clone_into(&mut config.database.uri);
    config.database.auto_migrate = false;
    config.workers.mode = WorkerMode::BackgroundQueue;
    config.queue = load_committed_config(&Environment::Development).queue;
    let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
        panic!("a Postgres queue, got {:?}", config.queue);
    };
    url.clone_into(&mut queue.uri);
    config
}

#[tokio::test]
async fn db_migrate_sets_up_the_queue_on_a_fresh_database_and_a_second_changes_nothing() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        assert_eq!(queue_table_shape(&db).await, Vec::<String>::new());

        let log = succeeded(&run_in_production(&url, &["db", "migrate"]), "db migrate");
        assert!(log.contains(SET_UP), "{log}");
        assert_all_migrations_applied(&db).await;
        let shape = queue_table_shape(&db).await;
        assert!(
            shape
                .iter()
                .any(|line| line == "constraint pg_loco_queue_pkey PRIMARY KEY (id)"),
            "{shape:#?}"
        );

        // A job goes through the queue with no start in between.
        let id = run_one_job(&url, &db).await;
        let jobs = queue_jobs(&db).await;

        // The second run applies no migration and finds the table complete.
        let log = succeeded(
            &run_in_production(&url, &["db", "migrate"]),
            "db migrate again",
        );
        assert!(log.contains("No pending migrations"), "{log}");
        assert!(log.contains(SET_UP), "{log}");
        assert_all_migrations_applied(&db).await;
        assert_eq!(queue_table_shape(&db).await, shape);
        assert_eq!(queue_jobs(&db).await, jobs);

        // A start on the table that `db migrate` set up: Loco's set-up runs
        // again, finds nothing to add and keeps the jobs, and the queue is
        // ready. Without a worker, so that no pool outlives the start.
        let server = App::boot(
            StartMode::ServerOnly,
            &Environment::Test,
            started_config(&url).await,
        )
        .await
        .expect("the application starts");
        let router = server.router.clone().expect("a router");
        let readiness = test_server(router).get("/_readiness").await;
        assert_eq!(readiness.status_code(), StatusCode::OK);
        server
            .app_context
            .db
            .close_by_ref()
            .await
            .expect("close the start's pool");
        drop(server);
        assert_eq!(queue_table_shape(&db).await, shape);
        assert_eq!(queue_jobs(&db).await, jobs);
        assert!(jobs.iter().any(|(job, ..)| *job == id), "{jobs:?}");

        db.close().await.expect("close");
    })
    .await;
}

#[tokio::test]
async fn the_configuration_of_the_command_s_environment_decides() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        // config/e2e.yaml runs jobs inline: no queue, so no table, as a
        // start of it would leave. (config/test.yaml, which does the same,
        // logs nothing.)
        let env = [
            ("LOCO_ENV", "e2e"),
            ("DATABASE_URL", url.as_str()),
            ("LOG_LEVEL", "info"),
        ];
        let run = run_cli(&env, &["db", "migrate"], PATIENCE);
        let log = succeeded(&run, "db migrate in e2e");
        assert!(log.contains(NO_QUEUE), "{log}");
        assert!(!log.contains(SET_UP), "{log}");
        assert_eq!(queue_table_shape(&db).await, Vec::<String>::new());

        // clap takes `-e` once at each subcommand level and keeps the
        // deepest level's value, here e2e's: the set-up follows the
        // environment that Loco ran in, not the first `-e`.
        let args = ["-e", "development", "db", "migrate", "-e", "e2e"];
        let log = succeeded(
            &run_cli(&env, &args, PATIENCE),
            "-e development db migrate -e e2e",
        );
        assert!(log.contains(NO_QUEUE), "{log}");
        assert!(!log.contains(SET_UP), "{log}");
        assert_eq!(queue_table_shape(&db).await, Vec::<String>::new());

        // `-e` wins over LOCO_ENV, for the set-up as for Loco.
        let run = run_cli(&env, &["-e", "development", "db", "migrate"], PATIENCE);
        let log = succeeded(&run, "db migrate -e development");
        assert!(log.contains(SET_UP), "{log}");
        assert_ne!(queue_table_shape(&db).await, Vec::<String>::new());

        db.close().await.expect("close");
    })
    .await;
}

#[tokio::test]
async fn only_db_migrate_sets_the_table_up() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        // A command that applies no migration builds the same context, the
        // queue included, but sets nothing up, as before.
        let log = succeeded(&run_in_development(&url, &["db", "status"]), "db status");
        assert!(!log.contains(SET_UP), "{log}");
        assert!(!log.contains(NO_QUEUE), "{log}");
        assert_eq!(queue_table_shape(&db).await, Vec::<String>::new());

        let log = succeeded(&run_in_development(&url, &["db", "migrate"]), "db migrate");
        assert!(log.contains(SET_UP), "{log}");
        assert_ne!(queue_table_shape(&db).await, Vec::<String>::new());

        db.close().await.expect("close");
    })
    .await;
}

#[tokio::test]
async fn a_set_up_that_fails_keeps_the_migrations_and_says_what_to_do() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        // A table of an older Loco, without its primary key, whose job ids
        // are not unique: Loco's set-up cannot add the key and stops.
        db.execute_unprepared(
            "CREATE TABLE pg_loco_queue (id VARCHAR NOT NULL, name VARCHAR NOT NULL, \
             task_data JSONB NOT NULL, status VARCHAR NOT NULL DEFAULT 'queued', \
             run_at TIMESTAMPTZ NOT NULL, interval BIGINT, \
             created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), \
             updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), tags JSONB); \
             INSERT INTO pg_loco_queue (id, name, task_data, run_at) VALUES \
             ('twin', 'Invented', '{}', NOW()), ('twin', 'Invented', '{}', NOW())",
        )
        .await
        .expect("an older table");
        let before = queue_table_shape(&db).await;

        let run = run_in_development(&url, &["db", "migrate"]);
        assert_eq!(run.status.code(), Some(1), "{}", run.stderr);
        assert!(run.stderr.starts_with(SET_UP_FAILED), "{}", run.stderr);
        for part in [
            "cannot add a primary key to pg_loco_queue: job id 'twin' appears more than once",
            "The migrations stay applied.",
            "run `db migrate` again, which applies no migration twice and sets the",
            "(ADR 0075)",
        ] {
            assert!(run.stderr.contains(part), "{part}: {}", run.stderr);
        }
        assert!(!run.stdout.contains(SET_UP), "{}", run.stdout);
        assert_all_migrations_applied(&db).await;
        // Loco's set-up runs in one transaction: the table is as it was.
        assert_eq!(queue_table_shape(&db).await, before);

        db.close().await.expect("close");
    })
    .await;
}

#[tokio::test]
async fn nothing_is_set_up_after_a_command_that_loco_failed() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        // Only new connections get the setting; the migrations' first
        // statement creates their own table, which a read-only database
        // refuses.
        db.execute_unprepared(
            "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET \
             default_transaction_read_only = on', current_database()); END $$",
        )
        .await
        .expect("make the database read-only");

        let run = run_in_development(&url, &["db", "migrate"]);
        assert!(!run.status.success(), "{}", run.stdout);
        assert!(
            run.stderr.contains("read-only transaction"),
            "{}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("could not be set up"),
            "{}",
            run.stderr
        );
        assert!(!run.stdout.contains(SET_UP), "{}", run.stdout);
        assert_eq!(queue_table_shape(&db).await, Vec::<String>::new());

        db.close().await.expect("close");
    })
    .await;
}

/// Asserts that `run` is a `db migrate` with nothing to apply whose set-up
/// of the queue's table gave up on its lock: its exit code and what its error
/// says.
fn assert_set_up_gave_up(run: &CliRun) {
    assert_eq!(run.status.code(), Some(1), "{}", run.stderr);
    assert!(run.stderr.starts_with(SET_UP_FAILED), "{}", run.stderr);
    for part in [
        "the set-up waited 2000 ms (settings.job_queue.setup_lock_timeout_ms) for a lock in \
         vain and gave up",
        "It takes an ACCESS EXCLUSIVE lock on pg_loco_queue",
        "(ADR 0076)",
        "the table is as it was",
        "The migrations stay applied.",
        "run `db migrate` again",
    ] {
        assert!(run.stderr.contains(part), "{part}: {}", run.stderr);
    }
    assert!(!run.stdout.contains(SET_UP), "{}", run.stdout);
}

/// Runs `db migrate` as production's migrate Job runs it before every
/// deployment, with no migration pending, while another session holds the
/// queue's table, and asks the running server for its readiness while the
/// set-up waits. The check's queue ping waits behind the set-up, and the
/// check answers once the set-up has given up.
///
/// Asserts what holds however late the check comes in: the command waits at
/// least the bound, gives up, exits and says why, and the check answers
/// `200`, for which it would wait as long as the holder without the bound.
///
/// - `url`: the test's database, migrated, whose queue table is held.
/// - `db`: a connection to it, outside the sessions that take part.
/// - `probe`: the running server on it.
///
/// Returns [`TooLate`] when the set-up had given up before the check was seen
/// waiting behind it, or when the check took longer than the bound and an
/// [`ANSWER`].
async fn set_up_with_a_check_behind(
    url: &str,
    db: &DatabaseConnection,
    probe: &TestServer,
) -> Result<(), TooLate> {
    let started = Instant::now();
    let migrate_url = url.to_owned();
    let mut migrate =
        tokio::task::spawn_blocking(move || run_in_production(&migrate_url, &["db", "migrate"]));
    let assert_gave_up_in_time = |run: &CliRun| {
        let took = started.elapsed();
        assert!(took >= BOUND, "{took:?}");
        assert_set_up_gave_up(run);
    };
    tokio::select! {
        () = wait_for_lock_request(db, LockRequest::QueueTable("AccessExclusiveLock")) => {}
        run = &mut migrate => {
            assert_gave_up_in_time(&run.expect("the command ran"));
            return Err(TooLate("the set-up gave up before it was seen waiting".to_owned()));
        }
    }
    let asked = Instant::now();

    let mut readiness = Box::pin(async {
        let response = probe.get("/_readiness").await;
        (response, Instant::now())
    });
    let too_early = tokio::select! {
        () = wait_for_lock_request(db, LockRequest::QueueTable("AccessShareLock")) => None,
        answer = &mut readiness => Some(answer),
    };
    let queued = too_early.is_none();
    let (response, answered) = match too_early {
        Some(answer) => answer,
        // Without the bound, the check would wait as long as the holder.
        None => timeout(time_limit(BOUND + SLACK), readiness)
            .await
            .expect("the readiness check answers within the bound"),
    };
    assert_eq!(response.status_code(), StatusCode::OK);

    let run = migrate.await.expect("the command ran");
    let exited = asked.elapsed();
    assert!(exited <= time_limit(BOUND + SLACK), "{exited:?}");
    assert_gave_up_in_time(&run);

    if !queued {
        return Err(TooLate(
            "the set-up gave up before the check was seen waiting behind it".to_owned(),
        ));
    }
    // The set-up's wait began before `asked`, so the check, which waited
    // behind it, answers within the bound after it, give or take the moment
    // that the answer takes.
    let waited = answered.duration_since(asked);
    if waited > BOUND + time_limit(ANSWER) {
        return Err(TooLate(format!("the readiness check took {waited:?}")));
    }
    Ok(())
}

#[tokio::test]
async fn a_set_up_held_up_by_a_reader_gives_up_in_time_and_keeps_the_migrations() {
    with_empty_database(|url| async move {
        let db = connect(&url).await;
        succeeded(&run_in_production(&url, &["db", "migrate"]), "db migrate");
        let shape = queue_table_shape(&db).await;

        // A running server on the same database, whose readiness pings the
        // queue as Loco's `/_readiness` does. Without a worker, so that no
        // pool outlives the test.
        let server = App::boot(
            StartMode::ServerOnly,
            &Environment::Test,
            started_config(&url).await,
        )
        .await
        .expect("the application starts");
        let probe = test_server(server.router.clone().expect("a router"));
        assert_eq!(probe.get("/_readiness").await.status_code(), StatusCode::OK);

        // A session that read the table and keeps its transaction open, as a
        // long read or a pg_dump does, for the whole run of the command.
        let holder = connect(&url).await;
        let held = holder.begin().await.expect("begin");
        held.execute_unprepared("SELECT count(*) FROM pg_loco_queue")
            .await
            .expect("read the table");

        stage(async || {
            let outcome = set_up_with_a_check_behind(&url, &db, &probe).await;
            assert_all_migrations_applied(&db).await;
            assert_eq!(queue_table_shape(&db).await, shape);
            outcome
        })
        .await;

        // Once the holder has ended, the next `db migrate` applies nothing
        // and sets the table up, changing nothing.
        held.rollback().await.expect("end the holder's transaction");
        holder.close().await.expect("close the holder");
        let log = succeeded(
            &run_in_production(&url, &["db", "migrate"]),
            "db migrate again",
        );
        assert!(log.contains("No pending migrations"), "{log}");
        assert!(log.contains(SET_UP), "{log}");
        assert_eq!(queue_table_shape(&db).await, shape);
        assert_eq!(probe.get("/_readiness").await.status_code(), StatusCode::OK);

        server
            .app_context
            .db
            .close_by_ref()
            .await
            .expect("close the start's pool");
        drop(server);
        db.close().await.expect("close");
    })
    .await;
}
