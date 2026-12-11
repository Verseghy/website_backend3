//! The `colleagues` migration (ADR 0009, ADR 0011; parity COL-01, COL-02):
//! the column set, the identity that takes legacy ids, names that may
//! repeat, the category's range, and the audit columns' references to
//! `users`. Every name is invented.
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
                 FROM information_schema.columns WHERE table_name = 'colleagues' ORDER BY 1",
            )
            .await,
            [
                "awards text YES",
                "category smallint NO",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "image text YES",
                "jobs text YES",
                "name text NO",
                "roles text YES",
                "subjects text YES",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn legacy_ids_are_kept_and_names_may_repeat_but_name_and_category_are_required() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // ADR 0009, primary-key rules 1 and 2: the importer inserts legacy
        // ids. No uniqueness rule covers colleague names.
        db.execute_unprepared(
            "INSERT INTO colleagues (id, name, category) \
             VALUES (42, 'Próba Csiga', 1), (7, 'Próba Csiga', 1)",
        )
        .await
        .expect("explicit ids and one name twice");
        assert_eq!(
            texts(db, "SELECT id::text FROM colleagues ORDER BY colleagues.id").await,
            ["7", "42"]
        );
        // Every free text, the image and the audit columns may be empty.
        db.execute_unprepared(
            "INSERT INTO colleagues (name, category, jobs, subjects, roles, awards, image) \
             VALUES ('Próba Őz', 0, NULL, NULL, NULL, NULL, NULL)",
        )
        .await
        .expect("no optional value");
        assert_refused(
            db,
            "INSERT INTO colleagues (category) VALUES (1)",
            "\"name\"",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO colleagues (name) VALUES ('Próba Zsák')",
            "\"category\"",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_category_is_one_of_the_five_headings() {
    // data-migration.md §6.5: backend1's codes 0 to 4.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for code in 0..=4 {
            db.execute_unprepared(&format!(
                "INSERT INTO colleagues (name, category) VALUES ('Próba {code}', {code})"
            ))
            .await
            .unwrap_or_else(|error| panic!("{code}: {error}"));
        }
        for code in [-1, 5, 32767] {
            assert_refused(
                db,
                &format!("INSERT INTO colleagues (name, category) VALUES ('Más', {code})"),
                "colleagues_category_known",
            )
            .await;
        }
        assert_refused(
            db,
            "UPDATE colleagues SET category = 5",
            "colleagues_category_known",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_audit_columns_reference_accounts_that_cannot_be_deleted() {
    // ADR 0011 §2, §6: ON DELETE RESTRICT, as `users`' own audit columns.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO users (pid, name, email) \
             VALUES (gen_random_uuid(), 'Próba', 'titkar@example.test')",
        )
        .await
        .expect("an account");
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("colleagues_{column}_fkey");
            db.execute_unprepared(&format!(
                "DELETE FROM colleagues; \
                 INSERT INTO colleagues (name, category, {column}) \
                 SELECT 'Próba Csiga', 1, id FROM users"
            ))
            .await
            .unwrap_or_else(|error| panic!("{column}: {error}"));
            assert_refused(db, "DELETE FROM users", &constraint).await;
            // An id that names no account is refused too.
            assert_refused(
                db,
                &format!("INSERT INTO colleagues (name, category, {column}) VALUES ('Más', 1, -1)"),
                &constraint,
            )
            .await;
        }
    })
    .await;
}
