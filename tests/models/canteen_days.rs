//! The `canteen_days` model (parity CAN-01; ADR 0010, ADR 0011 §3, ADR 0018
//! §4.1 and §4.6): the live finders leave trashed days out; a page of the
//! list comes by date, the latest first, with the id tie-break, and filtered
//! by id as the checked query asks; each day is read with its dishes in slot
//! order, which `domain::canteen::listed_dishes` then orders by course; the
//! days of a week of the week view are the live ones of its Budapest
//! calendar days (ADR 0018 §4.4), and those of the public API's week the
//! same days with their live dishes only (public-api.md §7.8);
//! `App::truncate` empties the days and their links; and the seed's days are
//! created once each, at their Budapest midnights, with the dishes they
//! name. Rows are written in SQL with explicit ids, as the importer will
//! write them. Every name is invented.
//!
//! The window and the snapshot of a page are `models::list_page`'s, which
//! `labels.rs` covers.

use backend3::{
    app::App,
    domain::{
        canteen::{DayDish, LIST},
        dishes::DishCourse,
        list_query,
        seed::{SeedCanteenDay, SeedDish},
    },
    models::{
        canteen_day_dishes,
        canteen_days::{CanteenDayRow, Entity, Model},
        dishes,
    },
};
use chrono::{DateTime, NaiveDate, Utc};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, PaginatorTrait, Statement,
};

use crate::support::with_app;

/// Runs `sql` and panics with its error when PostgreSQL refuses it.
async fn run(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The version of every day that [`day`] writes: a fixed `updated_at`, so
/// that the tests stay off the database's clock.
const VERSION: &str = "2026-12-01T10:00:00Z";

/// Inserts a live canteen day on `date`, a `YYYY-MM-DD` day, at its Budapest
/// midnight, with the version [`VERSION`].
async fn day(db: &DatabaseConnection, id: i64, date: &str) {
    run(
        db,
        &format!(
            "INSERT INTO canteen_days (id, date, updated_at) \
             VALUES ({id}, TIMESTAMP '{date} 00:00' AT TIME ZONE 'Europe/Budapest', \
             TIMESTAMPTZ '{VERSION}')"
        ),
    )
    .await;
}

/// Moves the day `id` to the trash. Only whether `deleted_at` is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
async fn trash(db: &DatabaseConnection, id: i64) {
    run(
        db,
        &format!(
            "UPDATE canteen_days SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' \
             WHERE id = {id}"
        ),
    )
    .await;
}

/// The ids of a page of the live days for the query `raw`, and the total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

/// The instant of an RFC 3339 text.
fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("RFC 3339")
        .to_utc()
}

/// A seed canteen day.
fn seed_day(date: (i32, u32, u32), dishes: &'static [SeedDish]) -> SeedCanteenDay {
    SeedCanteenDay {
        date: NaiveDate::from_ymd_opt(date.0, date.1, date.2).expect("a day"),
        dishes,
    }
}

/// A dish of a seed day.
const fn dish(name: &'static str, course: DishCourse) -> SeedDish {
    SeedDish { name, course }
}

/// The text in the first column of each row that `sql` returns.
async fn texts(db: &DatabaseConnection, sql: &str) -> Vec<String> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index(0).expect("text"))
        .collect()
}

#[tokio::test]
async fn the_live_finders_leave_trashed_days_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        day(db, 1, "2026-09-01").await;
        day(db, 2, "2026-09-02").await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live days");
        assert_eq!(live.iter().map(|row| row.id).collect::<Vec<_>>(), [1]);
        assert_eq!(Model::find_live_by_id(db, 1).await.expect("live").id, 1);
        let found = Model::find_live_row_by_id(db, 1).await.expect("live");
        assert_eq!(
            found,
            CanteenDayRow {
                id: 1,
                date: utc("2026-08-31T22:00:00Z").into(),
                updated_at: utc(VERSION).into(),
                dish_ids: vec![],
                dish_names: vec![],
                dish_courses: vec![],
            }
        );
        for missing in [2, 3, 0, -1] {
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
        assert_eq!(page(db, "").await, (vec![1], 1));
        assert_eq!(page(db, "id=2").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn days_come_by_date_the_latest_first_then_by_id() {
    // CAN-01, "date DESC", and SHR-03's tie-break. Summer and winter days,
    // whose midnights are 22:00 and 23:00 UTC of the day before, keep the
    // calendar's order.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, date) in [
            (1, "2026-10-24"),
            (2, "2027-01-04"),
            (3, "2026-03-30"),
            (4, "2026-10-26"),
            (5, "2026-10-25"),
        ] {
            day(db, id, date).await;
        }
        // A trashed day on a date that a live one has: it is not listed.
        day(db, 6, "2026-12-01").await;
        trash(db, 6).await;
        day(db, 7, "2026-12-01").await;
        assert_eq!(page(db, "").await, (vec![2, 7, 4, 5, 1, 3], 6));
        assert_eq!(page(db, "sort=date&order=DESC").await.0, [2, 7, 4, 5, 1, 3]);
        assert_eq!(page(db, "sort=date&order=ASC").await.0, [3, 1, 5, 4, 7, 2]);
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4, 5, 7]);
        assert_eq!(page(db, "sort=id&order=DESC").await.0, [7, 5, 4, 3, 2, 1]);
        assert_eq!(page(db, "perPage=10&page=1").await.0.len(), 6);
        assert_eq!(page(db, "perPage=10&page=2").await, (vec![], 6));
    })
    .await;
}

#[tokio::test]
async fn the_days_of_a_week_are_the_live_ones_of_its_budapest_calendar_days() {
    // ADR 0018 §4.4, ADR 0010 point 10: the week view reads the live days
    // whose Budapest calendar day is in the week, by date, each with its
    // dishes. 2026-W43 runs from Monday 19 October to Sunday 25 October, the
    // day the clocks go back; a midnight in summer time is 22:00 UTC the day
    // before, so a filter on the UTC day would take the Sunday before and
    // miss the week's own Sunday.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // A day in the trash on the date of a live one, day 6's: a delete
        // frees the date (ADR 0018 §4.1), and the week holds the live day.
        day(db, 7, "2026-10-22").await;
        trash(db, 7).await;
        for (id, date) in [
            (1, "2026-10-18"),
            (2, "2026-10-25"),
            (3, "2026-10-19"),
            (4, "2026-10-26"),
            (5, "2026-10-21"),
            (6, "2026-10-22"),
        ] {
            day(db, id, date).await;
        }
        trash(db, 5).await;
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES (10, 'Gulyásleves', 0), \
             (11, 'Rakott krumpli', 1); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (6, 11, 0), (6, 10, 1)",
        )
        .await;
        let between = |first: (u32, u32), last: (u32, u32)| {
            let db = db.clone();
            async move {
                let first = NaiveDate::from_ymd_opt(2026, first.0, first.1).expect("a day");
                let last = NaiveDate::from_ymd_opt(2026, last.0, last.1).expect("a day");
                Model::live_rows_between(&db, first, last)
                    .await
                    .expect("the week's days")
            }
        };
        let week = between((10, 19), (10, 25)).await;
        assert_eq!(week.iter().map(|row| row.id).collect::<Vec<_>>(), [3, 6, 2]);
        assert_eq!(week[1].dish_ids, [11, 10]);
        assert_eq!(week[1].dish_names, ["Rakott krumpli", "Gulyásleves"]);
        assert_eq!(week[1].dish_courses, [1, 0]);
        assert_eq!(week[2].date, utc("2026-10-24T22:00:00Z"));
        for (first, last, ids) in [
            // One day; the trashed one reads like none.
            ((10, 26), (10, 26), &[4][..]),
            ((10, 21), (10, 21), &[]),
            // The live day of a date with a trashed one too.
            ((10, 22), (10, 22), &[6]),
            // A range that ends before it starts holds nothing.
            ((10, 25), (10, 19), &[]),
            ((10, 1), (10, 31), &[1, 3, 6, 2, 4]),
        ] {
            let rows = between(first, last).await;
            assert_eq!(
                rows.iter().map(|row| row.id).collect::<Vec<_>>(),
                ids,
                "{first:?} {last:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_public_week_holds_the_same_days_without_the_dishes_in_the_trash() {
    // public-api.md §7.8: the public API reads the days of a week as the
    // week view does (the test above), but a dish in the trash is absent
    // from its day, which stays listed, and the other dishes keep their slot
    // order. The dish trash refuses to trash a dish that a live day uses
    // (ADR 0011 §3), so the links to dish 13 are written in SQL. 2026-W43
    // ends on Sunday 25 October, the day the clocks go back, whose midnight
    // is still in summer time.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // A day in the trash on the date of a live one, day 6's, with a
        // live dish of its own: neither reaches the week.
        day(db, 7, "2026-10-22").await;
        trash(db, 7).await;
        for (id, date) in [
            (1, "2026-10-18"),
            (2, "2026-10-25"),
            (3, "2026-10-19"),
            (4, "2026-10-26"),
            (5, "2026-10-21"),
            (6, "2026-10-22"),
        ] {
            day(db, id, date).await;
        }
        trash(db, 5).await;
        // Day 6 holds the dish in the trash between two live ones, in slots
        // that run against the ids; day 3 holds only that dish.
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES (10, 'Gulyásleves', 0), \
             (11, 'Rakott krumpli', 1), (12, 'Lencsefőzelék', 1), (13, 'Palacsinta', 2); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (6, 11, 0), (6, 13, 1), (6, 10, 2), (3, 13, 0), (2, 12, 0), (7, 10, 0), \
             (4, 13, 0), (4, 11, 1); \
             UPDATE dishes SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = 13",
        )
        .await;
        let on = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).expect("a day");
        let row = |id, date: &str, dishes: &[(i64, &str, i16)]| CanteenDayRow {
            id,
            date: utc(date).into(),
            updated_at: utc(VERSION).into(),
            dish_ids: dishes.iter().map(|dish| dish.0).collect(),
            dish_names: dishes.iter().map(|dish| dish.1.to_owned()).collect(),
            dish_courses: dishes.iter().map(|dish| dish.2).collect(),
        };

        let week =
            Model::live_rows_with_live_dishes_between(db, on(2026, 10, 19), on(2026, 10, 25))
                .await
                .expect("the week's days");
        assert_eq!(
            week,
            [
                // Every dish of the day is in the trash: listed, with none.
                row(3, "2026-10-18T22:00:00Z", &[]),
                row(
                    6,
                    "2026-10-21T22:00:00Z",
                    &[(11, "Rakott krumpli", 1), (10, "Gulyásleves", 0)]
                ),
                // The Sunday the clocks go back is in its own week.
                row(2, "2026-10-24T22:00:00Z", &[(12, "Lencsefőzelék", 1)]),
            ]
        );
        // The week view's read of the same days keeps the links as stored.
        let admin = Model::live_rows_between(db, on(2026, 10, 19), on(2026, 10, 25))
            .await
            .expect("the week view's days");
        assert_eq!(
            admin.iter().map(|row| row.id).collect::<Vec<_>>(),
            week.iter().map(|row| row.id).collect::<Vec<_>>()
        );
        assert_eq!(admin[0].dish_ids, [13]);
        assert_eq!(admin[1].dish_ids, [11, 13, 10]);

        for (first, last, ids) in [
            ((2026, 10, 26), (2026, 10, 26), &[4][..]),
            // The trashed day reads like none.
            ((2026, 10, 21), (2026, 10, 21), &[]),
            ((2026, 10, 22), (2026, 10, 22), &[6]),
            ((2026, 10, 25), (2026, 10, 19), &[]),
            // The Sunday of 9999-W52, the last that the public path names
            // (§2.5): a calendar-day bound that no stored day reaches.
            ((2026, 10, 19), (10000, 1, 2), &[3, 6, 2, 4]),
        ] {
            let rows = Model::live_rows_with_live_dishes_between(
                db,
                on(first.0, first.1, first.2),
                on(last.0, last.1, last.2),
            )
            .await
            .expect("the days");
            assert_eq!(
                rows.iter().map(|row| row.id).collect::<Vec<_>>(),
                ids,
                "{first:?} {last:?}"
            );
        }
        // Day 4's dish in the trash leaves its other dish in its slot.
        let monday =
            Model::live_rows_with_live_dishes_between(db, on(2026, 10, 26), on(2026, 10, 26))
                .await
                .expect("the Monday");
        assert_eq!(monday[0].dish_ids, [11]);
    })
    .await;
}

#[tokio::test]
async fn a_days_dishes_are_read_in_slot_order_and_listed_by_course() {
    // ADR 0018 §4.1: the slots keep the editor's order; §4.6: the list shows
    // the dishes labelled by course. The slots run against the dishes' ids
    // and against the order in which the rows were inserted, so only an
    // `ORDER BY position` reads them in this order: day 1's two main dishes
    // stand in slots 0 and 2 with the higher id first, and day 2's dessert
    // comes before its soup.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        day(db, 1, "2026-09-01").await;
        day(db, 2, "2026-09-02").await;
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES \
             (10, 'Rakott krumpli', 1), (11, 'Zöldborsóleves', 0), \
             (12, 'Lencsefőzelék', 1), (13, 'Palacsinta', 2); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 10, 2), (1, 12, 0), (1, 11, 1), (2, 11, 1), (2, 13, 0)",
        )
        .await;
        // A trashed dish stays on its day: the admin reads the links as
        // stored (the dish trash refuses to trash a dish that a live day
        // uses, so this test trashes it in SQL).
        run(
            db,
            "UPDATE dishes SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = 13",
        )
        .await;

        let query = list_query::parse(&LIST, None).expect("the default");
        let rows = Model::list_live_page(db, &query).await.expect("page").rows;
        assert_eq!(
            rows.iter()
                .map(|row| (
                    row.id,
                    row.dish_ids.clone(),
                    row.dish_names.clone(),
                    row.dish_courses.clone()
                ))
                .collect::<Vec<_>>(),
            [
                (
                    2,
                    vec![13, 11],
                    vec!["Palacsinta".to_owned(), "Zöldborsóleves".to_owned()],
                    vec![2, 0]
                ),
                (
                    1,
                    vec![12, 11, 10],
                    vec![
                        "Lencsefőzelék".to_owned(),
                        "Zöldborsóleves".to_owned(),
                        "Rakott krumpli".to_owned()
                    ],
                    vec![1, 0, 1]
                ),
            ]
        );
        let dish = |id, name: &str, course| DayDish {
            id,
            name: name.to_owned(),
            course,
        };
        // By course, and the two main dishes in their slot order, not by id.
        assert_eq!(
            Model::find_live_row_by_id(db, 1)
                .await
                .expect("day 1")
                .listed_dishes()
                .expect("stored courses"),
            [
                dish(11, "Zöldborsóleves", DishCourse::Soup),
                dish(12, "Lencsefőzelék", DishCourse::MainDish),
                dish(10, "Rakott krumpli", DishCourse::MainDish),
            ]
        );
        assert_eq!(
            Model::find_live_row_by_id(db, 2)
                .await
                .expect("day 2")
                .listed_dishes()
                .expect("stored courses"),
            [
                dish(11, "Zöldborsóleves", DishCourse::Soup),
                dish(13, "Palacsinta", DishCourse::Dessert),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_id_filter_reads_up_to_100_days_on_one_page_of_100() {
    // ra-core's getMany (recipe 11 step 2 of the project skill).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO canteen_days (id, date) \
             SELECT id, (DATE '2026-09-01' + id)::timestamp AT TIME ZONE 'Europe/Budapest' \
             FROM generate_series(1, 101) AS id",
        )
        .await;
        let ids: Vec<String> = (2..=101).map(|id| format!("id={id}")).collect();
        assert_eq!(
            page(db, &format!("{}&perPage=100", ids.join("&"))).await,
            ((2..=101).rev().collect(), 100)
        );
        assert_eq!(page(db, "id=1&id=101&id=500").await, (vec![101, 1], 2));
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_days_their_links_and_the_dishes() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        day(db, 1, "2026-09-01").await;
        day(db, 2, "2026-09-02").await;
        trash(db, 2).await;
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES (10, 'Gulyásleves', 0); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 10, 0), (2, 10, 0)",
        )
        .await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(db).await.expect("days"), 0);
        assert_eq!(
            canteen_day_dishes::Entity::find()
                .count(db)
                .await
                .expect("links"),
            0
        );
        assert_eq!(dishes::Entity::find().count(db).await.expect("dishes"), 0);
    })
    .await;
}

#[tokio::test]
async fn seed_canteen_days_creates_the_missing_dates_once_with_their_dishes() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // A live day that the seed leaves as it is, and a trashed one whose
        // date the seed takes.
        day(db, 900, "2026-09-01").await;
        day(db, 901, "2026-12-14").await;
        trash(db, 901).await;
        // A live dish that the seed reuses, one of another course and a
        // trashed one of the same name and course, which it does not.
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES \
             (50, 'Gulyásleves', 0), (51, 'Rakott krumpli', 0), (52, 'Rakott krumpli', 1); \
             UPDATE dishes SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = 52",
        )
        .await;
        let seed = [
            seed_day(
                (2026, 9, 1),
                const { &[dish("Palacsinta", DishCourse::Dessert)] },
            ),
            // Winter time: the midnight is 23:00 UTC of the day before.
            seed_day(
                (2026, 12, 14),
                const {
                    &[
                        dish("Rakott krumpli", DishCourse::MainDish),
                        dish("Gulyásleves", DishCourse::Soup),
                    ]
                },
            ),
            // Summer time: 22:00 UTC; and a dish that the day before
            // created.
            seed_day(
                (2026, 10, 24),
                const {
                    &[
                        dish("Gulyásleves", DishCourse::Soup),
                        dish("Rakott krumpli", DishCourse::MainDish),
                        dish("Somlói galuska", DishCourse::Dessert),
                    ]
                },
            ),
        ];

        assert_eq!(Model::seed_canteen_days(db, &seed).await.expect("first"), 2);
        assert_eq!(
            Model::seed_canteen_days(db, &seed).await.expect("second"),
            0
        );

        // The live day of 2026-09-01 keeps no dish of the seed. The new
        // rows take the identity's first ids, in the seed's order.
        let kept = Model::find_live_row_by_id(db, 900)
            .await
            .expect("still live");
        assert!(kept.dish_ids.is_empty(), "{kept:?}");
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, date = TIMESTAMPTZ '2026-12-13 23:00:00+00', \
                 date = TIMESTAMPTZ '2026-10-23 22:00:00+00', created_by IS NULL, \
                 updated_by IS NULL, deleted_at IS NULL) \
                 FROM canteen_days ORDER BY id"
            )
            .await,
            [
                "1|t|f|t|t|t",
                "2|f|t|t|t|t",
                "900|f|f|t|t|t",
                "901|t|f|t|t|f",
            ]
        );
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', id, name, course, deleted_at IS NULL) \
                 FROM dishes ORDER BY id"
            )
            .await,
            [
                "1|Rakott krumpli|1|t",
                "2|Somlói galuska|2|t",
                "50|Gulyásleves|0|t",
                "51|Rakott krumpli|0|t",
                "52|Rakott krumpli|1|f",
            ]
        );
        assert_eq!(
            texts(
                db,
                "SELECT concat_ws('|', canteen_day_id, dish_id, position) \
                 FROM canteen_day_dishes ORDER BY canteen_day_id, position"
            )
            .await,
            ["1|1|0", "1|50|1", "2|50|0", "2|1|1", "2|2|2"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_seed_day_without_a_stored_midnight_is_refused_and_nothing_is_written() {
    // backend3 stores no calendar day after the last year of chrono-tz's
    // table (`budapest::date_to_stored_midnight`, ADR 0041).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let seed = [
            seed_day(
                (2026, 9, 1),
                const { &[dish("Gulyásleves", DishCourse::Soup)] },
            ),
            seed_day(
                (2150, 9, 1),
                const { &[dish("Palacsinta", DishCourse::Dessert)] },
            ),
        ];
        let error = Model::seed_canteen_days(db, &seed)
            .await
            .expect_err("a day after the tz table");
        assert!(
            matches!(&error, ModelError::Message(message) if message.contains("2150-09-01")),
            "{error}"
        );
        assert_eq!(Entity::find().count(db).await.expect("days"), 0);
        assert_eq!(dishes::Entity::find().count(db).await.expect("dishes"), 0);
    })
    .await;
}
