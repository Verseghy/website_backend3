//! Helpers shared by the integration tests.
//!
//! The `/api/v1` specification tests (public-api.md §16) have helpers of
//! their own: [`fixtures`], the named fixtures of public-api.md §17.1 with
//! the soft-deleted twin of every public row (ADR 0011); [`openapi_schema`],
//! the validation of a body against the served OpenAPI document (ADR 0005
//! §4); [`public_samples`], the per-route samples of the global suite;
//! [`public_sizes`], what bounds the list of each route (ADR 0023 §4); and
//! [`public_rules`], the global rules of §16.3 that the suite checks.
//!
//! - [`safety_net`]: the checks every admin-editable entity runs on its own
//!   write methods (ADR 0011), and [`probe_notes`], the test-only entity
//!   they are proven on.
//! - [`trash`]: the checks every entity with a trash runs on its delete,
//!   restore and purge, and on their routes (ADR 0011 §6), proven on the same
//!   entity.
//! - [`record_types`]: one line for every record type, with its table, its
//!   routes, its trash and where the public side shows it, held to what the
//!   application lists (ADR 0011 §1), and [`safety_net_run`], which takes each
//!   type through its life over the HTTP API.
//! - [`owned_file_probes`]: a test-only entity that owns files in every
//!   column shape, with its file-owner registrations, for the owned-files
//!   model, the `DeleteOwnedFiles` worker and the `orphan_sweep` task
//!   (ADR 0011 §6, ADR 0016 §3).
//! - [`queued`]: a copy of the test's context that queues jobs as
//!   production does, and the jobs it queued, for the tests that run under
//!   `ForegroundBlocking`.
//! - [`admin_probe`]: probe tables for the admin route table's guard
//!   (ADR 0007 §5), with invented accounts, their grants and their session
//!   tokens.
//! - [`session_refresh`]: session tokens placed on the app clock's timeline
//!   for the tests of the sliding refresh (ADR 0006 §1), and readers of the
//!   cookie it sets.
//! - [`authz_matrix`]: the role matrix harness, which calls every route of
//!   a route table as each role, as no role, as each single grant and as
//!   each all-but-one set, against what the route's requirement says
//!   (ADR 0007 §5).
//! - [`form_rules`]: the harness of the shared form and validation rules
//!   (parity SHR-07, SHR-09, SHR-10, SHR-13), which sends every field of a
//!   registry of admin writes its limits, empty values and unknown members,
//!   and compares the registry with the route table and the schema.
//! - [`caches`]: the `Null` and the in-memory cache, and one that records its
//!   inserts or fails, for the tests of what is kept in Loco's cache (ADR 0016
//!   §2).
//! - [`concurrent`]: a second pool and a wait for a lock, for the model
//!   tests that run two saves at the same time.
//! - [`log_capture`]: the one way in which a test takes the log lines of the
//!   code it runs, so that it loses none beside other tests or to another
//!   thread.
//! - [`hashing_cost`]: a hasher that counts, for the tests that several paths
//!   compute the same password hashes.
//! - [`library_patterns`]: which texts name an entry of the media library,
//!   written as SQL `LIKE` patterns, which `domain::media_references` is held
//!   to.
//! - [`slow_database`](slow_database::slow_database): a proxy that makes the
//!   test's database slow to answer.
//! - [`staged`]: a scene that a test stages while a bound of backend3 runs,
//!   once more when a busy machine was too late for it.
//! - [`vacuum_truncate`]: the tables that vacuum must not truncate, rows
//!   that each takes, and their storage parameters as the catalog holds
//!   them, for the tests of the migration that sets them.
//! - [`time_limit()`]: the wall-clock limits of the tests, which a slow
//!   machine stretches with `TEST_TIME_LIMIT_FACTOR`.

pub mod admin_probe;
pub mod authz_matrix;
pub mod caches;
pub mod concurrent;
pub mod fixtures;
pub mod form_rules;
pub mod hashing_cost;
pub mod history;
pub mod library_patterns;
pub mod log_capture;
pub mod office_files;
pub mod openapi_schema;
pub mod owned_file_probes;
pub mod probe_notes;
pub mod public_rules;
pub mod public_samples;
pub mod public_sizes;
pub mod queued;
pub mod read_counts;
pub mod record_types;
pub mod safety_net;
pub mod safety_net_run;
pub mod session_refresh;
pub mod sitemap_xml;
pub mod slow_database;
pub mod staged;
pub mod stale_save;
mod time_limit;
pub mod trash;
pub mod vacuum_truncate;

use std::{
    collections::BTreeSet,
    io::{self, Read},
    net::{SocketAddr, TcpListener},
    num::NonZeroUsize,
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicI32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use axum::{
    ServiceExt,
    extract::Request,
    http::{
        StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, HeaderName, ORIGIN, VARY},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::{App, set_clock, trim_trailing_slash},
    controllers::v1::openapi::DOCUMENT_ROUTE,
    domain::{
        api_path::{ApiFamily, api_family},
        base_url::BaseUrl,
        clock::Clock,
        migration_locks::MIGRATOR_APPLICATION_NAME,
        task_lock_key::task_lock_key,
    },
    models::{
        dashboard::DashboardReads,
        password_hashing::PasswordHashing,
        users::{Model, SignInOutcome},
    },
    settings::MediaSettings,
    workers::generate_sitemap::Sitemap,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, TimeDelta, Utc};
use futures_util::FutureExt;
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement,
    TransactionTrait,
    prelude::{DateTimeWithTimeZone, Uuid},
};
use serde_json::{Value, json};

pub use self::time_limit::time_limit;

/// The admin UI fixture of `config/test.yaml` (ADR 0004 §4).
pub const FIXTURE_DIST: &str = "tests/fixtures/admin-dist";
/// The one hashed asset in the fixture.
pub const FIXTURE_ASSET: &str = "assets/index-B7xKq2Lm.js";

/// The bytes of a file in the admin UI fixture.
pub fn fixture(relative: &str) -> Vec<u8> {
    std::fs::read(repository_root().join(FIXTURE_DIST).join(relative))
        .unwrap_or_else(|error| panic!("fixture {relative}: {error}"))
}

/// The package root, which is also the working directory of the tests.
pub fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Loads `config/<environment>.yaml` alone, as the repository commits it,
/// with its templates rendered as Loco renders them.
///
/// `Environment::load` would deep-merge a developer's git-ignored
/// `config/<environment>.local.yaml` over the committed file (loco-rs 1.4.0
/// `Config::from_folder`, `.gitignore`). A test that checks what the
/// repository publishes (the throwaway keys of ADR 0034 §2, the settings the
/// ADRs fix) must not see a personal override, so this copies the committed
/// file into a folder of its own, loads that folder and removes it again.
///
/// - `environment`: the environment whose committed file is loaded; its
///   name is the file's stem (`e2e` for `Environment::Any("e2e")`).
///
/// # Panics
///
/// When the file is missing or does not load; the message names the file.
pub fn load_committed_config(
    environment: &loco_rs::environment::Environment,
) -> loco_rs::config::Config {
    let name = format!("{environment}.yaml");
    let committed = repository_root().join("config").join(&name);
    // CARGO_TARGET_TMPDIR is cargo's scratch directory for integration
    // tests, inside the target directory; the UUID keeps parallel tests
    // apart.
    let folder =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("committed-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    let loaded = std::fs::copy(&committed, folder.join(&name))
        .map_err(|error| error.to_string())
        .and_then(|_| {
            loco_rs::config::Config::from_folder(environment, &folder)
                .map_err(|error| error.to_string())
        });
    // Removed before the result is checked, so a failing load leaves nothing
    // behind either.
    let _ = std::fs::remove_dir_all(&folder);
    loaded.unwrap_or_else(|error| panic!("config/{name}: {error}"))
}

/// A TCP listener that never accepts on its own, used to prove whether a
/// process tried to connect to a database address.
///
/// The kernel completes the TCP handshake into the listen backlog even though
/// nobody calls `accept`, so after the process under test has exited a
/// non-blocking `accept` tells whether it ever opened a connection.
pub struct ConnectionProbe {
    listener: TcpListener,
}

impl ConnectionProbe {
    /// Binds a probe on an ephemeral port of `address`, for example
    /// `127.0.0.1` or `127.0.0.2` (any 127.0.0.0/8 address works on Linux).
    pub fn bind(address: &str) -> Self {
        let listener = TcpListener::bind((address, 0))
            .unwrap_or_else(|error| panic!("bind probe on {address}: {error}"));
        listener.set_nonblocking(true).expect("non-blocking probe");
        Self { listener }
    }

    /// Binds one probe on each of two addresses, both on the same ephemeral
    /// port, to tell which of the two a process connects to when only the
    /// address differs. It tries again when the port it got on `first` is
    /// taken on `second`.
    pub fn bind_pair(first: &str, second: &str) -> (Self, Self) {
        for _ in 0..20 {
            let probe = Self::bind(first);
            if let Ok(listener) = TcpListener::bind((second, probe.port())) {
                listener.set_nonblocking(true).expect("non-blocking probe");
                return (probe, Self { listener });
            }
        }
        panic!("no port is free on both {first} and {second}");
    }

    /// The port the probe listens on.
    pub fn port(&self) -> u16 {
        self.listener.local_addr().expect("probe address").port()
    }

    /// Whether any connection reached the probe so far.
    pub fn was_connected(&self) -> bool {
        match self.listener.accept() {
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => false,
            Err(error) => panic!("probe accept: {error}"),
        }
    }
}

/// The outcome of one `backend3-cli` run.
pub struct CliRun {
    /// The exit status.
    pub status: ExitStatus,
    /// Everything the process wrote to stdout, where production writes its
    /// JSON log (ADR 0023 §9).
    pub stdout: String,
    /// Everything the process wrote to stderr.
    pub stderr: String,
}

/// Runs the built `backend3-cli` with exactly the given environment (the
/// test's own environment is not inherited) and the package root as working
/// directory, and waits at most `timeout`, stretched by [`time_limit()`].
///
/// Both output streams are read while the process runs, each on a thread of
/// its own: a child that fills a pipe's buffer (64 KiB on Linux) before it
/// exits would otherwise block forever, and `doctor --config` prints the
/// whole configuration.
pub fn run_cli(env: &[(&str, &str)], args: &[&str], timeout: Duration) -> CliRun {
    let timeout = time_limit(timeout);
    let mut child = Command::new(env!("CARGO_BIN_EXE_backend3-cli"))
        .env_clear()
        .envs(env.iter().copied())
        .args(args)
        .current_dir(repository_root())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn backend3-cli");
    let stdout = read_to_end(child.stdout.take().expect("piped stdout"));
    let stderr = read_to_end(child.stderr.take().expect("piped stderr"));

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for backend3-cli") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("backend3-cli {args:?} did not exit within {timeout:?}");
        }
        thread::sleep(Duration::from_millis(20));
    };

    CliRun {
        status,
        stdout: stdout.join().expect("read stdout"),
        stderr: stderr.join().expect("read stderr"),
    }
}

/// The `application_name` of the connections that a `backend3-cli` child
/// opens to a test's own database, so the test can wait for them to end.
const CHILD_APPLICATION: &str = "backend3-cli-test";

/// The URL of the test's own database for a [`run_cli`] child process, with
/// its connections tagged for [`wait_for_children_to_disconnect`].
///
/// - `ctx`: the test's context ([`with_app`]).
pub fn child_database_url(ctx: &AppContext) -> String {
    let mut url = url::Url::parse(&ctx.config.database.uri).expect("the test database URL");
    url.query_pairs_mut()
        .append_pair("application_name", CHILD_APPLICATION);
    url.into()
}

/// Waits until the server has ended every session of the child processes
/// that connected with [`child_database_url`].
///
/// A child closes its sockets when it exits, and PostgreSQL ends their
/// sessions a moment later, on its own time. [`with_app`] drops the test's
/// database when the test ends, and PostgreSQL refuses that while another
/// session still uses it, so the test waits here first. A child that runs
/// `db migrate` names its migrator's sessions itself, with its process id
/// after `MIGRATOR_APPLICATION_NAME` (ADR 0079), so those count too.
///
/// - `ctx`: the test's context.
pub async fn wait_for_children_to_disconnect(ctx: &AppContext) {
    let sql = format!(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
         AND (application_name = '{CHILD_APPLICATION}' \
         OR starts_with(application_name, '{MIGRATOR_APPLICATION_NAME} '))"
    );
    for _ in 0..500 {
        let row = ctx
            .db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
            .await
            .expect("count the child sessions")
            .expect("one row");
        if row.try_get_by_index::<i64>(0).expect("a count") == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the child processes' database sessions did not end within 10 s");
}

/// Reads `stream` to its end on a thread of its own, as text (lossily, so a
/// stray byte cannot fail the test before its assertions run).
fn read_to_end(mut stream: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).expect("read the output");
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// A fresh, empty directory below Cargo's scratch directory for the test
/// target (`CARGO_TARGET_TMPDIR`, inside the git-ignored `target/`), with a
/// name no other test or process uses; removed with everything in it when
/// dropped.
pub struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Creates the directory; `label` starts its name, to tell runs apart
    /// when one is kept for debugging.
    pub fn new(label: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{label}-{}-{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("create {}: {error}", path.display()));
        Self(path)
    }

    /// The directory.
    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `TOTP_ENCRYPTION_KEY` for the child processes that load
/// config/production.yaml ([`run_cli`]): a key made when the test runs
/// ([`run_time_key`]), a new one on every call. Tests that need a key
/// production refuses use
/// `backend3::domain::totp_secret::PUBLISHED_LOCAL_KEY` instead.
pub fn cli_totp_key() -> String {
    run_time_key()
}

/// A `JWT_SECRET` for the child processes that load config/production.yaml
/// ([`run_cli`]): a secret made when the test runs ([`run_time_key`]), a new
/// one on every call. Tests that need a secret production refuses take it
/// from `backend3::domain::session_jwt::PUBLISHED_JWT_SECRETS` or from a
/// local configuration file instead.
pub fn cli_jwt_secret() -> String {
    run_time_key()
}

/// A `CONTENT_MAC_KEY` (or `CONTENT_MAC_PREVIOUS_KEY`) for the child
/// processes that load config/production.yaml ([`run_cli`]): a key made when
/// the test runs ([`run_time_key`]), a new one on every call, so two calls
/// give two keys of a ring. Tests that need a key production refuses use
/// `backend3::domain::rich_text::integrity::PUBLISHED_LOCAL_KEY` instead.
pub fn cli_content_mac_key() -> String {
    run_time_key()
}

/// The base64 of 64 bytes made when the test runs, a new value on every
/// call: what a test that starts the production configuration sets as a
/// key.
///
/// ADR 0034 §3: production refuses every key that this repository holds,
/// and a test that starts the production configuration uses a key that no
/// committed file holds. A fixed value here would be such a key that
/// production accepts.
///
/// The bytes are four version 4 UUIDs, from the generator of the uuid crate
/// that Loco already builds, so the tests need no random crate of their
/// own. Six bits of each UUID are fixed (version and variant), which leaves
/// 488 random bits: plenty for a key that only has to be new and unknown.
fn run_time_key() -> String {
    let bytes: Vec<u8> = (0..4).flat_map(|_| Uuid::new_v4().into_bytes()).collect();
    STANDARD.encode(bytes)
}

/// Boots the app on its own fresh database (Loco's per-test databases), runs
/// `test` with the full router and the app context, drops the database
/// afterwards, also when `test` panics, and returns what `test` returned.
///
/// Loco 1.4.0 drops the per-test database when its boot result is dropped,
/// with a plain `DROP DATABASE` that PostgreSQL refuses while the app's pool
/// still holds connections (loco-rs 1.4.0 `testing/db.rs`, `cleanup_db`).
/// This helper closes the pool first, and the connection of the dashboard's
/// reads, which is not one of the pool's, so the database is always removed.
///
/// The sitemap's job writes nothing until the test gives it a volume of its
/// own ([`keep_the_sitemap_off_the_shared_volume`]). Everything else is as
/// the application boots it ([`with_app_as_booted`]).
pub async fn with_app<F, Fut, T>(test: F) -> T
where
    F: FnOnce(axum::Router, AppContext) -> Fut,
    Fut: Future<Output = T>,
{
    with_app_as_booted(|router, ctx| async move {
        keep_the_sitemap_off_the_shared_volume(&ctx);
        // Boxed, because the largest tests are futures so deep that one more
        // around them passes the compiler's recursion limit.
        Box::pin(test(router, ctx)).await
    })
    .await
}

/// Makes the sitemap's job wait for an import that never comes, as production
/// does before the cut-over (ADR 0136), until the test inserts a
/// [`Sitemap`] handle with a volume of its own.
///
/// The test configuration runs every job inline and gives all tests one
/// media volume, and each save of a published post or page queues this job
/// (ADR 0019 §4). The tests run in parallel, each on a database of its own,
/// while the lock that keeps two runs apart is one database's. So without
/// this, every test that publishes something would write the same file, and
/// one test's run would remove what another's is staging.
fn keep_the_sitemap_off_the_shared_volume(ctx: &AppContext) {
    let handle = ctx
        .shared_store
        .get::<Sitemap>()
        .expect("App::after_context stores the sitemap's handle");
    ctx.shared_store.insert(Sitemap {
        allow_without_import: false,
        ..handle
    });
}

/// [`with_app`] with the application exactly as it boots, the sitemap's
/// handle on the shared volume included: for the tests of what the process
/// stores. A test that publishes something uses [`with_app`].
pub async fn with_app_as_booted<F, Fut, T>(test: F) -> T
where
    F: FnOnce(axum::Router, AppContext) -> Fut,
    Fut: Future<Output = T>,
{
    let boot = boot_test_with_create_db::<App>()
        .await
        .expect("boot the test app on a fresh database");
    let router = boot.router.clone().expect("server mode builds a router");
    let outcome = AssertUnwindSafe(test(router, boot.app_context.clone()))
        .catch_unwind()
        .await;
    boot.app_context
        .db
        .close_by_ref()
        .await
        .expect("close the database pool");
    let reads = boot.app_context.shared_store.get::<DashboardReads>();
    let reads = reads.expect("App::after_context stores the dashboard's reads");
    reads.close().await.expect("close the dashboard's reads");
    drop(boot);
    match outcome {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Like [`with_app`], with Loco's test server in front of the router, so
/// requests pass the whole middleware stack.
///
/// The router is wrapped exactly as `App::serve` wraps it in production
/// ([`backend3::app::trim_trailing_slash`]), so request tests see the
/// trailing-slash normalisation too (public-api.md DEC-10).
pub async fn with_server<F, Fut, T>(test: F) -> T
where
    F: FnOnce(TestServer, AppContext) -> Fut,
    Fut: Future<Output = T>,
{
    with_app(|router, ctx| async move { test(test_server(router), ctx).await }).await
}

/// Loco's test server in front of `router`, wrapped exactly as `App::serve`
/// wraps the application router in production
/// ([`backend3::app::trim_trailing_slash`]). [`with_server`] uses it for the
/// application; the harness tests (`tests/requests/public_harness.rs`) put
/// their probe routers behind it, so both see the same trailing-slash
/// normalisation and client address.
///
/// - `router`: the router to serve.
///
/// # Panics
///
/// When the test server cannot start.
pub fn test_server(router: axum::Router) -> TestServer {
    TestServer::new_with_config(
        ServiceExt::<Request>::into_make_service_with_connect_info::<SocketAddr>(
            trim_trailing_slash(router),
        ),
        RequestConfig::default(),
    )
    .expect("start the test server")
}

/// Hashing permits for a model test that signs in or seeds an account
/// without the app's own: two, with a wait that no test reaches.
pub fn hashing() -> PasswordHashing {
    let permits = NonZeroUsize::MIN.saturating_add(1);
    PasswordHashing::new(permits, Duration::from_secs(120))
}

/// Looks `email` up and checks `password` for it, as the sign-ins do, with
/// [`hashing`]'s permits.
///
/// - `db`: the test's database.
/// - `email`: the address as typed.
/// - `password`: the password as typed.
/// - `force_change_short`: `force_change_short_legacy_password`, as
///   `Model::authenticate` takes it.
/// - `now`: the instant of the sign-in. A temporary password has expired from
///   its `temp_password_expires_at` on.
pub async fn authenticate(
    db: &DatabaseConnection,
    email: &str,
    password: &str,
    force_change_short: bool,
    now: DateTimeWithTimeZone,
) -> SignInOutcome {
    let account = Model::find_for_sign_in(db, email).await.expect("query");
    Model::authenticate(
        account,
        &hashing(),
        password,
        force_change_short,
        now.to_utc(),
    )
    .await
    .expect("hash")
}

/// Takes the advisory lock of the task `task_name` on a transaction of its
/// own and returns it, playing another run of the task that is still going
/// (ADR 0016 §4). The lock is held until the transaction ends or is dropped.
///
/// - `db`: the app's pool (`ctx.db`); the task under test runs on its other
///   connection.
/// - `task_name`: the name the task registers in its `TaskInfo`. Every
///   task's lock-held test locks by that name, so a task that locked under
///   any other name would run its work and fail the test.
pub async fn hold_task_lock(db: &DatabaseConnection, task_name: &str) -> DatabaseTransaction {
    let key = task_lock_key(task_name).unwrap_or_else(|error| panic!("{error}"));
    let holder = db.begin().await.expect("open the holding transaction");
    let sql = "SELECT pg_try_advisory_xact_lock($1)";
    let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, [key.into()]);
    let row = holder
        .query_one_raw(statement)
        .await
        .expect("query the task lock");
    let taken = row
        .expect("one row")
        .try_get_by_index::<bool>(0)
        .expect(sql);
    assert!(taken, "the lock of task {task_name} is already held");
    holder
}

/// The app clock of a time-dependent test (public-api.md §16.2): it stands
/// still at the instant the test chose and moves only when the test moves
/// it. [`with_app_at`] and [`with_server_at`] install one and hand it over.
#[derive(Debug)]
pub struct TestClock {
    now: Mutex<DateTime<Utc>>,
}

impl TestClock {
    /// A clock that stands at `start`.
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(start),
        }
    }

    /// Moves the clock to `instant`, forwards or backwards.
    pub fn set(&self, instant: DateTime<Utc>) {
        *self.lock() = instant;
    }

    /// Moves the clock forward by `step` (zero keeps it) and returns the new
    /// instant.
    ///
    /// # Panics
    ///
    /// On a negative `step` (a test that goes back says so with
    /// [`TestClock::set`]), and past the end of chrono's range.
    pub fn advance(&self, step: TimeDelta) -> DateTime<Utc> {
        assert!(
            step >= TimeDelta::zero(),
            "TestClock::advance moves forward only, and got {step}; use TestClock::set to move \
             the clock back"
        );
        let mut now = self.lock();
        *now = now.checked_add_signed(step).unwrap_or_else(|| {
            panic!(
                "TestClock::advance: {} plus {step} is outside chrono's range",
                *now
            )
        });
        *now
    }

    /// The guarded instant. Every write is one assignment, so a lock poisoned
    /// by a panicking test still holds a whole `DateTime` and is taken over.
    fn lock(&self) -> MutexGuard<'_, DateTime<Utc>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.lock()
    }
}

/// A clock that is a step later at every reading, so that a handler that read
/// it twice would give away the second reading in its answer. A test installs
/// it with `backend3::app::set_clock`.
#[derive(Debug)]
pub struct RunawayClock {
    /// The first instant that it answers.
    start: DateTime<Utc>,
    /// How much later each reading is than the one before.
    step: TimeDelta,
    /// How often it was read.
    readings: AtomicI32,
}

impl RunawayClock {
    /// A clock that nobody has read yet.
    ///
    /// - `start`: the instant of the first reading.
    /// - `step`: how much later each further reading is.
    pub fn new(start: DateTime<Utc>, step: TimeDelta) -> Self {
        Self {
            start,
            step,
            readings: AtomicI32::new(0),
        }
    }

    /// How often it was read.
    pub fn readings(&self) -> i32 {
        self.readings.load(Ordering::SeqCst)
    }
}

impl Clock for RunawayClock {
    fn now(&self) -> DateTime<Utc> {
        self.start + self.step * self.readings.fetch_add(1, Ordering::SeqCst)
    }
}

/// Replaces the app clock of `ctx` with a [`TestClock`] at `start`, for a test
/// that boots a server of its own; the others use [`with_app_at`].
///
/// - `ctx`: the context whose store every copy shares.
/// - `start`: what the clock answers until the test moves it.
pub fn install_test_clock(ctx: &AppContext, start: DateTime<Utc>) -> Arc<TestClock> {
    let clock = Arc::new(TestClock::new(start));
    set_clock(ctx, clock.clone());
    clock
}

/// Like [`with_app`], with the app clock at `start` until the test moves the
/// [`TestClock`] it receives with the router and the context.
///
/// - `start`: what `backend3::app::clock(&ctx)` answers when the test begins.
/// - `test`: the test body.
///
/// The clock replaces the system clock after boot, in the store that every
/// copy of the context shares, so routes, workers and tasks read it; code
/// that runs during boot (hooks, initializers) still sees the system clock.
pub async fn with_app_at<F, Fut, T>(start: DateTime<Utc>, test: F) -> T
where
    F: FnOnce(axum::Router, AppContext, Arc<TestClock>) -> Fut,
    Fut: Future<Output = T>,
{
    with_app(|router, ctx| async move {
        let clock = install_test_clock(&ctx, start);
        test(router, ctx, clock).await
    })
    .await
}

/// Like [`with_server`], with the test clock of [`with_app_at`].
///
/// - `start`: what `backend3::app::clock(&ctx)` answers when the test begins.
/// - `test`: the test body; it gets the server, the context and the clock.
pub async fn with_server_at<F, Fut, T>(start: DateTime<Utc>, test: F) -> T
where
    F: FnOnce(TestServer, AppContext, Arc<TestClock>) -> Fut,
    Fut: Future<Output = T>,
{
    with_server(|server, ctx| async move {
        let clock = install_test_clock(&ctx, start);
        test(server, ctx, clock).await
    })
    .await
}

/// Creates Loco's job queue table, `pg_loco_queue`, in the test's database
/// with Loco's own set-up function, as a process with `queue.kind: Postgres`
/// does at startup. `config/test.yaml` configures no queue (jobs run
/// inline), so a per-test database has no queue table until this runs.
///
/// - `ctx`: the test's context; the table goes into its database.
pub async fn create_queue_table(ctx: &AppContext) {
    loco_rs::bgworker::pg::initialize_database(ctx.db.get_postgres_connection_pool())
        .await
        .expect("create pg_loco_queue");
}

/// The shape of `pg_loco_queue` in the database of `db`, one sorted line per
/// fact: the table's oid, which changes when the table is dropped and made
/// again, each column with its type, nullability and default, each index's
/// definition and each constraint's. Empty when the table does not exist.
///
/// Two equal shapes mean that nothing changed the table in between, so a
/// test can tell a set-up that found nothing to do from one that changed
/// the table or made it anew.
///
/// - `db`: a connection to the database.
pub async fn queue_table_shape(db: &DatabaseConnection) -> Vec<String> {
    let sql = "SELECT 'table ' || oid::text FROM pg_class \
         WHERE oid = to_regclass('public.pg_loco_queue') \
         UNION ALL SELECT 'column ' || column_name || ' ' || data_type || ' ' || is_nullable \
             || ' ' || coalesce(column_default, '') \
         FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'pg_loco_queue' \
         UNION ALL SELECT 'index ' || indexdef FROM pg_indexes \
         WHERE schemaname = 'public' AND tablename = 'pg_loco_queue' \
         UNION ALL SELECT 'constraint ' || conname || ' ' || pg_get_constraintdef(oid) \
         FROM pg_constraint WHERE conrelid = to_regclass('public.pg_loco_queue') \
         ORDER BY 1";
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("read the queue table's shape")
        .iter()
        .map(|row| row.try_get_by_index::<String>(0).expect("a line"))
        .collect()
}

/// The jobs in `pg_loco_queue`, as `(id, name, status)` sorted by id.
///
/// - `db`: a connection to the database, which must hold the table.
pub async fn queue_jobs(db: &DatabaseConnection) -> Vec<(String, String, String)> {
    let sql = "SELECT id, name, status FROM pg_loco_queue ORDER BY id";
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("read the jobs")
        .iter()
        .map(|row| {
            (
                row.try_get_by_index(0).expect("id"),
                row.try_get_by_index(1).expect("name"),
                row.try_get_by_index(2).expect("status"),
            )
        })
        .collect()
}

/// A lock that a session of the test's database asks for and does not get
/// yet, as `pg_locks` shows it ([`wait_for_lock_request`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockRequest {
    /// A lock of this mode on `pg_loco_queue`, such as `AccessExclusiveLock`,
    /// which the queue's set-up takes, or `AccessShareLock`, a reader's.
    QueueTable(&'static str),
    /// An advisory lock, such as the one that keeps two of Loco's set-ups
    /// of the queue apart.
    Advisory,
    /// A lock of mode `mode` on the table `table` of the `public` schema,
    /// such as the `ShareRowExclusiveLock` on `users` that a migration
    /// takes to add a foreign key that points at it (ADR 0079).
    Table {
        /// The table's name.
        table: &'static str,
        /// The lock's mode, as `pg_locks` names it.
        mode: &'static str,
    },
}

/// Waits until a session of the database of `db` waits for `request`, so
/// that a test can act while the queue's set-up, or a reader behind it,
/// waits. Fails the test when none does within a minute, stretched by
/// [`time_limit()`]. [`lock_requests`] counts them.
///
/// Reads only `pg_locks`, `pg_class` and `pg_database`, which take no lock on
/// `pg_loco_queue` or on another table of the schema, so the wait itself
/// never queues behind the set-up or a migration.
///
/// A request that lasts only for the set-up's bound can end between two
/// polls. So a caller races this wait with the operation that it watches
/// (`tokio::select!`), and, when that operation ends first, fails with a
/// message of its own or stages the scene again ([`staged`]), instead of
/// waiting here for a request that is gone.
///
/// - `db`: a connection to the test's database, other than the waiting one.
/// - `request`: the lock that some session waits for.
pub async fn wait_for_lock_request(db: &DatabaseConnection, request: LockRequest) {
    let deadline = Instant::now() + time_limit(Duration::from_secs(60));
    while lock_requests(db, request).await == 0 {
        assert!(
            Instant::now() < deadline,
            "no session asked for {request:?} in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// How many sessions of the database of `db` wait for `request` now, read as
/// [`wait_for_lock_request`] reads it.
///
/// - `db`: a connection to the test's database, other than the waiting ones.
/// - `request`: the lock that the sessions wait for.
pub async fn lock_requests(db: &DatabaseConnection, request: LockRequest) -> i64 {
    let this_database =
        "database = (SELECT oid FROM pg_database WHERE datname = current_database())";
    let sql = match request {
        LockRequest::QueueTable(mode) => format!(
            "SELECT count(*) FROM pg_locks WHERE NOT granted AND locktype = 'relation' \
             AND mode = '{mode}' AND {this_database} AND relation = (SELECT oid FROM pg_class \
             WHERE relname = 'pg_loco_queue' AND relnamespace = 'public'::regnamespace)"
        ),
        LockRequest::Advisory => format!(
            "SELECT count(*) FROM pg_locks WHERE NOT granted AND locktype = 'advisory' \
             AND {this_database}"
        ),
        LockRequest::Table { table, mode } => format!(
            "SELECT count(*) FROM pg_locks WHERE NOT granted AND locktype = 'relation' \
             AND mode = '{mode}' AND {this_database} AND relation = (SELECT oid FROM pg_class \
             WHERE relname = '{table}' AND relnamespace = 'public'::regnamespace)"
        ),
    };
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("read pg_locks")
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// Runs `test` with the URL of a database of its own, created empty on the
/// server of `config/test.yaml` (or `DATABASE_URL`), as a database that was
/// just dropped and created again is: no migration has run and no table
/// exists, not even the job queue's. Drops the database afterwards, also
/// when `test` panics, and returns what `test` returned.
///
/// Loco makes the database and its name (`_loco_test_...`,
/// `loco_rs::testing::db::init_test_db_creation`), as for [`with_app`]. The
/// drop is `DROP DATABASE ... WITH (FORCE)`, which ends the sessions that a
/// child process or a pool of the test may still hold there, so the test
/// needs to wait for none of them; PostgreSQL ends only the sessions of this
/// database.
///
/// - `test`: the test body; it gets the database's URL.
pub async fn with_empty_database<F, Fut, T>(test: F) -> T
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = T>,
{
    let config = App::load_config(&loco_rs::environment::Environment::Test)
        .await
        .expect("load config/test.yaml");
    let database = loco_rs::testing::db::init_test_db_creation(&config.database.uri)
        .expect("name a database of the test's own");
    database.init_db().await;
    let url = database.get_connection_str().to_owned();
    let outcome = AssertUnwindSafe(test(url.clone())).catch_unwind().await;
    drop_empty_database(&url).await;
    match outcome {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Drops the database of `url`, which [`with_empty_database`] created, from
/// the server's `postgres` database.
async fn drop_empty_database(url: &str) {
    let mut root = url::Url::parse(url).expect("the database URL");
    let name = root.path().trim_start_matches('/').to_owned();
    assert!(
        name.starts_with("_loco_test_"),
        "only a database of the test's own is dropped, not {name:?}"
    );
    root.set_path("/postgres");
    let server = sea_orm::Database::connect(root.as_str())
        .await
        .expect("connect to the postgres database");
    server
        .execute_unprepared(&format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"))
        .await
        .expect("drop the test's database");
    server.close().await.expect("close the connection");
}

/// Enqueues one job through Loco's Postgres queue, due `due_in_seconds`
/// from now (negative: overdue), and returns its id. No worker runs in the
/// tests, so it stays queued like a job in a process that runs no worker.
///
/// - `ctx`: the test's context; the job goes into its database.
/// - `due_in_seconds`: when the job becomes due, relative to "now".
///
/// "Now" is PostgreSQL's `now()`, not the wall clock of the test process:
/// the queue query measures the age of a due job with the database's clock
/// (`src/models/job_queue.rs`), and recipe 7 of the project skill keeps
/// wall-clock reads out of the tests.
pub async fn enqueue_job(ctx: &AppContext, due_in_seconds: i64) -> String {
    let sql = "SELECT now()";
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("read the database clock");
    let now = row
        .expect("one row")
        .try_get_by_index::<DateTime<Utc>>(0)
        .expect(sql);
    let run_at = now + TimeDelta::seconds(due_in_seconds);
    loco_rs::bgworker::pg::enqueue(
        ctx.db.get_postgres_connection_pool(),
        "TestWorker",
        serde_json::json!({ "id": 1 }),
        run_at,
        None,
        None,
        None,
    )
    .await
    .expect("enqueue a job")
}

/// A second session on the test's database that holds an `ACCESS EXCLUSIVE`
/// lock on `pg_loco_queue`, as a migration's `ALTER TABLE` would, so every
/// query of the table waits for it. The session has a connection of its
/// own, outside the application's pool.
pub struct QueueTableLock {
    session: DatabaseConnection,
    transaction: DatabaseTransaction,
}

impl QueueTableLock {
    /// Takes the lock; the table must exist ([`create_queue_table`]).
    ///
    /// - `ctx`: the test's context; the lock is on its database.
    pub async fn take(ctx: &AppContext) -> Self {
        let session = sea_orm::Database::connect(ctx.config.database.uri.as_str())
            .await
            .expect("open a second session");
        let transaction = session.begin().await.expect("begin");
        transaction
            .execute_unprepared("LOCK TABLE pg_loco_queue IN ACCESS EXCLUSIVE MODE")
            .await
            .expect("lock pg_loco_queue");
        Self {
            session,
            transaction,
        }
    }

    /// Releases the lock and closes the session, which `with_app` needs
    /// before it can drop the database.
    pub async fn release(self) {
        self.transaction.rollback().await.expect("release the lock");
        self.session
            .close()
            .await
            .expect("close the second session");
    }
}

/// The origin of the public website, whose browser code calls `/api/v1`
/// cross-origin (ADR 0014).
pub const SITE_ORIGIN: &str = "https://verseghy-gimnazium.net";

/// The admin origin of the test configuration (`settings.admin_auth.origin`
/// of `config/test.yaml`): the `Origin` that a browser at the admin sends
/// with every write. A test request that writes with the session cookie
/// sends it too, or the route table's guard answers `403 origin_mismatch`
/// before anything else (ADR 0006 §3, ADR 0044);
/// `tests/requests/admin_origin.rs` checks that it matches the
/// configuration. The role matrix's request builder sends it on every
/// write ([`authz_matrix`]).
pub const ADMIN_ORIGIN: &str = "http://localhost:5150";

/// The header `name` of `response` as text, or `None` when it is absent.
///
/// Fails the test when the response carries the header more than once:
/// `TestResponse::maybe_header` would show only the first value, and a
/// browser rejects a CORS answer with two `Access-Control-Allow-Origin`
/// values.
pub fn header_text(response: &TestResponse, name: &HeaderName) -> Option<String> {
    let values: Vec<String> = response
        .iter_headers_by_name(name.clone())
        .map(|value| value.to_str().expect("an ASCII header").to_owned())
        .collect();
    assert!(
        values.len() <= 1,
        "{name} is sent more than once: {values:?}"
    );
    values.into_iter().next()
}

/// Every `Access-Control-*` header of `response`, the response headers of
/// the CORS protocol (Fetch standard, "HTTP responses"), in order and with
/// repeated values kept, so that a duplicate or an unexpected one fails the
/// comparison.
///
/// - `response`: the response to read.
pub fn cors_headers(response: &TestResponse) -> Vec<(String, String)> {
    response
        .iter_headers()
        .filter(|(name, _)| name.as_str().starts_with("access-control-"))
        .map(|(name, value)| {
            let value = value.to_str().expect("an ASCII header").to_owned();
            (name.as_str().to_owned(), value)
        })
        .collect()
}

/// Sends `GET path` the way the public site's browser code does: a CORS
/// simple request, with an `Origin` header and no custom header (ADR 0014).
///
/// - `server`: the test server.
/// - `path`: the path and query to request.
pub async fn public_get(server: &TestServer, path: &str) -> TestResponse {
    server.get(path).add_header(ORIGIN, SITE_ORIGIN).await
}

/// Every `/api/v1` path of Loco's route table (`AppRoutes::collect()`, what
/// `cargo loco routes` prints), with each `{parameter}` segment replaced by
/// `1`, so that a test of a rule for every public route also checks the
/// routes a later slice adds.
///
/// `1` has the syntax of every path parameter of public-api.md §2.5, so the
/// request reaches the route. On an empty database its answer may be a
/// `404`, which carries the same CORS header as a `200`.
///
/// - `ctx`: the test's context, whose `App::routes` is read.
pub fn public_paths(ctx: &AppContext) -> Vec<String> {
    public_routes(ctx)
        .iter()
        .map(|route| sample_path(route))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Every `/api/v1` route template of Loco's route table, sorted and each
/// once (a route with several methods is one template), for the tests that
/// check a rule per route: the global suite (`tests/requests/public_global.rs`)
/// sends each one the samples registered for it.
///
/// - `ctx`: the test's context, whose `App::routes` is read.
///
/// # Panics
///
/// When the table has no OpenAPI document route: the tests would then pass
/// on an empty table.
pub fn public_routes(ctx: &AppContext) -> Vec<String> {
    let routes: BTreeSet<String> = App::routes(ctx)
        .collect()
        .into_iter()
        .filter(|route| api_family(&route.uri) == Some(ApiFamily::V1))
        .map(|route| route.uri)
        .collect();
    assert!(routes.contains(DOCUMENT_ROUTE), "{routes:?}");
    routes.into_iter().collect()
}

/// `template` with every `{...}` segment replaced by `1`.
///
/// - `template`: a route path as Loco's route table writes it, such as
///   `/api/v1/posts/{id}`.
pub fn sample_path(template: &str) -> String {
    template
        .split('/')
        .map(|segment| {
            if segment.starts_with('{') && segment.ends_with('}') {
                "1"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Asserts the CORS headers of an `/api/v1` response other than a preflight
/// answer (ADR 0014, DEC-18): exactly one `Access-Control-Allow-Origin: *`,
/// no other CORS header (so never `Access-Control-Allow-Credentials`), and
/// no `Vary` on the origin, because the answer is the same for every origin.
///
/// - `response`: the response to check.
/// - `context`: what was requested, for the failure message.
pub fn assert_public_cors(response: &TestResponse, context: &str) {
    assert_eq!(
        cors_headers(response),
        [("access-control-allow-origin".to_owned(), "*".to_owned())],
        "{context}: every /api/v1 response allows any origin, and nothing more"
    );
    for vary in response.iter_headers_by_name(VARY) {
        let vary = vary.to_str().expect("an ASCII header").to_ascii_lowercase();
        assert!(!vary.contains("origin"), "{context}: Vary: {vary}");
    }
}

/// Asserts that a response carries no CORS header at all, as on `/admin`,
/// `/api/admin`, the health routes and every other path outside `/api/v1`
/// (ADR 0014).
///
/// - `response`: the response to check.
/// - `context`: what was requested, for the failure message.
pub fn assert_no_cors(response: &TestResponse, context: &str) {
    assert_eq!(cors_headers(response), [], "{context}");
}

/// Asserts the JSON `404` of the public API and of backend1's retired REST
/// routes (public-api.md §8): `application/json`, one `Cache-Control:
/// no-store` and the `Error` body with `not_found`. The CORS header is
/// checked separately, because only `/api/v1` sends it.
///
/// - `response`: the response to check.
/// - `context`: what was requested, for the failure message.
pub fn assert_public_not_found(response: &TestResponse, context: &str) {
    assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{context}");
    assert_eq!(
        header_text(response, &CONTENT_TYPE).as_deref(),
        Some("application/json"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(
        response.json::<Value>(),
        json!({ "error": "not_found", "description": "Resource was not found" }),
        "{context}"
    );
}

/// `MEDIA_PUBLIC_BASE_URL` for the child processes that load
/// config/production.yaml ([`run_cli`]): the production value of
/// public-api.md §2.3, a public address that the public website already
/// shows, not a secret.
pub const CLI_MEDIA_PUBLIC_BASE_URL: &str =
    "https://backend.microshift.verseghy-gimnazium.net/storage";

/// `PUBLIC_SITE_URL` for the same child processes: the public website's
/// address (ADR 0015 §5), not a secret either.
pub const CLI_PUBLIC_SITE_URL: &str = "https://verseghy-gimnazium.net";

/// A media volume of one test's own: a new directory below Cargo's
/// per-target scratch directory (`target/tmp`, `CARGO_TARGET_TMPDIR`), which
/// is git-ignored and never `/tmp`, so tests that write image files run in
/// parallel without sharing a file. It holds the three directories of
/// `settings.media` (ADR 0015 §3), as siblings: the root exists, the staging
/// and trash directories do not until an upload creates them. Everything is
/// removed when the value is dropped, also when the test fails.
pub struct TempMedia {
    /// The directory that holds the three.
    base: PathBuf,
    /// The media settings that point into it.
    settings: MediaSettings,
}

impl TempMedia {
    /// A new, empty media volume with no free-space reserve.
    pub fn new() -> Self {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("media-{}", Uuid::new_v4().simple()));
        let root = base.join("public");
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create {}: {error}", root.display()));
        let settings = MediaSettings {
            root,
            tmp_dir: base.join("tmp"),
            trash_dir: base.join("trash"),
            min_free_bytes: 0,
            public_base_url: BaseUrl::parse("http://localhost/storage").expect("a base URL"),
            serve_storage: false,
        };
        Self { base, settings }
    }

    /// The media settings of this volume.
    pub fn settings(&self) -> &MediaSettings {
        &self.settings
    }

    /// The media settings of this volume with `min_free_bytes` set.
    ///
    /// - `min_free_bytes`: the free-space reserve to use.
    pub fn settings_with_reserve(&self, min_free_bytes: u64) -> MediaSettings {
        MediaSettings {
            min_free_bytes,
            ..self.settings.clone()
        }
    }

    /// The directory that holds the volume's three directories.
    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Every file below `dir`, its symbolic links included and followed by
    /// none, as paths relative to `dir`, sorted. A missing `dir` has none.
    ///
    /// - `dir`: the directory to list, such as the root or the staging
    ///   directory.
    pub fn files(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_owned()];
        while let Some(current) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in entries {
                let entry = entry.expect("a directory entry");
                let path = entry.path();
                if entry.file_type().expect("a file type").is_dir() {
                    pending.push(path);
                } else {
                    found.push(path.strip_prefix(dir).expect("below dir").to_owned());
                }
            }
        }
        found.sort();
        found
    }
}

impl Drop for TempMedia {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// The bytes of a file of the image corpus (`tests/fixtures/images/`,
/// ADR 0015 "Image tests").
///
/// - `relative`: the path below the corpus directory, such as
///   `jpeg/camera.jpg`.
pub fn image_fixture(relative: &str) -> Vec<u8> {
    let path = repository_root()
        .join("tests/fixtures/images")
        .join(relative);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
