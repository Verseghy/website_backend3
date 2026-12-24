//! The `menu_items` model (parity MENU-01, MENU-02; ADR 0011 §3, ADR 0018
//! §3): the live finders leave trashed items out, a row carries its page's
//! title and whether the public menu hides it for its page, and its parent's
//! name, the admin list orders, searches and filters the live items, the
//! tree reads them all in the menu's order, the public menu's read gives each
//! live item the slug of its page while that page is visible, `stored_names`
//! reads the names of
//! live and trashed items (ADR 0098), and `App::truncate` empties the
//! table. Rows are written in SQL with explicit ids, as the importer will
//! write them. Every name is invented.

use std::collections::{BTreeMap, BTreeSet};

use backend3::{
    app::App,
    domain::{list_query::parse, menu::LIST, public_menu::StoredItem, public_pages::PageState},
    models::menu_items::{Entity, MenuItemRow, Model},
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait};

use crate::support::with_app;

/// Writes three pages, a published one (1), a hidden one (2) and a trashed
/// one (3), and seven menu items: two menücsoportok (1 and 2), their items
/// (3 to 6, the page links among them), and 7 in the trash.
pub async fn insert_menu(db: &DatabaseConnection) {
    db.execute_unprepared(
        "INSERT INTO pages (id, title, slug, published, deleted_at) VALUES \
         (1, 'Az iskola története', 'tortenet', true, NULL), \
         (2, 'Felvételi tájékoztató', 'felveteli', false, NULL), \
         (3, 'Régi oldal', 'regi', true, '2026-12-07 08:00+00'); \
         INSERT INTO menu_items \
         (id, name, kind, page_id, link, parent_id, position, updated_at, deleted_at) VALUES \
         (1, 'Rólunk', 'internal_link', NULL, '/rolunk', NULL, 0, '2026-12-01 08:00+00', NULL), \
         (2, 'További információk', 'external_link', NULL, 'https://example.org/', NULL, 1, \
          '2026-12-02 08:00+00', NULL), \
         (3, 'Iskolatörténet', 'page_link', 1, NULL, 1, 1, '2026-12-03 08:00+00', NULL), \
         (4, 'Csengetési rend', 'internal_link', NULL, '/csengetes', 1, 0, \
          '2026-12-04 08:00+00', NULL), \
         (5, 'Beiskolázás', 'page_link', 2, NULL, 2, 0, '2026-12-05 08:00+00', NULL), \
         (6, 'Archívum', 'page_link', 3, NULL, 2, 1, '2026-12-06 08:00+00', NULL), \
         (7, 'Régi menüpont', 'internal_link', NULL, '/regi', 2, 2, '2026-12-06 09:00+00', \
          '2026-12-07 08:00+00')",
    )
    .await
    .expect("the menu");
}

/// The ids and the total of the admin list's page that the query `raw` asks
/// for.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query = parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

/// The row of live item `id`.
async fn row(db: &DatabaseConnection, id: i64) -> MenuItemRow {
    Model::find_live_row_by_id(db, id)
        .await
        .unwrap_or_else(|error| panic!("{id}: {error}"))
}

#[tokio::test]
async fn the_live_finders_leave_trashed_items_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_menu(db).await;
        let live = Model::find_live().all(db).await.expect("live items");
        assert_eq!(live.len(), 6);
        assert!(live.iter().all(|item| item.id != 7));
        assert_eq!(
            Model::find_live_by_id(db, 4).await.expect("live").name,
            "Csengetési rend"
        );
        for missing in [7, 8, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_row_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
            assert!(
                matches!(
                    Model::find_live_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_row_carries_its_page_and_its_parent() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_menu(db).await;
        let published = row(db, 3).await;
        assert_eq!(
            (
                published.kind.as_str(),
                published.page_id,
                published.page_title.as_deref(),
                published.page_hidden,
                published.link.as_deref(),
                published.parent_id,
                published.parent_name.as_deref(),
                published.position,
            ),
            (
                "page_link",
                Some(1),
                Some("Az iskola története"),
                false,
                None,
                Some(1),
                Some("Rólunk"),
                1
            )
        );
        // A hidden page and a trashed one: the public menu leaves the item
        // out (ADR 0018 §3.5), so the row says so.
        let hidden = row(db, 5).await;
        assert_eq!(
            (hidden.page_title.as_deref(), hidden.page_hidden),
            (Some("Felvételi tájékoztató"), true)
        );
        let trashed = row(db, 6).await;
        assert_eq!(
            (trashed.page_title.as_deref(), trashed.page_hidden),
            (Some("Régi oldal"), true)
        );
        // A top-level link has neither a page nor a parent.
        let link = row(db, 2).await;
        assert_eq!(
            (
                link.kind.as_str(),
                link.page_id,
                link.page_title,
                link.page_hidden,
                link.link.as_deref(),
                link.parent_id,
                link.parent_name,
                link.position,
            ),
            (
                "external_link",
                None,
                None,
                false,
                Some("https://example.org/"),
                None,
                None,
                1
            )
        );
    })
    .await;
}

#[tokio::test]
async fn the_admin_list_orders_searches_and_filters_the_live_items() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_menu(db).await;
        for (raw, ids) in [
            // The newest first, as backend1 listed them.
            ("", &[6, 5, 4, 3, 2, 1][..]),
            // „Csengetési” after „Beiskolázás”, and „Rólunk” before
            // „További” (ADR 0020 §4).
            ("sort=name", &[6, 5, 4, 3, 1, 2]),
            ("sort=name&order=DESC", &[2, 1, 3, 4, 5, 6]),
            // Ties by id descending whatever the direction (SHR-03).
            ("sort=kind", &[2, 4, 1, 6, 5, 3]),
            ("sort=position", &[5, 4, 1, 6, 3, 2]),
            // The top level, without a parent, comes last when ascending.
            ("sort=parent_name", &[4, 3, 6, 5, 2, 1]),
            ("sort=updated_at&order=DESC", &[6, 5, 4, 3, 2, 1]),
            ("sort=id", &[1, 2, 3, 4, 5, 6]),
            // By name, link, page title and menücsoport, without regard to
            // case and accents (ADR 0020 §3).
            ("q=ISKOLA", &[5, 3]),
            ("q=csengetes", &[4]),
            ("q=example.org", &[2]),
            ("q=felveteli", &[5]),
            ("q=tovabbi", &[6, 5, 2]),
            // One menücsoport in the public menu's order, and the top level.
            ("parent_id=1&sort=position&order=ASC", &[4, 3]),
            ("parent_id=2&sort=position&order=ASC", &[5, 6]),
            ("top_level=true", &[2, 1]),
            ("top_level=true&q=rolunk", &[1]),
            ("id=1&id=7", &[1]),
        ] {
            assert_eq!(
                page(db, raw).await,
                (ids.to_vec(), ids.len() as u64),
                "{raw}"
            );
        }
        assert_eq!(page(db, "page=2&perPage=10").await, (vec![], 6));
    })
    .await;
}

#[tokio::test]
async fn the_tree_reads_every_live_item_the_top_level_first_then_each_parents_in_order() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(
            Model::live_tree(db).await.expect("tree"),
            Vec::<MenuItemRow>::new()
        );
        insert_menu(db).await;
        // A live item under the trashed 7, which the rules never leave (a
        // menücsoport with live items is not trashed, ADR 0018 §3.3), but
        // the tree still answers: the admin shows it on the top level.
        db.execute_unprepared(
            "INSERT INTO menu_items (id, name, kind, link, parent_id, position) VALUES \
             (8, 'Árva menüpont', 'internal_link', '/arva', 7, 0)",
        )
        .await
        .expect("the orphan");
        let tree = Model::live_tree(db).await.expect("tree");
        // The top level (no parent) first, then by parent id, each list in
        // `position` order: 4 before 3 and 5 before 6 by position, not id.
        assert_eq!(
            tree.iter()
                .map(|row| (row.id, row.parent_id, row.position))
                .collect::<Vec<_>>(),
            [
                (1, None, 0),
                (2, None, 1),
                (4, Some(1), 0),
                (3, Some(1), 1),
                (5, Some(2), 0),
                (6, Some(2), 1),
                (8, Some(7), 0),
            ]
        );
        // Each row as the list reads it: its page and its parent.
        let admissions = &tree[4];
        assert_eq!(
            (
                admissions.page_title.as_deref(),
                admissions.page_hidden,
                admissions.parent_name.as_deref()
            ),
            (
                Some("Felvételi tájékoztató"),
                true,
                Some("További információk")
            )
        );
        assert_eq!(tree[6].parent_name.as_deref(), Some("Régi menüpont"));
    })
    .await;
}

/// The live item `id` as the public menu's read answers it.
async fn public_item(db: &DatabaseConnection, id: i64) -> StoredItem {
    let mut items = Model::live_public_menu(db).await.expect("the live items");
    items.retain(|item| item.id == id);
    items.pop().unwrap_or_else(|| panic!("{id} is not read"))
}

#[tokio::test]
async fn the_public_menu_reads_every_live_item_once_with_its_own_columns() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(Model::live_public_menu(db).await.expect("none"), []);
        insert_menu(db).await;
        let items = Model::live_public_menu(db).await.expect("the live items");
        let mut ids: Vec<i64> = items.iter().map(|item| item.id).collect();
        ids.sort_unstable();
        // Not 7, which is in the trash.
        assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
        assert_eq!(
            public_item(db, 3).await,
            StoredItem {
                id: 3,
                name: "Iskolatörténet".to_owned(),
                kind: "page_link".to_owned(),
                link: None,
                parent_id: Some(1),
                position: 1,
                page_slug: Some("tortenet".to_owned()),
            }
        );
        assert_eq!(
            public_item(db, 2).await,
            StoredItem {
                id: 2,
                name: "További információk".to_owned(),
                kind: "external_link".to_owned(),
                link: Some("https://example.org/".to_owned()),
                parent_id: None,
                position: 1,
                page_slug: None,
            }
        );
    })
    .await;
}

#[tokio::test]
async fn the_public_menu_has_the_slug_of_a_page_exactly_while_the_page_is_visible() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_menu(db).await;
        // Every state there is, against the one rule of public-api.md §3.
        for (published, in_trash) in [(true, false), (true, true), (false, false), (false, true)] {
            let deleted_at = if in_trash {
                "CURRENT_TIMESTAMP"
            } else {
                "NULL"
            };
            db.execute_unprepared(&format!(
                "UPDATE pages SET published = {published}, deleted_at = {deleted_at} WHERE id = 1"
            ))
            .await
            .expect("the page's state");
            let state = PageState {
                published,
                in_trash,
            };
            assert_eq!(
                public_item(db, 3).await.page_slug.is_some(),
                state.is_visible(),
                "{state:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_stored_names_are_the_rows_live_or_in_the_trash_and_no_other_id_has_one() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_menu(db).await;
        // No ids, no names.
        assert_eq!(
            Model::stored_names(db, &BTreeSet::new())
                .await
                .expect("names"),
            BTreeMap::new()
        );
        // A live item (1) by its name, one in the trash (7) by the name its
        // row keeps, which the history shows for a move's parent (ADR 0098);
        // an id without a row (99, as after a purge) is not in the answer.
        assert_eq!(
            Model::stored_names(db, &BTreeSet::from([1, 7, 99]))
                .await
                .expect("names"),
            BTreeMap::from([(1, "Rólunk".to_owned()), (7, "Régi menüpont".to_owned())])
        );
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_menu_items_with_their_parents() {
    with_app(|_router, ctx| async move {
        insert_menu(&ctx.db).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(&ctx.db).await.expect("count"), 0);
    })
    .await;
}
