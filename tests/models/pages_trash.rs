//! The trash of the `pages` model (parity PAGE-01, NEW-05; ADR 0011 §3, §5,
//! §6, ADR 0018 §2.5): `ActiveModel::move_to_trash`, `restore` and `purge`
//! pass every check of the trash helper (`tests/support/trash.rs`) for a user
//! and for the system, with entries that carry the title; a delete is refused
//! while a live menu item links the page, and a purge while any item does,
//! one in the trash included, each with the newest items by name and the
//! number of all; a restore whose slug a live page has taken, committed or
//! not yet, is refused and writes nothing, and the live page's title is
//! read for its refusal; a delete waits for a menu item save that links the
//! page and is then refused, also where the sessions start under
//! `REPEATABLE READ`, and a menu item save that waited for the delete finds
//! no live page; of a restore and a purge at the same time only the first
//! happens; and the reads of the admin: the „Menüpont” column and the
//! „Nincs menüpontja” filter, also in the list of the trash, and the items
//! that the warning names before a page is hidden, those that link it and
//! those under them. Every title and name is invented.
//!
//! The steps run as the handlers run them, in a transaction from
//! `begin_trash_step`; the menu item saves in one of their own.

use backend3::{
    domain::{
        activity::Actor,
        input::{FieldError, FieldRule},
        list_query::parse,
        menu::{MenuItemInput, MenuItemKind, PAGE_ID_FIELD},
        pages::LIST,
        trash::Dependents,
    },
    models::{
        menu_items::{self, PageLinkScope},
        pages::{
            ActiveModel, EditPageError, Model, PageMenuItems, PageRow, begin_trash_step,
            menu_items_in_the_way,
        },
        revisions::{self, refused_field},
        trash::Deletion,
    },
};
use loco_rs::{
    app::AppContext,
    model::{ModelError, ModelResult},
};
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait,
};

use super::pages_write::{PageSaves, create, editor, input, sanitising, totals};
use crate::support::{
    concurrent::{commit_once_one_waits, default_isolation_level, with_second_pool},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Page `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn page(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for PageSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        page(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        page(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for PageSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        page(id).purge(txn, actor, None).await.map(|_| ())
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

/// Runs `step`, a menu item save or another write that is no step of the
/// trash, in a transaction of its own on `db`, under the session's default
/// isolation level (see [`end`]).
async fn run<T, F>(db: &DatabaseConnection, step: F) -> ModelResult<T>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<T>,
{
    end(db.begin().await.expect("begin"), step).await
}

/// Runs a step of the trash as the handlers do, in a transaction of its own
/// from `begin_trash_step` on `db` (see [`end`]).
async fn run_step<T, F>(db: &DatabaseConnection, step: F) -> ModelResult<T>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<T>,
{
    end(begin_trash_step(db).await.expect("begin"), step).await
}

/// Moves page `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        page(id).move_to_trash(txn, Actor::System, None).await
    })
    .await
}

/// Brings page `id` back as the system.
async fn restore(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        page(id).restore(txn, Actor::System, None).await
    })
    .await
}

/// Deletes page `id` for good as the system.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run_step(db, async |txn| {
        page(id).purge(txn, Actor::System, None).await
    })
    .await
}

/// Creates a published page called `title`, with the slug that the title
/// gives, and returns its id.
async fn new_page(ctx: &AppContext, title: &str) -> i64 {
    create(ctx, Actor::System, &input(title, None, true))
        .await
        .id
}

/// The checked input of a menu item called `name` that links page `page_id`.
fn link(name: &str, page_id: i64) -> MenuItemInput {
    MenuItemInput::check(name, MenuItemKind::PageLink, Some(page_id), None)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Saves a new top-level menu item called `name` that links page `page_id`
/// on `txn`, and returns its id.
async fn new_link(txn: &DatabaseTransaction, name: &str, page_id: i64) -> ModelResult<i64> {
    menu_items::Model::create(txn, Actor::System, &link(name, page_id), None, None)
        .await
        .map(|item| item.id)
}

/// Saves a new menu item called `name` under the item `parent_id`, which
/// links page `page_id` when it is given and is an internal link otherwise,
/// in a transaction of its own on `db`, and returns its id.
async fn new_child(
    db: &DatabaseConnection,
    name: &str,
    parent_id: i64,
    page_id: Option<i64>,
) -> i64 {
    let input = match page_id {
        Some(page_id) => link(name, page_id),
        None => MenuItemInput::check(name, MenuItemKind::InternalLink, None, Some("/e2e"))
            .unwrap_or_else(|error| panic!("{name}: {error}")),
    };
    run(db, async |txn| {
        menu_items::Model::create(txn, Actor::System, &input, Some(parent_id), None).await
    })
    .await
    .unwrap_or_else(|error| panic!("{name}: {error}"))
    .id
}

/// Runs `sql`, panicking on an error.
async fn sql(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The menu items in the way that `outcome` was refused for.
fn refusal<T: std::fmt::Debug>(outcome: ModelResult<T>) -> Dependents {
    let error = outcome.expect_err("menu items are in the way");
    menu_items_in_the_way(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone()
}

/// `total` menu items, of which a refusal names `names`.
fn dependents(total: i64, names: &[&str]) -> Dependents {
    Dependents {
        total,
        names: names.iter().map(|&name| name.to_owned()).collect(),
    }
}

/// The ids and „Menüpont” of the rows and the total of the list's page that
/// the query `raw` asks for, of the live pages or, with `trashed=true`, of
/// the trash.
async fn listed(db: &DatabaseConnection, raw: &str) -> (Vec<(i64, bool)>, u64) {
    let query = parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let (rows, total): (Vec<PageRow>, u64) = if query.in_trash() {
        let page = Model::list_trashed_page(db, &query)
            .await
            .unwrap_or_else(|error| panic!("{raw}: {error}"));
        let rows = page.rows.into_iter().map(|(row, _): (_, Deletion)| row);
        (rows.collect(), page.total)
    } else {
        let page = Model::list_live_page(db, &query)
            .await
            .unwrap_or_else(|error| panic!("{raw}: {error}"));
        (page.rows, page.total)
    };
    let rows = rows.iter().map(|row| (row.id, row.has_menu_item)).collect();
    (rows, total)
}

#[tokio::test]
async fn the_page_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let user = Actor::User(editor(&ctx).await);
        assert_trash(&ctx.db, &PageSaves::new(&ctx), Actor::System, user).await;
        assert_trash(&ctx.db, &PageSaves::new(&ctx), user, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        let trashed = Model::find_trashed_by_id(db, id).await;
        assert!(matches!(trashed, Err(ModelError::EntityNotFound)));
        let trashed_row = Model::find_trashed_row_by_id(db, id).await;
        assert!(matches!(trashed_row, Err(ModelError::EntityNotFound)));
        delete(db, id).await.expect("trashed");
        let trashed = Model::find_trashed_by_id(db, id).await.expect("trashed");
        assert_eq!(trashed.title, "Felvételi tájékoztató");
        let row = Model::find_trashed_row_by_id(db, id)
            .await
            .expect("its row");
        assert_eq!((row.id, row.has_menu_item), (id, false));
        for live in [
            Model::find_live_by_id(db, id).await.map(|_| ()),
            Model::find_live_row_by_id(db, id).await.map(|_| ()),
            Model::live_menu_items(db, id).await.map(|_| ()),
        ] {
            assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");
        }

        let deleted = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.move_to_trash(txn, Actor::System, None).await
        })
        .await;
        let purged = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.purge(txn, Actor::System, None).await
        })
        .await;
        for error in [deleted.expect_err("no id"), purged.expect_err("no id")] {
            assert_eq!(error.to_string(), EditPageError::NoId.to_string());
            assert_eq!(menu_items_in_the_way(&error), None);
        }
    })
    .await;
}

#[tokio::test]
async fn live_items_refuse_a_delete_and_any_item_refuses_a_purge_by_name_and_number() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        let other = new_page(&ctx, "Csengetési rend").await;
        for number in 1..=7 {
            let name = format!("{number}. menüpont");
            run(db, async |txn| new_link(txn, &name, id).await)
                .await
                .expect("an item");
        }
        run(db, async |txn| new_link(txn, "Más oldalé", other).await)
            .await
            .expect("an item of another page");
        let before = totals(db).await;

        // The newest five are named, by id.
        let newest = [
            "7. menüpont",
            "6. menüpont",
            "5. menüpont",
            "4. menüpont",
            "3. menüpont",
        ];
        assert_eq!(refusal(delete(db, id).await), dependents(7, &newest));
        assert_eq!(totals(db).await, before, "a refused delete writes nothing");
        Model::find_live_by_id(db, id).await.expect("still live");
        // The warning before the page is hidden names the same items, and no
        // item is under them.
        let warned = Model::live_menu_items(db, id).await.expect("the items");
        assert_eq!(
            warned,
            PageMenuItems {
                linking: dependents(7, &newest),
                under: dependents(0, &[]),
            }
        );

        // An item in the trash keeps no page from the trash.
        sql(
            db,
            "UPDATE menu_items SET deleted_at = now() \
             WHERE name NOT IN ('2. menüpont', 'Más oldalé')",
        )
        .await;
        assert_eq!(
            refusal(delete(db, id).await),
            dependents(1, &["2. menüpont"])
        );
        sql(
            db,
            "UPDATE menu_items SET deleted_at = now() WHERE name = '2. menüpont'",
        )
        .await;
        delete(db, id).await.expect("no live item is left");

        // It does keep it from being deleted for good.
        let before = totals(db).await;
        assert_eq!(refusal(purge(db, id).await), dependents(7, &newest));
        assert_eq!(totals(db).await, before, "a refused purge writes nothing");
        sql(
            db,
            "DELETE FROM menu_items WHERE name NOT IN ('1. menüpont', 'Más oldalé')",
        )
        .await;
        assert_eq!(
            refusal(purge(db, id).await),
            dependents(1, &["1. menüpont"])
        );
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");
        sql(db, "DELETE FROM menu_items WHERE name = '1. menüpont'").await;
        purge(db, id).await.expect("no item is left");
        // The state is asked first: a live page is not found by a purge.
        let live = purge(db, other).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");
    })
    .await;
}

#[tokio::test]
async fn the_shared_query_counts_live_items_or_every_item_and_only_those_of_the_page() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        let none = menu_items::Model::linking_page(db, PageLinkScope::Any, id).await;
        assert_eq!(none.expect("read"), dependents(0, &[]));
        run(db, async |txn| new_link(txn, "Felvételi", id).await)
            .await
            .expect("an item");
        let trashed = run(db, async |txn| new_link(txn, "Régi felvételi", id).await)
            .await
            .expect("an item");
        sql(
            db,
            &format!("UPDATE menu_items SET deleted_at = now() WHERE id = {trashed}"),
        )
        .await;
        // Another kind with the same name links no page.
        sql(
            db,
            "INSERT INTO menu_items (name, kind, link, position) \
             VALUES ('Felvételi', 'internal_link', '/felveteli', 9)",
        )
        .await;
        let read = async |scope| {
            menu_items::Model::linking_page(db, scope, id)
                .await
                .expect("read")
        };
        assert_eq!(
            read(PageLinkScope::Live).await,
            dependents(1, &["Felvételi"])
        );
        assert_eq!(
            read(PageLinkScope::Any).await,
            dependents(2, &["Régi felvételi", "Felvételi"])
        );
    })
    .await;
}

#[tokio::test]
async fn the_warning_also_names_the_live_items_under_the_linking_ones_once() {
    // ADR 0018 §3.5: the public menu leaves out a hidden page's item
    // "together with its subtree", and §2.5's warning names "the menu items
    // that will disappear".
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        let other = new_page(&ctx, "Csengetési rend").await;
        let linking = run(db, async |txn| new_link(txn, "Felvételi", id).await)
            .await
            .expect("an item");
        let elsewhere = run(db, async |txn| new_link(txn, "Iskola", other).await)
            .await
            .expect("an item of another page");
        let gone = run(db, async |txn| new_link(txn, "Régi felvételi", id).await)
            .await
            .expect("an item");
        new_child(db, "Jelentkezés", linking, None).await;
        new_child(db, "Csengetés", linking, Some(other)).await;
        // An item under a linking one that links the page itself is named
        // once, among the linking ones.
        new_child(db, "Tájékoztató", linking, Some(id)).await;
        let trashed = new_child(db, "Régi jelentkezés", linking, None).await;
        // Under an item of another page, or under one in the trash.
        new_child(db, "Órarend", elsewhere, Some(id)).await;
        new_child(db, "Archívum", gone, None).await;
        new_child(db, "Tablók", elsewhere, None).await;
        sql(
            db,
            &format!("UPDATE menu_items SET deleted_at = now() WHERE id IN ({trashed}, {gone})"),
        )
        .await;

        let under = menu_items::Model::under_page_links(db, id)
            .await
            .expect("read");
        assert_eq!(under, dependents(2, &["Csengetés", "Jelentkezés"]));
        let warned = Model::live_menu_items(db, id).await.expect("the items");
        assert_eq!(
            warned,
            PageMenuItems {
                linking: dependents(3, &["Órarend", "Tájékoztató", "Felvételi"]),
                under: dependents(2, &["Csengetés", "Jelentkezés"]),
            }
        );
        // The other page's warning: its own item's children, and its own
        // linking item under this page's.
        assert_eq!(
            Model::live_menu_items(db, other).await.expect("the items"),
            PageMenuItems {
                linking: dependents(2, &["Csengetés", "Iskola"]),
                under: dependents(2, &["Tablók", "Órarend"]),
            }
        );
    })
    .await;
}

#[tokio::test]
async fn the_title_of_the_live_page_with_a_slug_is_read_alone() {
    // The page that a refused restore names (ADR 0018 §2.1).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = new_page(&ctx, "Felvételi tájékoztató").await;
        delete(db, trashed).await.expect("trashed");
        let title = async |slug| Model::live_title_by_slug(db, slug).await.expect("read");
        assert_eq!(title("felveteli-tajekoztato").await, None, "in the trash");
        create(
            &ctx,
            Actor::System,
            &input("Új felvételi", Some("felveteli-tajekoztato"), false),
        )
        .await;
        assert_eq!(
            title("felveteli-tajekoztato").await.as_deref(),
            Some("Új felvételi"),
            "a hidden page is live"
        );
        assert_eq!(title("nincs-ilyen").await, None);
    })
    .await;
}

#[tokio::test]
async fn a_restore_whose_slug_a_live_page_took_is_refused_and_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        delete(db, id).await.expect("trashed");
        // A trashed page's slug is free for a new page (ADR 0018 §2.1).
        let taker = create(
            &ctx,
            Actor::System,
            &input("Új felvételi", Some("felveteli-tajekoztato"), true),
        )
        .await;
        let before = totals(db).await;
        let refused = restore(db, id).await;
        assert!(
            matches!(refused, Err(ModelError::EntityAlreadyExists)),
            "{refused:?}"
        );
        assert_eq!(totals(db).await, before);
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");

        // Once the live page moves to another slug, the restore goes through.
        sql(
            db,
            &format!(
                "UPDATE pages SET slug = 'uj-felveteli' WHERE id = {}",
                taker.id
            ),
        )
        .await;
        let restored = restore(db, id).await.expect("restored");
        assert_eq!(restored.slug, "felveteli-tajekoztato");
        assert!(restored.published, "a restore keeps the state");
    })
    .await;
}

#[tokio::test]
async fn a_restore_that_meets_an_uncommitted_slug_waits_and_is_then_refused() {
    // The index decides, also against a create that has not committed yet:
    // the restore waits for it and is then refused, never a `500`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let saving = &sanitising(&ctx);
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        delete(db, id).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the create");
            let typed = input("Új felvételi", Some("felveteli-tajekoztato"), true);
            Model::create(&first, saving, Actor::System, &typed, None)
                .await
                .expect("the slug is free among the live pages");
            let (outcome, ()) = tokio::join!(restore(&pool, id), commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityAlreadyExists)),
                "{outcome:?}"
            );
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
    // The purge locks the trashed row before it reads the menu items, so a
    // restore, after which an item could link the page again, and a purge
    // never both go through.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let restored = new_page(&ctx, "Visszaállított oldal").await;
        let purged = new_page(&ctx, "Törölt oldal").await;
        delete(db, restored).await.expect("trashed");
        delete(db, purged).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_trash_step(&pool).await.expect("begin the restore");
            page(restored)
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
            page(purged)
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
        // The restored page kept its history, the purged one has none.
        Model::find_live_by_id(db, restored).await.expect("live");
        for (id, expected) in [(restored, 1), (purged, 0)] {
            let left = revisions::Model::for_record(db, "pages", id)
                .await
                .expect("revisions");
            assert_eq!(left.len(), expected, "{id}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_delete_waits_for_an_item_save_that_links_the_page_and_is_then_refused() {
    // The sessions start under `REPEATABLE READ`, as a setting of the server,
    // the database or the role may make them: the delete's read after its
    // lock would then keep the snapshot taken before the save committed, and
    // miss its item. The step's own `READ COMMITTED` (`begin_trash_step`)
    // sees it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let save = pool.begin().await.expect("begin the save");
            new_link(&save, "Felvételi", id).await.expect("an item");
            let (outcome, ()) = tokio::join!(delete(&pool, id), commit_once_one_waits(db, save));
            assert_eq!(refusal(outcome), dependents(1, &["Felvételi"]));
        })
        .await;
        Model::find_live_by_id(db, id).await.expect("still live");
    })
    .await;
}

#[tokio::test]
async fn an_item_save_that_waited_for_a_delete_finds_no_page() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = new_page(&ctx, "Felvételi tájékoztató").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_trash_step(&pool).await.expect("begin the delete");
            page(id)
                .move_to_trash(&first, Actor::System, None)
                .await
                .expect("no item links the page yet");
            let save = run(&pool, async |txn| new_link(txn, "Késő", id).await);
            let (outcome, ()) = tokio::join!(save, commit_once_one_waits(db, first));
            let error = outcome.expect_err("the page is in the trash");
            assert_eq!(
                refused_field(&error),
                Some(FieldError::new(PAGE_ID_FIELD, FieldRule::UnavailableRecord)),
                "{error}"
            );
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_lists_show_and_filter_whether_a_live_item_links_each_page() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let linked = new_page(&ctx, "Felvételi tájékoztató").await;
        let twice = new_page(&ctx, "Csengetési rend").await;
        let unlinked = new_page(&ctx, "Menza").await;
        let only_trashed = new_page(&ctx, "Régi oldal").await;
        let gone = new_page(&ctx, "Archívum").await;
        let gone_too = new_page(&ctx, "Régi archívum").await;
        for (name, id) in [
            ("Felvételi", linked),
            ("Csengetés", twice),
            ("Órarend", twice),
            ("Régi", only_trashed),
        ] {
            run(db, async |txn| new_link(txn, name, id).await)
                .await
                .expect("an item");
        }
        sql(
            db,
            "UPDATE menu_items SET deleted_at = now() WHERE name = 'Régi'",
        )
        .await;
        delete(db, gone).await.expect("trashed");
        delete(db, gone_too).await.expect("trashed");

        // A page that two items link is one row, counted once.
        assert_eq!(
            listed(db, "").await,
            (
                vec![
                    (only_trashed, false),
                    (unlinked, false),
                    (twice, true),
                    (linked, true),
                ],
                4
            )
        );
        assert_eq!(
            listed(db, "without_menu_item=true").await,
            (vec![(only_trashed, false), (unlinked, false)], 2)
        );
        assert_eq!(
            listed(db, "without_menu_item=true&q=menza").await,
            (vec![(unlinked, false)], 1)
        );
        assert_eq!(
            listed(db, "without_menu_item=true&perPage=10&page=2").await,
            (vec![], 2)
        );
        // The trash shows the column too, and takes the filter beside it.
        assert_eq!(
            listed(db, "trashed=true").await,
            (vec![(gone_too, false), (gone, false)], 2)
        );
        assert_eq!(
            listed(db, "trashed=true&without_menu_item=true&q=regi").await,
            (vec![(gone_too, false)], 1)
        );
        let shown = |id| async move {
            Model::find_live_row_by_id(db, id)
                .await
                .expect("live")
                .has_menu_item
        };
        assert!(shown(twice).await && !shown(only_trashed).await);
    })
    .await;
}
