//! The `dishes` model (parity DSH-01, DSH-03; ADR 0011 §3, ADR 0020 §4): the
//! live finders leave trashed dishes out; a page of the list comes by name in
//! the Hungarian alphabet with the id tie-break, so dishes of one name keep a
//! fixed order, filtered, searched and windowed as the checked query asks,
//! with the total of the whole list; a stored course reads back as its
//! course; and `App::truncate` empties the table. Rows are written in SQL with
//! explicit ids, as the importer will write them; the dish writes and their
//! safety net have their own tests (`dishes_write.rs`). Every name is
//! invented.

use backend3::{
    app::App,
    domain::{
        dishes::{DishCourse, LIST},
        list_query::{self, ListQuery},
    },
    models::dishes::{Entity, Model, UnknownCourse},
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait};

use crate::support::with_app;

/// The instant these tests write to `deleted_at`: only whether it is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
const TRASHED_AT: &str = "TIMESTAMPTZ '2026-11-15 08:00:00+00'";

/// Inserts a live dish with an explicit id, as the importer will.
///
/// - `db`: the test's database.
/// - `id`: the dish's id.
/// - `name`: its name, without a quote.
/// - `course`: its course's code.
async fn dish(db: &DatabaseConnection, id: i64, name: &str, course: i16) {
    db.execute_unprepared(&format!(
        "INSERT INTO dishes (id, name, course) VALUES ({id}, '{name}', {course})"
    ))
    .await
    .unwrap_or_else(|error| panic!("{name}: {error}"));
}

/// Moves the dish `id` to the trash, straight in the table.
async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE dishes SET deleted_at = {TRASHED_AT} WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The dishes' list query of `raw`.
fn query(raw: &str) -> ListQuery {
    list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"))
}

/// The ids of a page of the live dishes for `raw`, and the total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let page = Model::list_live_page(db, &query(raw))
        .await
        .expect("a page");
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

#[tokio::test]
async fn the_live_finders_leave_trashed_dishes_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        dish(db, 1, "Gulyásleves", 0).await;
        dish(db, 2, "Rántott sajt", 1).await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live dishes");
        assert_eq!(live.iter().map(|dish| dish.id).collect::<Vec<_>>(), [1]);
        // The trashed row is still there.
        assert_eq!(Entity::find().count(db).await.expect("count"), 2);

        let found = Model::find_live_by_id(db, 1).await.expect("live");
        assert_eq!(
            (
                found.id,
                found.name.as_str(),
                found.course().expect("a course")
            ),
            (1, "Gulyásleves", DishCourse::Soup)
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
    })
    .await;
}

#[tokio::test]
async fn each_stored_code_reads_back_as_its_course_and_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for course in DishCourse::ALL {
            let id = i64::from(course.code()) + 1;
            dish(db, id, "Próba", course.code()).await;
            let stored = Model::find_live_by_id(db, id).await.expect("live");
            assert_eq!(stored.course().expect("a course"), course);
            let snapshot = stored.revision_snapshot().expect("a snapshot");
            assert_eq!((snapshot.name.as_str(), snapshot.course), ("Próba", course));
        }
    })
    .await;
}

#[test]
fn a_code_that_the_check_refuses_is_an_error_that_names_the_dish() {
    // The CHECK keeps such a row out of the table, so the model is given one
    // that never was stored.
    let stored = Model {
        created_at: "2026-12-11T08:00:00Z".parse().expect("RFC 3339"),
        updated_at: "2026-12-11T08:00:00Z".parse().expect("RFC 3339"),
        id: 9,
        name: "Próba".to_owned(),
        course: 3,
        created_by: None,
        updated_by: None,
        deleted_at: None,
        deleted_by: None,
    };
    for error in [
        stored.course().expect_err("no course"),
        stored.revision_snapshot().expect_err("no snapshot"),
    ] {
        let ModelError::Any(any) = error else {
            panic!("expected ModelError::Any, got {error:?}");
        };
        assert_eq!(
            any.downcast_ref::<UnknownCourse>(),
            Some(&UnknownCourse { id: 9, code: 3 })
        );
    }
}

#[tokio::test]
async fn the_ten_words_come_in_hungarian_order() {
    // ADR 0020, the probe's ten words: only `hu` puts every `c…` before
    // every `cs…` and every `z…` before every `zs…`. Inserted in an order
    // that is neither the Hungarian nor the byte order.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let inserted = [
            "zsák", "alma", "óra", "csiga", "őz", "cukor", "zúgó", "olló", "ábra", "öröm",
        ];
        for (index, name) in inserted.iter().enumerate() {
            let id = i64::try_from(index).expect("small") + 1;
            // The courses go round, so the order is the name's alone.
            dish(db, id, name, i16::try_from(index % 3).expect("small")).await;
        }
        let names = |page: backend3::models::list_page::Page<Model>| {
            page.rows
                .into_iter()
                .map(|row| row.name)
                .collect::<Vec<_>>()
        };
        let ascending = Model::list_live_page(db, &query(""))
            .await
            .expect("the default order");
        assert_eq!(ascending.total, 10);
        assert_eq!(
            names(ascending),
            [
                "ábra", "alma", "cukor", "csiga", "olló", "óra", "öröm", "őz", "zúgó", "zsák"
            ]
        );
        // Descending is the exact reverse: the names are distinct.
        let descending = Model::list_live_page(db, &query("sort=name&order=DESC"))
            .await
            .expect("descending");
        assert_eq!(
            names(descending),
            [
                "zsák", "zúgó", "őz", "öröm", "óra", "olló", "csiga", "cukor", "alma", "ábra"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn dishes_of_one_name_fall_back_to_the_id_descending() {
    // DSH-03: names repeat; SHR-03: "then id descending", in both
    // directions of every sort.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        dish(db, 1, "Gulyásleves", 0).await;
        dish(db, 2, "Almás pite", 2).await;
        dish(db, 3, "Gulyásleves", 0).await;
        dish(db, 4, "Gulyásleves", 1).await;
        dish(db, 5, "Almás pite", 2).await;
        assert_eq!(page(db, "").await.0, [5, 2, 4, 3, 1]);
        assert_eq!(page(db, "sort=name&order=DESC").await.0, [4, 3, 1, 5, 2]);
        // By course: soups, main dishes, desserts.
        assert_eq!(page(db, "sort=course&order=ASC").await.0, [3, 1, 4, 5, 2]);
        assert_eq!(page(db, "sort=course&order=DESC").await.0, [5, 2, 4, 3, 1]);
        // The id itself, both ways.
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4, 5]);
        assert_eq!(page(db, "sort=id&order=DESC").await.0, [5, 4, 3, 2, 1]);
    })
    .await;
}

#[tokio::test]
async fn the_search_finds_names_without_regard_to_case_and_accents() {
    // ADR 0020 §3, SHR-04: the search box over the name.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        dish(db, 1, "Gulyásleves", 0).await;
        dish(db, 2, "Babgulyás", 1).await;
        dish(db, 3, "Rántott sajt", 1).await;
        dish(db, 4, "GULYÁS", 1).await;
        trash(db, 4).await;
        assert_eq!(page(db, "q=gulyas").await, (vec![2, 1], 2));
        assert_eq!(page(db, "q=%20LEVES%20").await, (vec![1], 1));
        assert_eq!(page(db, "q=sajt&sort=id&order=DESC").await, (vec![3], 1));
        assert_eq!(page(db, "q=t%C3%A9szta").await, (Vec::new(), 0));
        // An empty term sets no filter.
        assert_eq!(page(db, "q=").await, (vec![2, 1, 3], 3));
    })
    .await;
}

#[tokio::test]
async fn a_page_is_a_window_of_the_order_and_the_id_filter_reads_live_dishes() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // 27 dishes named so that the name order is the id order.
        for id in 1..=27 {
            dish(db, id, &format!("Étel {id:02}"), 1).await;
        }
        trash(db, 27).await;
        let all: Vec<i64> = (1..=26).collect();
        assert_eq!(page(db, "").await, (all[..25].to_vec(), 26));
        assert_eq!(page(db, "page=2").await, (all[25..].to_vec(), 26));
        assert_eq!(
            page(db, "page=3&perPage=10").await,
            (all[20..].to_vec(), 26)
        );
        assert_eq!(page(db, "page=4&perPage=10").await, (Vec::new(), 26));
        // ra-core's getMany: in the list's order, trashed and missing ids
        // left out; the total counts the filtered list.
        assert_eq!(page(db, "id=27&id=5&id=3&id=99").await, (vec![3, 5], 2));
        assert_eq!(page(db, "id=27").await, (Vec::new(), 0));
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_dishes() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        dish(db, 1, "Gulyásleves", 0).await;
        dish(db, 2, "Palacsinta", 2).await;
        trash(db, 2).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(db).await.expect("count"), 0);
    })
    .await;
}
