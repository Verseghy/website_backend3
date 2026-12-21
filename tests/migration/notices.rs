//! The `notices` migration (ADR 0009, ADR 0010, ADR 0011, ADR 0019 §5;
//! parity NEW-01): the column set, messages that may repeat, the three
//! priorities, the optional link and end of visibility, and the audit
//! columns' references to `users`. Every message is invented.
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
                 FROM information_schema.columns WHERE table_name = 'notices' ORDER BY 1",
            )
            .await,
            [
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "link text YES",
                "message text NO",
                "priority text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
                "visible_until timestamp with time zone YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn messages_may_repeat_and_the_link_and_the_end_may_be_empty_but_not_the_rest() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // ADR 0009, primary-key rule 1; ADR 0019 sets no uniqueness rule for
        // notices.
        db.execute_unprepared(
            "INSERT INTO notices (id, message, priority) \
             VALUES (42, 'Zárva', 'low'), (7, 'Zárva', 'low')",
        )
        .await
        .expect("explicit ids and one message twice");
        assert_eq!(
            texts(db, "SELECT id::text FROM notices ORDER BY notices.id").await,
            ["7", "42"]
        );
        // The link, the end of the visibility and the audit columns may be
        // empty, and the end is an instant in any offset.
        db.execute_unprepared(
            "INSERT INTO notices (id, message, link, priority, visible_until) VALUES \
             (1, 'Nyílt nap', NULL, 'high', NULL), \
             (2, 'Felvételi', '/pages/felveteli', 'medium', '2026-10-25 02:30:00+01')",
        )
        .await
        .expect("an optional link and end");
        assert_eq!(
            texts(
                db,
                "SELECT to_char(visible_until AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') \
                 FROM notices WHERE id = 2",
            )
            .await,
            ["2026-10-25 01:30:00"]
        );
        for (column, sql) in [
            ("message", "INSERT INTO notices (priority) VALUES ('low')"),
            ("priority", "INSERT INTO notices (message) VALUES ('Más')"),
        ] {
            assert_refused(db, sql, &format!("\"{column}\"")).await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_priority_is_one_of_the_three_codes() {
    // ADR 0019 §5: the values of the Angular `AlertMessagePriority` enum.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for priority in ["low", "medium", "high"] {
            db.execute_unprepared(&format!(
                "INSERT INTO notices (message, priority) VALUES ('Próba', '{priority}')"
            ))
            .await
            .unwrap_or_else(|error| panic!("{priority}: {error}"));
        }
        for priority in ["", "Low", "HIGH", " low", "urgent", "magas", "0"] {
            assert_refused(
                db,
                &format!("INSERT INTO notices (message, priority) VALUES ('Más', '{priority}')"),
                "notices_priority_known",
            )
            .await;
        }
        assert_refused(
            db,
            "UPDATE notices SET priority = 'critical'",
            "notices_priority_known",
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
             VALUES (gen_random_uuid(), 'Próba', 'admin@example.test')",
        )
        .await
        .expect("an account");
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("notices_{column}_fkey");
            db.execute_unprepared(&format!(
                "DELETE FROM notices; \
                 INSERT INTO notices (message, priority, {column}) \
                 SELECT 'Zárva', 'low', id FROM users"
            ))
            .await
            .unwrap_or_else(|error| panic!("{column}: {error}"));
            assert_refused(db, "DELETE FROM users", &constraint).await;
            // An id that names no account is refused too.
            assert_refused(
                db,
                &format!(
                    "INSERT INTO notices (message, priority, {column}) VALUES ('Más', 'low', -1)"
                ),
                &constraint,
            )
            .await;
        }
        // Each audit reference has its index (ADR 0009, "Constraints").
        assert_eq!(
            texts(
                db,
                "SELECT indexname FROM pg_indexes \
                 WHERE tablename = 'notices' AND indexname LIKE '%\\_by\\_idx' ORDER BY 1",
            )
            .await,
            [
                "notices_created_by_idx",
                "notices_deleted_by_idx",
                "notices_updated_by_idx",
            ]
        );
    })
    .await;
}
