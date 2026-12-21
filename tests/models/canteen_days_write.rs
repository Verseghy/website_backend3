//! The canteen day writes of the `canteen_days` model (parity CAN-02,
//! NEW-06; ADR 0011 §2-§7, ADR 0018 §4.1, §4.4, §4.5): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system; a create
//! stores the day at its Budapest midnight with its dishes in slot order,
//! empty slots skipped, and its revision and entry labelled with the day, as
//! the trash's label in SQL labels it too; the slot order survives an edit
//! that changes only the order, which still moves the version, and a revert
//! to an earlier revision; a date that another live day has is
//! `EntityAlreadyExists`, one of a trashed day is free, and a save that meets
//! the date in another save's uncommitted row waits for its outcome (recipe
//! 12 step 7 of the project skill); a dish that is missing or in the trash
//! is refused at its slot, also one that the day already had, since a live
//! day holds 2 or 3 live dishes (ADR 0018 §4.4, §4.5), and one that goes
//! while the save waits for it too; the save's dishes stay locked against a
//! move to the trash until it ends; an edit of a missing or trashed day is
//! `EntityNotFound`, and one without an id `NoId`; and the join table never
//! takes more than three dishes. Days and dishes are written through the
//! models, so the identity hands out the ids; every name is invented.

use std::sync::atomic::{AtomicI64, Ordering};

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        canteen::{CanteenDayInput, CanteenDayRevision},
        dishes::{DishCourse, DishInput},
        input::{FieldError, FieldRule},
        revision::Reason,
    },
    models::{
        activity_log, canteen_day_dishes,
        canteen_days::{ActiveModel, Column, EditCanteenDayError, Entity, Model},
        dishes,
        revisions::{self, refused_field},
        trash::Trashable,
    },
};
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Statement,
    TransactionTrait, sea_query::Expr,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, until_one_waits, with_second_pool},
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// A calendar day; panics on an impossible one.
fn day(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("a calendar day")
}

/// The checked input of `date` and the three `slots`; panics on a refusal.
///
/// - `date`: the day.
/// - `slots`: the slots as the form sends them, `None` for an empty one.
pub fn input(date: NaiveDate, slots: &[Option<i64>]) -> CanteenDayInput {
    CanteenDayInput::check(Some(date), slots)
        .unwrap_or_else(|error| panic!("{date} {slots:?}: {error}"))
}

/// Creates and commits a live dish as the system, and returns its id.
///
/// - `db`: the test's database.
/// - `name`: its name.
/// - `course`: its course.
async fn dish(db: &DatabaseConnection, name: &str, course: DishCourse) -> i64 {
    let txn = db.begin().await.expect("begin");
    let checked = DishInput::check(name, Some(course)).expect("a dish");
    let dish = dishes::Model::create(&txn, Actor::System, &checked, None)
        .await
        .unwrap_or_else(|error| panic!("create {name}: {error}"));
    txn.commit().await.expect("commit");
    dish.id
}

/// Three live dishes, one of each course: a soup, a main dish and a dessert.
pub async fn three_dishes(db: &DatabaseConnection) -> [i64; 3] {
    [
        dish(db, "Paradicsomleves", DishCourse::Soup).await,
        dish(db, "Rakott krumpli", DishCourse::MainDish).await,
        dish(db, "Almás pite", DishCourse::Dessert).await,
    ]
}

/// Moves `table`'s row `id` to the trash, at a fixed instant.
async fn trash(db: &DatabaseConnection, table: &str, id: i64) {
    let sql = format!(
        "UPDATE {table} SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = {id}"
    );
    db.execute_unprepared(&sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The number of rows of `table`.
async fn count(db: &DatabaseConnection, table: &str) -> i64 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT count(*) FROM {table}"),
    ))
    .await
    .expect("count")
    .expect("one row")
    .try_get_by_index(0)
    .expect("a count")
}

/// Whether another session could take `lock` on dish `id` now: 1 when it
/// could, 0 while a transaction holds a lock that conflicts with it
/// (`SKIP LOCKED` leaves such a row out instead of waiting).
///
/// - `db`: the test's database; the probe runs outside the save's session.
/// - `id`: the dish.
/// - `lock`: the locking clause, such as `FOR SHARE`.
pub async fn lockable(db: &DatabaseConnection, id: i64, lock: &str) -> i64 {
    let sql = format!(
        "SELECT count(*) FROM (SELECT id FROM dishes WHERE id = {id} {lock} SKIP LOCKED) row"
    );
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// The number of days, links, revisions and activity entries, to show that
/// a refused save wrote none.
pub async fn totals(db: &DatabaseConnection) -> [i64; 4] {
    [
        count(db, "canteen_days").await,
        count(db, "canteen_day_dishes").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    ]
}

/// The links of day `id` as stored: each dish with its position, by
/// position.
async fn links(db: &DatabaseConnection, id: i64) -> Vec<(i64, i16)> {
    canteen_day_dishes::Entity::find()
        .filter(canteen_day_dishes::Column::CanteenDayId.eq(id))
        .order_by_asc(canteen_day_dishes::Column::Position)
        .all(db)
        .await
        .expect("read the links")
        .into_iter()
        .map(|link| (link.dish_id, link.position))
        .collect()
}

/// Creates and commits a canteen day as `actor`, and returns the stored row.
///
/// - `db`: the test's database.
/// - `actor`: who creates it.
/// - `date`: its day.
/// - `slots`: its slots.
pub async fn create(
    db: &DatabaseConnection,
    actor: Actor,
    date: NaiveDate,
    slots: &[Option<i64>],
) -> Model {
    let txn = db.begin().await.expect("begin");
    let saved = Model::create(&txn, actor, &input(date, slots), None)
        .await
        .unwrap_or_else(|error| panic!("create {date}: {error}"));
    txn.commit().await.expect("commit");
    saved
}

/// Edits and commits live day `id` as `actor`, and returns the stored row.
///
/// - `db`: the test's database.
/// - `actor`: who saves it.
/// - `id`: the day.
/// - `next`: the checked save.
/// - `revert_of`: the revision that the save was loaded from, if any.
async fn edit(
    db: &DatabaseConnection,
    actor: Actor,
    id: i64,
    next: &CanteenDayInput,
    revert_of: Option<i32>,
) -> Model {
    let txn = db.begin().await.expect("begin");
    let saved = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, actor, next, revert_of, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"));
    txn.commit().await.expect("commit");
    saved
}

/// Runs `save` in a transaction of its own, rolls it back, and returns its
/// outcome: for the refusals.
async fn refused_save<F>(db: &DatabaseConnection, save: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = save(&txn).await;
    txn.rollback().await.expect("roll back");
    outcome
}

/// An edit of day `id` with `next`, in a transaction that is rolled back.
async fn refused_edit(
    db: &DatabaseConnection,
    id: i64,
    next: &CanteenDayInput,
) -> ModelResult<Model> {
    refused_save(db, async |txn| {
        ActiveModel {
            id: ActiveValue::Unchanged(id),
            ..Default::default()
        }
        .edit(txn, Actor::System, next, None, None)
        .await
    })
    .await
}

/// The `changed_fields` of the newest entry of day `id`.
async fn latest_changed_fields(db: &DatabaseConnection, id: i64) -> Option<serde_json::Value> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("canteen_days"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read")
        .expect("the latest entry")
        .details
        .and_then(|details| details.get(CHANGED_FIELDS_KEY).cloned())
}

/// The canteen days under the safety-net helper: each create and each update
/// takes the next unused day, so that no two live days share one, and each
/// update moves the first dish to the last slot, so that the date and the
/// dishes change on every call.
pub struct CanteenDaySaves {
    /// The three dishes that every day names.
    dishes: [i64; 3],
    /// How many days the saves have taken so far.
    taken: AtomicI64,
}

impl CanteenDaySaves {
    /// The saves of days with `dishes`.
    pub const fn new(dishes: [i64; 3]) -> Self {
        Self {
            dishes,
            taken: AtomicI64::new(0),
        }
    }

    /// The next unused day, from 2030-01-01 on.
    fn next_day(&self) -> NaiveDate {
        day(2030, 1, 1) + TimeDelta::days(self.taken.fetch_add(1, Ordering::Relaxed))
    }
}

impl SafetyNetEntity for CanteenDaySaves {
    type Snapshot = CanteenDayRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let [soup, main, dessert] = self.dishes;
        Model::create(
            txn,
            actor,
            &input(self.next_day(), &[Some(soup), Some(main), Some(dessert)]),
            Some("canteen-days-safety-net".to_owned()),
        )
        .await
        .map(|saved| saved.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let mut slots: Vec<Option<i64>> = canteen_day_dishes::Model::dish_ids(txn, id)
            .await?
            .into_iter()
            .map(Some)
            .collect();
        slots.rotate_left(1);
        current
            .into_active_model()
            .edit(txn, actor, &input(self.next_day(), &slots), revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["date".to_owned(), "dish_ids".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> CanteenDayRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the day")
            .expect("the day exists")
            .revision_snapshot(db)
            .await
            .expect("a stored midnight")
    }

    fn label(&self, snapshot: &CanteenDayRevision) -> Option<String> {
        // A canteen day is content, so its entries carry its calendar day
        // (ADR 0011 §5), as the admin shows it.
        Some(snapshot.date.format("%Y-%m-%d").to_string())
    }
}

#[tokio::test]
async fn the_canteen_day_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let saves = CanteenDaySaves::new(three_dishes(&ctx.db).await);
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &saves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored = revisions::Model::for_record(&ctx.db, "canteen_days", id)
                .await
                .expect("revisions");
            assert_eq!(
                stored
                    .iter()
                    .map(|revision| (revision.revision_no, revision.schema_version))
                    .collect::<Vec<_>>(),
                [(1, 1), (2, 1), (3, 1)],
                "{actor:?}"
            );
            assert_eq!(stored[0].reason(), Ok(Reason::Create), "revision 1 of {id}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_create_stores_the_day_at_its_midnight_with_its_dishes_in_slot_order() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let [soup, main, dessert] = three_dishes(db).await;
        // The middle slot is empty: the dessert closes up to position 1.
        let saved = create(
            db,
            Actor::User(editor.id),
            day(2026, 9, 1),
            &[Some(main), None, Some(dessert)],
        )
        .await;
        let midnight: DateTime<Utc> = "2026-08-31T22:00:00Z".parse().expect("an instant");
        assert_eq!(saved.date.to_utc(), midnight);
        assert_eq!(saved.day().expect("a midnight"), day(2026, 9, 1));
        assert_eq!(
            (
                saved.created_by,
                saved.updated_by,
                saved.deleted_at,
                saved.deleted_by
            ),
            (Some(editor.id), Some(editor.id), None, None)
        );
        assert_eq!(saved.created_at, saved.updated_at);
        assert_eq!(links(db, saved.id).await, [(main, 0), (dessert, 1)]);
        let revision = revisions::Model::for_record(db, "canteen_days", saved.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(
            revision.snapshot,
            json!({"date": "2026-09-01", "dish_ids": [main, dessert]})
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("canteen_days"))
            .filter(activity_log::Column::EntityId.eq(saved.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("2026-09-01"));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.client_address(), None);

        // A winter day: midnight is 23:00 UTC the day before; three dishes
        // in the order of their slots, whatever their courses.
        let winter = create(
            db,
            Actor::System,
            day(2026, 12, 7),
            &[Some(dessert), Some(soup), Some(main)],
        )
        .await;
        let midnight: DateTime<Utc> = "2026-12-06T23:00:00Z".parse().expect("an instant");
        assert_eq!(winter.date.to_utc(), midnight);
        assert_eq!(
            links(db, winter.id).await,
            [(dessert, 0), (soup, 1), (main, 2)]
        );
        assert_eq!(
            winter.revision_snapshot(db).await.expect("a snapshot"),
            CanteenDayRevision {
                date: day(2026, 12, 7),
                dish_ids: vec![dessert, soup, main],
            }
        );
    })
    .await;
}

#[tokio::test]
async fn a_day_is_labelled_by_its_calendar_day_in_rust_and_in_the_trashs_sql() {
    // Every Budapest midnight is the day before in UTC, so a label that read
    // the stored instant in another zone would name the wrong day. The SQL
    // label, which the global trash selects (`Trashable::label_expr`), binds
    // the zone as a parameter of its own: in a statement with parameters
    // before and after it, each value must still reach its own place.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, _] = three_dishes(db).await;
        let slots = [Some(soup), Some(main), None];
        // Summer and winter time, and the first day of each after the
        // clocks change.
        for date in [
            day(2026, 7, 1),
            day(2026, 12, 7),
            day(2026, 3, 29),
            day(2026, 10, 25),
        ] {
            let saved = create(db, Actor::System, date, &slots).await;
            let expected = date.format("%Y-%m-%d").to_string();
            assert_eq!(
                <Entity as Trashable>::entry_label(&saved).as_deref(),
                Some(expected.as_str()),
                "{date}"
            );
            let label = <Entity as Trashable>::label_expr().expect("a content record's label");
            let read: Option<(String, String, i64)> = Entity::find()
                .select_only()
                .expr_as(Expr::val("előtte"), "before")
                .expr_as(label, "label")
                .column(Column::Id)
                .filter(Column::Id.eq(saved.id))
                .into_tuple()
                .one(db)
                .await
                .unwrap_or_else(|error| panic!("{date}: {error}"));
            assert_eq!(
                read,
                Some(("előtte".to_owned(), expected, saved.id)),
                "{date}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_slot_order_survives_an_edit_of_the_order_alone_and_a_revert() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let date = day(2026, 10, 5);
        let first = create(
            db,
            Actor::System,
            date,
            &[Some(soup), Some(main), Some(dessert)],
        )
        .await;

        // The same dishes in another order: the version moves, the entry
        // names the dishes alone, and the links take the new order.
        let reordered = edit(
            db,
            Actor::System,
            first.id,
            &input(date, &[Some(dessert), None, Some(soup)]),
            None,
        )
        .await;
        assert!(reordered.updated_at > first.updated_at);
        assert_eq!(links(db, first.id).await, [(dessert, 0), (soup, 1)]);
        assert_eq!(
            latest_changed_fields(db, first.id).await,
            Some(json!(["dish_ids"]))
        );
        let reordered_again = edit(
            db,
            Actor::System,
            first.id,
            &input(date, &[Some(soup), Some(dessert), None]),
            None,
        )
        .await;
        assert!(reordered_again.updated_at > reordered.updated_at);
        assert_eq!(links(db, first.id).await, [(soup, 0), (dessert, 1)]);

        // A revert loads revision 1's fields and saves them with its number.
        let stored = revisions::Model::for_record(db, "canteen_days", first.id)
            .await
            .expect("revisions");
        let loaded: CanteenDayRevision =
            serde_json::from_value(stored[0].snapshot.clone()).expect("revision 1's fields");
        let slots: Vec<Option<i64>> = loaded.dish_ids.iter().copied().map(Some).collect();
        edit(
            db,
            Actor::System,
            first.id,
            &input(loaded.date, &slots),
            Some(stored[0].revision_no),
        )
        .await;
        assert_eq!(
            links(db, first.id).await,
            [(soup, 0), (main, 1), (dessert, 2)]
        );
        let stored = revisions::Model::for_record(db, "canteen_days", first.id)
            .await
            .expect("revisions");
        assert_eq!(stored.len(), 4);
        assert_eq!(stored[3].reason(), Ok(Reason::Revert));
        assert_eq!(stored[3].snapshot, stored[0].snapshot);
        assert_eq!(
            latest_changed_fields(db, first.id).await,
            Some(json!(["dish_ids"]))
        );
    })
    .await;
}

#[tokio::test]
async fn a_date_that_another_live_day_has_is_refused_and_a_trashed_days_is_free() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let slots = [Some(soup), Some(main), Some(dessert)];
        let taken = create(db, Actor::System, day(2026, 9, 1), &slots).await;
        let other = create(db, Actor::System, day(2026, 9, 2), &slots).await;
        let before = totals(db).await;

        let outcome = refused_save(db, async |txn| {
            Model::create(txn, Actor::System, &input(day(2026, 9, 1), &slots), None).await
        })
        .await;
        assert!(
            matches!(outcome, Err(ModelError::EntityAlreadyExists)),
            "{outcome:?}"
        );
        let outcome = refused_edit(db, other.id, &input(day(2026, 9, 1), &slots)).await;
        assert!(
            matches!(outcome, Err(ModelError::EntityAlreadyExists)),
            "{outcome:?}"
        );
        assert_eq!(totals(db).await, before);

        // A day keeps its own date.
        edit(
            db,
            Actor::System,
            other.id,
            &input(day(2026, 9, 2), &slots),
            None,
        )
        .await;

        // Once the day is in the trash, its date is free for a new day and
        // for another day's edit.
        trash(db, "canteen_days", taken.id).await;
        let again = create(db, Actor::System, day(2026, 9, 1), &slots).await;
        assert_ne!(again.id, taken.id);
        trash(db, "canteen_days", again.id).await;
        let moved = edit(
            db,
            Actor::System,
            other.id,
            &input(day(2026, 9, 1), &slots),
            None,
        )
        .await;
        assert_eq!(moved.day().expect("a midnight"), day(2026, 9, 1));
    })
    .await;
}

#[tokio::test]
async fn a_dish_that_is_missing_or_trashed_is_refused_at_its_slot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let trashed = dish(db, "Lomtári főzelék", DishCourse::MainDish).await;
        trash(db, "dishes", trashed).await;
        let missing = dessert + 1000;
        let date = day(2026, 11, 3);
        let before = totals(db).await;
        for (slots, slot) in [
            ([Some(soup), Some(trashed), Some(dessert)], "dish_ids.1"),
            ([Some(soup), Some(main), Some(missing)], "dish_ids.2"),
            // An empty slot keeps the slot's own path.
            ([Some(missing), None, Some(trashed)], "dish_ids.0"),
            ([None, Some(soup), Some(trashed)], "dish_ids.2"),
        ] {
            let error = refused_save(db, async |txn| {
                Model::create(txn, Actor::System, &input(date, &slots), None).await
            })
            .await
            .expect_err("an unavailable dish");
            assert_eq!(
                refused_field(&error),
                Some(FieldError::new(slot, FieldRule::UnavailableRecord)),
                "{slots:?}: {error}"
            );
        }
        assert_eq!(totals(db).await, before);

        // An edit that adds one is refused the same way.
        let saved = create(db, Actor::System, date, &[Some(soup), Some(main), None]).await;
        let before = totals(db).await;
        let error = refused_edit(
            db,
            saved.id,
            &input(date, &[Some(soup), Some(trashed), None]),
        )
        .await
        .expect_err("an unavailable dish");
        assert_eq!(
            refused_field(&error),
            Some(FieldError::new("dish_ids.1", FieldRule::UnavailableRecord))
        );
        assert_eq!(totals(db).await, before);
        assert_eq!(links(db, saved.id).await, [(soup, 0), (main, 1)]);
    })
    .await;
}

#[tokio::test]
async fn a_dish_that_the_day_already_had_is_refused_at_its_slot_once_it_is_in_the_trash() {
    // A live day holds 2 or 3 live dishes (ADR 0018 §4.4, §4.5): a dish is a
    // record that a live day depends on, unlike a post's label (D208), so an
    // edit asks about every dish, also one that the day had before.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let saved = create(
            db,
            Actor::System,
            day(2026, 9, 14),
            &[Some(soup), Some(main), None],
        )
        .await;
        trash(db, "dishes", main).await;
        let before = totals(db).await;
        for (slots, slot) in [
            // The same dishes, only the date changes.
            ([Some(soup), Some(main), None], "dish_ids.1"),
            // In another slot, beside a dish that the save adds.
            ([Some(main), Some(dessert), Some(soup)], "dish_ids.0"),
        ] {
            let error = refused_edit(db, saved.id, &input(day(2026, 9, 15), &slots))
                .await
                .expect_err("a dish in the trash");
            assert_eq!(
                refused_field(&error),
                Some(FieldError::new(slot, FieldRule::UnavailableRecord)),
                "{slots:?}: {error}"
            );
        }
        assert_eq!(totals(db).await, before);
        assert_eq!(links(db, saved.id).await, [(soup, 0), (main, 1)]);

        // Once the editor takes it off, the day is saved.
        edit(
            db,
            Actor::System,
            saved.id,
            &input(day(2026, 9, 15), &[Some(soup), Some(dessert), None]),
            None,
        )
        .await;
        assert_eq!(links(db, saved.id).await, [(soup, 0), (dessert, 1)]);
        assert_eq!(
            latest_changed_fields(db, saved.id).await,
            Some(json!(["date", "dish_ids"]))
        );
    })
    .await;
}

/// How the first of two concurrent saves ends, in the tests of a save that
/// meets it.
#[derive(Debug, Clone, Copy)]
pub enum FirstSave {
    /// The first save commits.
    Commits,
    /// The first save rolls back.
    RollsBack,
}

/// The second of two concurrent saves: a create, or an edit of day `edits`,
/// in a transaction of its own that it commits when the save goes through
/// and rolls back otherwise; returns the save's outcome.
///
/// - `pool`: the second pool, whose sessions take part.
/// - `edits`: the day to edit, or `None` for a create.
/// - `next`: the checked save.
async fn second_save(
    pool: &DatabaseConnection,
    edits: Option<i64>,
    next: &CanteenDayInput,
) -> ModelResult<Model> {
    let txn = pool.begin().await.expect("begin the second save");
    let outcome = match edits {
        Some(id) => {
            Model::find_live_by_id(&txn, id)
                .await
                .expect("live")
                .into_active_model()
                .edit(&txn, Actor::System, next, None, None)
                .await
        }
        None => Model::create(&txn, Actor::System, next, None).await,
    };
    if outcome.is_ok() {
        txn.commit().await.expect("commit the second save");
    } else {
        txn.rollback().await.expect("roll the second save back");
    }
    outcome
}

#[tokio::test]
async fn a_save_that_meets_an_uncommitted_date_waits_for_its_outcome() {
    // The live-date index decides, not a lookup before the write (recipe 12
    // step 7): a second save of a date that a first, uncommitted save wrote
    // waits for the first. Once the first commits, the second is the
    // conflict, never a database error, which a lookup that could not see the
    // uncommitted row would have let through; once it rolls back, the date
    // is free.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let other = create(
            db,
            Actor::System,
            day(2026, 10, 1),
            &[Some(soup), Some(main), None],
        )
        .await
        .id;
        let before = totals(db).await;
        // The first save is a create; the second, a create or an edit of
        // `other`, takes the same date, with other dishes: the dish locks of
        // the two saves are shared ones, so only the date makes it wait.
        let cases = [
            (FirstSave::Commits, false, day(2026, 10, 5)),
            (FirstSave::Commits, true, day(2026, 10, 6)),
            (FirstSave::RollsBack, false, day(2026, 10, 7)),
            (FirstSave::RollsBack, true, day(2026, 10, 8)),
        ];
        // Two sessions for the two saves; the poll runs on the app's pool.
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (first_save, second_edits, date) in cases {
                let case = format!("{first_save:?}, the second edits: {second_edits}");
                let first = pool.begin().await.expect("begin the first save");
                Model::create(
                    &first,
                    Actor::System,
                    &input(date, &[Some(soup), Some(main), None]),
                    None,
                )
                .await
                .unwrap_or_else(|error| panic!("{case}: the first save: {error}"));
                let next = input(date, &[Some(main), Some(dessert), None]);
                let second = second_save(&pool, second_edits.then_some(other), &next);
                // The first save ends only once the database shows the
                // second waiting for it, so the second really met it.
                let end_first = async {
                    until_one_waits(db).await;
                    let ended = match first_save {
                        FirstSave::Commits => first.commit().await,
                        FirstSave::RollsBack => first.rollback().await,
                    };
                    ended.expect("end the first save");
                };
                let (outcome, ()) = tokio::join!(second, end_first);
                match first_save {
                    FirstSave::Commits => assert!(
                        matches!(outcome, Err(ModelError::EntityAlreadyExists)),
                        "{case}: {outcome:?}"
                    ),
                    FirstSave::RollsBack => {
                        let saved = outcome.unwrap_or_else(|error| panic!("{case}: {error}"));
                        assert_eq!(saved.day().expect("a midnight"), date, "{case}");
                    }
                }
            }
        })
        .await;
        // The two committed first saves and the created second one are a day
        // each, and the one accepted edit moved `other` to 2026-10-08; each
        // of the four saves wrote its links, revision and entry, the refused
        // ones nothing.
        let days: Vec<NaiveDate> = Entity::find()
            .order_by_asc(Column::Id)
            .all(db)
            .await
            .expect("read the days")
            .iter()
            .map(|stored| stored.day().expect("a midnight"))
            .collect();
        assert_eq!(
            days,
            [
                day(2026, 10, 8),
                day(2026, 10, 5),
                day(2026, 10, 6),
                day(2026, 10, 7)
            ]
        );
        let [days_before, links_before, revisions_before, entries_before] = before;
        assert_eq!(
            totals(db).await,
            [
                days_before + 3,
                links_before + 6,
                revisions_before + 4,
                entries_before + 4
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_dish_that_is_gone_once_the_save_had_waited_for_it_is_refused_at_its_slot() {
    // The save locks its dishes `FOR SHARE`, so it waits for a move to the
    // trash or a permanent delete that has not ended, and then reads the dish
    // as that left it: a check without the lock would let the moves through,
    // and answer the deletes with a foreign key error.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let kept = create(
            db,
            Actor::System,
            day(2026, 11, 2),
            &[Some(soup), Some(main), None],
        )
        .await;
        let first_gone = dish(db, "Lencsefőzelék", DishCourse::MainDish).await;
        let second_gone = dish(db, "Mákos tészta", DishCourse::MainDish).await;
        let uri = ctx.config.database.uri.clone();
        let cases = [
            // A create that names the dish, in its third slot.
            (
                format!("UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = {first_gone}"),
                None,
                [Some(soup), Some(dessert), Some(first_gone)],
                "dish_ids.2",
            ),
            (
                format!("DELETE FROM dishes WHERE id = {second_gone}"),
                None,
                [Some(second_gone), Some(dessert), None],
                "dish_ids.0",
            ),
            // An edit of a day that had the dish already.
            (
                format!("UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = {main}"),
                Some(kept.id),
                [Some(soup), Some(main), None],
                "dish_ids.1",
            ),
        ];
        let before = totals(db).await;
        with_second_pool(&uri, 2, |pool| async move {
            for (gone, edits, slots, slot) in cases {
                let first = pool.begin().await.expect("begin");
                first.execute_unprepared(&gone).await.expect(&gone);
                let second = pool.begin().await.expect("begin");
                let next = input(day(2026, 11, 3), &slots);
                let save = async {
                    match edits {
                        Some(id) => {
                            ActiveModel {
                                id: ActiveValue::Unchanged(id),
                                ..Default::default()
                            }
                            .edit(&second, Actor::System, &next, None, None)
                            .await
                        }
                        None => Model::create(&second, Actor::System, &next, None).await,
                    }
                };
                let (outcome, ()) = tokio::join!(save, commit_once_one_waits(db, first));
                second.rollback().await.expect("roll back");
                assert_eq!(
                    refused_field(&outcome.expect_err(&gone)),
                    Some(FieldError::new(slot, FieldRule::UnavailableRecord)),
                    "{gone}"
                );
            }
        })
        .await;
        // Only the three moves and deletes were committed.
        assert_eq!(totals(db).await, before);
        assert_eq!(links(db, kept.id).await, [(soup, 0), (main, 1)]);
    })
    .await;
}

#[tokio::test]
async fn the_dishes_of_a_save_stay_locked_against_the_trash_until_it_ends_but_not_for_other_saves()
{
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let saved = create(
            db,
            Actor::System,
            day(2026, 11, 9),
            &[Some(soup), Some(main), None],
        )
        .await;
        for (creates, slots) in [
            (true, [Some(main), Some(dessert), None]),
            // The edit keeps `soup` and `main` and adds `dessert`: every dish
            // of the day is locked, the kept ones too.
            (false, [Some(soup), Some(main), Some(dessert)]),
        ] {
            let txn = db.begin().await.expect("begin");
            let next = input(day(2026, 11, 10), &slots);
            if creates {
                Model::create(&txn, Actor::System, &next, None)
                    .await
                    .expect("created");
            } else {
                ActiveModel {
                    id: ActiveValue::Unchanged(saved.id),
                    ..Default::default()
                }
                .edit(&txn, Actor::System, &next, None, None)
                .await
                .expect("edited");
            }
            // `FOR NO KEY UPDATE` is the lock of a move to the trash, `FOR
            // SHARE` that of another save.
            for dish in slots.into_iter().flatten() {
                let case = format!("creates: {creates}, dish {dish}");
                assert_eq!(lockable(db, dish, "FOR NO KEY UPDATE").await, 0, "{case}");
                assert_eq!(lockable(db, dish, "FOR SHARE").await, 1, "{case}");
            }
            txn.rollback().await.expect("roll back");
            for dish in slots.into_iter().flatten() {
                assert_eq!(
                    lockable(db, dish, "FOR NO KEY UPDATE").await,
                    1,
                    "creates: {creates}, dish {dish}, after the save"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_day_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, _] = three_dishes(db).await;
        let slots = [Some(soup), Some(main), None];
        let saved = create(db, Actor::System, day(2026, 9, 21), &slots).await;
        trash(db, "canteen_days", saved.id).await;
        let before = totals(db).await;
        for id in [saved.id, saved.id + 1000] {
            let outcome = refused_edit(db, id, &input(day(2026, 9, 22), &slots)).await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{id}: {outcome:?}"
            );
        }
        assert_eq!(totals(db).await, before);
        // The trashed row kept its date and its dishes.
        let stored = Entity::find_by_id(saved.id)
            .one(db)
            .await
            .expect("read")
            .expect("the trashed row");
        assert_eq!(stored.day().expect("a midnight"), day(2026, 9, 21));
        assert_eq!(links(db, saved.id).await, [(soup, 0), (main, 1)]);

        // Without an id there is no row to edit: refused before any query.
        let outcome = refused_save(db, async |txn| {
            ActiveModel::default()
                .edit(
                    txn,
                    Actor::System,
                    &input(day(2026, 9, 22), &slots),
                    None,
                    None,
                )
                .await
        })
        .await;
        let Err(error) = outcome else {
            panic!("an edit without an id was accepted");
        };
        assert_eq!(error.to_string(), EditCanteenDayError::NoId.to_string());
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed_and_keeps_its_creator() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let creator =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let editor = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let [soup, main, dessert] = three_dishes(db).await;
        let saved = create(
            db,
            Actor::User(creator.id),
            day(2026, 9, 28),
            &[Some(soup), Some(main), None],
        )
        .await;
        for (date, slots, changed) in [
            (
                day(2026, 9, 29),
                [Some(soup), Some(main), None],
                json!(["date"]),
            ),
            (
                day(2026, 9, 29),
                [Some(soup), Some(main), Some(dessert)],
                json!(["dish_ids"]),
            ),
            (
                day(2026, 9, 28),
                [Some(soup), None, Some(main)],
                json!(["date", "dish_ids"]),
            ),
            // The same day and dishes, the empty slot elsewhere: an entry
            // that lists no field (ADR 0011 §4: every update writes one
            // revision).
            (day(2026, 9, 28), [None, Some(soup), Some(main)], json!([])),
        ] {
            let stored = edit(
                db,
                Actor::User(editor.id),
                saved.id,
                &input(date, &slots),
                None,
            )
            .await;
            assert_eq!(
                (stored.created_by, stored.updated_by),
                (Some(creator.id), Some(editor.id)),
                "{date} {slots:?}"
            );
            assert_eq!(
                latest_changed_fields(db, saved.id).await,
                Some(changed),
                "{date} {slots:?}"
            );
        }
        let stored = revisions::Model::for_record(db, "canteen_days", saved.id)
            .await
            .expect("revisions");
        assert_eq!(stored.len(), 5);
        assert!(
            stored[1..]
                .iter()
                .all(|revision| revision.reason() == Ok(Reason::Update))
        );
    })
    .await;
}

#[tokio::test]
async fn the_join_table_never_takes_more_than_three_dishes_of_a_day() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let fourth = dish(db, "Túrós csusza", DishCourse::MainDish).await;
        let saved = create(
            db,
            Actor::System,
            day(2026, 10, 12),
            &[Some(soup), Some(main), None],
        )
        .await;
        let txn = db.begin().await.expect("begin");
        let outcome = canteen_day_dishes::Model::replace_dishes(
            &txn,
            saved.id,
            &[soup, main, dessert, fourth],
        )
        .await;
        txn.rollback().await.expect("roll back");
        let Err(error) = outcome else {
            panic!("four dishes were linked to one day");
        };
        assert!(error.to_string().contains("at most 3"), "{error}");
        assert_eq!(links(db, saved.id).await, [(soup, 0), (main, 1)]);
    })
    .await;
}
