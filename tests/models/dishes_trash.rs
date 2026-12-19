//! The trash of the `dishes` model (parity DSH-01, DSH-04, NEW-05; ADR 0011
//! §3, §5, §6, ADR 0018 §4.1): `ActiveModel::move_to_trash`, `restore` and
//! `purge` pass every check of the trash helper (`tests/support/trash.rs`)
//! for a user and for the system, with entries that carry the name; a
//! delete is refused while a live canteen day uses the dish, and a purge
//! while any day does, one in the trash included, each with the latest days
//! by date and the number of all; a restore is never refused, also beside a
//! live dish of the same name; a delete waits for a day save that holds the
//! dish and is then refused, also where the sessions start under
//! `REPEATABLE READ`, and a day save that waited for the delete finds no
//! live dish and is refused at its slot; a purge waits for a link to the
//! dish that is being written and is then refused; of a restore and a purge
//! at the same time only the first happens; and the list of the trash.
//! Every name is invented.
//!
//! The steps run as the handlers run them, in a transaction from
//! `begin_trash_step`. A day save that a test holds the delete against is
//! the real one, `canteen_days::Model::create`, with its `FOR SHARE` on the
//! live dishes (`dishes::Model::lock_live_ids`), so that the tests hold the
//! delete to the lock that the save takes. The other days and their links,
//! those in the trash and those that a save would refuse among them, are
//! written in SQL.

use backend3::{
    domain::{
        activity::Actor,
        authz::Role,
        canteen::CanteenDayInput,
        dishes::{DishCourse, LIST},
        history::ShownActor,
        input::{FieldError, FieldRule},
        list_query::parse,
        trash::Dependents,
    },
    models::{
        canteen_days,
        dishes::{ActiveModel, EditDishError, Model, begin_trash_step, days_in_the_way},
        revisions::{self, refused_field},
    },
};
use chrono::NaiveDate;
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement,
    TransactionTrait,
};

use super::dishes_write::{DishSaves, create, totals};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, default_isolation_level, with_second_pool},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Dish `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn dish(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for DishSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        dish(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        dish(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for DishSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        dish(id).purge(txn, actor, None).await.map(|_| ())
    }
}

/// Runs `step` in `txn`, commits it when it succeeds and rolls it back
/// otherwise, and returns its outcome.
async fn end<T, F>(txn: DatabaseTransaction, step: F) -> ModelResult<T>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<T>,
{
    let outcome = step(&txn).await;
    let ended = match outcome {
        Ok(_) => txn.commit().await,
        Err(_) => txn.rollback().await,
    };
    ended.expect("end the transaction");
    outcome
}

/// Runs a step of the trash as the handlers do, in a transaction of its own
/// from `begin_trash_step` on `db` (see [`end`]).
async fn run_step<T, F>(db: &DatabaseConnection, step: F) -> ModelResult<T>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<T>,
{
    end(begin_trash_step(db).await.expect("begin"), step).await
}

/// Moves dish `id` to the trash as `actor`.
async fn delete_as(db: &DatabaseConnection, actor: Actor, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        dish(id).move_to_trash(txn, actor, None).await
    })
    .await
}

/// Moves dish `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    delete_as(db, Actor::System, id).await
}

/// Brings dish `id` back as the system.
async fn restore(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        dish(id).restore(txn, Actor::System, None).await
    })
    .await
}

/// Deletes dish `id` for good as the system.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        dish(id).purge(txn, Actor::System, None).await
    })
    .await
}

/// Creates a soup called `name` as the system, and returns its id.
async fn new_dish(db: &DatabaseConnection, name: &str) -> i64 {
    create(db, Actor::System, name, DishCourse::Soup).await.id
}

/// Runs `sql`, panicking on an error.
async fn sql<C: ConnectionTrait>(db: &C, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Inserts a live canteen day on `date`, a `YYYY-MM-DD` day, at its Budapest
/// midnight, with `dish_ids` in its slots in their order, and returns its
/// id.
async fn new_day<C: ConnectionTrait>(db: &C, date: &str, dish_ids: &[i64]) -> i64 {
    let insert = format!(
        "INSERT INTO canteen_days (date) \
         VALUES (TIMESTAMP '{date} 00:00' AT TIME ZONE 'Europe/Budapest') RETURNING id"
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

/// Moves the canteen day `id` to the trash. Only whether `deleted_at` is
/// NULL matters, so a fixed instant keeps the tests off the database's
/// clock.
async fn trash_day<C: ConnectionTrait>(db: &C, id: i64) {
    sql(
        db,
        &format!(
            "UPDATE canteen_days SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' \
             WHERE id = {id}"
        ),
    )
    .await;
}

/// The checked save of a canteen day on 2026-09-01 with `dish_ids` in its
/// slots in their order, for the real day save,
/// `canteen_days::Model::create`, which locks the live dishes among them
/// `FOR SHARE` (`dishes::Model::lock_live_ids`) and then either writes the
/// day or refuses the first dish that is not live at its slot, writing
/// nothing; panics on a refusal of the input itself.
///
/// - `dish_ids`: the dishes, two or three, each once.
fn day_input(dish_ids: &[i64]) -> CanteenDayInput {
    let date = NaiveDate::from_ymd_opt(2026, 9, 1).expect("a calendar day");
    let slots: Vec<Option<i64>> = dish_ids.iter().copied().map(Some).collect();
    CanteenDayInput::check(Some(date), &slots)
        .unwrap_or_else(|error| panic!("{date} {slots:?}: {error}"))
}

/// The days in the way that `outcome` was refused for.
fn refusal<T: std::fmt::Debug>(outcome: ModelResult<T>) -> Dependents {
    let error = outcome.expect_err("canteen days are in the way");
    days_in_the_way(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone()
}

/// `total` days, of which a refusal names the dates `names`.
fn days(total: i64, names: &[&str]) -> Dependents {
    Dependents {
        total,
        names: names.iter().map(|&name| name.to_owned()).collect(),
    }
}

#[tokio::test]
async fn the_dish_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let user = Actor::User(editor.id);
        assert_trash(&ctx.db, &DishSaves, Actor::System, user).await;
        assert_trash(&ctx.db, &DishSaves, user, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_dish(db, "Gulyásleves").await;
        let trashed = Model::find_trashed_by_id(db, id).await;
        assert!(matches!(trashed, Err(ModelError::EntityNotFound)));
        delete(db, id).await.expect("trashed");
        let trashed = Model::find_trashed_by_id(db, id).await.expect("trashed");
        assert_eq!(trashed.name, "Gulyásleves");
        let live = Model::find_live_by_id(db, id).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");

        let nobody = async |purging: bool| {
            run_step(db, async |txn| {
                let nobody = ActiveModel::default();
                if purging {
                    nobody.purge(txn, Actor::System, None).await
                } else {
                    nobody.move_to_trash(txn, Actor::System, None).await
                }
            })
            .await
        };
        for purging in [false, true] {
            let error = nobody(purging).await.expect_err("no id");
            assert_eq!(error.to_string(), EditDishError::NoId.to_string());
            assert_eq!(days_in_the_way(&error), None);
        }
    })
    .await;
}

#[tokio::test]
async fn live_days_refuse_a_delete_and_any_day_refuses_a_purge_by_date_and_number() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_dish(db, "Gulyásleves").await;
        let other = new_dish(db, "Lencsefőzelék").await;
        // Seven days, written out of date order, and one of another dish.
        let mut day_ids = Vec::new();
        for date in [
            "2026-09-01",
            "2026-12-14",
            "2027-01-04",
            "2026-10-24",
            "2026-03-30",
            "2026-11-02",
            "2025-05-20",
        ] {
            day_ids.push(new_day(db, date, &[id, other]).await);
        }
        new_day(db, "2027-02-01", &[other]).await;
        let before = totals(db).await;

        // The latest five are named, by date: the stored instants are the
        // Budapest midnights, in summer and in winter time.
        let latest = [
            "2027. 01. 04.",
            "2026. 12. 14.",
            "2026. 11. 02.",
            "2026. 10. 24.",
            "2026. 09. 01.",
        ];
        assert_eq!(refusal(delete(db, id).await), days(7, &latest));
        assert_eq!(totals(db).await, before, "a refused delete writes nothing");
        Model::find_live_by_id(db, id).await.expect("still live");

        // A day in the trash keeps no dish from the trash.
        for &day in &day_ids[1..] {
            trash_day(db, day).await;
        }
        assert_eq!(refusal(delete(db, id).await), days(1, &["2026. 09. 01."]));
        trash_day(db, day_ids[0]).await;
        delete(db, id).await.expect("no live day is left");

        // It does keep it from being deleted for good, the days in the trash
        // named as the live ones were, and a live day of the same date as
        // one in the trash beside it.
        let again = new_day(db, "2027-01-04", &[id]).await;
        let before = totals(db).await;
        assert_eq!(
            refusal(purge(db, id).await),
            days(
                8,
                &[
                    "2027. 01. 04.",
                    "2027. 01. 04.",
                    "2026. 12. 14.",
                    "2026. 11. 02.",
                    "2026. 10. 24.",
                ]
            )
        );
        assert_eq!(totals(db).await, before, "a refused purge writes nothing");
        // Only the days whose links name the dish count: those that keep the
        // other dish alone, and the other dish's own day, are no reason.
        sql(
            db,
            &format!(
                "DELETE FROM canteen_day_dishes WHERE dish_id = {id} AND canteen_day_id <> {again}"
            ),
        )
        .await;
        assert_eq!(refusal(purge(db, id).await), days(1, &["2027. 01. 04."]));
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");
        // The purge of a day removes its links (`ON DELETE CASCADE`), and
        // then nothing holds the dish.
        sql(db, &format!("DELETE FROM canteen_days WHERE id = {again}")).await;
        purge(db, id).await.expect("no day is left");
        // The state is asked first: a live dish is not found by a purge.
        let live = purge(db, other).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");
    })
    .await;
}

#[tokio::test]
async fn a_restore_is_never_refused_by_the_days_or_by_a_name() {
    // A dish refers to no other record, and names are not unique (DSH-03).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_dish(db, "Gulyásleves").await;
        let day = new_day(db, "2026-09-01", &[id]).await;
        trash_day(db, day).await;
        delete(db, id).await.expect("only a trashed day uses it");
        let namesake = new_dish(db, "Gulyásleves").await;
        let restored = restore(db, id).await.expect("restored");
        assert_eq!(restored.name, "Gulyásleves");
        assert!(restored.deleted_at.is_none());
        Model::find_live_by_id(db, namesake)
            .await
            .expect("live too");
        // A restore of a live dish is not found.
        let live = restore(db, id).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");
    })
    .await;
}

#[tokio::test]
async fn a_delete_waits_for_a_day_save_that_holds_the_dish_and_is_then_refused() {
    // The sessions start under `REPEATABLE READ`, as a setting of the server,
    // the database or the role may make them: the delete's read after its
    // lock would then keep the snapshot taken before the save committed, and
    // miss its day. The step's own `READ COMMITTED` (`begin_trash_step`)
    // sees it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_dish(db, "Gulyásleves").await;
        let other = new_dish(db, "Palacsinta").await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let save = pool.begin().await.expect("begin the save");
            canteen_days::Model::create(&save, Actor::System, &day_input(&[id, other]), None)
                .await
                .expect("both dishes are live");
            let (outcome, ()) = tokio::join!(delete(&pool, id), commit_once_one_waits(db, save));
            assert_eq!(refusal(outcome), days(1, &["2026. 09. 01."]));
        })
        .await;
        Model::find_live_by_id(db, id).await.expect("still live");
    })
    .await;
}

#[tokio::test]
async fn a_day_save_that_waited_for_a_delete_finds_no_live_dish() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_dish(db, "Gulyásleves").await;
        let other = new_dish(db, "Palacsinta").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_trash_step(&pool).await.expect("begin the delete");
            dish(id)
                .move_to_trash(&first, Actor::System, None)
                .await
                .expect("no day uses the dish yet");
            // The dish in the trash is in the second slot, so a refusal there
            // also shows that the first, `other`, was found live.
            let save = async {
                let txn = pool.begin().await.expect("begin the save");
                let outcome = canteen_days::Model::create(
                    &txn,
                    Actor::System,
                    &day_input(&[other, id]),
                    None,
                )
                .await;
                // Committed all the same, to show that the refusal wrote nothing.
                txn.commit().await.expect("commit the save");
                outcome
            };
            let (outcome, ()) = tokio::join!(save, commit_once_one_waits(db, first));
            assert_eq!(
                refused_field(&outcome.expect_err("the dish in the trash is not live")),
                Some(FieldError::new("dish_ids.1", FieldRule::UnavailableRecord)),
                "only the dish in the trash is not live"
            );
        })
        .await;
        Model::find_trashed_by_id(db, id)
            .await
            .expect("in the trash");
        let count: i64 = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT count(*) FROM canteen_days",
            ))
            .await
            .expect("count")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
        assert_eq!(count, 0, "the refused save wrote no day");
    })
    .await;
}

#[tokio::test]
async fn a_purge_waits_for_a_link_to_the_dish_and_is_then_refused() {
    // A link to a dish in the trash is only ever a day's in the trash (a
    // day's restore will refuse a dish in the trash, ADR 0011 §3). The
    // foreign key check of its write holds the dish's row, which the purge's
    // lock waits for; the purge then sees the link.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_dish(db, "Gulyásleves").await;
        delete(db, id).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let write = pool.begin().await.expect("begin the write");
            let day = new_day(&write, "2026-09-01", &[id]).await;
            trash_day(&write, day).await;
            let (outcome, ()) = tokio::join!(purge(&pool, id), commit_once_one_waits(db, write));
            assert_eq!(refusal(outcome), days(1, &["2026. 09. 01."]));
        })
        .await;
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn of_a_restore_and_a_purge_at_the_same_time_only_the_first_happens() {
    // The purge locks the trashed row before it reads the days, so a
    // restore, after which a day could use the dish again, and a purge never
    // both go through.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let restored = new_dish(db, "Gulyásleves").await;
        let purged = new_dish(db, "Palacsinta").await;
        delete(db, restored).await.expect("trashed");
        delete(db, purged).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_trash_step(&pool).await.expect("begin the restore");
            dish(restored)
                .restore(&first, Actor::System, None)
                .await
                .expect("restored");
            let (outcome, ()) =
                tokio::join!(purge(&pool, restored), commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a purge after the restore: {outcome:?}"
            );

            let first = begin_trash_step(&pool).await.expect("begin the purge");
            dish(purged)
                .purge(&first, Actor::System, None)
                .await
                .expect("purged");
            let (outcome, ()) =
                tokio::join!(restore(&pool, purged), commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a restore after the purge: {outcome:?}"
            );
        })
        .await;
        // The restored dish kept its history, the purged one has none.
        Model::find_live_by_id(db, restored).await.expect("live");
        for (id, expected) in [(restored, 1), (purged, 0)] {
            let left = revisions::Model::for_record(db, "dishes", id)
                .await
                .expect("revisions");
            assert_eq!(left.len(), expected, "{id}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_list_of_the_trash_shows_the_trashed_dishes_by_name_with_who_deleted_them() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let secretary =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let soup = new_dish(db, "Zöldborsóleves").await;
        let cake = new_dish(db, "Almás pite").await;
        let live = new_dish(db, "Bableves").await;
        delete_as(db, Actor::User(secretary.id), soup)
            .await
            .expect("trashed");
        delete(db, cake).await.expect("trashed");
        let page = async |params: &str| {
            let query = parse(&LIST, Some(params)).expect("valid");
            let live = Model::list_live_page(db, &query).await.expect("a page");
            assert!(live.rows.iter().all(|row| row.deleted_at.is_none()));
            Model::list_trashed_page(db, &query).await.expect("a page")
        };

        // By name in the Hungarian alphabet, as the live list orders them.
        let trashed = page("trashed=true").await;
        assert_eq!(trashed.total, 2);
        let rows: Vec<_> = trashed
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, deletion.by.clone()))
            .collect();
        let by_secretary = ShownActor::User {
            name: secretary.name.clone(),
            active: true,
        };
        assert_eq!(rows, [(cake, ShownActor::System), (soup, by_secretary)]);
        for (row, deletion) in &trashed.rows {
            assert_eq!(row.deleted_at, Some(deletion.at), "{}", row.name);
        }
        assert!(trashed.rows.iter().all(|(row, _)| row.id != live));

        // The search and the sorts of the live list.
        let searched = page("trashed=true&q=zoldborso").await;
        let ids: Vec<_> = searched.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!((ids, searched.total), (vec![soup], 1));
        let descending = page("trashed=true&sort=name&order=DESC").await;
        let ids: Vec<_> = descending.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!(ids, [soup, cake]);
    })
    .await;
}
