//! The dish writes of the `dishes` model (parity DSH-02, DSH-03, SHR-10;
//! ADR 0011 §2-§7): `Model::create` and `ActiveModel::edit` pass every check
//! of the safety-net helper (`tests/support/safety_net.rs`) for a user and
//! for the system; a create stores the checked input with its audit columns,
//! its revision and its entry labelled with the name; a name that another
//! dish has, in any course, is saved like any other; an edit of a missing or
//! trashed dish is `EntityNotFound`, and one without an id `NoId`; an edit
//! lists exactly the fields it changed, and one that changes nothing still
//! writes its revision. Dishes are written through the model, so the
//! identity hands out the ids; every name is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        dishes::{DishCourse, DishInput, DishRevision},
        revision::Reason,
    },
    models::{
        activity_log,
        dishes::{ActiveModel, EditDishError, Entity, Model},
        revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The checked input of `name` and `course`; panics on a refusal.
///
/// - `name`: the name as a request would send it.
/// - `course`: the course.
pub fn input(name: &str, course: DishCourse) -> DishInput {
    DishInput::check(name, Some(course)).unwrap_or_else(|error| panic!("{name}: {error}"))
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

/// The number of dishes, revisions and activity entries, to show that a
/// refused save wrote none.
pub async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "dishes").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// Creates and commits a dish as `actor`, and returns the stored row.
///
/// - `db`: the test's database.
/// - `actor`: who creates it.
/// - `name`: its name.
/// - `course`: its course.
pub async fn create(
    db: &DatabaseConnection,
    actor: Actor,
    name: &str,
    course: DishCourse,
) -> Model {
    let txn = db.begin().await.expect("begin");
    let dish = Model::create(&txn, actor, &input(name, course), None)
        .await
        .unwrap_or_else(|error| panic!("create {name}: {error}"));
    txn.commit().await.expect("commit");
    dish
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

/// The `changed_fields` of the newest entry of dish `id`.
async fn latest_changed_fields(db: &DatabaseConnection, id: i64) -> Option<serde_json::Value> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("dishes"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read")
        .expect("the latest entry")
        .details
        .and_then(|details| details.get(CHANGED_FIELDS_KEY).cloned())
}

/// The dishes under the safety-net helper: every create the same name, as
/// names are not unique (DSH-03), and each update a longer name and the
/// next course.
pub struct DishSaves;

impl SafetyNetEntity for DishSaves {
    type Snapshot = DishRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        Model::create(
            txn,
            actor,
            &input("Próba étel", DishCourse::Soup),
            Some("dishes-safety-net".to_owned()),
        )
        .await
        .map(|dish| dish.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let course = match current.course()? {
            DishCourse::Soup => DishCourse::MainDish,
            DishCourse::MainDish => DishCourse::Dessert,
            DishCourse::Dessert => DishCourse::Soup,
        };
        let next = input(&format!("{} +", current.name), course);
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["course".to_owned(), "name".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> DishRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the dish")
            .expect("the dish exists")
            .revision_snapshot()
            .expect("a known course")
    }

    fn label(&self, snapshot: &DishRevision) -> Option<String> {
        // A dish is content, so its entries carry its name (ADR 0011 §5).
        Some(snapshot.name.clone())
    }
}

#[tokio::test]
async fn the_dish_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &DishSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored = revisions::Model::for_record(&ctx.db, "dishes", id)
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
async fn a_create_stores_the_checked_input_and_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor =
            account_with(&ctx, "menza@example.test", &[Role::Secretary], &[], |_| {}).await;
        let dish = create(
            db,
            Actor::User(editor.id),
            "  Rántott sajt ",
            DishCourse::MainDish,
        )
        .await;
        assert_eq!(
            (dish.name.as_str(), dish.course),
            ("Rántott sajt", DishCourse::MainDish.code())
        );
        assert_eq!(
            (
                dish.created_by,
                dish.updated_by,
                dish.deleted_at,
                dish.deleted_by
            ),
            (Some(editor.id), Some(editor.id), None, None)
        );
        assert_eq!(dish.created_at, dish.updated_at);
        let revision = revisions::Model::for_record(db, "dishes", dish.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(
            revision.snapshot,
            json!({"name": "Rántott sajt", "course": "main_dish"})
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("dishes"))
            .filter(activity_log::Column::EntityId.eq(dish.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("Rántott sajt"));
        assert_eq!(entry.revision_id, Some(revision.id));
        // A content entry holds no client address (ADR 0011 §5).
        assert_eq!(entry.client_address(), None);
    })
    .await;
}

#[tokio::test]
async fn a_name_that_another_dish_has_is_saved_like_any_other() {
    // DSH-03: names are not unique, in one course or across courses, and
    // an edit may take another dish's name.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let first = create(db, actor, "Gulyásleves", DishCourse::Soup).await;
        let second = create(db, actor, "Gulyásleves", DishCourse::Soup).await;
        let third = create(db, actor, "GULYÁSLEVES", DishCourse::MainDish).await;
        let other = create(db, actor, "Babgulyás", DishCourse::MainDish).await;
        assert_eq!([first.id < second.id, second.id < third.id], [true, true]);
        let txn = db.begin().await.expect("begin");
        let edited = other
            .into_active_model()
            .edit(
                &txn,
                actor,
                &input("Gulyásleves", DishCourse::Soup),
                None,
                None,
            )
            .await
            .expect("another dish's name");
        txn.commit().await.expect("commit");
        assert_eq!(edited.name, "Gulyásleves");
        assert_eq!(count(db, "dishes").await, 4);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_dish_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let dish = create(db, actor, "Lomtár", DishCourse::Dessert).await;
        db.execute_unprepared(&format!(
            "UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            dish.id
        ))
        .await
        .expect("trash");
        let before = totals(db).await;
        for id in [dish.id, dish.id + 1000] {
            let outcome = refused_save(db, async |txn| {
                ActiveModel {
                    id: ActiveValue::Unchanged(id),
                    ..Default::default()
                }
                .edit(txn, actor, &input("Új név", DishCourse::Soup), None, None)
                .await
            })
            .await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{id}: {outcome:?}"
            );
        }
        assert_eq!(totals(db).await, before);
        // The trashed row kept its fields.
        let stored = Entity::find_by_id(dish.id)
            .one(db)
            .await
            .expect("read")
            .expect("the trashed row");
        assert_eq!(
            (stored.name.as_str(), stored.course),
            ("Lomtár", DishCourse::Dessert.code())
        );

        // Without an id there is no row to edit: refused before any query.
        let outcome = refused_save(db, async |txn| {
            ActiveModel::default()
                .edit(txn, actor, &input("Új név", DishCourse::Soup), None, None)
                .await
        })
        .await;
        let Err(error) = outcome else {
            panic!("an edit without an id was accepted");
        };
        assert_eq!(error.to_string(), EditDishError::NoId.to_string());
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
        let dish = create(
            db,
            Actor::User(creator.id),
            "Lencsefőzelék",
            DishCourse::MainDish,
        )
        .await;
        for (name, course, changed) in [
            ("Lencsefőzelék", DishCourse::Soup, json!(["course"])),
            ("Lencseleves", DishCourse::Soup, json!(["name"])),
            (
                "Lencsefőzelék",
                DishCourse::MainDish,
                json!(["course", "name"]),
            ),
            // Trimmed, the same values: an entry that lists no field (ADR
            // 0011 §4: every update writes one revision).
            (" Lencsefőzelék ", DishCourse::MainDish, json!([])),
        ] {
            let txn = db.begin().await.expect("begin");
            let saved = Model::find_live_by_id(&txn, dish.id)
                .await
                .expect("live")
                .into_active_model()
                .edit(
                    &txn,
                    Actor::User(editor.id),
                    &input(name, course),
                    None,
                    None,
                )
                .await
                .expect("saved");
            txn.commit().await.expect("commit");
            assert_eq!(
                (saved.created_by, saved.updated_by),
                (Some(creator.id), Some(editor.id)),
                "{name}"
            );
            assert_eq!(
                latest_changed_fields(db, dish.id).await,
                Some(changed),
                "{name} {course:?}"
            );
        }
        let stored = revisions::Model::for_record(db, "dishes", dish.id)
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
