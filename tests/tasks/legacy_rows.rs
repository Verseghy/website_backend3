//! A legacy MySQL database of a test's own, with synthetic rows
//! (data-migration.md §12).
//!
//! The compose source's `verseghy` holds no rows, and its account `loco` may
//! only read it, as the cut-over's account may. The import refuses such a
//! source, because it has no roles (data-migration.md §6.13). So a test whose
//! run goes through, or that needs legacy rows, runs in [`with_legacy_rows`]:
//! it makes a database `verseghy_test_<random>` in the same server, loads
//! `tests/fixtures/legacy/schema.sql`, the roles and permissions of
//! `access.sql` beside it and the test's own SQL into it, and drops it at the
//! end. So each test writes the
//! rows it is about next to its assertions, tests with different rows run in
//! parallel, and a new row never needs a new container.
//!
//! The rows are written by hand, in the legacy format, and invented: never
//! copied from a production dump.

use std::{
    fs,
    future::Future,
    panic::{AssertUnwindSafe, resume_unwind},
    process,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use backend3::{
    domain::import_mysql::source::SourceDatabaseUrl, tasks::import_mysql::source::connect_options,
};
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, MySqlPool, mysql::MySqlPoolOptions};

use crate::support::{repository_root, time_limit};

/// The compose source's account for databases with rows (compose.yaml): no
/// password, and no right on `verseghy`.
const ROWS_ACCOUNT_URL: &str = "mysql://loco_rows@127.0.0.1:3306";

/// A pool of one connection to `url`, with a short acquire timeout.
fn one_connection(url: &str) -> MySqlPool {
    let options = connect_options(&SourceDatabaseUrl::new(url.to_owned()), "test")
        .unwrap_or_else(|error| panic!("{error}"));
    MySqlPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(time_limit(Duration::from_secs(5)))
        .connect_lazy_with(options.into_inner())
}

/// Runs `statements`, which may be several, on `pool`.
async fn execute(pool: &MySqlPool, statements: &str) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(AssertSqlSafe(statements.to_owned()))
        .execute(pool)
        .await
        .map(|_| ())
}

/// Runs `test` with the URL of a new legacy database that holds `rows`, and
/// drops the database afterwards, also when `test` panics.
///
/// - `rows`: SQL statements that fill the legacy tables, which are empty but
///   for the roles and permissions; may be empty.
/// - `test`: the test, which receives the database's URL, the value of
///   `settings.import.source_database_url`.
pub(crate) async fn with_legacy_rows<F, Fut, T>(rows: &str, test: F) -> T
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = T>,
{
    let server = one_connection(ROWS_ACCOUNT_URL);
    // nextest runs every test in a process of its own, and the instant tells
    // a later process with the same id apart, should a killed test have left
    // its database behind.
    let nanoseconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos();
    let name = format!("verseghy_test_{}_{nanoseconds}", process::id());
    if let Err(error) = execute(&server, &format!("CREATE DATABASE `{name}`")).await {
        panic!(
            "the MySQL source of compose.yaml does not let `loco_rows` make a database at \
             127.0.0.1:3306 ({error}). A container made before that account existed needs to be \
             made again: `podman-compose --profile import up -d mysql` (or `docker compose ...`) \
             recreates it"
        );
    }
    let url = format!("{ROWS_ACCOUNT_URL}/{name}");
    let outcome = AssertUnwindSafe(async {
        let database = one_connection(&url);
        let fixtures = repository_root().join("tests/fixtures/legacy");
        for file in ["schema.sql", "access.sql"] {
            let statements = fs::read_to_string(fixtures.join(file)).expect(file);
            execute(&database, &statements).await.expect(file);
        }
        // MySQL refuses an empty statement.
        if !rows.is_empty() {
            execute(&database, rows).await.expect("the synthetic rows");
        }
        database.close().await;
        test(url.clone()).await
    })
    .catch_unwind()
    .await;
    execute(&server, &format!("DROP DATABASE `{name}`"))
        .await
        .expect("drop the test's legacy database");
    server.close().await;
    outcome.unwrap_or_else(|panic| resume_unwind(panic))
}
