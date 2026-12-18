//! The `menu_items` migration (ADR 0009, ADR 0011, ADR 0018 §3.1; parity
//! MENU-01, MENU-02): the column set, the kind and the two shape CHECKs that
//! tie a kind to its target, the unique sibling positions among live items
//! with the top level as one group, and the references to pages, to parent
//! items and to accounts. Every name is invented.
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

/// Moves the identity of `menu_items.id` past the explicit ids that a test
/// wrote, as the importer does after the legacy ids (ADR 0009), so that a
/// row written without an id is refused by the rule under test, not by the
/// primary key.
///
/// - `db`: the test's database.
/// - `next`: the id that the next row without one gets.
async fn restart_ids(db: &DatabaseConnection, next: i64) {
    run(
        db,
        &format!("ALTER TABLE menu_items ALTER COLUMN id RESTART WITH {next}"),
    )
    .await;
}

/// Writes the page with id 1, which the page links of the tests name.
async fn page(db: &DatabaseConnection) {
    run(
        db,
        "INSERT INTO pages (id, title, slug) VALUES (1, 'Rólunk', 'rolunk')",
    )
    .await;
}

#[tokio::test]
async fn the_table_has_exactly_the_planned_columns() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = 'menu_items' ORDER BY 1",
            )
            .await,
            [
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "kind text NO",
                "link text YES",
                "name text NO",
                "page_id bigint YES",
                "parent_id bigint YES",
                "position integer NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn each_kind_is_stored_with_its_target_and_a_legacy_id_is_kept() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        page(db).await;
        run(
            db,
            "INSERT INTO menu_items (id, name, kind, page_id, link, position) VALUES \
             (7, 'Rólunk', 'page_link', 1, NULL, 0), \
             (15, 'Hírek', 'internal_link', NULL, '/hirek', 1), \
             (31, 'Partner', 'external_link', NULL, 'https://example.org/', 2)",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, kind, page_id, link, position) \
                 FROM menu_items ORDER BY id"
            )
            .await,
            [
                "7|page_link|1|0",
                "15|internal_link|/hirek|1",
                "31|external_link|https://example.org/|2",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_kind_is_one_of_the_three() {
    with_app(|_router, ctx| async move {
        for kind in ["", "link", "Page_link", "page-link", "page_link "] {
            assert_refused(
                &ctx.db,
                &format!(
                    "INSERT INTO menu_items (name, kind, link, position) \
                     VALUES ('Próba', '{kind}', '/x', 0)"
                ),
                "menu_items_kind_known",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_page_link_has_a_page_and_the_other_kinds_a_link() {
    // ADR 0018 §3.1's two shape CHECKs: neither both targets nor none.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        page(db).await;
        for (kind, page_id, link, constraint) in [
            // A page link without its page, or with a link besides it.
            ("page_link", "NULL", "NULL", "menu_items_page_link_has_page"),
            ("page_link", "1", "'/x'", "menu_items_other_kinds_have_link"),
            // A link without its link, or with a page besides it: backend1's
            // stray `page_id = 1` on its internal links (ADR 0018, "Menu").
            (
                "internal_link",
                "NULL",
                "NULL",
                "menu_items_other_kinds_have_link",
            ),
            (
                "internal_link",
                "1",
                "'/x'",
                "menu_items_page_link_has_page",
            ),
            (
                "external_link",
                "NULL",
                "NULL",
                "menu_items_other_kinds_have_link",
            ),
            (
                "external_link",
                "1",
                "'https://example.org'",
                "menu_items_page_link_has_page",
            ),
        ] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO menu_items (name, kind, page_id, link, position) \
                     VALUES ('Próba', '{kind}', {page_id}, {link}, 0)"
                ),
                constraint,
            )
            .await;
        }
        // A kind changed without its target is refused the same way.
        run(
            db,
            "INSERT INTO menu_items (id, name, kind, page_id, position) \
             VALUES (1, 'Rólunk', 'page_link', 1, 0)",
        )
        .await;
        assert_refused(
            db,
            "UPDATE menu_items SET kind = 'internal_link' WHERE id = 1",
            "menu_items_",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn live_siblings_never_share_a_position_and_the_top_level_is_one_group() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO menu_items (id, name, kind, link, parent_id, position) VALUES \
             (1, 'Rólunk', 'internal_link', '/rolunk', NULL, 0), \
             (2, 'További információk', 'internal_link', '/tovabb', NULL, 1), \
             (3, 'Iskolatörténet', 'internal_link', '/tortenet', 1, 0), \
             (4, 'Beiskolázás', 'internal_link', '/beiskolazas', 2, 0)",
        )
        .await;
        restart_ids(db, 10).await;
        // NULLS NOT DISTINCT: a second top-level item at a taken position is
        // refused, as a second child of one parent is.
        for (parent_id, position) in [("NULL", 0), ("NULL", 1), ("1", 0), ("2", 0)] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO menu_items (name, kind, link, parent_id, position) \
                     VALUES ('Más', 'internal_link', '/mas', {parent_id}, {position})"
                ),
                "menu_items_live_sibling_position",
            )
            .await;
        }
        // The same position under another parent, and a trashed item at a
        // live one's position, are allowed; restoring the trashed one is not.
        run(
            db,
            "INSERT INTO menu_items (id, name, kind, link, parent_id, position, deleted_at) \
             VALUES (5, 'Régi', 'internal_link', '/regi', NULL, 0, '2026-12-07 08:00+00')",
        )
        .await;
        assert_refused(
            db,
            "UPDATE menu_items SET deleted_at = NULL WHERE id = 5",
            "menu_items_live_sibling_position",
        )
        .await;
        // The index is not deferrable, so one UPDATE that swaps two positions
        // fails; the moves renumber in two steps through negative positions
        // (ADR 0018 §3.3), which no CHECK forbids.
        assert_refused(
            db,
            "UPDATE menu_items SET position = 1 - position WHERE parent_id IS NULL \
             AND deleted_at IS NULL",
            "menu_items_live_sibling_position",
        )
        .await;
        run(
            db,
            "UPDATE menu_items SET position = -(position + 1) WHERE parent_id IS NULL \
             AND deleted_at IS NULL; \
             UPDATE menu_items SET position = CASE id WHEN 1 THEN 1 ELSE 0 END \
             WHERE parent_id IS NULL AND deleted_at IS NULL",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, position) FROM menu_items \
                 WHERE parent_id IS NULL AND deleted_at IS NULL ORDER BY position"
            )
            .await,
            ["2|0", "1|1"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_linked_page_and_a_parent_with_items_cannot_be_deleted() {
    // ADR 0011 §6: a purge waits until nothing references the row.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        page(db).await;
        run(
            db,
            "INSERT INTO menu_items (id, name, kind, page_id, link, parent_id, position) VALUES \
             (1, 'Rólunk', 'page_link', 1, NULL, NULL, 0), \
             (2, 'Hírek', 'internal_link', NULL, '/hirek', 1, 0)",
        )
        .await;
        restart_ids(db, 10).await;
        assert_refused(
            db,
            "DELETE FROM pages WHERE id = 1",
            "menu_items_page_id_fkey",
        )
        .await;
        assert_refused(
            db,
            "DELETE FROM menu_items WHERE id = 1",
            "menu_items_parent_id_fkey",
        )
        .await;
        // Ids that name no row are refused too.
        assert_refused(
            db,
            "INSERT INTO menu_items (name, kind, page_id, position) \
             VALUES ('Más', 'page_link', 99, 1)",
            "menu_items_page_id_fkey",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO menu_items (name, kind, link, parent_id, position) \
             VALUES ('Más', 'internal_link', '/mas', 99, 0)",
            "menu_items_parent_id_fkey",
        )
        .await;
        // The child first, then its parent and the page.
        run(
            db,
            "DELETE FROM menu_items WHERE id = 2; DELETE FROM menu_items WHERE id = 1; \
             DELETE FROM pages WHERE id = 1",
        )
        .await;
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
             VALUES (gen_random_uuid(), 'Próba', 'menu@example.test')",
        )
        .await;
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("menu_items_{column}_fkey");
            run(
                db,
                &format!(
                    "DELETE FROM menu_items; \
                     INSERT INTO menu_items (name, kind, link, position, {column}) \
                     SELECT 'Próba', 'internal_link', '/x', 0, id FROM users"
                ),
            )
            .await;
            assert_refused(db, "DELETE FROM users", &constraint).await;
            assert_refused(
                db,
                &format!(
                    "INSERT INTO menu_items (name, kind, link, position, {column}) \
                     VALUES ('Más', 'internal_link', '/x', 1, -1)"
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
    // PostgreSQL does not index foreign keys by itself; a purge of a page, an
    // item or an account looks the referencing rows up.
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT indexname FROM pg_indexes WHERE tablename = 'menu_items' ORDER BY 1",
            )
            .await,
            [
                "menu_items_created_by_idx",
                "menu_items_deleted_by_idx",
                "menu_items_live_sibling_position",
                "menu_items_page_id_idx",
                "menu_items_parent_id_idx",
                "menu_items_pkey",
                "menu_items_updated_by_idx",
            ]
        );
    })
    .await;
}
