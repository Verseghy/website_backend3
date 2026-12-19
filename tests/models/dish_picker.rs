//! The dish picker of the `dishes` model (parity CAN-03, DSH-03; ADR 0018
//! §4.3, ADR 0020 §3, §4): `Model::picker` offers the live dishes whose name
//! contains the term without regard to case and accents, at most 20, grouped
//! by course with the slot's course first, each group by usage count, then
//! by name in the Hungarian alphabet, then the newer first; a usage count is
//! the number of live canteen days that use the dish, a day in the trash
//! left out, and a dish in the trash is never offered; a dish whose folded
//! name is repeated in its course carries the latest of its days, the others
//! none. `Model::create_in_picker` refuses a name that a live dish of the
//! course has after folding, naming the one that the picker lists first and
//! writing nothing, creates it in another course or beside a dish in the
//! trash, and writes the dish with its revision and entry otherwise; two
//! inline creates of one name never both pass, also where the sessions start
//! under `REPEATABLE READ`, while the creates of another course and the
//! „Ételek” create do not wait for one. Every name is invented.

use std::time::Duration;

use backend3::{
    domain::{
        activity::Actor,
        budapest,
        dish_picker::{PickerGroup, PickerQuery},
        dishes::DishCourse,
    },
    models::dishes::{Model, NameTaken, begin_inline_create, name_taken},
};
use chrono::NaiveDate;
use loco_rs::model::ModelResult;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use url::form_urlencoded;

use super::dishes_write::{create, input, totals};
use crate::support::{
    concurrent::{
        backend_pid, default_isolation_level, isolation_level, until_blocked_by, with_second_pool,
    },
    time_limit, with_app,
};

/// Runs `sql`, panicking on an error.
async fn sql<C: ConnectionTrait>(db: &C, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Creates a live dish as the system, and returns its id.
async fn dish(db: &DatabaseConnection, name: &str, course: DishCourse) -> i64 {
    create(db, Actor::System, name, course).await.id
}

/// Inserts a canteen day on `date`, a `YYYY-MM-DD` day, at its Budapest
/// midnight, with `dish_ids` in its slots in their order, in the trash when
/// `trashed`, and returns its id. Only whether `deleted_at` is NULL matters,
/// so a fixed instant keeps the tests off the database's clock.
async fn day(db: &DatabaseConnection, date: &str, dish_ids: &[i64], trashed: bool) -> i64 {
    let deleted_at = if trashed {
        "TIMESTAMPTZ '2026-12-11 08:00:00+00'"
    } else {
        "NULL"
    };
    let insert = format!(
        "INSERT INTO canteen_days (date, deleted_at) \
         VALUES (TIMESTAMP '{date} 00:00' AT TIME ZONE 'Europe/Budapest', {deleted_at}) \
         RETURNING id"
    );
    let id: i64 = db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, insert))
        .await
        .unwrap_or_else(|error| panic!("{date}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("an id");
    for (position, dish_id) in dish_ids.iter().enumerate() {
        sql(
            db,
            &format!(
                "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) \
                 VALUES ({id}, {dish_id}, {position})"
            ),
        )
        .await;
    }
    id
}

/// Moves dish `id` to the trash, as `day` does a day.
async fn trash_dish(db: &DatabaseConnection, id: i64) {
    sql(
        db,
        &format!(
            "UPDATE dishes SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = {id}"
        ),
    )
    .await;
}

/// The checked query of a slot of `course` with the term `term`, encoded as
/// a browser encodes it.
fn query(course: DishCourse, term: &str) -> PickerQuery {
    let raw = form_urlencoded::Serializer::new(String::new())
        .append_pair("q", term)
        .append_pair("course", course.as_str())
        .finish();
    PickerQuery::parse(Some(&raw)).unwrap_or_else(|error| panic!("{raw}: {error}"))
}

/// One offered dish as the tests compare it: its name, its usage count and
/// the calendar day of its last use, if the picker sends one.
type Offered = (String, i64, Option<NaiveDate>);

/// The groups that the picker offers a slot of `course` for `term`, each
/// with its course and its dishes in order.
async fn offered(
    db: &DatabaseConnection,
    course: DishCourse,
    term: &str,
) -> Vec<(DishCourse, Vec<Offered>)> {
    let groups = Model::picker(db, &query(course, term))
        .await
        .unwrap_or_else(|error| panic!("{term:?}: {error}"));
    groups
        .into_iter()
        .map(|PickerGroup { course, options }| {
            let options = options
                .into_iter()
                .map(|option| {
                    let last = option
                        .last_used
                        .map(|midnight| budapest::midnight_to_date(midnight).expect("a midnight"));
                    (option.name, option.days, last)
                })
                .collect();
            (course, options)
        })
        .collect()
}

/// `name` used on `days`, without a last day.
fn used(name: &str, days: i64) -> Offered {
    (name.to_owned(), days, None)
}

/// `name` used on `days`, last on `last`, a `YYYY-MM-DD` day.
fn used_last(name: &str, days: i64, last: &str) -> Offered {
    (
        name.to_owned(),
        days,
        Some(last.parse().expect("a calendar day")),
    )
}

#[tokio::test]
async fn the_picker_counts_the_live_days_of_each_live_dish_and_groups_by_course() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let gulyas = dish(db, "Gulyásleves", DishCourse::Soup).await;
        let bab = dish(db, "Bableves", DishCourse::Soup).await;
        let porkolt = dish(db, "Pörkölt", DishCourse::MainDish).await;
        let rakott = dish(db, "Rakott krumpli", DishCourse::MainDish).await;
        let palacsinta = dish(db, "Palacsinta", DishCourse::Dessert).await;
        let gone = dish(db, "Bejgli", DishCourse::Dessert).await;
        day(db, "2026-09-01", &[gulyas, porkolt, palacsinta], false).await;
        day(db, "2026-09-02", &[gulyas, rakott], false).await;
        day(db, "2026-09-03", &[gulyas, porkolt, gone], false).await;
        // A day in the trash is no menu: it adds to no count.
        day(db, "2026-09-04", &[bab, porkolt, palacsinta], true).await;
        // A dish in the trash is never offered, however much it was used.
        trash_dish(db, gone).await;

        assert_eq!(
            offered(db, DishCourse::MainDish, "").await,
            [
                (
                    DishCourse::MainDish,
                    vec![used("Pörkölt", 2), used("Rakott krumpli", 1)]
                ),
                (
                    DishCourse::Soup,
                    vec![used("Gulyásleves", 3), used("Bableves", 0)]
                ),
                (DishCourse::Dessert, vec![used("Palacsinta", 1)]),
            ]
        );
        // The slot's course first, then the others in the order of a meal.
        let courses = |groups: Vec<(DishCourse, Vec<Offered>)>| {
            groups
                .into_iter()
                .map(|(course, _)| course)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            courses(offered(db, DishCourse::Dessert, "").await),
            [DishCourse::Dessert, DishCourse::Soup, DishCourse::MainDish]
        );
        assert_eq!(
            courses(offered(db, DishCourse::Soup, "").await),
            [DishCourse::Soup, DishCourse::MainDish, DishCourse::Dessert]
        );
        // A course without a match has no group; nothing at all, no group.
        assert_eq!(
            offered(db, DishCourse::Soup, "palacs").await,
            [(DishCourse::Dessert, vec![used("Palacsinta", 1)])]
        );
        assert_eq!(offered(db, DishCourse::Soup, "bejgli").await, []);
    })
    .await;
}

#[tokio::test]
async fn equal_counts_go_by_the_hungarian_alphabet_then_the_newer_first() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // In the Hungarian alphabet „cs” is a letter after „c”, and „ö” one
        // after „o” and before „s”: byte order would put „Csirkepaprikás”
        // first and „Ököruszály” after „Sólet”.
        for name in ["Csirkepaprikás", "Cukkinifőzelék", "Ököruszály", "Ostya"] {
            dish(db, name, DishCourse::MainDish).await;
        }
        let older = dish(db, "Sólet", DishCourse::MainDish).await;
        let newer = dish(db, "Sólet", DishCourse::MainDish).await;
        assert!(older < newer);
        assert_eq!(
            offered(db, DishCourse::MainDish, "").await,
            [(
                DishCourse::MainDish,
                vec![
                    used("Cukkinifőzelék", 0),
                    used("Csirkepaprikás", 0),
                    used("Ostya", 0),
                    used("Ököruszály", 0),
                    used("Sólet", 0),
                    used("Sólet", 0),
                ]
            )]
        );
        let ids: Vec<i64> = Model::picker(db, &query(DishCourse::MainDish, "sólet"))
            .await
            .expect("offered")
            .into_iter()
            .flat_map(|group| group.options)
            .map(|option| option.id)
            .collect();
        assert_eq!(ids, [newer, older]);
        // A use goes before the alphabet.
        let ostya = Model::picker(db, &query(DishCourse::MainDish, "ostya"))
            .await
            .expect("offered")[0]
            .options[0]
            .id;
        day(db, "2026-10-05", &[ostya, older], false).await;
        let names: Vec<String> = offered(db, DishCourse::MainDish, "")
            .await
            .into_iter()
            .flat_map(|(_, options)| options)
            .map(|(name, _, _)| name)
            .collect();
        assert_eq!(
            names,
            [
                "Ostya",
                "Sólet",
                "Cukkinifőzelék",
                "Csirkepaprikás",
                "Ököruszály",
                "Sólet",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_name_repeated_in_its_course_carries_the_last_live_day_of_each_dish() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Three dishes with one folded name in one course: the legacy
        // duplicates that DSH-03 keeps.
        let first = dish(db, "Rántott sajt", DishCourse::MainDish).await;
        let second = dish(db, "RÁNTOTT SAJT", DishCourse::MainDish).await;
        dish(db, "rantott sajt", DishCourse::MainDish).await;
        // The same name in another course is no repetition there.
        let sweet = dish(db, "Rántott sajt", DishCourse::Dessert).await;
        let soup = dish(db, "Zöldborsóleves", DishCourse::Soup).await;
        day(db, "2026-03-02", &[soup, first], false).await;
        // Summer time: the day is still the calendar day of its midnight.
        day(db, "2026-06-15", &[soup, first, sweet], false).await;
        day(db, "2026-11-30", &[soup, second], false).await;
        // A later day in the trash is no use.
        day(db, "2026-12-07", &[soup, second], true).await;
        // A dish in the trash repeats no name either.
        let trashed = dish(db, "Rántott Sajt", DishCourse::Dessert).await;
        trash_dish(db, trashed).await;

        let expected_main = vec![
            used_last("Rántott sajt", 2, "2026-06-15"),
            used_last("RÁNTOTT SAJT", 1, "2026-11-30"),
            (String::from("rantott sajt"), 0, None),
        ];
        assert_eq!(
            offered(db, DishCourse::MainDish, "rántott").await,
            [
                (DishCourse::MainDish, expected_main.clone()),
                (DishCourse::Dessert, vec![used("Rántott sajt", 1)]),
            ]
        );
        // The term keeps every dish of a folded name or none, so the count
        // of the repeated name is the same with any term that matches it.
        assert_eq!(
            offered(db, DishCourse::MainDish, "SAJT").await[0],
            (DishCourse::MainDish, expected_main)
        );
        assert_eq!(
            offered(db, DishCourse::Soup, "").await[0],
            (DishCourse::Soup, vec![used("Zöldborsóleves", 3)])
        );
    })
    .await;
}

#[tokio::test]
async fn the_term_matches_without_case_or_accents_and_the_picker_offers_at_most_20() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for number in 1..=25 {
            dish(db, &format!("Főzelék {number:02}"), DishCourse::MainDish).await;
        }
        dish(db, "Árvíztűrő tükörfúrógép", DishCourse::Dessert).await;
        let names = |groups: Vec<(DishCourse, Vec<Offered>)>| {
            groups
                .into_iter()
                .flat_map(|(_, options)| options)
                .map(|(name, _, _)| name)
                .collect::<Vec<_>>()
        };
        // Equal counts, so by name; the 20 that come first.
        let first_20: Vec<String> = (1..=20).map(|n| format!("Főzelék {n:02}")).collect();
        assert_eq!(
            names(offered(db, DishCourse::MainDish, "FOZELEK").await),
            first_20
        );
        assert_eq!(offered(db, DishCourse::MainDish, "").await[0].1.len(), 20);
        // Before anything is typed the slot's course fills the 20 places.
        assert_eq!(offered(db, DishCourse::MainDish, "  ").await.len(), 1);
        assert_eq!(
            names(offered(db, DishCourse::MainDish, "ARVIZTURO TUKOR").await),
            ["Árvíztűrő tükörfúrógép"]
        );
        // `%` and `_` mean themselves.
        assert_eq!(
            names(offered(db, DishCourse::MainDish, "%").await),
            Vec::<String>::new()
        );
        assert_eq!(
            names(offered(db, DishCourse::MainDish, "lék_2").await),
            Vec::<String>::new()
        );
    })
    .await;
}

/// Runs the inline create of `name` in `course` as the handler does, in a
/// transaction of its own from `begin_inline_create`, which it commits when
/// the create succeeds and rolls back otherwise.
async fn create_inline(
    db: &DatabaseConnection,
    name: &str,
    course: DishCourse,
) -> ModelResult<Model> {
    let txn = begin_inline_create(db).await.expect("begin");
    let outcome = Model::create_in_picker(&txn, Actor::System, &input(name, course), None).await;
    match outcome {
        Ok(_) => txn.commit().await.expect("commit"),
        Err(_) => txn.rollback().await.expect("roll back"),
    }
    outcome
}

/// The dish that refused `outcome`.
fn taken(outcome: ModelResult<Model>) -> NameTaken {
    let error = outcome.expect_err("the name is taken");
    name_taken(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone()
}

#[tokio::test]
async fn an_inline_create_refuses_a_folded_name_of_the_course_and_names_that_dish() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let sajt = dish(db, "Rántott sajt", DishCourse::MainDish).await;
        let before = totals(db).await;
        for typed in ["Rántott sajt", "RÁNTOTT SAJT", " rantott sajt "] {
            assert_eq!(
                taken(create_inline(db, typed, DishCourse::MainDish).await),
                NameTaken {
                    id: sajt,
                    name: "Rántott sajt".to_owned(),
                },
                "{typed:?}"
            );
        }
        // A refused create writes nothing: no dish, revision or entry.
        assert_eq!(totals(db).await, before);

        // Of the legacy duplicates, the one that the picker lists first: the
        // most used.
        dish(db, "Palacsinta", DishCourse::Dessert).await;
        let common = dish(db, "palacsinta", DishCourse::Dessert).await;
        let soup = dish(db, "Húsleves", DishCourse::Soup).await;
        day(db, "2026-09-07", &[soup, common], false).await;
        assert_eq!(
            taken(create_inline(db, "PALACSINTA", DishCourse::Dessert).await),
            NameTaken {
                id: common,
                name: "palacsinta".to_owned(),
            }
        );

        // Another course, a dish in the trash and a name that only contains
        // another are no refusal.
        create_inline(db, "Rántott sajt", DishCourse::Dessert)
            .await
            .expect("another course");
        let trashed = dish(db, "Bableves", DishCourse::Soup).await;
        trash_dish(db, trashed).await;
        create_inline(db, "bableves", DishCourse::Soup)
            .await
            .expect("the other is in the trash");
        create_inline(db, "Rántott", DishCourse::MainDish)
            .await
            .expect("a shorter name");
    })
    .await;
}

#[tokio::test]
async fn an_inline_create_writes_the_dish_with_its_revision_and_entry() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let before = totals(db).await;
        let created = create_inline(db, "  Lencsefőzelék ", DishCourse::MainDish)
            .await
            .expect("created");
        assert_eq!(created.name, "Lencsefőzelék");
        assert_eq!(created.course, DishCourse::MainDish.code());
        assert_eq!(created.deleted_at, None);
        assert_eq!(totals(db).await, (before.0 + 1, before.1 + 1, before.2 + 1));
        assert_eq!(
            Model::find_live_by_id(db, created.id).await.expect("live"),
            created
        );
    })
    .await;
}

/// How long a test waits for a create that must not wait for a lock before
/// it calls it stuck.
fn not_stuck() -> Duration {
    time_limit(Duration::from_secs(5))
}

#[tokio::test]
async fn of_two_inline_creates_of_one_name_only_the_first_creates() {
    // Under `REPEATABLE READ`, the second create's snapshot would be taken
    // before its wait for the lock ended, miss the first one's dish and
    // create a second: the create sets `READ COMMITTED` itself.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_inline_create(&pool).await.expect("begin the first");
            assert_eq!(isolation_level(&first).await, "read committed");
            let created = Model::create_in_picker(
                &first,
                Actor::System,
                &input("Lencsefőzelék", DishCourse::MainDish),
                None,
            )
            .await
            .expect("the first creates");
            let holder = backend_pid(&first).await;
            let (second, ()) = tokio::join!(
                create_inline(&pool, "LENCSEFOZELEK", DishCourse::MainDish),
                async {
                    until_blocked_by(db, holder).await;
                    first.commit().await.expect("commit the first");
                }
            );
            assert_eq!(
                taken(second),
                NameTaken {
                    id: created.id,
                    name: "Lencsefőzelék".to_owned(),
                }
            );
        })
        .await;
        let names: Vec<String> = offered(db, DishCourse::MainDish, "lencse")
            .await
            .into_iter()
            .flat_map(|(_, options)| options)
            .map(|(name, _, _)| name)
            .collect();
        assert_eq!(names, ["Lencsefőzelék"]);
    })
    .await;
}

#[tokio::test]
async fn a_create_that_waited_for_one_that_was_rolled_back_creates_the_dish() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_inline_create(&pool).await.expect("begin the first");
            Model::create_in_picker(
                &first,
                Actor::System,
                &input("Tökfőzelék", DishCourse::MainDish),
                None,
            )
            .await
            .expect("the first creates");
            let holder = backend_pid(&first).await;
            let (second, ()) = tokio::join!(
                create_inline(&pool, "tökfőzelék", DishCourse::MainDish),
                async {
                    until_blocked_by(db, holder).await;
                    first.rollback().await.expect("roll the first back");
                }
            );
            assert_eq!(second.expect("created").name, "tökfőzelék");
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_lock_holds_back_neither_another_course_nor_the_dishes_own_create() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_inline_create(&pool).await.expect("begin the first");
            Model::create_in_picker(
                &first,
                Actor::System,
                &input("Mákos guba", DishCourse::Dessert),
                None,
            )
            .await
            .expect("the first creates");
            // The first holds the dessert lock until it ends: a create that
            // waited for it would never end here.
            let main = tokio::time::timeout(
                not_stuck(),
                create_inline(&pool, "Mákos guba", DishCourse::MainDish),
            )
            .await
            .expect("another course does not wait");
            main.expect("created in another course");
            // The „Ételek” create keeps duplicates (DSH-03) and takes no lock.
            let own = tokio::time::timeout(
                not_stuck(),
                create(&pool, Actor::System, "Mákos guba", DishCourse::Dessert),
            )
            .await
            .expect("the dishes' own create does not wait");
            assert_eq!(own.name, "Mákos guba");
            first.commit().await.expect("commit the first");
        })
        .await;
        let desserts: Vec<Offered> = offered(db, DishCourse::Dessert, "mákos")
            .await
            .into_iter()
            .find(|(course, _)| *course == DishCourse::Dessert)
            .expect("the desserts")
            .1;
        assert_eq!(desserts.len(), 2, "{desserts:?}");
    })
    .await;
}
