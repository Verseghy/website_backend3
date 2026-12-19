//! The move of a menu item, `ActiveModel::move_to` of the `menu_items`
//! model (parity MENU-03; ADR 0011 §4, §5, ADR 0018 §3.2, §3.3, ADR 0080,
//! ADR 0090).
//!
//! Among its siblings: the item's list gets the positions `0..n-1` in its
//! new order, with the item at the index, clamped, and no other list
//! changes; one `reorder` entry names the item, without details, and no
//! revision or audit column changes; a move to the item's own place writes
//! nothing; a gap and a trashed sibling's place are left behind; a missing
//! or trashed item and an active model without an id are refused and write
//! nothing; a refused entry rolls the move back; the move's transaction is
//! `READ COMMITTED` whatever the database's default; two moves of one list
//! at the same moment both count, the second after the first; and neither an
//! edit that holds a sibling's row nor a create that holds the table and
//! then takes the moved list's parent for its new item deadlocks with a
//! move.
//!
//! To another parent: both lists are renumbered, the item takes its new
//! parent, and the same one `reorder` entry and nothing else is written, its
//! details naming the old and the new parent, null for the top level; a
//! parent that is missing or in the trash, the item itself or one under it
//! (a cycle) and a parent too deep for the menu's two levels are refused and
//! write nothing; and under its table lock, two such moves cannot together
//! take items deeper than the cap, a move among siblings waits for it and
//! then sees its list as it left it, a move among siblings whose item it
//! took goes where it names and its entry names the parent that it took the
//! item from, a second move to the parent that it gave the item stays among
//! that parent's items and its entry names no parent, a create under the
//! moved item waits and then meets the depth
//! it left, it waits for a create under its item and then counts the new
//! item, and an edit that holds the item's row and the move both commit.
//! Every name is invented.

use backend3::{
    domain::{
        activity::{Action, Actor},
        menu::{MenuItemInput, MenuItemKind, MenuMoveError, MenuParentError},
    },
    models::{
        activity_log,
        menu_items::{
            ActiveModel, Column, EditMenuItemError, Entity, Model, begin_move, refused_move,
            refused_parent,
        },
        revisions,
        stale_save::{BasedOn, lock_and_check},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::json;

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
        .move_to(&txn, actor, parent_id, index, Some("menu-move".to_owned()))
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
async fn a_move_to_another_parent_renumbers_both_lists_and_writes_one_reorder_entry() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let before = rows(db).await;
        let revisions_before = count(db, "revisions").await;
        // Hírek under Rólunk, between Történet and Tablók: the top level
        // closes its place, and Tablók makes room.
        let moved = move_item(db, Actor::System, menu.hirek, Some(menu.rolunk), 1)
            .await
            .expect("the move");
        assert_eq!(
            (moved.id, moved.parent_id, moved.position),
            (menu.hirek, Some(menu.rolunk), 1)
        );
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1)]
        );
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.tortenet, 0), (menu.hirek, 1), (menu.tablok, 2)]
        );
        // A place is no property, under another parent either (ADR 0080 §2,
        // ADR 0090 §2): no revision, and the audit columns, the version among
        // them (ADR 0064), stay.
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
        assert_eq!(
            (entry.entity_type.as_deref(), entry.entity_id),
            (Some("menu_items"), Some(menu.hirek))
        );
        assert_eq!(entry.label.as_deref(), Some("Hírek"));
        assert_eq!(entry.revision_id, None);
        // The entry names where the item came from and went, the top level
        // as null (ADR 0090 §2; research: DECISIONS R61 (D277)).
        assert_eq!(
            entry.details,
            Some(json!({"old_parent_id": null, "new_parent_id": menu.rolunk}))
        );
        assert_eq!(entry.request_id.as_deref(), Some("menu-move"));

        // Történet out to the top level, first, at the place that it had:
        // its parent changes all the same.
        move_item(db, Actor::System, menu.tortenet, None, 0)
            .await
            .expect("the move");
        assert_eq!(
            list(db, None).await,
            [(menu.tortenet, 0), (menu.rolunk, 1), (menu.kapcsolat, 2)]
        );
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.hirek, 0), (menu.tablok, 1)]
        );
        // Last under Rólunk, clamped, from the top level's first place.
        move_item(db, Actor::System, menu.tortenet, Some(menu.rolunk), 99)
            .await
            .expect("the move");
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1)]
        );
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.hirek, 0), (menu.tablok, 1), (menu.tortenet, 2)]
        );
        // Tablók from Rólunk to Kapcsolat, from one menücsoport to another.
        move_item(db, Actor::System, menu.tablok, Some(menu.kapcsolat), 0)
            .await
            .expect("the move");
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.hirek, 0), (menu.tortenet, 1)]
        );
        assert_eq!(list(db, Some(menu.kapcsolat)).await, [(menu.tablok, 0)]);
        assert_eq!(
            reorder_entries(db)
                .await
                .into_iter()
                .map(|entry| (entry.entity_id, entry.details))
                .collect::<Vec<_>>(),
            [
                (
                    Some(menu.hirek),
                    Some(json!({"old_parent_id": null, "new_parent_id": menu.rolunk}))
                ),
                (
                    Some(menu.tortenet),
                    Some(json!({"old_parent_id": menu.rolunk, "new_parent_id": null}))
                ),
                (
                    Some(menu.tortenet),
                    Some(json!({"old_parent_id": null, "new_parent_id": menu.rolunk}))
                ),
                (
                    Some(menu.tablok),
                    Some(json!({"old_parent_id": menu.rolunk, "new_parent_id": menu.kapcsolat}))
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_to_a_parent_that_the_menu_refuses_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        db.execute_unprepared(&format!(
            "UPDATE menu_items SET deleted_at = now() WHERE id = {}",
            menu.kapcsolat
        ))
        .await
        .expect("trash Kapcsolat");
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        for (id, parent, refusal) in [
            // Missing, and in the trash.
            (menu.hirek, Some(999_999), MenuMoveError::UnavailableParent),
            (
                menu.hirek,
                Some(menu.kapcsolat),
                MenuMoveError::UnavailableParent,
            ),
            (
                menu.tortenet,
                Some(menu.kapcsolat),
                MenuMoveError::UnavailableParent,
            ),
            // Under itself, and under one of its own items: a cycle, before
            // the depth.
            (menu.rolunk, Some(menu.rolunk), MenuMoveError::Cycle),
            (menu.rolunk, Some(menu.tortenet), MenuMoveError::Cycle),
            (menu.tortenet, Some(menu.tortenet), MenuMoveError::Cycle),
            // Rólunk takes its two items a level down, and Hírek or
            // Történet would go to a third level.
            (menu.rolunk, Some(menu.hirek), MenuMoveError::MaxDepth),
            (menu.hirek, Some(menu.tablok), MenuMoveError::MaxDepth),
            (menu.tortenet, Some(menu.tablok), MenuMoveError::MaxDepth),
        ] {
            let error = move_item(db, Actor::System, id, parent, 0)
                .await
                .expect_err("refused");
            assert_eq!(
                refused_move(&error),
                Some(refusal),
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
        for (id, parent) in [
            (999_999, None),
            (menu.tablok, Some(menu.rolunk)),
            (menu.tablok, None),
        ] {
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
            .move_to(&txn, Actor::System, None, 0, None)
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
                .move_to(&first, Actor::System, None, 0, None)
                .await
                .expect("the first move");
            let first_pid = backend_pid(&first).await;
            let second = async {
                let txn = begin_move(&pool).await.expect("begin the second move");
                // Hírek first, in the list that the first move leaves.
                let moved = item(menu.hirek)
                    .move_to(&txn, Actor::System, None, 0, None)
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
                    .move_to(&txn, Actor::System, None, 0, None)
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
                    .move_to(&txn, Actor::System, None, 0, None)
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

/// Begins a move to another parent on `pool` and runs it up to its writes:
/// item `id` under `parent_id` at `index`, uncommitted, so that it holds its
/// table lock; returns its transaction and its server process id.
async fn hold_a_move(
    pool: &DatabaseConnection,
    id: i64,
    parent_id: Option<i64>,
    index: i64,
) -> (DatabaseTransaction, i32) {
    let txn = begin_move(pool).await.expect("begin the first move");
    item(id)
        .move_to(&txn, Actor::System, parent_id, index, None)
        .await
        .expect("the first move");
    let pid = backend_pid(&txn).await;
    (txn, pid)
}

/// Runs move `id` under `parent_id` at `index` in a transaction of its own
/// on `pool`, which commits when the move is accepted.
async fn second_move(
    pool: &DatabaseConnection,
    id: i64,
    parent_id: Option<i64>,
    index: i64,
) -> ModelResult<Model> {
    let txn = begin_move(pool).await.expect("begin the second move");
    let outcome = item(id)
        .move_to(&txn, Actor::System, parent_id, index, None)
        .await;
    if outcome.is_ok() {
        txn.commit().await.expect("commit the second move");
    } else {
        txn.rollback().await.expect("roll the second move back");
    }
    outcome
}

#[tokio::test]
async fn two_moves_to_other_parents_cannot_together_go_deeper_than_the_menu() {
    // Each is fine on its own, and their lists do not meet: Tablók from
    // Rólunk under Hírek, and Hírek from the top level under Kapcsolat.
    // Together they would put Tablók on a third level. The second waits for
    // the first one's table lock, then reads Hírek with its new item, and
    // refuses. The sessions start under `REPEATABLE READ`, under which the
    // read after the lock would not see the first move.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, first_pid) = hold_a_move(&pool, menu.tablok, Some(menu.hirek), 0).await;
            assert_eq!(isolation_level(&first).await, "read committed");
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first move");
            };
            let (refused, ()) = tokio::join!(
                second_move(&pool, menu.hirek, Some(menu.kapcsolat), 0),
                end_first
            );
            let error = refused.expect_err("too deep together");
            assert_eq!(
                refused_move(&error),
                Some(MenuMoveError::MaxDepth),
                "{error:?}"
            );
        })
        .await;
        assert_eq!(list(db, Some(menu.hirek)).await, [(menu.tablok, 0)]);
        assert_eq!(list(db, Some(menu.kapcsolat)).await, []);
        assert_eq!(reorder_entries(db).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_move_among_siblings_waits_for_a_move_to_another_parent_and_sees_its_list() {
    // Kapcsolat goes first under Rólunk. A move of Tablók within Rólunk
    // that read its list before would renumber Történet and Tablók over
    // Kapcsolat's place; it waits for the table lock instead and then locks
    // the list with Kapcsolat in it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, first_pid) = hold_a_move(&pool, menu.kapcsolat, Some(menu.rolunk), 0).await;
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first move");
            };
            let (moved, ()) = tokio::join!(
                second_move(&pool, menu.tablok, Some(menu.rolunk), 0),
                end_first
            );
            assert_eq!(moved.expect("the second move").position, 0);
        })
        .await;
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.tablok, 0), (menu.kapcsolat, 1), (menu.tortenet, 2)]
        );
        assert_eq!(list(db, None).await, [(menu.rolunk, 0), (menu.hirek, 1)]);
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_move_among_siblings_whose_item_another_move_took_goes_where_it_names() {
    // The second move reads Hírek on the top level and asks for its first
    // place there. While it waits for the list's locks, the first takes
    // Hírek under Rólunk; the locked list no longer has it, so the second
    // gives the list back and takes Hírek to where it names: first on the
    // top level.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, first_pid) = hold_a_move(&pool, menu.hirek, Some(menu.rolunk), 2).await;
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first move");
            };
            let (moved, ()) = tokio::join!(second_move(&pool, menu.hirek, None, 0), end_first);
            let moved = moved.expect("the second move");
            assert_eq!((moved.parent_id, moved.position), (None, 0));
        })
        .await;
        assert_eq!(
            list(db, None).await,
            [(menu.hirek, 0), (menu.rolunk, 1), (menu.kapcsolat, 2)]
        );
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.tortenet, 0), (menu.tablok, 1)]
        );
        // Both moves are logged, and the second names the parent that the
        // first one gave the item, as read under its lock, not the top
        // level that its screen showed (ADR 0090, Q3).
        assert_eq!(
            reorder_entries(db)
                .await
                .into_iter()
                .map(|entry| (entry.entity_id, entry.details))
                .collect::<Vec<_>>(),
            [
                (
                    Some(menu.hirek),
                    Some(json!({"old_parent_id": null, "new_parent_id": menu.rolunk}))
                ),
                (
                    Some(menu.hirek),
                    Some(json!({"old_parent_id": menu.rolunk, "new_parent_id": null}))
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_to_a_parent_that_another_move_gave_the_item_meanwhile_is_a_move_among_siblings() {
    // Two editors press „Beljebb” on Hírek, both into Rólunk. The second
    // reads Hírek on the top level and so takes the table lock; while it
    // waits, the first puts Hírek last under Rólunk. Under the lock the
    // second reads Hírek already there: its move stays among Rólunk's items
    // (to the first place that it names), and its entry names no parent,
    // since the item did not change parent in it. The old parent comes from
    // that read under the lock, never from the request or the first read
    // (ADR 0090 §2).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, first_pid) = hold_a_move(&pool, menu.hirek, Some(menu.rolunk), 2).await;
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first move");
            };
            let (moved, ()) = tokio::join!(
                second_move(&pool, menu.hirek, Some(menu.rolunk), 0),
                end_first
            );
            let moved = moved.expect("the second move");
            assert_eq!((moved.parent_id, moved.position), (Some(menu.rolunk), 0));
        })
        .await;
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.hirek, 0), (menu.tortenet, 1), (menu.tablok, 2)]
        );
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1)]
        );
        assert_eq!(
            reorder_entries(db)
                .await
                .into_iter()
                .map(|entry| (entry.entity_id, entry.details))
                .collect::<Vec<_>>(),
            [
                (
                    Some(menu.hirek),
                    Some(json!({"old_parent_id": null, "new_parent_id": menu.rolunk}))
                ),
                (Some(menu.hirek), None),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_create_under_a_moved_item_waits_and_meets_the_depth_that_the_move_left() {
    // Hírek goes under Rólunk. A create under Hírek waits for the move's
    // table lock, then reads Hírek on the second level, and refuses.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, first_pid) = hold_a_move(&pool, menu.hirek, Some(menu.rolunk), 0).await;
            let create = async {
                let txn = pool.begin().await.expect("begin the create");
                let created = Model::create(
                    &txn,
                    Actor::System,
                    &internal("Pályázatok", "/palyazatok"),
                    Some(menu.hirek),
                    None,
                )
                .await;
                txn.rollback().await.expect("roll the create back");
                created
            };
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the move");
            };
            let (created, ()) = tokio::join!(create, end_first);
            let error = created.expect_err("too deep");
            assert_eq!(
                refused_parent(&error),
                Some(MenuParentError::MaxDepth),
                "{error:?}"
            );
        })
        .await;
        assert_eq!(list(db, Some(menu.hirek)).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_move_to_another_parent_waits_for_a_create_under_its_item_and_counts_it() {
    // A create under Hírek holds the table, then the move of Hírek under
    // Rólunk waits for it, reads Hírek with its new item, and refuses: the
    // two would make three levels.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let creating = pool.begin().await.expect("begin the create");
            Model::create(
                &creating,
                Actor::System,
                &internal("Pályázatok", "/palyazatok"),
                Some(menu.hirek),
                None,
            )
            .await
            .expect("the create");
            let create_pid = backend_pid(&creating).await;
            let end_create = async {
                until_blocked_by(db, create_pid).await;
                creating.commit().await.expect("commit the create");
            };
            let (refused, ()) = tokio::join!(
                second_move(&pool, menu.hirek, Some(menu.rolunk), 0),
                end_create
            );
            let error = refused.expect_err("too deep with the new item");
            assert_eq!(
                refused_move(&error),
                Some(MenuMoveError::MaxDepth),
                "{error:?}"
            );
        })
        .await;
        assert_eq!(list(db, Some(menu.hirek)).await.len(), 1);
        assert_eq!(reorder_entries(db).await.len(), 0);
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_holds_the_item_and_a_move_to_another_parent_both_commit() {
    // The edit holds Hírek's row from its version check on, so the move's
    // table lock waits for it. The edit's own `UPDATE` asks for a lock on
    // the table that the waiting move's request conflicts with; PostgreSQL
    // grants it first, because the edit already holds a lock that the move
    // waits for, so the edit commits and the move then reads its name.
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
            let (moved, ()) = tokio::join!(
                second_move(&pool, menu.hirek, Some(menu.rolunk), 0),
                end_edit
            );
            assert_eq!(moved.expect("the move").parent_id, Some(menu.rolunk));
        })
        .await;
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.hirek, 0), (menu.tortenet, 1), (menu.tablok, 2)]
        );
        let entries = reorder_entries(db).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label.as_deref(), Some("Hírek és események"));
    })
    .await;
}
