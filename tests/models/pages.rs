//! The `pages` model (parity PAGE-01; ADR 0011 §3, ADR 0018 §2): the live
//! finders keep hidden pages and leave trashed ones out, the admin list
//! orders, searches and filters them, a new page's slug skips those of live
//! and trashed pages, the seed's pages are created once each, with the empty
//! body tagged for each as a create stores it, and
//! `App::truncate` empties the table. Rows are written in SQL with explicit
//! ids, as the importer will write them. Every title is invented.

use backend3::{
    app::App,
    controllers::admin::content_sanitising,
    domain::{
        list_query::parse,
        pages::LIST,
        rich_text::{
            POLICY_VERSION,
            integrity::{Verdict, verify},
        },
        seed::SeedPage,
    },
    models::pages::{Entity, Model},
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryOrder};

use crate::support::with_app;

/// Writes six pages: 2 and 5 are hidden, and 6 is in the trash.
async fn insert_pages(db: &DatabaseConnection) {
    db.execute_unprepared(
        "INSERT INTO pages (id, title, slug, internal_note, published, updated_at, deleted_at) \
         VALUES \
         (1, 'Csengetés', 'csengetes', NULL, true, '2026-12-03 08:00+00', NULL), \
         (2, 'Cukrászat', 'zarva', 'őszi archívum', false, '2026-12-01 08:00+00', NULL), \
         (3, 'Őszi szünet', 'szunet-2', NULL, true, '2026-12-05 08:00+00', NULL), \
         (4, 'Menza', 'menza', 'feltöltendő', true, '2026-12-01 08:00+00', NULL), \
         (5, 'Menza', 'menza-1', NULL, false, '2026-12-04 08:00+00', NULL), \
         (6, 'Őszi menza', 'menza-2', NULL, true, '2026-12-06 08:00+00', '2026-12-07 08:00+00')",
    )
    .await
    .expect("the pages");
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

#[tokio::test]
async fn the_live_finders_keep_hidden_pages_and_leave_trashed_ones_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        let live = Model::find_live().all(db).await.expect("live pages");
        assert_eq!(live.len(), 5);
        assert!(live.iter().all(|page| page.id != 6));
        let hidden = Model::find_live_row_by_id(db, 5).await.expect("live");
        assert_eq!(
            (
                hidden.title.as_str(),
                hidden.slug.as_str(),
                hidden.published
            ),
            ("Menza", "menza-1", false)
        );
        for missing in [6, 7, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_row_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_admin_list_orders_searches_and_filters_the_live_pages() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        for (raw, ids) in [
            // The newest first, as backend1 listed them.
            ("", &[5, 4, 3, 2, 1][..]),
            // „Cukrászat” before „Csengetés”, and ties by id descending
            // whatever the direction (SHR-03).
            ("sort=title", &[2, 1, 5, 4, 3]),
            ("sort=title&order=DESC", &[3, 5, 4, 1, 2]),
            ("sort=slug", &[1, 4, 5, 3, 2]),
            ("sort=published", &[5, 2, 4, 3, 1]),
            ("sort=updated_at&order=DESC", &[3, 5, 1, 4, 2]),
            ("sort=id", &[1, 2, 3, 4, 5]),
            // By title and internal note, by note, and by slug (ADR 0020 §3).
            ("q=OSZI", &[3, 2]),
            ("q=feltoltendo", &[4]),
            ("q=szunet-", &[3]),
            ("published=true", &[4, 3, 1]),
            ("published=false", &[5, 2]),
            ("published=false&q=menza", &[5]),
            ("id=1&id=6", &[1]),
        ] {
            assert_eq!(
                page(db, raw).await,
                (ids.to_vec(), ids.len() as u64),
                "{raw}"
            );
        }
        assert_eq!(page(db, "page=2&perPage=10").await, (vec![], 5));
    })
    .await;
}

#[tokio::test]
async fn an_id_filter_reads_up_to_100_pages_at_once() {
    // ra-core's getMany asks for `perPage=100`; the default page is 25.
    with_app(|_router, ctx| async move {
        ctx.db
            .execute_unprepared(
                "INSERT INTO pages (id, title, slug) \
                 SELECT id, 'Próba ' || id, 'proba-' || id FROM generate_series(1, 40) AS id",
            )
            .await
            .expect("40 pages");
        let ids: Vec<String> = (1..=30).map(|id| format!("id={id}")).collect();
        let (rows, total) = page(&ctx.db, &format!("perPage=100&{}", ids.join("&"))).await;
        assert_eq!((rows, total), ((1..=30).rev().collect(), 30));
    })
    .await;
}

#[tokio::test]
async fn a_new_slug_skips_those_of_live_and_trashed_pages() {
    // ADR 0018 §2.1, §2.3: 4 has `menza`, 5 `menza-1` and the trashed 6
    // `menza-2`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        for (title, slug) in [
            ("Menza", "menza-3"),
            ("Menza 2", "menza-2-1"),
            ("Őszi menza", "oszi-menza"),
            ("??", "oldal"),
        ] {
            assert_eq!(
                Model::generate_slug(db, title).await.expect(title),
                slug,
                "{title}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_seed_pages_are_created_once_with_the_slugs_their_titles_give() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        // Past the explicit ids, as the importer leaves the sequence.
        db.execute_unprepared("ALTER TABLE pages ALTER COLUMN id RESTART WITH 100")
            .await
            .expect("the sequence");
        let sanitising = content_sanitising(&ctx).expect("App::after_context stores it");
        let seeded = |title, internal_note| SeedPage {
            title,
            internal_note,
            published: true,
        };
        // A live page has the first title; only a trashed one has the second.
        let pages = [
            seeded("Menza", None),
            seeded("Őszi menza", Some("Jegyzet")),
            seeded("Menza!", None),
        ];
        for created in [2, 0] {
            assert_eq!(
                Model::seed_pages(db, &sanitising, &pages)
                    .await
                    .expect("seed"),
                created
            );
        }
        let rows = Model::find_live()
            .order_by_asc(backend3::models::pages::Column::Id)
            .all(db)
            .await
            .expect("live pages");
        assert_eq!(
            rows[5..]
                .iter()
                .map(|page| (
                    page.title.as_str(),
                    page.slug.as_str(),
                    page.internal_note.as_deref(),
                    page.published
                ))
                .collect::<Vec<_>>(),
            [
                ("Őszi menza", "oszi-menza", Some("Jegyzet"), true),
                ("Menza!", "menza-3", None, true),
            ]
        );
        // Each seed page has the empty body as a create stores it, tagged for
        // its own id, so that a read of it is verbatim (editor.md §8.2). The
        // ids come from the identity, past the explicit ones.
        for page in &rows[5..] {
            assert!(page.id >= 100, "{}", page.id);
            assert_eq!(
                (page.content.as_str(), page.content_policy.as_deref()),
                ("", Some(POLICY_VERSION)),
                "{}",
                page.title
            );
            assert_eq!(
                verify(&page.stored_body(), sanitising.integrity()),
                Verdict::Current,
                "{}",
                page.title
            );
        }
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_pages() {
    with_app(|_router, ctx| async move {
        insert_pages(&ctx.db).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(&ctx.db).await.expect("count"), 0);
    })
    .await;
}
