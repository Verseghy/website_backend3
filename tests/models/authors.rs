//! The `authors` model (parity AUT-01; ADR 0011 §3, ADR 0020 §3 and §4): the
//! live finders leave trashed authors out; a page of the list comes in the
//! Hungarian alphabet with the id tie-break, filtered and searched as the
//! checked query asks; `App::truncate` empties the table; and the seed's
//! authors are created once each. Rows are written in SQL with explicit ids,
//! as the importer will write them. Every name is invented.
//!
//! The window and the snapshot of a page are `models::list_page`'s, which
//! `labels.rs` covers.

use backend3::{
    app::App,
    domain::{authors::LIST, list_query, seed::SeedAuthor},
    models::authors::{Entity, Model},
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait};

use crate::support::with_app;

/// Inserts a live author; `description` `None` is NULL.
async fn author(db: &DatabaseConnection, id: i64, name: &str, description: Option<&str>) {
    let description = description.map_or("NULL".to_owned(), |text| format!("'{text}'"));
    db.execute_unprepared(&format!(
        "INSERT INTO authors (id, name, description) VALUES ({id}, '{name}', {description})"
    ))
    .await
    .unwrap_or_else(|error| panic!("{name}: {error}"));
}

/// Moves the author `id` to the trash. Only whether `deleted_at` is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE authors SET deleted_at = TIMESTAMPTZ '2026-12-07 08:00:00+00' WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The ids of a page of the live authors for the query `raw`, and the total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

#[tokio::test]
async fn the_live_finders_leave_trashed_authors_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db, 1, "Alma szakkör", Some("Diákok")).await;
        author(db, 2, "Barack szakkör", None).await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live authors");
        assert_eq!(live.iter().map(|author| author.id).collect::<Vec<_>>(), [1]);
        let found = Model::find_live_by_id(db, 1).await.expect("live");
        assert_eq!(
            (found.name.as_str(), found.description.as_deref()),
            ("Alma szakkör", Some("Diákok"))
        );
        for missing in [2, 3, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
        assert_eq!(page(db, "").await, (vec![1], 1));
        assert_eq!(page(db, "q=barack").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn the_batch_finder_reads_the_live_authors_among_the_ids_by_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db, 1, "Alma szakkör", Some("Diákok")).await;
        author(db, 2, "Barack szakkör", None).await;
        author(db, 3, "Cseresznye szakkör", None).await;
        trash(db, 2).await;

        // A repeated id counts once; a trashed or missing one has no entry.
        let found = Model::find_live_by_ids(db, &[3, 2, 1, 3, 99])
            .await
            .expect("live authors");
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), [1, 3]);
        assert_eq!(found[&1].name, "Alma szakkör");
        assert_eq!(found[&1].description.as_deref(), Some("Diákok"));
        assert_eq!(found[&3].name, "Cseresznye szakkör");
        assert!(
            Model::find_live_by_ids(db, &[2])
                .await
                .expect("no live author")
                .is_empty()
        );
        // No ids: an empty map, without a query.
        assert!(
            Model::find_live_by_ids(db, &[])
                .await
                .expect("nothing to read")
                .is_empty()
        );
    })
    .await;
}

#[tokio::test]
async fn the_ten_words_come_in_hungarian_order() {
    // ADR 0020, the probe's ten words; each id is the word's place in the
    // Hungarian alphabet. Inserted in neither that nor the byte order.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, name) in [
            (10, "zsák"),
            (2, "alma"),
            (6, "óra"),
            (4, "csiga"),
            (8, "őz"),
            (3, "cukor"),
            (9, "zúgó"),
            (5, "olló"),
            (1, "ábra"),
            (7, "öröm"),
        ] {
            author(db, id, name, None).await;
        }
        let ascending: Vec<i64> = (1..=10).collect();
        let descending: Vec<i64> = (1..=10).rev().collect();
        assert_eq!(page(db, "").await, (ascending, 10));
        assert_eq!(page(db, "sort=name&order=DESC").await, (descending, 10));
    })
    .await;
}

#[tokio::test]
async fn equal_names_and_descriptions_fall_back_to_the_id_descending() {
    // SHR-03, in both directions of the sort. A missing description sorts
    // as PostgreSQL sorts NULL: last ascending, first descending.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db, 1, "Próba", Some("csapat")).await;
        author(db, 2, "Próba", None).await;
        author(db, 3, "Alma", Some("cukrászok")).await;
        author(db, 4, "Barack", Some("csapat")).await;
        author(db, 5, "Citrom", None).await;
        assert_eq!(page(db, "").await.0, [3, 4, 5, 2, 1]);
        assert_eq!(page(db, "sort=name&order=DESC").await.0, [2, 1, 5, 4, 3]);
        assert_eq!(
            page(db, "sort=description&order=ASC").await.0,
            [3, 4, 1, 5, 2]
        );
        assert_eq!(
            page(db, "sort=description&order=DESC").await.0,
            [5, 2, 4, 1, 3]
        );
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4, 5]);
    })
    .await;
}

#[tokio::test]
async fn a_search_matches_the_name_or_the_description() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db, 1, "Őszi kör", None).await;
        author(db, 2, "Alma", Some("ŐSZI szerkesztők")).await;
        author(db, 3, "Barack", Some("tavaszi szerkesztők")).await;
        assert_eq!(page(db, "q=oszi").await, (vec![2, 1], 2));
        assert_eq!(page(db, "q=SZERKESZTOK").await, (vec![2, 3], 2));
        // One column must hold the whole term.
        assert_eq!(page(db, "q=alma+oszi").await, (vec![], 0));
        assert_eq!(page(db, "q=oszi&id=1&id=3").await, (vec![1], 1));
    })
    .await;
}

#[tokio::test]
async fn the_id_filter_reads_up_to_100_authors_on_one_page_of_100() {
    // ra-core's getMany (recipe 11 step 2 of the project skill).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO authors (id, name) \
             SELECT id, 'Próba ' || lpad(id::text, 3, '0') FROM generate_series(1, 101) AS id",
        )
        .await
        .expect("101 authors");
        let ids: Vec<String> = (2..=101).map(|id| format!("id={id}")).collect();
        assert_eq!(
            page(db, &format!("{}&perPage=100", ids.join("&"))).await,
            ((2..=101).collect(), 100)
        );
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_authors() {
    with_app(|_router, ctx| async move {
        author(&ctx.db, 1, "Alma szakkör", None).await;
        author(&ctx.db, 2, "Barack szakkör", None).await;
        trash(&ctx.db, 2).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(&ctx.db).await.expect("count"), 0);
    })
    .await;
}

#[tokio::test]
async fn seed_authors_creates_the_missing_names_once_and_counts_them() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db, 900, "Alma szakkör", Some("Marad")).await;
        author(db, 901, "Barack szakkör", None).await;
        trash(db, 901).await;
        let seed = ["Alma szakkör", "Barack szakkör"].map(|name| SeedAuthor {
            name,
            description: Some("Kitalált"),
            image: None,
        });

        // The live name is taken, the trashed one is not.
        assert_eq!(Model::seed_authors(db, &seed).await.expect("first"), 1);
        assert_eq!(Model::seed_authors(db, &seed).await.expect("second"), 0);

        let kept = Model::find_live_by_id(db, 900).await.expect("still live");
        assert_eq!(kept.description.as_deref(), Some("Marad"));
        assert_eq!(Entity::find().count(db).await.expect("count"), 3);
    })
    .await;
}
