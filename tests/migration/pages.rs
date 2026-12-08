//! The `pages` migration (ADR 0009, ADR 0011, ADR 0013 §6, ADR 0018 §2.1;
//! parity PAGE-01, PAGE-02): the column set, the defaults of a new page, the
//! slug's form and its uniqueness among live pages, and the audit columns'
//! references to `users`. Every title is invented.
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
                 FROM information_schema.columns WHERE table_name = 'pages' ORDER BY 1",
            )
            .await,
            [
                "content text NO",
                "content_mac text YES",
                "content_policy text YES",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "internal_note text YES",
                "published boolean NO",
                "seo_description text YES",
                "slug text NO",
                "title text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_new_page_is_hidden_and_empty_and_keeps_a_legacy_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared("INSERT INTO pages (id, title, slug) VALUES (42, 'Próba', 'proba')")
            .await
            .expect("a page");
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, published, content = '', content_policy IS NULL) \
                 FROM pages"
            )
            .await,
            ["42|f|t|t"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_slug_is_lower_case_ascii_letters_digits_and_hyphens() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // The table takes every legacy form; only generated slugs never
        // start with a hyphen or double it.
        for slug in ["a", "menza-2026", "-a--b-"] {
            db.execute_unprepared(&format!(
                "INSERT INTO pages (title, slug) VALUES ('Próba', '{slug}')"
            ))
            .await
            .unwrap_or_else(|error| panic!("{slug}: {error}"));
        }
        for slug in ["", "Menza", "próba", "a b", "a/b", "a_b", "a\n"] {
            assert_refused(
                db,
                &format!("INSERT INTO pages (title, slug) VALUES ('Próba', '{slug}')"),
                "pages_slug_format",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn no_two_live_pages_share_a_slug() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Two trashed pages and a live one may (ADR 0018 §2.1).
        db.execute_unprepared(
            "INSERT INTO pages (title, slug, deleted_at) VALUES \
             ('Régi', 'menza', '2026-12-07 08:00+00'), \
             ('Régebbi', 'menza', '2026-12-06 08:00+00'), \
             ('Új', 'menza', NULL)",
        )
        .await
        .expect("one live page with the slug");
        for sql in [
            "INSERT INTO pages (title, slug) VALUES ('Más', 'menza')",
            "UPDATE pages SET deleted_at = NULL WHERE title = 'Régi'",
        ] {
            assert_refused(db, sql, "pages_live_slug_key").await;
        }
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
             VALUES (gen_random_uuid(), 'Próba', 'oldal@example.test')",
        )
        .await
        .expect("an account");
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("pages_{column}_fkey");
            db.execute_unprepared(&format!(
                "DELETE FROM pages; \
                 INSERT INTO pages (title, slug, {column}) SELECT 'Próba', 'proba', id FROM users"
            ))
            .await
            .unwrap_or_else(|error| panic!("{column}: {error}"));
            assert_refused(db, "DELETE FROM users", &constraint).await;
            // An id that names no account is refused too.
            assert_refused(
                db,
                &format!("INSERT INTO pages (title, slug, {column}) VALUES ('Más', 'mas', -1)"),
                &constraint,
            )
            .await;
        }
    })
    .await;
}
