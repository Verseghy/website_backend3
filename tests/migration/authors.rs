//! The `authors` migration (ADR 0009, ADR 0011; parity AUT-01, AUT-02): the
//! column set, the identity that takes legacy ids, names that may repeat, and
//! the audit columns' references to `users`. Every name is invented.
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
                 FROM information_schema.columns WHERE table_name = 'authors' ORDER BY 1",
            )
            .await,
            [
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "description text YES",
                "id bigint NO",
                "image text YES",
                "name text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn legacy_ids_are_kept_and_names_may_repeat_but_not_be_missing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // ADR 0009, primary-key rules 1 and 2: the importer inserts legacy
        // ids. No uniqueness rule covers author names.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (42, 'Próba szakkör'), (7, 'Próba szakkör')",
        )
        .await
        .expect("explicit ids and one name twice");
        assert_eq!(
            texts(db, "SELECT id::text FROM authors ORDER BY authors.id").await,
            ["7", "42"]
        );
        assert_refused(
            db,
            "INSERT INTO authors (description) VALUES ('Név nélkül')",
            "\"name\"",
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
             VALUES (gen_random_uuid(), 'Próba', 'szerzo@example.test')",
        )
        .await
        .expect("an account");
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("authors_{column}_fkey");
            db.execute_unprepared(&format!(
                "DELETE FROM authors; \
                 INSERT INTO authors (name, {column}) SELECT 'Próba szakkör', id FROM users"
            ))
            .await
            .unwrap_or_else(|error| panic!("{column}: {error}"));
            assert_refused(db, "DELETE FROM users", &constraint).await;
            // An id that names no account is refused too.
            assert_refused(
                db,
                &format!("INSERT INTO authors (name, {column}) VALUES ('Más', -1)"),
                &constraint,
            )
            .await;
        }
    })
    .await;
}
