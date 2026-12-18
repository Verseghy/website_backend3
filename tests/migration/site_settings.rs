//! The `site_settings` migration (ADR 0009, ADR 0011, ADR 0019 §5; parity
//! NEW-03): the column set without a trash, no row after the migration (the
//! pre-import invariant), one row at most, the phones as an array that
//! defaults to `[]`, the six-digit OM identifier with its leading zeros, and
//! the references to accounts. Every value is invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the indexes are in the schema snapshot too.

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
async fn the_table_has_exactly_the_planned_columns_and_no_trash() {
    // ADR 0011 §1, §2: the audit columns, and no `deleted_at` or
    // `deleted_by`, because the record cannot be deleted.
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = 'site_settings' ORDER BY 1",
            )
            .await,
            [
                "address text YES",
                "contact_email text YES",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "footer_email text YES",
                "id bigint NO",
                "om_identifier text YES",
                "phones jsonb NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_migration_writes_no_row_and_the_identity_gives_record_one_once() {
    // The release-1 seed writes the record after the cut-over import, and the
    // pre-import invariant keeps the seed's tables empty until then.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(
            texts(db, "SELECT count(*)::text FROM site_settings").await,
            ["0"]
        );
        run(db, "INSERT INTO site_settings DEFAULT VALUES").await;
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, phones, address IS NULL, contact_email IS NULL, \
                 footer_email IS NULL, om_identifier IS NULL, created_at = updated_at) \
                 FROM site_settings"
            )
            .await,
            ["1|[]|t|t|t|t|t"]
        );
        assert_refused(
            db,
            "INSERT INTO site_settings DEFAULT VALUES",
            "site_settings_single_row",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_table_holds_record_one_and_no_other() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for id in ["0", "2", "-1", "9007199254740991"] {
            assert_refused(
                db,
                &format!("INSERT INTO site_settings (id) VALUES ({id})"),
                "site_settings_single_row",
            )
            .await;
        }
        run(db, "INSERT INTO site_settings (id) VALUES (1)").await;
        assert_refused(
            db,
            "INSERT INTO site_settings (id) VALUES (1)",
            "site_settings_pkey",
        )
        .await;
        assert_refused(
            db,
            "UPDATE site_settings SET id = 2",
            "site_settings_single_row",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_phones_are_an_array() {
    // ADR 0009, "Column types": the array in the database, the element shape
    // in code, as for a post's gallery.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for phones in ["'{}'", "'\"56/514-953\"'", "'null'", "'1'"] {
            assert_refused(
                db,
                &format!("INSERT INTO site_settings (id, phones) VALUES (1, {phones})"),
                "site_settings_phones_array",
            )
            .await;
        }
        assert_refused(
            db,
            "INSERT INTO site_settings (id, phones) VALUES (1, NULL)",
            "phones",
        )
        .await;
        run(
            db,
            "INSERT INTO site_settings (id, phones) VALUES \
             (1, '[{\"number\": \"56/514-953\", \"label\": \"Titkárság\"}]')",
        )
        .await;
        assert_eq!(
            texts(db, "SELECT phones->0->>'label' FROM site_settings").await,
            ["Titkárság"]
        );
    })
    .await;
}

#[tokio::test]
async fn the_om_identifier_is_six_ascii_digits_with_its_leading_zeros() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for identifier in [
            "35992",
            "0359921",
            "03599a",
            "03 599",
            " 35992",
            "０３５９９２",
            "",
        ] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO site_settings (id, om_identifier) VALUES (1, '{identifier}')"
                ),
                "site_settings_om_identifier_format",
            )
            .await;
        }
        run(
            db,
            "INSERT INTO site_settings (id, om_identifier) VALUES (1, '035992')",
        )
        .await;
        assert_eq!(
            texts(db, "SELECT om_identifier FROM site_settings").await,
            ["035992"]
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
             VALUES (gen_random_uuid(), 'Próba', 'beallitas@example.test')",
        )
        .await;
        for column in ["created_by", "updated_by"] {
            let constraint = format!("site_settings_{column}_fkey");
            run(
                db,
                &format!(
                    "DELETE FROM site_settings; \
                     INSERT INTO site_settings (id, {column}) SELECT 1, id FROM users"
                ),
            )
            .await;
            assert_refused(db, "DELETE FROM users", &constraint).await;
            assert_refused(
                db,
                &format!(
                    "DELETE FROM site_settings; \
                     INSERT INTO site_settings (id, {column}) VALUES (1, -1)"
                ),
                &constraint,
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn every_reference_has_an_index() {
    // PostgreSQL does not index foreign keys by itself; a purge of an
    // account looks the referencing rows up.
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT indexname FROM pg_indexes WHERE tablename = 'site_settings' ORDER BY 1",
            )
            .await,
            [
                "site_settings_created_by_idx",
                "site_settings_pkey",
                "site_settings_updated_by_idx",
            ]
        );
    })
    .await;
}
