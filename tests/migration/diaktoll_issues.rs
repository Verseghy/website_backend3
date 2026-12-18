//! The `diaktoll_issues` migration (ADR 0009, ADR 0010 point 2, ADR 0011,
//! ADR 0019 §5; parity NEW-04): the column set, the Budapest midnight check,
//! the PDF's folder and the cover's, the default of `published`, and the
//! references to accounts. Every title and path is invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the indexes are in the schema snapshot.

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};

use crate::support::with_app;

/// A PDF path that the folder CHECK takes.
const PDF: &str = "'uploads/diaktoll/szam.pdf'";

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

/// An insert of an issue with `date`, `pdf` and `cover_image` as SQL
/// literals.
fn insert(date: &str, pdf: &str, cover_image: &str) -> String {
    format!(
        "INSERT INTO diaktoll_issues (title, date, pdf, cover_image) \
         VALUES ('Próba', {date}, {pdf}, {cover_image})"
    )
}

#[tokio::test]
async fn the_table_has_exactly_the_planned_columns() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = 'diaktoll_issues' \
                 ORDER BY 1",
            )
            .await,
            [
                "cover_image text YES",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "date timestamp with time zone NO",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "pdf text NO",
                "published boolean NO",
                "title text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_new_issue_is_hidden_without_a_cover_until_it_says_otherwise() {
    // ADR 0019 §5: `published` is a flag, false unless a save sets it; the
    // cover is optional.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(db, &insert("'2021-11-14 23:00:00+00'", PDF, "NULL")).await;
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', title, \
                 ((date AT TIME ZONE 'Europe/Budapest')::date)::text, pdf, \
                 coalesce(cover_image, '-'), published, created_at = updated_at) \
                 FROM diaktoll_issues"
            )
            .await,
            ["Próba|2021-11-15|uploads/diaktoll/szam.pdf|-|f|t"]
        );
        assert_refused(
            db,
            &format!(
                "INSERT INTO diaktoll_issues (title, date, pdf, published) \
                 VALUES ('Próba', '2021-11-14 23:00:00+00', {PDF}, NULL)"
            ),
            "published",
        )
        .await;
        // Every issue has a title and a PDF.
        assert_refused(
            db,
            &format!(
                "INSERT INTO diaktoll_issues (title, date, pdf) \
                 VALUES (NULL, '2021-11-14 23:00:00+00', {PDF})"
            ),
            "title",
        )
        .await;
        assert_refused(
            db,
            &insert("'2021-11-14 23:00:00+00'", "NULL", "NULL"),
            "pdf",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_date_is_a_budapest_midnight() {
    // ADR 0010 point 2; the same instants as `posts.date`'s test.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for midnight in [
            // Winter (+01:00) and summer (+02:00).
            "'2026-01-14 23:00:00+00'",
            "'2026-07-14 22:00:00+00'",
            // The two days of 2026 on which the clocks change, later in the
            // night.
            "'2026-03-28 23:00:00+00'",
            "'2026-10-24 22:00:00+00'",
            // Another offset: the midnight that starts 2026-01-16.
            "'2026-01-16 12:45:00+13:45'",
        ] {
            run(db, &insert(midnight, PDF, "NULL")).await;
        }
        for other in [
            // UTC midnights.
            "'2026-02-15 00:00:00+00'",
            "'2026-08-15 00:00:00+00'",
            // The winter offset in summer, and the summer offset in winter.
            "'2026-08-14 23:00:00+00'",
            "'2026-02-14 22:00:00+00'",
            "'2026-02-14 23:00:00.000001+00'",
            "'2026-02-14 22:59:59.999999+00'",
            "'2026-02-15 11:00:00+00'",
        ] {
            assert_refused(
                db,
                &insert(other, PDF, "NULL"),
                "diaktoll_issues_date_budapest_midnight",
            )
            .await;
        }
        // Every issue has a date.
        assert_refused(db, &insert("NULL", PDF, "NULL"), "date").await;
    })
    .await;
}

#[tokio::test]
async fn the_pdf_is_below_the_diaktoll_folder_and_the_cover_below_uploads() {
    // ADR 0019 §5: the PDFs live under `/storage/uploads/diaktoll/`; the
    // cover is any image of the media library. The domain checks the rest of
    // a path (`domain::library_refs`).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let day = "'2026-01-14 23:00:00+00'";
        for (pdf, cover) in [
            ("'uploads/diaktoll/a.pdf'", "NULL"),
            ("'uploads/diaktoll/2021/ősz.PDF'", "'uploads/kep.jpg'"),
            (PDF, "'uploads/Pictures/diaktoll/borito.png'"),
        ] {
            run(db, &insert(day, pdf, cover)).await;
        }
        for pdf in [
            "'uploads/diaktoll'",
            "'uploads/diaktolls/a.pdf'",
            "'uploads/a.pdf'",
            "'/storage/uploads/diaktoll/a.pdf'",
            "'diaktoll/a.pdf'",
            "' uploads/diaktoll/a.pdf'",
            "''",
        ] {
            assert_refused(
                db,
                &insert(day, pdf, "NULL"),
                "diaktoll_issues_pdf_in_folder",
            )
            .await;
        }
        for cover in [
            "'authors_images/a.jpg'",
            "'posts_images/a.jpg'",
            "'/storage/uploads/a.jpg'",
            "'uploads'",
            "''",
        ] {
            assert_refused(
                db,
                &insert(day, PDF, cover),
                "diaktoll_issues_cover_image_in_uploads",
            )
            .await;
        }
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
             VALUES (gen_random_uuid(), 'Próba', 'diaktoll@example.test')",
        )
        .await;
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("diaktoll_issues_{column}_fkey");
            run(
                db,
                &format!(
                    "DELETE FROM diaktoll_issues; \
                     INSERT INTO diaktoll_issues (title, date, pdf, {column}) \
                     SELECT 'Próba', '2026-01-14 23:00:00+00', {PDF}, id FROM users"
                ),
            )
            .await;
            assert_refused(db, "DELETE FROM users", &constraint).await;
            assert_refused(
                db,
                &format!(
                    "INSERT INTO diaktoll_issues (title, date, pdf, {column}) \
                     VALUES ('Más', '2026-01-14 23:00:00+00', {PDF}, -1)"
                ),
                &constraint,
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_date_and_every_reference_have_an_index() {
    // The public list and the admin's default order go by date (public-api.md
    // §7.17); PostgreSQL does not index foreign keys by itself, and a purge of
    // an account looks the referencing rows up.
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT indexname FROM pg_indexes WHERE tablename = 'diaktoll_issues' \
                 ORDER BY 1",
            )
            .await,
            [
                "diaktoll_issues_created_by_idx",
                "diaktoll_issues_date_idx",
                "diaktoll_issues_deleted_by_idx",
                "diaktoll_issues_pkey",
                "diaktoll_issues_updated_by_idx",
            ]
        );
    })
    .await;
}
