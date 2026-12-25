//! The `no_vacuum_truncate` migration
//! (`migration/src/m20261221_090000_no_vacuum_truncate.rs`): autovacuum and
//! a plain `VACUUM` never truncate `activity_log`, `revisions`,
//! `login_throttle_accounts` and `login_throttle_addresses`, nor their TOAST
//! tables, so that no sign-in and no write waits behind the
//! `ACCESS EXCLUSIVE` lock that a truncation takes.
//!
//! - The catalog holds `vacuum_truncate=false` on exactly these four tables
//!   and on their TOAST tables, and no other table names the parameter.
//! - The parameters do what they are for: the pattern of each table, rows
//!   inserted and rolled back, leaves empty pages that a `VACUUM` truncates
//!   off a copy of the table without the parameters, heap and TOAST table,
//!   and leaves on the table itself, vacuumed as often. Autovacuum resolves
//!   the parameter in the same function as a `VACUUM` without a `TRUNCATE`
//!   option (PostgreSQL 18 `src/backend/commands/vacuum.c`, `vacuum_rel`), so
//!   such a `VACUUM` stands in for it here, where waiting for autovacuum
//!   would take minutes.
//! - The migration's `down` leaves the four tables without parameters, as
//!   before it, and its `up` sets them again.
//!
//! The lock that the migration takes, while writers hold the tables and
//! while a vacuum does, is tested through the built `backend3-cli` in
//! `tests/cli/vacuum_truncate.rs`.

use std::time::Duration;

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait};
use tokio::time::sleep;

use crate::support::{
    vacuum_truncate::{
        NO_TRUNCATE_TABLES, TableOptions, expected_options, insert_rows, vacuum_truncate_options,
    },
    with_app,
};

/// The migration under test.
const MIGRATION: &str = "m20261221_090000_no_vacuum_truncate";

/// How many rows each table gets in [`a_vacuum_keeps_the_pages_that_rolled_back_rows_emptied`]:
/// several heap pages of each table, and over a MiB in the TOAST tables of
/// the two history tables.
const ROWS: u32 = 400;

/// The copy of a table without its parameters, for the comparison.
const COPY: &str = "probe_copy";

/// The `VACUUM` that both tables get, without a `TRUNCATE` option, so that
/// each table's parameters decide whether it truncates.
///
/// `INDEX_CLEANUP ON` is for the repetition ([`VACUUMS`]). A `VACUUM` that
/// finds dead rows on fewer than two percent of a table's pages leaves the
/// table's indexes alone, and with them what is left of these rows on their
/// pages (PostgreSQL 18 `src/backend/access/heap/vacuumlazy.c`,
/// `BYPASS_THRESHOLD_PAGES`), and a page with such a rest is not truncated.
/// When one `VACUUM` missed the last page of a TOAST table, which always has
/// an index, that page is the only one with dead rows for every later one, so
/// without the option no number of them would empty the table.
const VACUUM: &str = "VACUUM (INDEX_CLEANUP ON)";

/// How many times both tables are vacuumed at most, until the copy is empty.
///
/// One `VACUUM` may truncate nothing. It removes no row from a page that
/// another process has pinned, and it truncates only the pages after the last
/// one that still holds a row, so a pin on the last page keeps the whole table
/// (the same file, `lazy_scan_noprune`). The checkpointer and the background
/// writer pin each page while they write it, and the pages here have just been
/// written to. That lasts a moment, so the next [`VACUUM`], a [`PAUSE`] later,
/// finds the page free.
const VACUUMS: usize = 20;

/// The wait between two of the [`VACUUMS`].
const PAUSE: Duration = Duration::from_millis(100);

/// The one value of the first column of `sql`'s one row.
async fn value<T: sea_orm::TryGetable>(db: &impl ConnectionTrait, sql: &str) -> T {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .unwrap_or_else(|| panic!("{sql}: no row"))
        .try_get_by_index(0)
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

/// The bytes of `table`'s heap and of its TOAST table on disk.
async fn sizes(db: &DatabaseConnection, table: &str) -> (i64, i64) {
    let heap = value(db, &format!("SELECT pg_relation_size('{table}'::regclass)")).await;
    let toast = value(
        db,
        &format!(
            "SELECT pg_relation_size(reltoastrelid) FROM pg_class WHERE oid = '{table}'::regclass"
        ),
    )
    .await;
    (heap, toast)
}

/// Runs `sql` on `db`, failing the test with the statement on an error.
async fn run(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

#[tokio::test]
async fn vacuum_never_truncates_the_four_tables_nor_their_toast_tables() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            vacuum_truncate_options(&ctx.db, &NO_TRUNCATE_TABLES).await,
            expected_options()
        );
    })
    .await;
}

#[tokio::test]
async fn a_vacuum_keeps_the_pages_that_rolled_back_rows_emptied() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for table in NO_TRUNCATE_TABLES {
            // A copy with the same columns and no storage parameter of the
            // migration's. Autovacuum is off on it, so that only the
            // `VACUUM` below can truncate it, and the sizes read before it
            // are the rollback's.
            run(
                db,
                &format!(
                    "CREATE TABLE {COPY} (LIKE {table}) \
                     WITH (autovacuum_enabled = false, toast.autovacuum_enabled = false)"
                ),
            )
            .await;
            let rows: i64 = value(db, &format!("SELECT count(*) FROM {table}")).await;
            assert_eq!(rows, 0, "{table} is empty in a migrated test database");

            // Rows inserted and rolled back, as a failed sign-in's entry for
            // an address without an account is, or a write that fails after
            // its revision.
            let txn = db.begin().await.expect("begin");
            run(&txn, &insert_rows(table, 1, ROWS)).await;
            run(&txn, &format!("INSERT INTO {COPY} SELECT * FROM {table}")).await;
            txn.rollback().await.expect("roll the rows back");

            let (heap, toast) = sizes(db, table).await;
            let (copy_heap, copy_toast) = sizes(db, COPY).await;
            assert!(
                heap > 0 && copy_heap > 0,
                "{table}: the rows took heap pages"
            );
            if matches!(table, "activity_log" | "revisions") {
                assert!(
                    toast > 0 && copy_toast > 0,
                    "{table}: the long values went to the TOAST tables"
                );
            }

            // As often on the table as on the copy, so that the table keeps
            // its pages through the same `VACUUM`s that emptied the copy.
            for _ in 0..VACUUMS {
                run(db, &format!("{VACUUM} {table}")).await;
                run(db, &format!("{VACUUM} {COPY}")).await;
                if sizes(db, COPY).await == (0, 0) {
                    break;
                }
                sleep(PAUSE).await;
            }

            assert_eq!(
                sizes(db, COPY).await,
                (0, 0),
                "{table}: VACUUM truncates the empty pages off the copy without the parameters"
            );
            assert_eq!(
                sizes(db, table).await,
                (heap, toast),
                "{table}: VACUUM leaves its empty pages, heap and TOAST table"
            );
            run(db, &format!("DROP TABLE {COPY}")).await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_migration_rolls_back_to_no_parameters_and_applies_again() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let migrations = Migrator::migrations();
        let index = migrations
            .iter()
            .position(|migration| migration.name() == MIGRATION)
            .unwrap_or_else(|| panic!("{MIGRATION} is a migration of the Migrator"));
        // This migration and every one after it, however many land later.
        let steps = u32::try_from(migrations.len() - index).expect("a count");

        Migrator::down(db, Some(steps)).await.expect("down");
        let without: Vec<TableOptions> = expected_options()
            .into_iter()
            .map(|options| TableOptions {
                heap: None,
                toast: None,
                ..options
            })
            .collect();
        assert_eq!(
            vacuum_truncate_options(db, &NO_TRUNCATE_TABLES).await,
            without
        );

        Migrator::up(db, None).await.expect("up again");
        assert_eq!(
            vacuum_truncate_options(db, &NO_TRUNCATE_TABLES).await,
            expected_options()
        );
    })
    .await;
}
