//! The `dishes` migration (ADR 0009, ADR 0011, ADR 0018 §4.1; parity DSH-01,
//! DSH-02, DSH-03): the column set, the course CHECK, names that need not be
//! unique, the legacy ids, and the references to accounts. Every name is
//! invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the indexes are in the schema snapshot.

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};

use crate::support::with_app;

/// The text in the first column of each row that `sql` returns.
async fn texts(db: &DatabaseConnection, sql: &str) -> Vec<String> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index(0).expect("text"))
        .collect()
}

/// Runs `sql` and panics with its error when PostgreSQL refuses it.
async fn run(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Runs `sql`, expects PostgreSQL to refuse it, and checks that the refusal
/// names `constraint`.
async fn assert_refused(db: &DatabaseConnection, sql: &str, constraint: &str) {
    let error = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("refused by {constraint}: {sql}"));
    assert!(
        error.to_string().contains(constraint),
        "expected {constraint}, got: {error}"
    );
}

#[tokio::test]
async fn the_table_has_exactly_the_planned_columns() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = 'dishes' ORDER BY 1",
            )
            .await,
            [
                "course smallint NO",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "name text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn every_course_is_stored_and_a_legacy_id_is_kept() {
    // backend1's `canteen_menus.type`: 0 soup, 1 main dish, 2 dessert
    // (data-migration.md §6.6). The importer writes the legacy ids.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES \
             (7, 'Gulyásleves', 0), (15, 'Rántott sajt', 1), (31, 'Palacsinta', 2)",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, name, course, created_at = updated_at) \
                 FROM dishes ORDER BY id"
            )
            .await,
            [
                "7|Gulyásleves|0|t",
                "15|Rántott sajt|1|t",
                "31|Palacsinta|2|t",
            ]
        );
        // The identity goes on above the explicit ids once the importer
        // moves it there (ADR 0009, primary-key rule 2).
        run(db, "ALTER TABLE dishes ALTER COLUMN id RESTART WITH 32").await;
        run(db, "INSERT INTO dishes (name, course) VALUES ('Lencse', 1)").await;
        assert_eq!(
            texts(db, "SELECT id::text FROM dishes WHERE name = 'Lencse'").await,
            ["32"]
        );
    })
    .await;
}

#[tokio::test]
async fn the_course_is_one_of_the_three() {
    with_app(|_router, ctx| async move {
        for course in ["-1", "3", "4", "32767"] {
            assert_refused(
                &ctx.db,
                &format!("INSERT INTO dishes (name, course) VALUES ('Próba', {course})"),
                "dishes_course_known",
            )
            .await;
        }
        assert_refused(
            &ctx.db,
            "INSERT INTO dishes (name, course) VALUES ('Próba', NULL)",
            "course",
        )
        .await;
        assert_refused(
            &ctx.db,
            "INSERT INTO dishes (name) VALUES ('Próba')",
            "course",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_name_is_required_and_need_not_be_unique() {
    // DSH-03: the legacy data holds names more than once, and the picker
    // tells them apart by their usage counts (ADR 0018 §4.3).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_refused(
            db,
            "INSERT INTO dishes (name, course) VALUES (NULL, 0)",
            "name",
        )
        .await;
        run(
            db,
            "INSERT INTO dishes (name, course) VALUES \
             ('Gulyásleves', 0), ('Gulyásleves', 0), ('GULYÁSLEVES', 0), ('Gulyásleves', 1)",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT count(*)::text FROM dishes WHERE lower(name) = 'gulyásleves'"
            )
            .await,
            ["4"]
        );
    })
    .await;
}

#[tokio::test]
async fn the_audit_columns_reference_accounts_that_cannot_be_deleted() {
    // ADR 0011 §2, §6: ON DELETE RESTRICT, as the other entities' audit
    // columns.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO users (pid, name, email) \
             VALUES (gen_random_uuid(), 'Próba', 'etel@example.test')",
        )
        .await;
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("dishes_{column}_fkey");
            run(
                db,
                &format!(
                    "DELETE FROM dishes; \
                     INSERT INTO dishes (name, course, {column}) \
                     SELECT 'Próba', 0, id FROM users"
                ),
            )
            .await;
            assert_refused(db, "DELETE FROM users", &constraint).await;
            assert_refused(
                db,
                &format!("INSERT INTO dishes (name, course, {column}) VALUES ('Más', 1, -1)"),
                &constraint,
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn every_reference_has_an_index_and_the_name_none() {
    // PostgreSQL does not index foreign keys by itself; a purge of an
    // account looks the referencing rows up. No index on the name: names
    // are not unique (DSH-03).
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT indexname FROM pg_indexes WHERE tablename = 'dishes' ORDER BY 1",
            )
            .await,
            [
                "dishes_created_by_idx",
                "dishes_deleted_by_idx",
                "dishes_pkey",
                "dishes_updated_by_idx",
            ]
        );
    })
    .await;
}
