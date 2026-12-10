//! The menu item writes of the `menu_items` model (parity MENU-01, MENU-02,
//! SHR-10, SHR-13; ADR 0011 §2-§7, ADR 0018 §3): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system; each kind
//! is stored with its one target; a create appends the item last among the
//! live items of its parent, the top level being one group, a trashed item
//! not counted, and an edit never moves it (ADR 0018 §3.3); the page that a
//! save links stays locked `FOR SHARE` until the save ends, so a move of the
//! page to the trash waits for it; a page that is missing or in the trash
//! and a parent that is missing, in the trash or below the top level are
//! refused and write nothing, while a hidden page is allowed; an edit of a
//! missing or trashed item is `EntityNotFound`; two creates at the same
//! moment get the next two positions, the second after the first commits;
//! and an edit that holds its row while a create holds the table finishes
//! after the create, without a deadlock. Every name is invented.

use std::sync::atomic::{AtomicU32, Ordering};

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Permission,
        input::{FieldError, FieldRule},
        menu::{MenuItemInput, MenuItemKind, MenuItemRevision, MenuParentError, PAGE_ID_FIELD},
        revision::Reason,
    },
    models::{
        activity_log,
        menu_items::{ActiveModel, EditMenuItemError, Entity, Model, refused_parent},
        revisions,
        stale_save::{BasedOn, lock_and_check},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, Statement, TransactionTrait,
};
use serde_json::json;

use super::pages_write::{backend_pid, until_blocked_by};
use crate::support::{
    admin_probe::account_with,
    concurrent::with_second_pool,
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The checked input of an item; panics on a refusal.
///
/// - `name`: the name.
/// - `kind`: the kind.
/// - `page_id`: the page of a page link.
/// - `link`: the link of the two other kinds.
pub fn input(
    name: &str,
    kind: MenuItemKind,
    page_id: Option<i64>,
    link: Option<&str>,
) -> MenuItemInput {
    MenuItemInput::check(name, kind, page_id, link)
        .unwrap_or_else(|error| panic!("{name} {kind:?}: {error}"))
}

/// The checked input of an internal link named `name` to `link`.
fn internal(name: &str, link: &str) -> MenuItemInput {
    input(name, MenuItemKind::InternalLink, None, Some(link))
}

/// Runs `sql`, panicking on an error.
async fn run(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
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

/// The number of menu items, revisions and activity entries, to show that a
/// refused save wrote none.
async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "menu_items").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// Creates and commits an item under `parent_id` as `actor`, and returns the
/// stored row.
async fn create(
    db: &DatabaseConnection,
    actor: Actor,
    item: &MenuItemInput,
    parent_id: Option<i64>,
) -> Model {
    let txn = db.begin().await.expect("begin");
    let saved = Model::create(&txn, actor, item, parent_id, None)
        .await
        .unwrap_or_else(|error| panic!("create {item:?}: {error}"));
    txn.commit().await.expect("commit");
    saved
}

/// Saves `item` over item `id` as `actor` and commits, and returns the stored
/// row.
async fn edit(db: &DatabaseConnection, actor: Actor, id: i64, item: &MenuItemInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let saved = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, actor, item, None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id} {item:?}: {error}"));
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

/// The refused field inside `outcome`, or a panic for any other outcome.
fn refused_field(outcome: &ModelResult<Model>) -> FieldError {
    match outcome {
        Err(error) => revisions::refused_field(error)
            .unwrap_or_else(|| panic!("not a refused field: {error:?}")),
        Ok(item) => panic!("accepted: {item:?}"),
    }
}

/// The refused parent inside `outcome`, or a panic for any other outcome.
fn parent_refusal(outcome: &ModelResult<Model>) -> MenuParentError {
    match outcome {
        Err(error) => {
            refused_parent(error).unwrap_or_else(|| panic!("not a refused parent: {error:?}"))
        }
        Ok(item) => panic!("accepted: {item:?}"),
    }
}

/// The `(parent_id, position, id)` of every live item, in the menu's order.
async fn places(db: &DatabaseConnection) -> Vec<(Option<i64>, i32, i64)> {
    let mut places: Vec<_> = Model::find_live()
        .all(db)
        .await
        .expect("read the menu")
        .into_iter()
        .map(|item| (item.parent_id, item.position, item.id))
        .collect();
    places.sort_unstable();
    places
}

/// Writes the pages of the tests: 1 published, 2 hidden, 3 in the trash.
async fn insert_pages(db: &DatabaseConnection) {
    run(
        db,
        "INSERT INTO pages (id, title, slug, published, deleted_at) VALUES \
         (1, 'Az iskola története', 'tortenet', true, NULL), \
         (2, 'Felvételi tájékoztató', 'felveteli', false, NULL), \
         (3, 'Régi oldal', 'regi', true, '2026-12-07 08:00+00')",
    )
    .await;
}

/// The menu items under the safety-net helper: each create a new top-level
/// internal link, each update a longer name and a longer link.
#[derive(Default)]
pub struct MenuItemSaves {
    /// How many items this value has created, for the next name.
    created: AtomicU32,
}

impl SafetyNetEntity for MenuItemSaves {
    type Snapshot = MenuItemRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let number = self.created.fetch_add(1, Ordering::Relaxed) + 1;
        Model::create(
            txn,
            actor,
            &internal(&format!("Menüpont {number}"), &format!("/proba-{number}")),
            None,
            Some("menu-items-safety-net".to_owned()),
        )
        .await
        .map(|item| item.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let next = internal(
            &format!("{} +", current.name),
            &format!("{}-x", current.link.as_deref().unwrap_or("/")),
        );
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["link".to_owned(), "name".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> MenuItemRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the item")
            .expect("the item exists")
            .revision_snapshot()
    }

    fn label(&self, snapshot: &MenuItemRevision) -> Option<String> {
        // A menu item is content, so its entries carry its name (ADR 0011 §5).
        Some(snapshot.name.clone())
    }
}

/// An account with `edit menu` as its only grant.
async fn editor(ctx: &loco_rs::app::AppContext) -> i64 {
    account_with(
        ctx,
        "menu@example.test",
        &[],
        &[Permission::EditMenu],
        |_| {},
    )
    .await
    .id
}

#[tokio::test]
async fn the_menu_item_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let saves = MenuItemSaves::default();
        for actor in [Actor::User(editor(&ctx).await), Actor::System] {
            let id = assert_safety_net(&ctx.db, &saves, actor).await;
            let stored = revisions::Model::for_record(&ctx.db, "menu_items", id)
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
        }
    })
    .await;
}

#[tokio::test]
async fn each_kind_is_stored_with_its_one_target_and_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        let user = editor(&ctx).await;
        let page = create(
            db,
            Actor::User(user),
            &input(" Rólunk ", MenuItemKind::PageLink, Some(1), Some(" ")),
            None,
        )
        .await;
        assert_eq!(
            (
                page.name.as_str(),
                page.kind.as_str(),
                page.page_id,
                page.link.as_deref(),
                page.parent_id,
                page.position,
            ),
            ("Rólunk", "page_link", Some(1), None, None, 0)
        );
        assert_eq!(
            (
                page.created_by,
                page.updated_by,
                page.deleted_at,
                page.deleted_by
            ),
            (Some(user), Some(user), None, None)
        );
        let revision = revisions::Model::for_record(db, "menu_items", page.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(
            revision.snapshot,
            json!({"name": "Rólunk", "kind": "page_link", "page_id": 1, "link": null})
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("menu_items"))
            .filter(activity_log::Column::EntityId.eq(page.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("Rólunk"));
        assert_eq!(entry.revision_id, Some(revision.id));

        let internal_link = create(db, Actor::System, &internal("Hírek", " /hirek "), None).await;
        assert_eq!(
            (
                internal_link.kind.as_str(),
                internal_link.page_id,
                internal_link.link.as_deref(),
                internal_link.position,
                internal_link.created_by,
            ),
            ("internal_link", None, Some("/hirek"), 1, None)
        );
        let external = create(
            db,
            Actor::System,
            &input(
                "Partner",
                MenuItemKind::ExternalLink,
                None,
                Some("https://example.org/"),
            ),
            Some(page.id),
        )
        .await;
        assert_eq!(
            (
                external.kind.as_str(),
                external.page_id,
                external.link.as_deref(),
                external.parent_id,
                external.position,
            ),
            (
                "external_link",
                None,
                Some("https://example.org/"),
                Some(page.id),
                0
            )
        );
        // A hidden page is allowed; the list flags it (ADR 0018 §3.2).
        let hidden = create(
            db,
            Actor::System,
            &input("Felvételi", MenuItemKind::PageLink, Some(2), None),
            Some(page.id),
        )
        .await;
        assert_eq!((hidden.page_id, hidden.position), (Some(2), 1));
    })
    .await;
}

#[tokio::test]
async fn a_create_appends_the_item_last_among_the_live_items_of_its_parent() {
    // ADR 0018 §3.3. The top level is one group, as the index makes it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let first = create(db, actor, &internal("Rólunk", "/rolunk"), None).await;
        let second = create(db, actor, &internal("További", "/tovabbi"), None).await;
        let child = create(
            db,
            actor,
            &internal("Történet", "/tortenet"),
            Some(first.id),
        )
        .await;
        let other = create(
            db,
            actor,
            &internal("Archívum", "/archivum"),
            Some(second.id),
        )
        .await;
        let next = create(
            db,
            actor,
            &internal("Csengetés", "/csengetes"),
            Some(first.id),
        )
        .await;
        assert_eq!(
            places(db).await,
            [
                (None, 0, first.id),
                (None, 1, second.id),
                (Some(first.id), 0, child.id),
                (Some(first.id), 1, next.id),
                (Some(second.id), 0, other.id),
            ]
        );
        // A trashed last item does not count: the next item takes its
        // position, under a parent and at the top level alike. If the
        // trashed rows counted, each would get one more, and the live
        // positions would have a gap (ADR 0018 §3.1).
        let trash = async |id: i64| {
            run(
                db,
                &format!("UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}"),
            )
            .await;
        };
        trash(next.id).await;
        let after_trash = create(db, actor, &internal("Tablók", "/tablok"), Some(first.id)).await;
        assert_eq!(after_trash.position, 1);
        let third = create(db, actor, &internal("Kapcsolat", "/kapcsolat"), None).await;
        assert_eq!(third.position, 2);
        trash(third.id).await;
        let top = create(db, actor, &internal("Elérhetőség", "/elerhetoseg"), None).await;
        assert_eq!(top.position, 2);
        // A gap that no write of this slice leaves is never filled by a
        // collision: the next item goes after the largest live position.
        run(
            db,
            &format!("UPDATE menu_items SET position = 5 WHERE id = {}", child.id),
        )
        .await;
        let after_gap = create(
            db,
            actor,
            &internal("Alapítvány", "/alapitvany"),
            Some(first.id),
        )
        .await;
        assert_eq!(after_gap.position, 6);
    })
    .await;
}

#[tokio::test]
async fn the_page_of_a_save_stays_locked_until_it_ends_but_not_for_other_saves() {
    // A move of the page to the trash (`FOR NO KEY UPDATE`) waits until the
    // save of a link to it commits or rolls back, while another save that
    // links it (`FOR SHARE`) goes on; the module documentation of
    // `models::menu_items` says why.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        let page_link = input("Iskolatörténet", MenuItemKind::PageLink, Some(1), None);
        // Page 1 as another connection of the pool can lock it in a mode:
        // `SKIP LOCKED` leaves the row out while the save holds a lock that
        // conflicts with that mode, so the count is 0 then and 1 otherwise.
        let unlocked =
            |lock: &str| format!("(SELECT id FROM pages WHERE id = 1 {lock} SKIP LOCKED) row");
        let assert_locked = async || {
            for (lock, rows) in [("FOR NO KEY UPDATE", 0), ("FOR SHARE", 1)] {
                assert_eq!(count(db, &unlocked(lock)).await, rows, "{lock}");
            }
        };
        let item = create(db, Actor::System, &internal("Történet", "/tortenet"), None).await;

        let txn = db.begin().await.expect("begin");
        Model::create(&txn, Actor::System, &page_link, None, None)
            .await
            .expect("created");
        assert_locked().await;
        txn.rollback().await.expect("roll back");

        let txn = db.begin().await.expect("begin");
        item.into_active_model()
            .edit(&txn, Actor::System, &page_link, None, None)
            .await
            .expect("edited");
        assert_locked().await;
        txn.rollback().await.expect("roll back");

        // Once the save has ended, nothing holds the page.
        assert_eq!(count(db, &unlocked("FOR NO KEY UPDATE")).await, 1);
    })
    .await;
}

#[tokio::test]
async fn an_edit_changes_the_name_and_the_target_and_never_moves_the_item() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        let actor = Actor::System;
        let group = create(db, actor, &internal("Rólunk", "/rolunk"), None).await;
        create(db, actor, &internal("Hírek", "/hirek"), Some(group.id)).await;
        let item = create(
            db,
            actor,
            &internal("Történet", "/tortenet"),
            Some(group.id),
        )
        .await;
        // To a page link: the link goes, the page comes, the place stays.
        let page_link = input(" Iskolatörténet ", MenuItemKind::PageLink, Some(1), None);
        let edited = edit(db, actor, item.id, &page_link).await;
        assert_eq!(
            (
                edited.name.as_str(),
                edited.kind.as_str(),
                edited.page_id,
                edited.link.as_deref(),
                edited.parent_id,
                edited.position,
            ),
            (
                "Iskolatörténet",
                "page_link",
                Some(1),
                None,
                Some(group.id),
                1
            )
        );
        assert_eq!(
            (edited.created_at, edited.created_by),
            (item.created_at, None)
        );
        // And back to an external link.
        let external = input(
            "Iskolatörténet",
            MenuItemKind::ExternalLink,
            None,
            Some("http://example.org/tortenet"),
        );
        let edited = edit(db, actor, item.id, &external).await;
        assert_eq!(
            (
                edited.kind.as_str(),
                edited.page_id,
                edited.link.as_deref(),
                edited.parent_id,
                edited.position,
            ),
            (
                "external_link",
                None,
                Some("http://example.org/tortenet"),
                Some(group.id),
                1
            )
        );
        let revisions = revisions::Model::for_record(db, "menu_items", item.id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 3);
        assert_eq!(revisions[2].reason(), Ok(Reason::Update));
    })
    .await;
}

#[tokio::test]
async fn a_page_that_is_missing_or_in_the_trash_is_refused_and_nothing_is_written() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_pages(db).await;
        let actor = Actor::System;
        let item = create(db, actor, &internal("Hírek", "/hirek"), None).await;
        let before = totals(db).await;
        for page_id in [3, 99] {
            let page_link = input("Oldal", MenuItemKind::PageLink, Some(page_id), None);
            let created = refused_save(db, async |txn| {
                Model::create(txn, actor, &page_link, None, None).await
            })
            .await;
            let edited = refused_save(db, async |txn| {
                Model::find_live_by_id(txn, item.id)
                    .await?
                    .into_active_model()
                    .edit(txn, actor, &page_link, None, None)
                    .await
            })
            .await;
            for outcome in [created, edited] {
                assert_eq!(
                    refused_field(&outcome),
                    FieldError::new(PAGE_ID_FIELD, FieldRule::UnavailableRecord),
                    "{page_id}"
                );
            }
        }
        assert_eq!(totals(db).await, before);
        assert_eq!(
            Model::find_live_by_id(db, item.id)
                .await
                .expect("live")
                .link
                .as_deref(),
            Some("/hirek")
        );
    })
    .await;
}

#[tokio::test]
async fn a_parent_that_is_missing_trashed_or_below_the_top_level_is_refused() {
    // ADR 0018 §3.2: the parent exists, is live, and keeps the item within
    // MENU_MAX_DEPTH = 2 levels.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let group = create(db, actor, &internal("Rólunk", "/rolunk"), None).await;
        let child = create(db, actor, &internal("Hírek", "/hirek"), Some(group.id)).await;
        let trashed = create(db, actor, &internal("Régi", "/regi"), None).await;
        run(
            db,
            &format!(
                "UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ),
        )
        .await;
        let before = totals(db).await;
        for (parent_id, refusal) in [
            (child.id, MenuParentError::MaxDepth),
            (trashed.id, MenuParentError::Unavailable),
            (child.id + 1000, MenuParentError::Unavailable),
        ] {
            let outcome = refused_save(db, async |txn| {
                Model::create(txn, actor, &internal("Új", "/uj"), Some(parent_id), None).await
            })
            .await;
            assert_eq!(parent_refusal(&outcome), refusal, "{parent_id}");
        }
        // A third level that legacy rows might hold is refused too.
        run(
            db,
            &format!(
                "INSERT INTO menu_items (id, name, kind, link, parent_id, position) \
                 VALUES (900, 'Harmadik', 'internal_link', '/3', {}, 1)",
                child.id
            ),
        )
        .await;
        let outcome = refused_save(db, async |txn| {
            Model::create(txn, actor, &internal("Új", "/uj"), Some(900), None).await
        })
        .await;
        assert_eq!(parent_refusal(&outcome), MenuParentError::MaxDepth);
        // The page is checked first, in the order of the form.
        let outcome = refused_save(db, async |txn| {
            let page_link = input("Oldal", MenuItemKind::PageLink, Some(99), None);
            Model::create(txn, actor, &page_link, Some(child.id), None).await
        })
        .await;
        assert_eq!(
            refused_field(&outcome),
            FieldError::new(PAGE_ID_FIELD, FieldRule::UnavailableRecord)
        );
        assert_eq!(count(db, "menu_items").await, before.0 + 1);
        assert_eq!(
            (
                count(db, "revisions").await,
                count(db, "activity_log").await
            ),
            (before.1, before.2)
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_item_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let item = create(db, actor, &internal("Lomtár", "/lomtar"), None).await;
        run(
            db,
            &format!(
                "UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                item.id
            ),
        )
        .await;
        let before = totals(db).await;
        for id in [item.id, item.id + 1000] {
            let outcome = refused_save(db, async |txn| {
                ActiveModel {
                    id: ActiveValue::Unchanged(id),
                    ..Default::default()
                }
                .edit(txn, actor, &internal("Új", "/uj"), None, None)
                .await
            })
            .await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{id}: {outcome:?}"
            );
        }
        assert_eq!(totals(db).await, before);
        let outcome = refused_save(db, async |txn| {
            ActiveModel::default()
                .edit(txn, actor, &internal("Új", "/uj"), None, None)
                .await
        })
        .await;
        let Err(error) = outcome else {
            panic!("an edit without an id was accepted");
        };
        assert_eq!(error.to_string(), EditMenuItemError::NoId.to_string());
    })
    .await;
}

#[tokio::test]
async fn two_creates_at_the_same_moment_get_the_next_two_positions() {
    // The table lock serialises the creates: the second reads the last
    // position after the first committed, so the sibling index never refuses
    // it, at the top level too, where no parent row could be locked.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let before = totals(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the first create");
            let one = Model::create(&first, actor, &internal("Első", "/elso"), None, None)
                .await
                .expect("the first create");
            let first_pid = backend_pid(&first).await;
            let second = async {
                let txn = pool.begin().await.expect("begin the second create");
                let item = Model::create(&txn, actor, &internal("Második", "/masodik"), None, None)
                    .await
                    .expect("the second create");
                txn.commit().await.expect("commit the second create");
                item
            };
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first create");
            };
            let (two, ()) = tokio::join!(second, end_first);
            assert_eq!((one.position, two.position), (0, 1));
        })
        .await;
        let after = totals(db).await;
        assert_eq!(after, (before.0 + 2, before.1 + 2, before.2 + 2));
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_holds_its_row_waits_for_a_create_and_both_commit() {
    // The create takes no row lock on a menu item, so an edit that locked
    // its row for the version check and then waits for the create's table
    // lock is no deadlock: it goes on once the create commits.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let item = create(db, actor, &internal("Hírek", "/hirek"), None).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let editing = pool.begin().await.expect("begin the edit");
            let based_on = BasedOn::new(item.updated_at.into(), false);
            lock_and_check::<Entity>(&editing, item.id, based_on)
                .await
                .expect("the stored version");
            let creating = pool.begin().await.expect("begin the create");
            let created = Model::create(&creating, actor, &internal("Új", "/uj"), None, None)
                .await
                .expect("the create does not wait for the edit's row");
            let create_pid = backend_pid(&creating).await;
            let edit = async {
                let edited = ActiveModel {
                    id: ActiveValue::Unchanged(item.id),
                    ..Default::default()
                }
                .edit(&editing, actor, &internal("Hírek +", "/hirek"), None, None)
                .await
                .expect("the edit");
                editing.commit().await.expect("commit the edit");
                edited
            };
            let end_create = async {
                until_blocked_by(db, create_pid).await;
                creating.commit().await.expect("commit the create");
            };
            let (edited, ()) = tokio::join!(edit, end_create);
            assert_eq!(edited.name, "Hírek +");
            assert_eq!((created.position, edited.position), (1, 0));
        })
        .await;
    })
    .await;
}
