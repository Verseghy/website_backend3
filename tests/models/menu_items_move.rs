//! The move of a menu item among its siblings, `ActiveModel::move_among_siblings`
//! of the `menu_items` model (parity MENU-03; ADR 0011 §4, §5, ADR 0018
//! §3.3, ADR 0080): the item's list gets the positions `0..n-1` in its new
//! order, with the item at the index, clamped, and no other list changes;
//! one `reorder` entry names the item, and no revision or audit column
//! changes; a move to the item's own place writes nothing; a gap and a
//! trashed sibling's place are left behind; a parent other than the item's
//! own, a missing or trashed item and an active model without an id are
//! refused and write nothing; a refused entry rolls the move back; the
//! move's transaction is `READ COMMITTED` whatever the database's default;
//! two moves of one list at the same moment both count, the second after
//! the first; and neither an edit that holds a sibling's row nor a create
//! that holds the table and then takes the moved list's parent for its new
//! item deadlocks with a move. Every name is invented.

use backend3::{
    domain::{
        activity::{Action, Actor},
        menu::{MenuItemInput, MenuItemKind, MenuMoveError},
    },
    models::{
        activity_log,
        menu_items::{
            ActiveModel, Column, EditMenuItemError, Entity, Model, begin_move, refused_move,
        },
        revisions,
        stale_save::{BasedOn, lock_and_check},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    QueryFilter, QueryOrder, Statement, TransactionTrait,
};

use crate::support::{
    concurrent::{
        backend_pid, default_isolation_level, isolation_level, until_blocked_by, with_second_pool,
    },
    with_app,
};

/// The checked input of an internal link named `name` to `link`.
fn internal(name: &str, link: &str) -> MenuItemInput {
    MenuItemInput::check(name, MenuItemKind::InternalLink, None, Some(link))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Creates and commits an item named `name` under `parent_id`, last among
/// its siblings, and returns its id.
async fn create(db: &DatabaseConnection, name: &str, parent_id: Option<i64>) -> i64 {
    let txn = db.begin().await.expect("begin");
    let item = Model::create(
        &txn,
        Actor::System,
        &internal(name, &format!("/{}", name.to_lowercase())),
        parent_id,
        None,
    )
    .await
    .unwrap_or_else(|error| panic!("create {name}: {error}"));
    txn.commit().await.expect("commit");
    item.id
}

/// The menu of the tests: Rólunk (with Történet and Tablók), Hírek and
/// Kapcsolat on the top level, in that order.
struct Menu {
    rolunk: i64,
    hirek: i64,
    kapcsolat: i64,
    tortenet: i64,
    tablok: i64,
}

/// Creates [`Menu`].
async fn menu(db: &DatabaseConnection) -> Menu {
    let rolunk = create(db, "Rólunk", None).await;
    let hirek = create(db, "Hírek", None).await;
    let kapcsolat = create(db, "Kapcsolat", None).await;
    let tortenet = create(db, "Történet", Some(rolunk)).await;
    let tablok = create(db, "Tablók", Some(rolunk)).await;
    Menu {
        rolunk,
        hirek,
        kapcsolat,
        tortenet,
        tablok,
    }
}

/// The active model of a move: the item's id alone.
fn item(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

/// Moves item `id` as `actor` in a transaction of its own, which commits
/// when the move is accepted and rolls back otherwise, and returns its
/// outcome.
async fn move_item(
    db: &DatabaseConnection,
    actor: Actor,
    id: i64,
    parent_id: Option<i64>,
    index: i64,
) -> ModelResult<Model> {
    let txn = begin_move(db).await.expect("begin the move");
    let outcome = item(id)
        .move_among_siblings(&txn, actor, parent_id, index, Some("menu-move".to_owned()))
        .await;
    if outcome.is_ok() {
        txn.commit().await.expect("commit the move");
    } else {
        txn.rollback().await.expect("roll the move back");
    }
    outcome
}

/// The ids of the live items under `parent_id` in their positions' order,
/// with the positions.
async fn list(db: &DatabaseConnection, parent_id: Option<i64>) -> Vec<(i64, i32)> {
    let children = match parent_id {
        Some(parent_id) => Column::ParentId.eq(parent_id),
        None => Column::ParentId.is_null(),
    };
    Model::find_live()
        .filter(children)
        .order_by_asc(Column::Position)
        .all(db)
        .await
        .expect("read the list")
        .into_iter()
        .map(|item| (item.id, item.position))
        .collect()
}

/// Every menu item, trashed ones included, by id: what a refused or a
/// no-op move must leave as it was, audit columns included.
async fn rows(db: &DatabaseConnection) -> Vec<Model> {
    Entity::find()
        .order_by_asc(Column::Id)
        .all(db)
        .await
        .expect("read the menu")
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

/// The `reorder` entries, oldest first.
async fn reorder_entries(db: &DatabaseConnection) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::Action.eq(Action::Reorder.as_str()))
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the entries")
}

#[tokio::test]
async fn a_move_renumbers_its_list_and_writes_one_reorder_entry_and_no_revision() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let before = rows(db).await;
        let revisions_before = count(db, "revisions").await;
        // „Fel” on Kapcsolat: from 2 to 1, Hírek from 1 to 2.
        let moved = move_item(db, Actor::System, menu.kapcsolat, None, 1)
            .await
            .expect("the move");
        assert_eq!((moved.id, moved.position), (menu.kapcsolat, 1));
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1), (menu.hirek, 2)]
        );
        // Rólunk's own list is not touched.
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.tortenet, 0), (menu.tablok, 1)]
        );
        // A place is no property (ADR 0080 §2): no revision, and the audit
        // columns, the version among them (ADR 0064), stay.
        assert_eq!(count(db, "revisions").await, revisions_before);
        for (after, before) in rows(db).await.iter().zip(&before) {
            assert_eq!(
                (after.updated_at, after.updated_by, after.created_at),
                (before.updated_at, before.updated_by, before.created_at),
                "{}",
                after.name
            );
        }
        let entries = reorder_entries(db).await;
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.action(), Ok(Action::Reorder));
        assert_eq!(
            (entry.entity_type.as_deref(), entry.entity_id),
            (Some("menu_items"), Some(menu.kapcsolat))
        );
        assert_eq!(entry.label.as_deref(), Some("Kapcsolat"));
        assert_eq!(entry.actor_id, None);
        assert_eq!(entry.revision_id, None);
        assert_eq!(entry.details, None);
        assert_eq!(entry.request_id.as_deref(), Some("menu-move"));

        // „Le” on Történet, within Rólunk: the top level stays.
        move_item(db, Actor::System, menu.tortenet, Some(menu.rolunk), 1)
            .await
            .expect("the move");
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.tablok, 0), (menu.tortenet, 1)]
        );
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1), (menu.hirek, 2)]
        );
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn the_index_is_clamped_to_the_list() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        move_item(db, Actor::System, menu.rolunk, None, 99)
            .await
            .expect("last");
        assert_eq!(
            list(db, None).await,
            [(menu.hirek, 0), (menu.kapcsolat, 1), (menu.rolunk, 2)]
        );
        move_item(db, Actor::System, menu.rolunk, None, i64::MIN)
            .await
            .expect("first");
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.hirek, 1), (menu.kapcsolat, 2)]
        );
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_move_to_the_items_own_place_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        // In place, and „Fel” on the first and „Le” on the last, clamped.
        for (id, parent, index) in [
            (menu.hirek, None, 1),
            (menu.rolunk, None, -1),
            (menu.kapcsolat, None, 3),
            (menu.tablok, Some(menu.rolunk), 2),
        ] {
            let stayed = move_item(db, Actor::System, id, parent, index)
                .await
                .expect("accepted");
            assert_eq!(stayed.id, id);
        }
        assert_eq!(rows(db).await, before);
        assert_eq!(count(db, "activity_log").await, entries);
    })
    .await;
}

#[tokio::test]
async fn a_move_closes_the_gaps_of_its_list_and_leaves_a_trashed_siblings_place() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        // Hírek goes to the trash at 1, and the live ones keep 0 and 2. The
        // sibling index counts live items only, so a live item may take the
        // trashed one's place.
        db.execute_unprepared(&format!(
            "UPDATE menu_items SET deleted_at = now() WHERE id = {}",
            menu.hirek
        ))
        .await
        .expect("trash Hírek");
        move_item(db, Actor::System, menu.kapcsolat, None, 0)
            .await
            .expect("the move");
        assert_eq!(
            list(db, None).await,
            [(menu.kapcsolat, 0), (menu.rolunk, 1)]
        );
        let trashed = Entity::find_by_id(menu.hirek)
            .one(db)
            .await
            .expect("read")
            .expect("Hírek");
        assert_eq!(trashed.position, 1);
        // A move in place still closes a gap.
        db.execute_unprepared(&format!(
            "UPDATE menu_items SET position = 7 WHERE id = {}",
            menu.rolunk
        ))
        .await
        .expect("a gap");
        move_item(db, Actor::System, menu.kapcsolat, None, 0)
            .await
            .expect("the move");
        assert_eq!(
            list(db, None).await,
            [(menu.kapcsolat, 0), (menu.rolunk, 1)]
        );
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_move_to_another_parent_is_refused_and_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        for (id, parent) in [
            (menu.hirek, Some(menu.rolunk)),
            (menu.tortenet, None),
            (menu.tortenet, Some(menu.hirek)),
            (menu.tortenet, Some(menu.tortenet)),
            (menu.hirek, Some(999_999)),
        ] {
            let error = move_item(db, Actor::System, id, parent, 0)
                .await
                .expect_err("another parent");
            assert_eq!(
                refused_move(&error),
                Some(MenuMoveError::ParentChange),
                "{id} under {parent:?}: {error:?}"
            );
        }
        assert_eq!(rows(db).await, before);
        assert_eq!(count(db, "activity_log").await, entries);
    })
    .await;
}

#[tokio::test]
async fn a_move_of_a_missing_or_trashed_item_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        db.execute_unprepared(&format!(
            "UPDATE menu_items SET deleted_at = now() WHERE id = {}",
            menu.tablok
        ))
        .await
        .expect("trash Tablók");
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        for (id, parent) in [(999_999, None), (menu.tablok, Some(menu.rolunk))] {
            let error = move_item(db, Actor::System, id, parent, 0)
                .await
                .expect_err("not found");
            assert!(
                matches!(error, ModelError::EntityNotFound),
                "{id}: {error:?}"
            );
            assert_eq!(refused_move(&error), None);
        }
        let txn = begin_move(db).await.expect("begin");
        let error = ActiveModel::default()
            .move_among_siblings(&txn, Actor::System, None, 0, None)
            .await
            .expect_err("no id");
        txn.rollback().await.expect("roll back");
        assert_eq!(error.to_string(), EditMenuItemError::NoId.to_string());
        assert_eq!(rows(db).await, before);
        assert_eq!(count(db, "activity_log").await, entries);
    })
    .await;
}

#[tokio::test]
async fn a_refused_entry_rolls_the_move_back() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let before = rows(db).await;
        // The entry names an actor that no account is: its foreign key
        // refuses it after both steps were written.
        let error = move_item(db, Actor::User(999_999), menu.kapcsolat, None, 0)
            .await
            .expect_err("the entry is refused");
        assert!(matches!(error, ModelError::DbErr(_)), "{error:?}");
        assert_eq!(rows(db).await, before);
        assert_eq!(reorder_entries(db).await.len(), 0);
    })
    .await;
}

#[tokio::test]
async fn two_moves_of_one_list_at_the_same_moment_both_count() {
    // The second move waits for the first one's row locks, then reads the
    // positions that the first committed and moves on from there. The
    // sessions start under `REPEATABLE READ`, under which the second would
    // fail; the move's own `READ COMMITTED` lets it go on.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_move(&pool).await.expect("begin the first move");
            assert_eq!(isolation_level(&first).await, "read committed");
            // Kapcsolat first: Kapcsolat, Rólunk, Hírek.
            item(menu.kapcsolat)
                .move_among_siblings(&first, Actor::System, None, 0, None)
                .await
                .expect("the first move");
            let first_pid = backend_pid(&first).await;
            let second = async {
                let txn = begin_move(&pool).await.expect("begin the second move");
                // Hírek first, in the list that the first move leaves.
                let moved = item(menu.hirek)
                    .move_among_siblings(&txn, Actor::System, None, 0, None)
                    .await
                    .expect("the second move");
                txn.commit().await.expect("commit the second move");
                moved
            };
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first move");
            };
            let (moved, ()) = tokio::join!(second, end_first);
            assert_eq!(moved.position, 0);
        })
        .await;
        assert_eq!(
            list(db, None).await,
            [(menu.hirek, 0), (menu.kapcsolat, 1), (menu.rolunk, 2)]
        );
        assert_eq!(
            reorder_entries(db)
                .await
                .iter()
                .map(|entry| entry.entity_id)
                .collect::<Vec<_>>(),
            [Some(menu.kapcsolat), Some(menu.hirek)]
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_waits_for_an_edit_of_the_item_and_labels_its_entry_with_the_saved_name() {
    // The edit holds the item's row from its version check to its commit;
    // the move waits for it, then reads the item's row as the edit left it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let stored = Entity::find_by_id(menu.hirek)
            .one(db)
            .await
            .expect("read")
            .expect("Hírek");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let editing = pool.begin().await.expect("begin the edit");
            lock_and_check::<Entity>(
                &editing,
                menu.hirek,
                BasedOn::new(stored.updated_at.into(), false),
            )
            .await
            .expect("the stored version");
            let edit_pid = backend_pid(&editing).await;
            let moving = async {
                let txn = begin_move(&pool).await.expect("begin the move");
                item(menu.hirek)
                    .move_among_siblings(&txn, Actor::System, None, 0, None)
                    .await
                    .expect("the move");
                txn.commit().await.expect("commit the move");
            };
            let end_edit = async {
                until_blocked_by(db, edit_pid).await;
                item(menu.hirek)
                    .edit(
                        &editing,
                        Actor::System,
                        &internal("Hírek és események", "/hirek"),
                        None,
                        None,
                    )
                    .await
                    .expect("the edit");
                editing.commit().await.expect("commit the edit");
            };
            tokio::join!(moving, end_edit);
        })
        .await;
        assert_eq!(
            list(db, None).await,
            [(menu.hirek, 0), (menu.rolunk, 1), (menu.kapcsolat, 2)]
        );
        let entries = reorder_entries(db).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label.as_deref(), Some("Hírek és események"));
        // The edit's revision is the only new one.
        let revisions = revisions::Model::for_record(db, "menu_items", menu.hirek)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_create_under_a_moved_list_and_the_move_both_commit() {
    // The create holds the table lock, which the move's `UPDATE` waits for,
    // and then takes Rólunk, a row that the move of the top level holds,
    // `FOR KEY SHARE` for its new item's foreign key. The move holds it
    // `FOR NO KEY UPDATE`, which lets that through, so neither waits for the
    // other in a cycle.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let creating = pool.begin().await.expect("begin the create");
            // The create's first statement, as `Model::create` runs it.
            creating
                .execute_unprepared("LOCK TABLE menu_items IN SHARE ROW EXCLUSIVE MODE")
                .await
                .expect("the table lock");
            let create_pid = backend_pid(&creating).await;
            let moving = async {
                let txn = begin_move(&pool).await.expect("begin the move");
                item(menu.kapcsolat)
                    .move_among_siblings(&txn, Actor::System, None, 0, None)
                    .await
                    .expect("the move");
                txn.commit().await.expect("commit the move");
            };
            let create = async {
                until_blocked_by(db, create_pid).await;
                let created = Model::create(
                    &creating,
                    Actor::System,
                    &internal("Alapítvány", "/alapitvany"),
                    Some(menu.rolunk),
                    None,
                )
                .await
                .expect("the create does not wait for the move");
                creating.commit().await.expect("commit the create");
                created
            };
            let ((), created) = tokio::join!(moving, create);
            assert_eq!(created.position, 2);
        })
        .await;
        assert_eq!(
            list(db, None).await,
            [(menu.kapcsolat, 0), (menu.rolunk, 1), (menu.hirek, 2)]
        );
        assert_eq!(list(db, Some(menu.rolunk)).await.len(), 3);
    })
    .await;
}
