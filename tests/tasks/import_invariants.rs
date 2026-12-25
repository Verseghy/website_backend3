//! V8 of the legacy import (`tasks::import_mysql::invariants`,
//! data-migration.md §10), and what V8 leaves to the schema.
//!
//! **"All foreign keys, unique indexes and checks hold"** needs no query of
//! its own while PostgreSQL looks at each of them as the import writes a row.
//! It does not for a constraint that is `NOT VALID` or `NOT ENFORCED`, and one
//! that is deferrable may wait for the commit, which a dry run never makes. So
//! [`every_constraint_of_a_written_table_is_checked_as_a_row_is_written`] asks
//! the catalogue of the migrated schema for any such constraint or index, and
//! a migration that adds one fails there.
//!
//! **The six invariants** have a query each. The schema makes most of their
//! rows impossible, so [`each_invariant_finds_the_rows_that_break_it`] drops
//! those constraints first, inside its own transaction, to see each query find
//! its rows. A whole run that breaks one is made with a trigger that changes a
//! row after the last table is written.
//!
//! The two last tests show that a stored time that differs from the source
//! fails V11 for the posts and the accounts too. What V11 expects of a legacy
//! value is tested in `domain::import_mysql`.
//!
//! The rows are invented.

use std::fs;

use backend3::{
    domain::import_mysql::{
        invariants::{Invariant, SHOWN_IDS},
        target::{IMPORT_TARGET_TABLES, READ_ONLY_TARGET_TABLES},
    },
    tasks::import_mysql::invariants::check,
};
use bcrypt::Version;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde_json::{Value, json};

use super::import_mysql::{Paths, run_reported, target_row_counts, with_importable_source};
use crate::support::with_app;

/// Runs `statements`, which may be several.
async fn execute(db: &impl ConnectionTrait, statements: &str) {
    db.execute_unprepared(statements)
        .await
        .unwrap_or_else(|error| panic!("{statements}: {error}"));
}

/// The first column of the rows of `sql`, each a text.
async fn texts(db: &impl ConnectionTrait, sql: &str) -> Vec<String> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .iter()
        .map(|row| row.try_get_by_index(0).expect("a text"))
        .collect()
}

/// The tables that the import writes, with those that it only reads and whose
/// sequence it checks, as an SQL list.
fn tables_sql() -> String {
    let tables: Vec<String> = IMPORT_TARGET_TABLES
        .into_iter()
        .chain(READ_ONLY_TARGET_TABLES)
        .map(|table| format!("'{table}'"))
        .collect();
    tables.join(", ")
}

/// The constraints and unique indexes of those tables that PostgreSQL does not
/// check, for every row and as the row is written, each with why. `NOT NULL`
/// is a constraint of the catalogue too.
async fn unchecked(db: &impl ConnectionTrait) -> Vec<String> {
    let tables = tables_sql();
    texts(
        db,
        &format!(
            "SELECT conrelid::regclass || '.' || conname || ': ' || concat_ws(', ', \
             CASE WHEN NOT convalidated THEN 'NOT VALID' END, \
             CASE WHEN NOT conenforced THEN 'NOT ENFORCED' END, \
             CASE WHEN condeferrable THEN 'DEFERRABLE' END) \
             FROM pg_constraint \
             WHERE conrelid = ANY (ARRAY[{tables}]::regclass[]) \
             AND (NOT convalidated OR NOT conenforced OR condeferrable) \
             UNION ALL \
             SELECT indrelid::regclass || '.' || indexrelid::regclass || ': index not in use' \
             FROM pg_index \
             WHERE indrelid = ANY (ARRAY[{tables}]::regclass[]) \
             AND NOT (indisvalid AND indisready AND indislive) \
             ORDER BY 1"
        ),
    )
    .await
}

/// V8's "all foreign keys, unique indexes and checks hold", for the whole
/// migrated schema: none of them waits, and none is left out.
#[tokio::test]
async fn every_constraint_of_a_written_table_is_checked_as_a_row_is_written() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            unchecked(&ctx.db).await,
            Vec::<String>::new(),
            "V8 (data-migration.md §10) counts on PostgreSQL to check every constraint as the \
             import writes a row. Validate and enforce this one; for one that must be deferrable, \
             the import needs `SET CONSTRAINTS ALL IMMEDIATE` before it ends, because a dry run \
             never commits"
        );
        // Every one of the tables is there and has constraints, so that the
        // answer above is not that of an empty question.
        for table in IMPORT_TARGET_TABLES
            .into_iter()
            .chain(READ_ONLY_TARGET_TABLES)
        {
            let constraints = texts(
                &ctx.db,
                &format!(
                    "SELECT conname::text FROM pg_constraint WHERE conrelid = '{table}'::regclass"
                ),
            )
            .await;
            assert!(!constraints.is_empty(), "{table} has no constraint");
        }

        // Each kind that must not appear is found where there is one.
        let txn = ctx.db.begin().await.expect("a transaction");
        execute(
            &txn,
            "ALTER TABLE posts ADD CONSTRAINT late CHECK (id > 0) NOT VALID; \
             ALTER TABLE labels ADD CONSTRAINT said CHECK (id > 0) NOT ENFORCED; \
             ALTER TABLE menu_items ALTER CONSTRAINT menu_items_page_id_fkey \
             DEFERRABLE INITIALLY DEFERRED; \
             ALTER TABLE events ADD CONSTRAINT waits UNIQUE (title, starts_at) DEFERRABLE",
        )
        .await;
        assert_eq!(
            unchecked(&txn).await,
            [
                "events.waits: DEFERRABLE",
                // What is not enforced is not validated either.
                "labels.said: NOT VALID, NOT ENFORCED",
                "menu_items.menu_items_page_id_fkey: DEFERRABLE",
                "posts.late: NOT VALID",
            ]
        );
        txn.rollback().await.expect("a rollback");
    })
    .await;
}

/// The constraints that the document and `Invariant::held_by` name exist, on
/// the table that each query reads, so that "the schema already holds it" is
/// no memory of an older schema.
#[tokio::test]
async fn the_constraints_behind_the_invariants_exist() {
    with_app(|_router, ctx| async move {
        for invariant in Invariant::ALL {
            let table = invariant.table();
            let names = texts(
                &ctx.db,
                &format!(
                    "SELECT conname::text FROM pg_constraint \
                     WHERE conrelid = '{table}'::regclass \
                     UNION SELECT indexrelid::regclass::text FROM pg_index \
                     WHERE indrelid = '{table}'::regclass AND indisunique"
                ),
            )
            .await;
            for name in invariant.held_by() {
                assert!(
                    names.iter().any(|found| found == name),
                    "{} says that {table} has {name}: {names:?}",
                    invariant.name()
                );
            }
        }
    })
    .await;
}

/// Statements that take the constraints behind the invariants away. The test
/// runs them in its own transaction or its own database.
fn without_the_constraints() -> String {
    let drop = |table: &str, name: &str| {
        // A unique index over an expression is no constraint.
        if name.ends_with("_key") || name.ends_with("_live_date") {
            format!("DROP INDEX {name}")
        } else {
            format!("ALTER TABLE {table} DROP CONSTRAINT {name}")
        }
    };
    Invariant::ALL
        .into_iter()
        .flat_map(|invariant| {
            let names = invariant.held_by().iter();
            names.map(move |name| drop(invariant.table(), name))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Each query finds the rows that break its invariant, and only those: beside
/// each broken row stands one that the invariant allows.
#[tokio::test]
async fn each_invariant_finds_the_rows_that_break_it() {
    with_app(|_router, ctx| async move {
        let txn = ctx.db.begin().await.expect("a transaction");
        let clean = check(&txn).await.expect("V8 over an empty target");
        assert_eq!(clean.broken().count(), 0);

        execute(&txn, &without_the_constraints()).await;
        let midnight = |day: &str| format!("('{day}'::timestamp AT TIME ZONE 'Europe/Budapest')");
        let (first, second) = (midnight("2019-09-02"), midnight("2019-09-03"));
        execute(
            &txn,
            &format!(
                "INSERT INTO authors (id, name) VALUES (4, 'Próba Író'); \
                 INSERT INTO posts (id, title, color, published, author_id, date, index_image, \
                 preview_token) VALUES \
                 (1, 'Kész', '#111111', true, 4, {first}, 'index/a.jpg', 'a'), \
                 (2, 'Szerző nélkül', '#111111', true, NULL, {first}, 'index/a.jpg', 'b'), \
                 (3, 'Dátum nélkül', '#111111', true, 4, NULL, 'index/a.jpg', 'c'), \
                 (4, 'Kép nélkül', '#111111', true, 4, {first}, NULL, 'd'), \
                 (5, 'Vázlat', '#111111', false, NULL, NULL, NULL, 'e'); \
                 INSERT INTO canteen_days (id, date, deleted_at) VALUES (11, {first}, NULL), \
                 (12, {second}, NULL), (13, {second}, NULL), (14, {first}, now()); \
                 INSERT INTO labels (id, name, color, deleted_at) VALUES \
                 (21, 'Sport', '#111111', NULL), (22, 'SPORT', '#111111', NULL), \
                 (23, 'sport', '#111111', now()), (24, 'Spórt', '#111111', NULL); \
                 INSERT INTO pages (id, title, slug) VALUES (31, 'Házirend', 'hazirend'); \
                 INSERT INTO menu_items (id, name, kind, page_id, link, parent_id, position) \
                 VALUES (41, 'Első', 'page_link', 31, NULL, NULL, 0), \
                 (42, 'Második', 'internal_link', NULL, '/a', 41, 0), \
                 (43, 'Harmadik', 'internal_link', NULL, '/a', 42, 0), \
                 (44, 'Negyedik', 'internal_link', NULL, '/a', 43, 0), \
                 (45, 'Oldal nélkül', 'page_link', NULL, NULL, NULL, 1), \
                 (46, 'Nincs oldal', 'page_link', 99, NULL, NULL, 2)"
            ),
        )
        .await;
        let found: Vec<(Invariant, usize, Vec<i64>)> = check(&txn)
            .await
            .expect("V8 over the broken rows")
            .results()
            .iter()
            .map(|result| (result.invariant, result.found, result.first.clone()))
            .collect();
        assert_eq!(
            found,
            [
                (Invariant::PublishedPostAuthorAndDate, 2, vec![2, 3]),
                (Invariant::PublishedPostIndexImage, 1, vec![4]),
                (Invariant::LiveCanteenDates, 2, vec![12, 13]),
                (Invariant::LiveLabelNames, 2, vec![21, 22]),
                (Invariant::MenuDepth, 2, vec![43, 44]),
                (Invariant::PageLinkPage, 2, vec![45, 46]),
            ]
        );

        // Only the first ids are read back, and every row is counted.
        execute(
            &txn,
            "INSERT INTO posts (id, title, color, published, preview_token, index_image, date) \
             SELECT n, 'Cím', '#111111', true, n::text, 'index/a.jpg', \
             '2019-09-01T22:00:00Z' FROM generate_series(100, 129) AS n",
        )
        .await;
        let part = check(&txn).await.expect("V8 over thirty rows more");
        let result = &part.results()[0];
        assert_eq!(result.found, 32);
        assert_eq!(
            result.first.len(),
            usize::try_from(SHOWN_IDS).expect("small")
        );
        assert_eq!(result.first[..3], [2, 3, 100]);
        txn.rollback().await.expect("a rollback");
    })
    .await;
}

/// Two labels and an entry that leaves nothing to resolve.
const TWO_LABELS: &str = "INSERT INTO posts_labels (id, name, color) VALUES \
                          (1, 'Hírek', '#111111'), (2, 'Sport', '#222222')";

/// A run that ends with a broken invariant fails in both modes, names V8 and
/// the rows by their ids alone, and leaves nothing in the target.
///
/// Neither the schema nor a step lets such a row through, so the test's
/// database loses the index, and a trigger gives both labels one name once the
/// last table has its activity entry.
#[tokio::test]
async fn a_broken_invariant_fails_both_modes_at_the_end_and_leaves_nothing() {
    with_importable_source(TWO_LABELS, |ctx, _url| async move {
        execute(
            &ctx.db,
            "DROP INDEX labels_live_lower_name_key; \
             CREATE FUNCTION one_name() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN UPDATE labels SET name = 'Titkos'; RETURN NULL; END $$; \
             CREATE TRIGGER one_name AFTER INSERT ON activity_log FOR EACH ROW \
             WHEN (NEW.entity_type = 'menu_items') EXECUTE FUNCTION one_name()",
        )
        .await;
        for mode in ["dry-run", "apply"] {
            let run = run_reported(&ctx, mode, &Paths::new()).await;
            let message = run.error.expect("V8 fails");
            assert!(
                message.starts_with("V8 failed: 1 invariant of the imported data does not hold")
                    && message.ends_with("\n- labels: duplicate_live_label_name: 2 rows: id 1, 2"),
                "{mode}: {message}"
            );
            assert_eq!(run.summary["outcome"], "failed", "{mode}");
            assert_eq!(
                run.summary["checks"][7],
                json!({ "check": "V8", "outcome": "failed", "detail": "the invariants" }),
                "{mode}"
            );
            assert_eq!(
                run.summary["invariants"][3],
                json!({
                    "invariant": "duplicate_live_label_name", "table": "labels", "found": 2,
                    "first": [1, 2],
                }),
                "{mode}"
            );
            for text in [&message, &run.markdown, &run.summary.to_string()] {
                assert!(!text.contains("Titkos"), "{mode}: {text}");
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{mode}: {table}");
            }
        }
    })
    .await;
}

/// A post with a real date and one that D1 finds, and an account.
fn timed_rows() -> String {
    let hash = bcrypt::hash_with_result("egy jelszó 2026", 10)
        .expect("bcrypt hash")
        .format_for_version(Version::TwoY);
    format!(
        "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); \
         INSERT INTO posts_data (id, title, color, author_id, images, date, created_at, \
         updated_at, featured, published) VALUES \
         (3, 'Vázlat', '#111111', 4, '[]', '2023-01-15', '2023-01-14 09:00:00', \
         '2023-01-16 10:30:00', 0, 0), \
         (5, 'Régi', '#111111', 4, '[]', '2019-05-02', '2019-05-03 09:00:00', \
         '2019-05-03 10:30:00', 0, 0); \
         INSERT INTO users (id, name, email, password, created_at, updated_at) VALUES \
         (7, 'Próba Elek', 'elek@example.test', '{hash}', '2021-07-01 10:00:00', \
         '2022-07-01 10:00:00')"
    )
}

/// The resolution of [`timed_rows`]: post 5 is a day early.
const TIMED_ENTRIES: &str =
    "version = 1\n[[post_date_shift]]\npost_id = 5\nexpect_date = 2019-05-02\n";

/// Runs `mode` over [`timed_rows`] while a trigger changes each written row of
/// `table` as `change` says, and gives the run's error with the outcome of V11
/// for the table and for the run.
async fn v11_with_changed_rows(table: &str, change: &str) -> (Option<String>, Value, Value) {
    with_importable_source(&timed_rows(), |ctx, _url| async move {
        if !change.is_empty() {
            execute(
                &ctx.db,
                &format!(
                    "CREATE FUNCTION changed() RETURNS trigger LANGUAGE plpgsql AS \
                     $$ BEGIN {change}; RETURN NEW; END $$; \
                     CREATE TRIGGER changed BEFORE INSERT ON {table} FOR EACH ROW \
                     EXECUTE FUNCTION changed()"
                ),
            )
            .await;
        }
        let paths = Paths::new();
        fs::write(paths.resolutions(), TIMED_ENTRIES).expect("resolutions.toml");
        let run = run_reported(&ctx, "apply", &paths).await;
        (
            run.error.clone(),
            run.table(table)["checks"]["V11"].clone(),
            run.summary["checks"][10]["outcome"].clone(),
        )
    })
    .await
}

/// V11 reads the times of the posts and the accounts back: a post's date that is
/// on another day fails it, and so does an audit instant that is an hour or a
/// second off. A date off its midnight would never reach V11, because a CHECK of
/// the table refuses it.
#[tokio::test]
async fn a_changed_time_of_a_post_or_an_account_fails_v11() {
    for table in ["posts", "users"] {
        let (error, of_table, of_run) = v11_with_changed_rows(table, "").await;
        assert_eq!(error, None, "{table}");
        assert_eq!(
            (of_table, of_run),
            (json!("passed"), json!("passed")),
            "{table}"
        );
    }
    for (table, change) in [
        ("posts", "NEW.date = NEW.date - interval '1 day'"),
        (
            "posts",
            "NEW.updated_at = NEW.updated_at + interval '1 hour'",
        ),
        (
            "users",
            "NEW.created_at = NEW.created_at + interval '1 second'",
        ),
    ] {
        let (error, of_table, of_run) = v11_with_changed_rows(table, change).await;
        assert!(error.is_some(), "{table}: {change}");
        assert_eq!(
            (of_table, of_run),
            (json!("failed"), json!("failed")),
            "{table}: {change}"
        );
    }
}
