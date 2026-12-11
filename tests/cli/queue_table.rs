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
//! set-up that fails after the migrations, and a `db migrate` that Loco
//! fails, after which nothing is set up.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use axum::http::StatusCode;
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
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, timeout};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, cli_jwt_secret, cli_totp_key,
    load_committed_config, queue_jobs, queue_table_shape, run_cli, test_server, time_limit,
    with_empty_database,
};

/// How long one command, or one job through the queue, may take: all
/// migrations on a slow machine take a while.
const PATIENCE: Duration = Duration::from_secs(180);

/// The line that the set-up logs.
const SET_UP: &str = "set up the job queue's table pg_loco_queue, as a start does";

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
fn run_in_production(url: &str, args: &[&str]) -> CliRun {
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let env = [
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", url),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
    ];
    run_cli(&env, args, PATIENCE)
}

/// Asserts that `run` succeeded, and returns its stdout, the log.
fn succeeded(run: &CliRun, args: &str) -> String {
    assert!(
        run.status.success(),
        "{args}: {}\n{}",
        run.stderr,
        run.stdout
    );
    run.stdout.clone()
}

/// Connects to the database of `url`.
async fn connect(url: &str) -> DatabaseConnection {
    sea_orm::Database::connect(url)
        .await
        .expect("connect to the test's database")
}

/// The number that the first column of `sql`'s one row holds.
async fn count(db: &DatabaseConnection, sql: &str) -> i64 {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// Asserts that every migration is recorded as applied.
async fn assert_all_migrations_applied(db: &DatabaseConnection) {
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

/// Enqueues one probe job on the database of `db` and runs Loco's worker
/// loop until the job is `completed`, with Loco's Postgres queue on a pool of
/// the test's own and without its set-up, as no start has run. Returns the
/// job's id.
///
/// - `db`: a connection to the database, whose pool the queue uses and the
///   caller closes.
async fn run_one_job(db: &DatabaseConnection) -> String {
    #[allow(
        clippy::default_trait_access,
        reason = "the token is tokio-util's CancellationToken, a crate backend3 does not \
                  depend on, so its type is not named here"
    )]
    let queue = Queue::from_provider(Arc::new(PgQueue {
        pool: db.get_postgres_connection_pool().clone(),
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
        let id = run_one_job(&db).await;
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
