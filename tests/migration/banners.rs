//! The `banners` migration (ADR 0009, ADR 0011, ADR 0019 §5, ADR 0082;
//! parity NEW-02): the column set and its defaults, the image's CHECK, the
//! height's range, the positions that are unique among the live banners
//! only, and the references to accounts. Every value is invented.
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
                 FROM information_schema.columns WHERE table_name = 'banners' ORDER BY 1",
            )
            .await,
            [
                "alt text NO",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "height integer YES",
                "id bigint NO",
                "image text NO",
                "link text NO",
                "position integer NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
                "visible boolean NO",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_banner_is_shown_by_default_and_takes_the_natural_height() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO banners (image, alt, link, position) \
             VALUES ('uploads/partnerek/logo.png', 'Partner', '/pages/partner', 0)",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT visible::text || ' ' || coalesce(height::text, 'null') FROM banners",
            )
            .await,
            ["true null"]
        );
    })
    .await;
}

#[tokio::test]
async fn the_image_is_a_path_of_the_media_library() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for image in ["posts_images/a.png", "/uploads/a.png", "a.png", ""] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO banners (image, alt, link, position) \
                     VALUES ('{image}', 'Partner', '/', 0)"
                ),
                "banners_image_in_uploads",
            )
            .await;
        }
        run(
            db,
            "INSERT INTO banners (image, alt, link, position) \
             VALUES ('uploads/régi képek/Logó.PNG', 'Partner', '/', 0)",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_height_is_null_or_one_to_a_thousand_pixels() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (position, height) in [(0, "NULL"), (1, "1"), (2, "1000")] {
            run(
                db,
                &format!(
                    "INSERT INTO banners (image, alt, link, position, height) \
                     VALUES ('uploads/a.png', 'Partner', '/', {position}, {height})"
                ),
            )
            .await;
        }
        for height in ["0", "-1", "1001"] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO banners (image, alt, link, position, height) \
                     VALUES ('uploads/a.png', 'Partner', '/', 9, {height})"
                ),
                "banners_height_in_range",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn positions_are_unique_among_the_live_banners_only() {
    // A trashed banner keeps its place without blocking it (ADR 0082), and a
    // reorder passes through negative positions (`domain::tree`).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO banners (image, alt, link, position, deleted_at) VALUES \
             ('uploads/a.png', 'Régi', '/', 0, now()), \
             ('uploads/b.png', 'Régebbi', '/', 0, now()), \
             ('uploads/c.png', 'Élő', '/', 0, NULL), \
             ('uploads/d.png', 'Átmeneti', '/', -2, NULL)",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO banners (image, alt, link, position) \
             VALUES ('uploads/e.png', 'Másik', '/', 0)",
            "banners_live_position",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_audit_columns_reference_accounts_that_cannot_be_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for column in ["created_by", "updated_by", "deleted_by"] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO banners (image, alt, link, position, {column}) \
                     VALUES ('uploads/a.png', 'Partner', '/', 0, 999999)"
                ),
                &format!("banners_{column}_fkey"),
            )
            .await;
        }
        assert_eq!(
            texts(
                db,
                "SELECT conname || ' ' || confdeltype::text FROM pg_constraint \
                 WHERE conrelid = 'banners'::regclass AND contype = 'f' ORDER BY 1",
            )
            .await,
            [
                "banners_created_by_fkey r",
                "banners_deleted_by_fkey r",
                "banners_updated_by_fkey r",
            ]
        );
    })
    .await;
}
