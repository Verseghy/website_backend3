//! The trash of the `canteen_days` model (parity CAN-01, CAN-04, NEW-05; ADR
//! 0011 §3, §5, §6, ADR 0018 §4.1): `ActiveModel::move_to_trash`, `restore`
//! and `purge` pass every check of the trash helper
//! (`tests/support/trash.rs`) for a user and for the system, with entries
//! that carry the calendar day; a delete frees the date, which a new day may
//! take, and the restore of the trashed day is then refused with the date of
//! its locked row, writing nothing, until the date is free again; a restore
//! is refused while a dish of the day is in the trash, naming those dishes
//! in slot order, before any write, and brings a legacy day without 2 or 3
//! dishes back as it was, from the trash and as the undo of its delete
//! (research: DECISIONS R66 (D305)); a restore that meets the
//! date in another save's uncommitted row waits for its outcome; a restore
//! and a dish's delete run one after the other, each refusing what the other
//! committed, also where the sessions start under `REPEATABLE READ`; of a
//! restore and a purge at the same time only the first happens; a purge
//! removes the day's links and revisions and leaves its dishes; and the list
//! of the trash. Every name is invented.
//!
//! The steps run as the handlers run them, in a transaction from
//! `begin_trash_step`. The dish deletes are the real ones,
//! `dishes::ActiveModel::move_to_trash`, so that the tests hold the restore
//! to the lock that a dish's delete takes. A day of the legacy import that
//! breaks the rule of 2 or 3 dishes (data-migration.md §8, D7) is written in
//! SQL, since no save writes one.

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        canteen::{LIST, RestoreRefusal},
        history::ShownActor,
        list_query::parse,
        trash::Dependents,
    },
    models::{
        activity_log, canteen_day_dishes,
        canteen_days::{
            ActiveModel, EditCanteenDayError, Model, begin_trash_step, restore_refusal,
        },
        dishes::{self, days_in_the_way},
        revisions,
    },
};
use chrono::NaiveDate;
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, QueryFilter, QueryOrder, Statement, TransactionTrait,
};

use super::canteen_days_write::{CanteenDaySaves, create, input, three_dishes, totals};
use crate::support::{
    admin_probe::account_with,
    concurrent::{
        commit_once_one_waits, default_isolation_level, until_one_waits, with_second_pool,
    },
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// A calendar day; panics on an impossible one.
fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("a calendar day")
}

/// Day `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn day(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for CanteenDaySaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        day(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        day(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for CanteenDaySaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        day(id).purge(txn, actor, None).await.map(|_| ())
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

/// Moves day `id` to the trash as `actor`.
async fn delete_as(db: &DatabaseConnection, actor: Actor, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        day(id).move_to_trash(txn, actor, None).await
    })
    .await
}

/// Moves day `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    delete_as(db, Actor::System, id).await
}

/// Brings day `id` back as the system.
async fn restore(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        day(id).restore(txn, Actor::System, None).await
    })
    .await
}

/// Deletes day `id` for good as the system.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        day(id).purge(txn, Actor::System, None).await
    })
    .await
}

/// Moves dish `id` to the trash as the system, through the dishes' own step
/// in a transaction of its own.
async fn delete_dish(db: &DatabaseConnection, id: i64) -> ModelResult<dishes::Model> {
    let txn = dishes::begin_trash_step(db).await.expect("begin");
    end(txn, async |txn| {
        dishes::ActiveModel {
            id: ActiveValue::Unchanged(id),
            ..Default::default()
        }
        .move_to_trash(txn, Actor::System, None)
        .await
    })
    .await
}

/// Creates the live day on `on` with `dishes` in its first slots, as the
/// system, and returns its id.
async fn new_day(db: &DatabaseConnection, on: NaiveDate, dishes: &[i64]) -> i64 {
    let slots: Vec<Option<i64>> = dishes.iter().copied().map(Some).collect();
    create(db, Actor::System, on, &slots).await.id
}

/// Runs `sql`, panicking on an error.
async fn sql<C: ConnectionTrait>(db: &C, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Inserts a canteen day in the trash on `on`, at its Budapest midnight,
/// with `dish_ids` in its slots in their order, and returns its id: a day of
/// the legacy import, which may hold fewer than 2 dishes (data-migration.md
/// §8, D7). A fixed instant keeps the tests off the database's clock.
async fn legacy_trashed_day(db: &DatabaseConnection, on: NaiveDate, dish_ids: &[i64]) -> i64 {
    legacy_day(db, on, dish_ids, "TIMESTAMPTZ '2026-12-11 08:00:00+00'").await
}

/// Inserts a live canteen day of the legacy import on `on`, as
/// [`legacy_trashed_day`] does, and returns its id.
async fn legacy_live_day(db: &DatabaseConnection, on: NaiveDate, dish_ids: &[i64]) -> i64 {
    legacy_day(db, on, dish_ids, "NULL").await
}

/// Inserts a canteen day on `on` with `dish_ids` in its slots, whose
/// `deleted_at` is the SQL `deleted_at`, and returns its id. No save writes
/// such a day, so it is written in SQL, as the import writes it.
async fn legacy_day(
    db: &DatabaseConnection,
    on: NaiveDate,
    dish_ids: &[i64],
    deleted_at: &str,
) -> i64 {
    let insert = format!(
        "INSERT INTO canteen_days (date, deleted_at) \
         VALUES (TIMESTAMP '{on} 00:00' AT TIME ZONE 'Europe/Budapest', \
         {deleted_at}) RETURNING id"
    );
    let id: i64 = db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, insert))
        .await
        .unwrap_or_else(|error| panic!("{on}: {error}"))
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

/// The refusal that `outcome`'s restore met in the day's dishes.
fn refusal<T: std::fmt::Debug>(outcome: ModelResult<T>) -> RestoreRefusal {
    let error = outcome.expect_err("the dishes refuse the restore");
    restore_refusal(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone()
}

/// The refusal of dishes in the trash, `names` in slot order.
fn trashed(names: &[&str]) -> RestoreRefusal {
    RestoreRefusal::DishesTrashed {
        dishes: Dependents {
            total: i64::try_from(names.len()).expect("a few"),
            names: names.iter().map(|&name| name.to_owned()).collect(),
        },
    }
}

/// Asserts that `outcome` is the refusal of a date that another live day
/// has, naming `on`, the date of the restored day's row.
fn assert_date_taken<T: std::fmt::Debug>(outcome: &ModelResult<T>, on: NaiveDate) {
    let Err(error) = outcome else {
        panic!("the date is taken: {outcome:?}");
    };
    assert_eq!(
        restore_refusal(error),
        Some(&RestoreRefusal::DateTaken { date: on }),
        "the date is taken: {error}"
    );
}

#[tokio::test]
async fn the_canteen_day_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let user = Actor::User(editor.id);
        let saves = CanteenDaySaves::new(three_dishes(&ctx.db).await);
        assert_trash(&ctx.db, &saves, Actor::System, user).await;
        assert_trash(&ctx.db, &saves, user, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let id = new_day(db, date(2026, 9, 1), &[main, soup, dessert]).await;
        let trashed = Model::find_trashed_by_id(db, id).await;
        assert!(matches!(trashed, Err(ModelError::EntityNotFound)));
        let row = Model::find_trashed_row_by_id(db, id).await;
        assert!(matches!(row, Err(ModelError::EntityNotFound)), "{row:?}");
        let live = Model::find_live_row_by_id(db, id).await.expect("live");

        delete(db, id).await.expect("trashed");
        Model::find_trashed_by_id(db, id).await.expect("trashed");
        // The trashed day keeps its dishes in their slots, as the live one
        // had them.
        let row = Model::find_trashed_row_by_id(db, id)
            .await
            .expect("trashed");
        assert_eq!(row, live);
        assert_eq!(row.dish_ids, [main, soup, dessert]);
        for missing in [
            Model::find_live_by_id(db, id).await.map(|_| ()),
            Model::find_live_row_by_id(db, id).await.map(|_| ()),
        ] {
            assert!(
                matches!(missing, Err(ModelError::EntityNotFound)),
                "{missing:?}"
            );
        }

        for step in ["delete", "restore", "purge"] {
            let outcome = run_step(db, async |txn| {
                let nobody = ActiveModel::default();
                match step {
                    "delete" => nobody.move_to_trash(txn, Actor::System, None).await,
                    "restore" => nobody.restore(txn, Actor::System, None).await,
                    _ => nobody.purge(txn, Actor::System, None).await,
                }
            })
            .await;
            let error = outcome.expect_err("no id");
            assert_eq!(
                error.to_string(),
                EditCanteenDayError::NoId.to_string(),
                "{step}"
            );
            assert_eq!(restore_refusal(&error), None, "{step}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_delete_frees_the_date_and_the_restore_waits_until_it_is_free_again() {
    // ADR 0018 §4.1: "re-entering a deleted day is normal", and "restoring a
    // day whose date is taken is refused".
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let on = date(2026, 10, 24);
        let first = new_day(db, on, &[soup, main, dessert]).await;
        delete(db, first).await.expect("trashed");
        // The date is free: a new day takes it, with other dishes.
        let again = new_day(db, on, &[main, dessert]).await;
        let before = totals(db).await;
        let outcome = restore(db, first).await;
        assert_date_taken(&outcome, on);
        assert_eq!(totals(db).await, before, "a refused restore writes nothing");
        Model::find_trashed_by_id(db, first)
            .await
            .expect("still in the trash");

        // Once the new day is in the trash too, the first comes back with
        // its own dishes, and the second's restore is refused in turn.
        delete(db, again).await.expect("trashed");
        let restored = restore(db, first).await.expect("the date is free");
        assert!(restored.deleted_at.is_none());
        assert_eq!(
            canteen_day_dishes::Model::dish_ids(db, first)
                .await
                .expect("links"),
            [soup, main, dessert]
        );
        assert_date_taken(&restore(db, again).await, on);
        // Two days in the trash may share their date.
        delete(db, first).await.expect("trashed");
        for id in [first, again] {
            Model::find_trashed_by_id(db, id)
                .await
                .expect("in the trash");
        }
    })
    .await;
}

#[tokio::test]
async fn a_restore_is_refused_while_a_dish_of_the_day_is_in_the_trash() {
    // ADR 0011 §3: a restore never brings back a day that depends on a row in
    // the trash; ADR 0018 §4.1: a live day holds 2 or 3 live dishes.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        // The dessert in the first slot: the refusal names slot order.
        let id = new_day(db, date(2026, 9, 1), &[dessert, main, soup]).await;
        delete(db, id).await.expect("trashed");
        // The day is in the trash, so nothing holds its dishes.
        delete_dish(db, soup).await.expect("no live day uses it");
        delete_dish(db, dessert).await.expect("no live day uses it");
        let before = totals(db).await;
        assert_eq!(
            refusal(restore(db, id).await),
            trashed(&["Almás pite", "Paradicsomleves"])
        );
        assert_eq!(totals(db).await, before, "a refused restore writes nothing");

        // The dishes come back first, and then the day.
        for dish in [soup, dessert] {
            run_step(db, async |txn| {
                dishes::ActiveModel {
                    id: ActiveValue::Unchanged(dish),
                    ..Default::default()
                }
                .restore(txn, Actor::System, None)
                .await
            })
            .await
            .expect("restored");
        }
        restore(db, id).await.expect("every dish is live");
    })
    .await;
}

/// The ids of day `id`'s dishes as stored, in slot order.
async fn stored_dishes(db: &DatabaseConnection, id: i64) -> Vec<i64> {
    canteen_day_dishes::Model::dish_ids(db, id)
        .await
        .expect("read the links")
}

#[tokio::test]
async fn a_legacy_day_without_two_or_three_dishes_comes_back_as_it_was() {
    // Research: DECISIONS R66 (D305), "Restore it as it was": a restore does
    // not count the dishes, so the days that the import keeps with none or
    // one (data-migration.md §8, D7) come back from the trash and as the
    // undo of their delete, with the dishes they had. No stored day holds
    // four: the CHECK `canteen_day_dishes_position_slot` allows three slots,
    // so the domain's tests cover that count.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let one = legacy_trashed_day(db, date(2018, 3, 5), &[soup]).await;
        let none = legacy_trashed_day(db, date(2018, 3, 6), &[]).await;
        assert_eq!(restore(db, one).await.expect("one dish").id, one);
        assert_eq!(restore(db, none).await.expect("no dish").id, none);
        // A delete and its undo, as „Visszavonás” takes them, of a day that
        // the import wrote live.
        let live = legacy_live_day(db, date(2018, 3, 7), &[main]).await;
        for id in [one, none, live] {
            delete(db, id).await.expect("trashed");
            restore(db, id).await.expect("undone");
            Model::find_live_by_id(db, id).await.expect("live again");
        }
        assert_eq!(stored_dishes(db, one).await, [soup]);
        assert_eq!(stored_dishes(db, none).await, Vec::<i64>::new());
        assert_eq!(stored_dishes(db, live).await, [main]);
        let entries: Vec<Action> = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("canteen_days"))
            .filter(activity_log::Column::EntityId.eq(live))
            .order_by_asc(activity_log::Column::Id)
            .all(db)
            .await
            .expect("read the entries")
            .into_iter()
            .map(|entry| entry.action().expect("an action"))
            .collect();
        assert_eq!(entries, [Action::Delete, Action::Restore]);

        // A dish in the trash still refuses such a day (ADR 0011 §3).
        delete(db, one).await.expect("trashed");
        delete_dish(db, soup).await.expect("no live day uses it");
        let before = totals(db).await;
        assert_eq!(
            refusal(restore(db, one).await),
            trashed(&["Paradicsomleves"])
        );
        assert_eq!(totals(db).await, before, "a refused restore writes nothing");
        // And another live day on its date (ADR 0018 §4.1).
        delete(db, live).await.expect("trashed");
        new_day(db, date(2018, 3, 7), &[main, dessert]).await;
        let outcome = restore(db, live).await;
        assert_date_taken(&outcome, date(2018, 3, 7));
    })
    .await;
}

#[tokio::test]
async fn a_restore_that_meets_an_uncommitted_day_on_its_date_waits_for_its_outcome() {
    // Recipe 12 step 7 of the project skill: the index decides once the
    // other save has ended, so a rollback frees the date and a commit takes
    // it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let on = date(2026, 11, 2);
        let id = new_day(db, on, &[soup, main, dessert]).await;
        delete(db, id).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for commits in [false, true] {
                let other = pool.begin().await.expect("begin the save");
                Model::create(
                    &other,
                    Actor::System,
                    &input(on, &[Some(main), Some(dessert)]),
                    None,
                )
                .await
                .expect("the date is free");
                let (outcome, ()) = tokio::join!(restore(&pool, id), async {
                    until_one_waits(db).await;
                    if commits {
                        other.commit().await.expect("commit the save");
                    } else {
                        other.rollback().await.expect("roll the save back");
                    }
                });
                if commits {
                    assert_date_taken(&outcome, on);
                } else {
                    outcome.expect("the rolled back save left the date free");
                    // In the trash again for the second round.
                    delete(&pool, id).await.expect("trashed");
                }
            }
        })
        .await;
        Model::find_trashed_by_id(db, id)
            .await
            .expect("in the trash");
    })
    .await;
}

#[tokio::test]
async fn a_restore_that_waits_for_a_dish_delete_finds_the_dish_in_the_trash() {
    // The sessions start under `REPEATABLE READ`, as a setting of the server,
    // the database or the role may make them: the restore's lock on a dish
    // that the delete changed would then fail on a serialization error. The
    // step's own `READ COMMITTED` (`begin_trash_step`) reads the dish as the
    // delete left it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let id = new_day(db, date(2026, 9, 1), &[soup, main, dessert]).await;
        delete(db, id).await.expect("trashed");
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = dishes::begin_trash_step(&pool)
                .await
                .expect("begin the delete");
            dishes::ActiveModel {
                id: ActiveValue::Unchanged(main),
                ..Default::default()
            }
            .move_to_trash(&first, Actor::System, None)
            .await
            .expect("only a day in the trash uses it");
            let (outcome, ()) = tokio::join!(restore(&pool, id), commit_once_one_waits(db, first));
            assert_eq!(refusal(outcome), trashed(&["Rakott krumpli"]));
        })
        .await;
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn a_dish_delete_that_waits_for_a_restore_finds_the_live_day() {
    // The restore holds the day's dishes `FOR SHARE` until it ends, so the
    // dish's delete waits and then reads the restored day among the live
    // ones (the dishes' refusal, `dish.has_live_days`), also under
    // `REPEATABLE READ`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let id = new_day(db, date(2026, 9, 1), &[soup, main, dessert]).await;
        delete(db, id).await.expect("trashed");
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_trash_step(&pool).await.expect("begin the restore");
            day(id)
                .restore(&first, Actor::System, None)
                .await
                .expect("every dish is live");
            let (outcome, ()) = tokio::join!(
                delete_dish(&pool, dessert),
                commit_once_one_waits(db, first)
            );
            let error = outcome.expect_err("the restored day uses the dish");
            assert_eq!(
                days_in_the_way(&error),
                Some(&Dependents {
                    total: 1,
                    names: vec!["2026. 09. 01.".to_owned()],
                }),
                "{error}"
            );
        })
        .await;
        Model::find_live_by_id(db, id).await.expect("live");
        dishes::Model::find_live_by_id(db, dessert)
            .await
            .expect("still live");
    })
    .await;
}

#[tokio::test]
async fn of_a_restore_and_a_purge_at_the_same_time_only_the_first_happens() {
    // The restore locks the trashed row first, and the purge's `DELETE`
    // matches only a row in the trash, so the two never both go through.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let restored = new_day(db, date(2026, 9, 1), &[soup, main, dessert]).await;
        let purged = new_day(db, date(2026, 9, 2), &[soup, main]).await;
        delete(db, restored).await.expect("trashed");
        delete(db, purged).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_trash_step(&pool).await.expect("begin the restore");
            day(restored)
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
            day(purged)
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
        // The restored day kept its history, the purged one has none.
        Model::find_live_by_id(db, restored).await.expect("live");
        for (id, expected) in [(restored, 1), (purged, 0)] {
            let left = revisions::Model::for_record(db, "canteen_days", id)
                .await
                .expect("revisions");
            assert_eq!(left.len(), expected, "{id}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_purge_removes_the_links_and_the_revisions_and_keeps_the_dishes_and_the_label() {
    // ADR 0011 §6: the row, its canteen_day_dishes rows and its revisions.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let id = new_day(db, date(2026, 12, 14), &[soup, main, dessert]).await;
        let other = new_day(db, date(2026, 12, 15), &[soup, main]).await;
        delete(db, id).await.expect("trashed");
        let purged = purge(db, id).await.expect("purged");
        assert_eq!(purged.id, id);
        assert_eq!(
            canteen_day_dishes::Model::dish_ids(db, id)
                .await
                .expect("links"),
            Vec::<i64>::new()
        );
        let left = revisions::Model::for_record(db, "canteen_days", id)
            .await
            .expect("revisions");
        assert!(left.is_empty(), "{left:?}");
        // The other day keeps its links, and every dish stays live.
        assert_eq!(
            canteen_day_dishes::Model::dish_ids(db, other)
                .await
                .expect("links"),
            [soup, main]
        );
        for dish in [soup, main, dessert] {
            dishes::Model::find_live_by_id(db, dish)
                .await
                .expect("live");
        }
        // The purge entry keeps the calendar day (ADR 0011 §5).
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("canteen_days"))
            .filter(activity_log::Column::EntityId.eq(id))
            .order_by_desc(activity_log::Column::Id)
            .one(db)
            .await
            .expect("read")
            .expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Purge));
        assert_eq!(entry.label.as_deref(), Some("2026-12-14"));
        // A dish that only the purged day used may now be deleted for good.
        delete_dish(db, dessert).await.expect("no day uses it");
        run_step(db, async |txn| {
            dishes::ActiveModel {
                id: ActiveValue::Unchanged(dessert),
                ..Default::default()
            }
            .purge(txn, Actor::System, None)
            .await
        })
        .await
        .expect("no day is left");
    })
    .await;
}

#[tokio::test]
async fn the_list_of_the_trash_shows_the_trashed_days_by_date_with_who_deleted_them() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let secretary =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let [soup, main, dessert] = three_dishes(db).await;
        let older = new_day(db, date(2026, 3, 30), &[soup, main]).await;
        let newer = new_day(db, date(2027, 1, 4), &[dessert, soup, main]).await;
        let live = new_day(db, date(2026, 10, 24), &[main, soup]).await;
        delete_as(db, Actor::User(secretary.id), older)
            .await
            .expect("trashed");
        delete(db, newer).await.expect("trashed");
        // A dish in the trash is listed at its slot too: the list shows what
        // a restore would bring back.
        delete_dish(db, dessert).await.expect("no live day uses it");
        let page = async |params: &str| {
            let query = parse(&LIST, Some(params)).expect("valid");
            let live_page = Model::list_live_page(db, &query).await.expect("a page");
            assert!(
                live_page
                    .rows
                    .iter()
                    .all(|row| row.id != older && row.id != newer)
            );
            Model::list_trashed_page(db, &query).await.expect("a page")
        };

        // By date, the latest first, as the live list orders them.
        let trashed = page("trashed=true").await;
        assert_eq!(trashed.total, 2);
        let rows: Vec<_> = trashed
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, row.dish_ids.clone(), deletion.by.clone()))
            .collect();
        let by_secretary = ShownActor::User {
            name: secretary.name.clone(),
            active: true,
        };
        assert_eq!(
            rows,
            [
                (newer, vec![dessert, soup, main], ShownActor::System),
                (older, vec![soup, main], by_secretary),
            ]
        );
        assert!(trashed.rows.iter().all(|(row, _)| row.id != live));
        let ascending = page("trashed=true&sort=date&order=ASC").await;
        let ids: Vec<_> = ascending.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!(ids, [older, newer]);
        let named = page(&format!("trashed=true&id={live}&id={older}")).await;
        let ids: Vec<_> = named.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!((ids, named.total), (vec![older], 1));
    })
    .await;
}
