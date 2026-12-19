//! The trash of the `menu_items` model (parity MENU-01, NEW-05; ADR 0011 §3,
//! §5, §6, ADR 0018 §3.3, ADR 0090): `ActiveModel::move_to_trash`, `restore`
//! and `purge` pass every check of the trash helper (`tests/support/trash.rs`)
//! for a user and for the system, with entries that carry the name.
//!
//! The menu's own rules: a delete is refused while live items are under the
//! item, naming the newest ones and counting all, and closes the gap that it
//! leaves, so the positions of its list stay `0..n-1`, writing nothing for
//! the other items; a restore brings the item back last among the live items
//! of the parent that it kept, and is refused while that parent is in the
//! trash, while that parent has moved under another item, or while the page
//! that the item links is in the trash, each naming the row in the way; a
//! purge is refused while any item, one in the trash included, is under the
//! item; a refused step writes nothing; each finder reads only its own side
//! of the trash, and a page of the trash says when and by whom each item was
//! deleted, with the live list's search and sorts (ADR 0011 §8).
//!
//! The locks: every step runs at `READ COMMITTED` whatever the server's
//! default (`begin_write`), takes the table lock of a move to another parent
//! (`LOCK TABLE menu_items IN EXCLUSIVE MODE`, ADR 0090 §1), and so never
//! interleaves with a move, a create or another step: a delete waits for a
//! move among the siblings and then closes the gap in the list that the move
//! left; a move among the siblings waits for a delete and then sees the
//! closed list; a create under an item waits for its delete and then finds
//! no parent, and a delete waits for a create under its item and is then
//! refused; a restore waits for a move that takes its parent under another
//! item and is then refused; a restore and a delete of the page that it
//! links meet in either order without a deadlock, the second refused; of two
//! restores of one item only the first happens; and a create, which waits
//! for a delete of its page, is refused at its field under a server default
//! of `REPEATABLE READ` too, never with a serialization error. Every name is
//! invented.

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Permission,
        history::ShownActor,
        input::{FieldError, FieldRule},
        list_query::parse,
        menu::{LIST, MenuItemInput, MenuItemKind, MenuRestoreError, PAGE_ID_FIELD},
        trash::Dependents,
    },
    models::{
        activity_log,
        menu_items::{
            ActiveModel, ChildrenInTheWay, Column, EditMenuItemError, Entity, Model,
            RestoreRefused, begin_move, begin_write, children_in_the_way, refused_parent,
            refused_restore,
        },
        pages,
        revisions::refused_field,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, QueryFilter, QueryOrder, Statement,
};

use super::menu_items_write::MenuItemSaves;
use crate::support::{
    admin_probe::account_with,
    concurrent::{
        backend_pid, commit_once_one_waits, default_isolation_level, isolation_level,
        until_blocked_by, with_second_pool,
    },
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Item `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn item(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for MenuItemSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        item(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        item(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for MenuItemSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        item(id).purge(txn, actor, None).await.map(|_| ())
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

/// Runs `step` as the handlers do, in a transaction of its own from
/// `begin_write` on `db` (see [`end`]).
async fn run<T, F>(db: &DatabaseConnection, step: F) -> ModelResult<T>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<T>,
{
    end(begin_write(db).await.expect("begin"), step).await
}

/// Moves item `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        item(id).move_to_trash(txn, Actor::System, None).await
    })
    .await
}

/// Brings item `id` back as the system.
async fn restore(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        item(id).restore(txn, Actor::System, None).await
    })
    .await
}

/// Deletes item `id` for good as the system.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        item(id).purge(txn, Actor::System, None).await
    })
    .await
}

/// The checked input of an internal link named `name`.
fn internal(name: &str) -> MenuItemInput {
    MenuItemInput::check(
        name,
        MenuItemKind::InternalLink,
        None,
        Some(&format!("/{}", name.to_lowercase())),
    )
    .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The checked input of a link named `name` to page `page_id`.
fn page_link(name: &str, page_id: i64) -> MenuItemInput {
    MenuItemInput::check(name, MenuItemKind::PageLink, Some(page_id), None)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Creates and commits `input` under `parent_id`, last among its siblings,
/// and returns its id.
async fn create_with(
    db: &DatabaseConnection,
    input: &MenuItemInput,
    parent_id: Option<i64>,
) -> i64 {
    run(db, async |txn| {
        Model::create(txn, Actor::System, input, parent_id, None).await
    })
    .await
    .unwrap_or_else(|error| panic!("create {}: {error}", input.name()))
    .id
}

/// Creates and commits an internal link named `name` under `parent_id`.
async fn create(db: &DatabaseConnection, name: &str, parent_id: Option<i64>) -> i64 {
    create_with(db, &internal(name), parent_id).await
}

/// The menu of the tests: Rólunk (with Történet, Tablók and Névadónk),
/// Hírek and Kapcsolat on the top level, in that order.
struct Menu {
    rolunk: i64,
    hirek: i64,
    kapcsolat: i64,
    tortenet: i64,
    tablok: i64,
    nevadonk: i64,
}

/// Creates [`Menu`].
async fn menu(db: &DatabaseConnection) -> Menu {
    let rolunk = create(db, "Rólunk", None).await;
    let hirek = create(db, "Hírek", None).await;
    let kapcsolat = create(db, "Kapcsolat", None).await;
    let tortenet = create(db, "Történet", Some(rolunk)).await;
    let tablok = create(db, "Tablók", Some(rolunk)).await;
    let nevadonk = create(db, "Névadónk", Some(rolunk)).await;
    Menu {
        rolunk,
        hirek,
        kapcsolat,
        tortenet,
        tablok,
        nevadonk,
    }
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

/// Every menu item, trashed ones included, by id.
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

/// The actions of the activity entries about item `id`, oldest first.
async fn entries_of(db: &DatabaseConnection, id: i64) -> Vec<String> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("menu_items"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

/// Creates a published page called `title`, with a slug of its own, and
/// returns its id.
async fn new_page(db: &DatabaseConnection, title: &str, slug: &str) -> i64 {
    db.query_one_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO pages (title, slug, published) VALUES ($1, $2, true) RETURNING id",
        [title.into(), slug.into()],
    ))
    .await
    .expect("insert the page")
    .expect("its row")
    .try_get_by_index(0)
    .expect("its id")
}

/// Moves page `page_id` to the trash as the system, as its handler does.
async fn delete_page(db: &DatabaseConnection, page_id: i64) -> ModelResult<pages::Model> {
    end(
        pages::begin_trash_step(db).await.expect("begin"),
        async |txn| {
            pages::ActiveModel {
                id: ActiveValue::Unchanged(page_id),
                ..Default::default()
            }
            .move_to_trash(txn, Actor::System, None)
            .await
        },
    )
    .await
}

/// The items in the way that `outcome` was refused for.
fn children<T: std::fmt::Debug>(outcome: ModelResult<T>) -> Dependents {
    let error = outcome.expect_err("items are in the way");
    children_in_the_way(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .items
        .clone()
}

/// Why a restore was refused, and the name that its refusal shows.
fn refused<T: std::fmt::Debug>(outcome: ModelResult<T>) -> (MenuRestoreError, String) {
    let error = outcome.expect_err("the restore is refused");
    let RestoreRefused { reason, name } = refused_restore(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone();
    (reason, name)
}

/// `total` items, of which a refusal names `names`.
fn dependents(total: i64, names: &[&str]) -> Dependents {
    Dependents {
        total,
        names: names.iter().map(|&name| name.to_owned()).collect(),
    }
}

#[tokio::test]
async fn the_menu_item_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(
            &ctx,
            "menu@example.test",
            &[],
            &[Permission::EditMenu],
            |_| {},
        )
        .await;
        let saves = MenuItemSaves::default();
        let editor = Actor::User(editor.id);
        assert_trash(&ctx.db, &saves, Actor::System, editor).await;
        assert_trash(&ctx.db, &saves, editor, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        delete(db, menu.hirek).await.expect("trashed");
        assert_eq!(
            Model::find_trashed_by_id(db, menu.hirek)
                .await
                .expect("in the trash")
                .id,
            menu.hirek
        );
        assert!(matches!(
            Model::find_trashed_by_id(db, menu.kapcsolat).await,
            Err(ModelError::EntityNotFound)
        ));
        assert!(matches!(
            Model::find_live_by_id(db, menu.hirek).await,
            Err(ModelError::EntityNotFound)
        ));
        let row = Model::find_trashed_row_by_id(db, menu.hirek)
            .await
            .expect("the row of the trash");
        assert_eq!((row.id, row.name.as_str()), (menu.hirek, "Hírek"));
        assert!(matches!(
            Model::find_trashed_row_by_id(db, menu.kapcsolat).await,
            Err(ModelError::EntityNotFound)
        ));
        let before = rows(db).await;
        for outcome in [
            run(db, async |txn| {
                ActiveModel::default()
                    .move_to_trash(txn, Actor::System, None)
                    .await
            })
            .await,
            run(db, async |txn| {
                ActiveModel::default().restore(txn, Actor::System, None).await
            })
            .await,
            run(db, async |txn| {
                ActiveModel::default().purge(txn, Actor::System, None).await
            })
            .await,
        ] {
            let error = outcome.expect_err("no id");
            assert!(
                matches!(&error, ModelError::Any(source)
                    if source.downcast_ref::<EditMenuItemError>() == Some(&EditMenuItemError::NoId)),
                "{error:?}"
            );
        }
        assert_eq!(rows(db).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_delete_closes_the_gap_in_its_list_and_writes_nothing_for_the_others() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let before = rows(db).await;
        let revisions_before = count(db, "revisions").await;
        // Tablók, the middle of Rólunk's three: Névadónk moves up.
        let deleted = delete(db, menu.tablok).await.expect("trashed");
        assert_eq!(deleted.position, 1, "the item keeps its stored position");
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.tortenet, 0), (menu.nevadonk, 1)]
        );
        // Hírek, the middle of the top level: Kapcsolat moves up.
        delete(db, menu.hirek).await.expect("trashed");
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1)]
        );
        // Only the positions of the others changed: no audit column, no
        // revision, and one `delete` entry for each deleted item, none for
        // the others.
        let after = rows(db).await;
        for (old, new) in before.iter().zip(&after) {
            if old.id == menu.tablok || old.id == menu.hirek {
                continue;
            }
            assert_eq!(
                Model {
                    position: old.position,
                    ..new.clone()
                },
                *old,
                "item {} changed only its position",
                old.id
            );
        }
        assert_eq!(count(db, "revisions").await, revisions_before);
        assert_eq!(
            entries_of(db, menu.tablok).await.last().map(String::as_str),
            Some("delete")
        );
        assert!(
            !entries_of(db, menu.nevadonk)
                .await
                .contains(&"delete".to_owned())
        );
        assert!(
            !entries_of(db, menu.nevadonk)
                .await
                .contains(&"reorder".to_owned())
        );
        // The last of a list leaves no gap.
        delete(db, menu.nevadonk).await.expect("trashed");
        assert_eq!(list(db, Some(menu.rolunk)).await, [(menu.tortenet, 0)]);
    })
    .await;
}

#[tokio::test]
async fn a_restore_comes_back_last_in_its_list_and_the_positions_stay_dense() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        delete(db, menu.tortenet).await.expect("trashed");
        delete(db, menu.rolunk)
            .await
            .expect_err("Tablók and Névadónk are under it");
        // A move among the siblings meanwhile: Névadónk first.
        let txn = begin_move(db).await.expect("begin the move");
        item(menu.nevadonk)
            .move_to(&txn, Actor::System, Some(menu.rolunk), 0, None)
            .await
            .expect("moved");
        txn.commit().await.expect("commit the move");
        let restored = restore(db, menu.tortenet).await.expect("restored");
        assert_eq!(
            (restored.parent_id, restored.position, restored.deleted_at),
            (Some(menu.rolunk), 2, None)
        );
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.nevadonk, 0), (menu.tablok, 1), (menu.tortenet, 2)]
        );
        // A top-level item: last on the top level.
        delete(db, menu.hirek).await.expect("trashed");
        restore(db, menu.hirek).await.expect("restored");
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1), (menu.hirek, 2)]
        );
        assert_eq!(
            entries_of(db, menu.hirek).await,
            ["create", "delete", "restore"]
        );
    })
    .await;
}

#[tokio::test]
async fn live_items_refuse_a_delete_and_any_item_refuses_a_purge_by_name_and_number() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        for name in ["Tanárok", "Diákok", "Szülők"] {
            create(db, name, Some(menu.rolunk)).await;
        }
        let before = rows(db).await;
        // The newest five of the six, by name, and the number of all.
        assert_eq!(
            children(delete(db, menu.rolunk).await),
            dependents(6, &["Szülők", "Diákok", "Tanárok", "Névadónk", "Tablók"])
        );
        assert_eq!(rows(db).await, before, "a refused delete writes nothing");
        // Once every item under it is in the trash, the delete goes, but
        // the purge waits for those in the trash too.
        let under: Vec<i64> = list(db, Some(menu.rolunk))
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        for id in &under {
            delete(db, *id).await.expect("trashed");
        }
        delete(db, menu.rolunk)
            .await
            .expect("no live item under it");
        let before = rows(db).await;
        assert_eq!(children(purge(db, menu.rolunk).await).total, 6);
        assert_eq!(rows(db).await, before, "a refused purge writes nothing");
        for id in &under {
            purge(db, *id).await.expect("purged");
        }
        purge(db, menu.rolunk).await.expect("nothing under it");
        assert!(
            Entity::find_by_id(menu.rolunk)
                .one(db)
                .await
                .expect("read")
                .is_none()
        );
        // A refusal says what it is in English for the log.
        assert_eq!(
            ChildrenInTheWay {
                items: dependents(2, &["A", "B"])
            }
            .to_string(),
            "2 menu items are under the menu item"
        );
    })
    .await;
}

#[tokio::test]
async fn a_restore_under_a_trashed_parent_is_refused_by_the_parents_name_and_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        for id in [menu.tortenet, menu.tablok, menu.nevadonk, menu.rolunk] {
            delete(db, id).await.expect("trashed");
        }
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        assert_eq!(
            refused(restore(db, menu.tablok).await),
            (MenuRestoreError::ParentTrashed, "Rólunk".to_owned())
        );
        assert_eq!(rows(db).await, before);
        assert_eq!(count(db, "activity_log").await, entries);
        // The parent first, then the item.
        restore(db, menu.rolunk).await.expect("restored");
        restore(db, menu.tablok).await.expect("restored");
        assert_eq!(list(db, Some(menu.rolunk)).await, [(menu.tablok, 0)]);
    })
    .await;
}

#[tokio::test]
async fn a_restore_under_a_parent_that_moved_under_another_item_is_refused() {
    // ADR 0090 "Follow-up work": Kapcsolat's only item goes to the trash, and
    // Kapcsolat, empty now, moves under Hírek. Its item would be on a third
    // level.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let terkep = create(db, "Térkép", Some(menu.kapcsolat)).await;
        delete(db, terkep).await.expect("trashed");
        let txn = begin_move(db).await.expect("begin the move");
        item(menu.kapcsolat)
            .move_to(&txn, Actor::System, Some(menu.hirek), 0, None)
            .await
            .expect("an empty item moves under another");
        txn.commit().await.expect("commit the move");
        let before = rows(db).await;
        assert_eq!(
            refused(restore(db, terkep).await),
            (MenuRestoreError::MaxDepth, "Kapcsolat".to_owned())
        );
        assert_eq!(rows(db).await, before);
        // Back on the top level, Kapcsolat takes it again.
        let txn = begin_move(db).await.expect("begin the move");
        item(menu.kapcsolat)
            .move_to(&txn, Actor::System, None, 9, None)
            .await
            .expect("back on the top level");
        txn.commit().await.expect("commit the move");
        restore(db, terkep).await.expect("restored");
        assert_eq!(list(db, Some(menu.kapcsolat)).await, [(terkep, 0)]);
    })
    .await;
}

#[tokio::test]
async fn a_restore_of_an_item_whose_page_is_in_the_trash_is_refused_by_the_pages_title() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let page = new_page(db, "Felvételi tájékoztató", "felveteli").await;
        let felveteli = create_with(db, &page_link("Felvételi", page), Some(menu.rolunk)).await;
        delete(db, felveteli).await.expect("trashed");
        // No live item links the page now, so it goes to the trash.
        delete_page(db, page).await.expect("the page is trashed");
        let before = rows(db).await;
        assert_eq!(
            refused(restore(db, felveteli).await),
            (
                MenuRestoreError::PageTrashed,
                "Felvételi tájékoztató".to_owned()
            )
        );
        assert_eq!(rows(db).await, before);
        // A hidden page is no refusal: only the public menu leaves it out.
        db.execute_unprepared(&format!(
            "UPDATE pages SET deleted_at = NULL, published = false WHERE id = {page}"
        ))
        .await
        .expect("a hidden live page");
        restore(db, felveteli).await.expect("restored");
    })
    .await;
}

#[tokio::test]
async fn a_page_of_the_trash_says_when_and_by_whom_each_item_was_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let editor = account_with(
            &ctx,
            "menu@example.test",
            &[],
            &[Permission::EditMenu],
            |_| {},
        )
        .await;
        run(db, async |txn| {
            item(menu.tablok)
                .move_to_trash(txn, Actor::User(editor.id), None)
                .await
        })
        .await
        .expect("trashed");
        delete(db, menu.hirek).await.expect("trashed");
        let page = |raw: &str| {
            let query = parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
            async move {
                Model::list_trashed_page(db, &query)
                    .await
                    .unwrap_or_else(|error| panic!("{error}"))
            }
        };
        let all = page("trashed=true").await;
        assert_eq!(all.total, 2);
        // The newest item first, as in the live list, whenever it was deleted.
        let listed: Vec<_> = all
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, row.parent_name.clone(), deletion.by.clone()))
            .collect();
        assert_eq!(
            listed,
            [
                (
                    menu.tablok,
                    Some("Rólunk".to_owned()),
                    ShownActor::User {
                        name: editor.name.clone(),
                        active: true
                    }
                ),
                (menu.hirek, None, ShownActor::System),
            ]
        );
        // The search and the sorts of the live list, on the trash only.
        let searched = page("trashed=true&q=tabl").await;
        assert_eq!(
            searched
                .rows
                .iter()
                .map(|(row, _)| row.id)
                .collect::<Vec<_>>(),
            [menu.tablok]
        );
        let by_name = page("trashed=true&sort=name&order=ASC").await;
        assert_eq!(
            by_name
                .rows
                .iter()
                .map(|(row, _)| row.id)
                .collect::<Vec<_>>(),
            [menu.hirek, menu.tablok]
        );
        // The live list leaves them out.
        let live = Model::list_live_page(db, &parse(&LIST, None).expect("default"))
            .await
            .expect("the live list");
        assert_eq!(live.total, 4);
    })
    .await;
}

#[tokio::test]
async fn every_step_runs_at_read_committed_whatever_the_default() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| async move {
            let txn = begin_write(&pool).await.expect("begin");
            assert_eq!(isolation_level(&txn).await, "read committed");
            txn.rollback().await.expect("roll back");
        })
        .await;
    })
    .await;
}

/// Begins a move among the siblings on `pool`: item `id` to `index` of its
/// own list, uncommitted, so that it holds its list's rows; returns its
/// transaction and its server process id.
async fn hold_a_move(
    pool: &DatabaseConnection,
    id: i64,
    parent_id: Option<i64>,
    index: i64,
) -> (DatabaseTransaction, i32) {
    let txn = begin_move(pool).await.expect("begin the move");
    item(id)
        .move_to(&txn, Actor::System, parent_id, index, None)
        .await
        .expect("the move");
    let pid = backend_pid(&txn).await;
    (txn, pid)
}

/// Begins `step` in a transaction from `begin_write` on `pool` and runs it
/// up to its end, uncommitted, so that it holds the table lock; returns its
/// transaction and its server process id.
async fn hold<F>(pool: &DatabaseConnection, step: F) -> (DatabaseTransaction, i32)
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = begin_write(pool).await.expect("begin the step");
    step(&txn).await.expect("the step");
    let pid = backend_pid(&txn).await;
    (txn, pid)
}

/// Commits `first` once a session of `db` waits for it.
async fn commit_when_blocked(db: &DatabaseConnection, first: DatabaseTransaction, pid: i32) {
    until_blocked_by(db, pid).await;
    first.commit().await.expect("commit the first");
}

#[tokio::test]
async fn a_delete_waits_for_a_move_among_the_siblings_and_closes_the_gap_in_its_list() {
    // Névadónk goes first in Rólunk; Tablók, then the second, goes to the
    // trash. A delete that read the list before the move would renumber
    // the list that the move left. It waits for the move's row locks under
    // its table lock, and then reads the list as the move left it. The
    // sessions start under `REPEATABLE READ`, under which the read after
    // the lock would miss the move.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, pid) = hold_a_move(&pool, menu.nevadonk, Some(menu.rolunk), 0).await;
            let (deleted, ()) = tokio::join!(
                delete(&pool, menu.tablok),
                commit_when_blocked(db, first, pid)
            );
            deleted.expect("trashed");
        })
        .await;
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.nevadonk, 0), (menu.tortenet, 1)]
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_among_the_siblings_waits_for_a_delete_and_sees_the_closed_list() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, pid) = hold(&pool, async |txn| {
                item(menu.tortenet)
                    .move_to_trash(txn, Actor::System, None)
                    .await
            })
            .await;
            let moving = async {
                let txn = begin_move(&pool).await.expect("begin the move");
                // Névadónk to the first place of the list that the delete
                // closed.
                let moved = item(menu.nevadonk)
                    .move_to(&txn, Actor::System, Some(menu.rolunk), 0, None)
                    .await;
                txn.commit().await.expect("commit the move");
                moved
            };
            let (moved, ()) = tokio::join!(moving, commit_when_blocked(db, first, pid));
            assert_eq!(moved.expect("moved").position, 0);
        })
        .await;
        assert_eq!(
            list(db, Some(menu.rolunk)).await,
            [(menu.nevadonk, 0), (menu.tablok, 1)]
        );
    })
    .await;
}

#[tokio::test]
async fn a_create_under_an_item_waits_for_its_delete_and_finds_no_parent() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, pid) = hold(&pool, async |txn| {
                item(menu.hirek)
                    .move_to_trash(txn, Actor::System, None)
                    .await
            })
            .await;
            let creating = run(&pool, async |txn| {
                Model::create(
                    txn,
                    Actor::System,
                    &internal("Archívum"),
                    Some(menu.hirek),
                    None,
                )
                .await
            });
            let (created, ()) = tokio::join!(creating, commit_when_blocked(db, first, pid));
            let error = created.expect_err("the parent is in the trash");
            assert!(refused_parent(&error).is_some(), "{error:?}");
        })
        .await;
        assert_eq!(list(db, Some(menu.hirek)).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_delete_waits_for_a_create_under_its_item_and_is_then_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, pid) = hold(&pool, async |txn| {
                Model::create(
                    txn,
                    Actor::System,
                    &internal("Archívum"),
                    Some(menu.hirek),
                    None,
                )
                .await
            })
            .await;
            let (deleted, ()) = tokio::join!(
                delete(&pool, menu.hirek),
                commit_when_blocked(db, first, pid)
            );
            assert_eq!(children(deleted), dependents(1, &["Archívum"]));
        })
        .await;
        Model::find_live_by_id(db, menu.hirek)
            .await
            .expect("still live");
    })
    .await;
}

#[tokio::test]
async fn a_restore_waits_for_a_move_of_its_parent_under_another_item_and_is_then_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        let terkep = create(db, "Térkép", Some(menu.kapcsolat)).await;
        delete(db, terkep).await.expect("trashed");
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, pid) = hold_a_move(&pool, menu.kapcsolat, Some(menu.hirek), 0).await;
            let (restored, ()) =
                tokio::join!(restore(&pool, terkep), commit_when_blocked(db, first, pid));
            assert_eq!(
                refused(restored),
                (MenuRestoreError::MaxDepth, "Kapcsolat".to_owned())
            );
        })
        .await;
        Model::find_trashed_by_id(db, terkep)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn of_two_restores_of_one_item_only_the_first_happens() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        delete(db, menu.hirek).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, pid) = hold(&pool, async |txn| {
                item(menu.hirek).restore(txn, Actor::System, None).await
            })
            .await;
            let (second, ()) = tokio::join!(
                restore(&pool, menu.hirek),
                commit_when_blocked(db, first, pid)
            );
            assert!(
                matches!(second, Err(ModelError::EntityNotFound)),
                "{second:?}"
            );
        })
        .await;
        assert_eq!(
            entries_of(db, menu.hirek).await,
            ["create", "delete", "restore"]
        );
        assert_eq!(
            list(db, None).await,
            [(menu.rolunk, 0), (menu.kapcsolat, 1), (menu.hirek, 2)]
        );
    })
    .await;
}

#[tokio::test]
async fn a_restore_that_waits_for_a_delete_of_its_page_is_refused() {
    // The page's delete holds the page row; the restore, under its table
    // lock, waits for it with `FOR SHARE`, and then reads the page in the
    // trash. The page's delete reads the menu items with a plain read, so
    // the two never wait for each other in a cycle.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let page = new_page(db, "Felvételi tájékoztató", "felveteli").await;
        let felveteli = create_with(db, &page_link("Felvételi", page), None).await;
        delete(db, felveteli).await.expect("trashed");
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pages::begin_trash_step(&pool).await.expect("begin");
            pages::ActiveModel {
                id: ActiveValue::Unchanged(page),
                ..Default::default()
            }
            .move_to_trash(&first, Actor::System, None)
            .await
            .expect("no live item links the page");
            let (restored, ()) =
                tokio::join!(restore(&pool, felveteli), commit_once_one_waits(db, first));
            assert_eq!(refused(restored).0, MenuRestoreError::PageTrashed);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_delete_of_a_page_waits_for_a_restore_of_an_item_that_links_it_and_is_then_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let page = new_page(db, "Felvételi tájékoztató", "felveteli").await;
        let felveteli = create_with(db, &page_link("Felvételi", page), None).await;
        delete(db, felveteli).await.expect("trashed");
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let (first, _) = hold(&pool, async |txn| {
                item(felveteli).restore(txn, Actor::System, None).await
            })
            .await;
            let (deleted, ()) =
                tokio::join!(delete_page(&pool, page), commit_once_one_waits(db, first));
            let error = deleted.expect_err("a live item links the page");
            assert_eq!(
                pages::menu_items_in_the_way(&error).map(|items| items.total),
                Some(1),
                "{error:?}"
            );
        })
        .await;
        Model::find_live_by_id(db, felveteli)
            .await
            .expect("restored");
    })
    .await;
}

#[tokio::test]
async fn a_create_that_waits_for_a_delete_of_its_page_is_refused_at_its_field_under_repeatable_read()
 {
    // A server default of `REPEATABLE READ` would end the create's
    // `FOR SHARE` of the page, once the page's delete commits, in a
    // serialization error, a `500`; `begin_write` keeps it `READ
    // COMMITTED`, which reads the page in the trash and refuses it at
    // `page_id`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let page = new_page(db, "Felvételi tájékoztató", "felveteli").await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pages::begin_trash_step(&pool).await.expect("begin");
            pages::ActiveModel {
                id: ActiveValue::Unchanged(page),
                ..Default::default()
            }
            .move_to_trash(&first, Actor::System, None)
            .await
            .expect("no item links the page");
            let creating = run(&pool, async |txn| {
                Model::create(
                    txn,
                    Actor::System,
                    &page_link("Felvételi", page),
                    None,
                    None,
                )
                .await
            });
            let (created, ()) = tokio::join!(creating, commit_once_one_waits(db, first));
            let error = created.expect_err("the page is in the trash");
            assert_eq!(
                refused_field(&error),
                Some(FieldError::new(PAGE_ID_FIELD, FieldRule::UnavailableRecord)),
                "{error:?}"
            );
        })
        .await;
        assert_eq!(count(db, "menu_items").await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_entries_of_the_steps_name_the_item() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let menu = menu(db).await;
        delete(db, menu.hirek).await.expect("trashed");
        restore(db, menu.hirek).await.expect("restored");
        delete(db, menu.hirek).await.expect("trashed");
        purge(db, menu.hirek).await.expect("purged");
        let entries = activity_log::Entity::find()
            .filter(activity_log::Column::EntityId.eq(menu.hirek))
            .order_by_asc(activity_log::Column::Id)
            .all(db)
            .await
            .expect("read the entries");
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.action().expect("an action"), entry.label.as_deref()))
                .collect::<Vec<_>>(),
            [
                (Action::Create, Some("Hírek")),
                (Action::Delete, Some("Hírek")),
                (Action::Restore, Some("Hírek")),
                (Action::Delete, Some("Hírek")),
                (Action::Purge, Some("Hírek")),
            ]
        );
    })
    .await;
}
