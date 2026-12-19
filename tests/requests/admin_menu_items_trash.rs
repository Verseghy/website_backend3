//! `DELETE /api/admin/menu-items/{id}`, `POST /api/admin/menu-items/{id}/restore`
//! and `POST /api/admin/menu-items/{id}/purge`: the menu item trash (parity
//! MENU-01, NEW-05, SHR-12; ADR 0007 §4, ADR 0011 §2 to §6, §8, ADR 0018
//! §3.3, ADR 0090, ADR 0099, proposed).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed item
//! gone from the list and the record route, the entries, the global trash,
//! and the revisions gone after the purge. The rest is the menu's own: the
//! answers, with the item's new place after a restore; a trashed item gone
//! from the tree, whose lists stay `0..n-1`; the `409`s, without a field,
//! of a delete while live items are under the item and of a purge while any
//! item is, each naming the items and their number, and of a restore whose
//! parent is in the trash or under another item, or whose page is in the
//! trash, each naming that row, through the item's own routes, the list's
//! bulk routes (ADR 0056) and the global trash alike, and each writing
//! nothing; and the list of the trash, `trashed=true` (ADR 0011 §8), with
//! the live list's search and paging, for `edit menu` only. `tests/models/
//! menu_items_trash.rs` covers the locks; here, a create, an edit and a
//! restore that wait for a delete of their page are refused, not a `500`,
//! when the handlers' sessions start under `REPEATABLE READ`, so each
//! handler runs at `READ COMMITTED` itself. Every account, page and item is
//! invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        menu::MenuItemRevision,
    },
    models::{activity_log, menu_items, pages, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, send};
use crate::support::{
    admin_probe::account_with,
    concurrent::{
        commit_once_one_waits, default_isolation_level, isolation_level, with_second_pool,
    },
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/menu-items";

/// An account with `edit menu` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "menu@example.test",
        &[],
        &[Permission::EditMenu],
        |_| {},
    )
    .await
}

/// An account with the `admin` role, which may purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// Creates an internal link named `name` under `parent_id` through the API
/// as `user`, and returns its id.
async fn create(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    name: &str,
    parent_id: Option<i64>,
) -> i64 {
    let body = json!({
        "name": name,
        "kind": "internal_link",
        "page_id": null,
        "link": format!("/{}", name.to_lowercase()),
        "parent_id": parent_id,
    });
    let response = post_json(server, ctx, LIST, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{name}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// Runs `sql`, panicking on an error.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The number of menu items, pages, revisions and activity entries, to show
/// that a refused step wrote none.
async fn totals(ctx: &AppContext) -> [i64; 4] {
    let mut counts = [0; 4];
    for (count, table) in
        counts
            .iter_mut()
            .zip(["menu_items", "pages", "revisions", "activity_log"])
    {
        *count = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!("SELECT count(*) FROM {table}"),
            ))
            .await
            .expect("count")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
    }
    counts
}

/// Every menu item, trashed ones included, by id: what a refused step must
/// leave as it was.
async fn rows(ctx: &AppContext) -> Vec<menu_items::Model> {
    menu_items::Entity::find()
        .order_by_asc(menu_items::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the menu")
}

/// Takes `step` of item `id` as `user`: `delete`, `restore` or `purge`.
async fn step(
    (server, ctx): (&TestServer, &AppContext),
    step: &str,
    user: &User,
    id: i64,
) -> TestResponse {
    let record = format!("{LIST}/{id}");
    let (method, path) = match step {
        "delete" => (Method::DELETE, record),
        step => (Method::POST, format!("{record}/{step}")),
    };
    call(server, ctx, method, &path, Some(user)).await
}

/// Takes `name` of item `id` and asserts that it was done.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
}

/// The ids of the tree's items under `parent_id`, in the tree's order, with
/// their positions.
async fn tree_list(
    (server, ctx): (&TestServer, &AppContext),
    user: &User,
    parent_id: Option<i64>,
) -> Vec<(i64, i64)> {
    let response = call(
        server,
        ctx,
        Method::GET,
        &format!("{LIST}/tree"),
        Some(user),
    )
    .await;
    assert_eq!(response.status_code(), StatusCode::OK);
    let answer = response.json::<Value>();
    answer["data"]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|row| row["parent_id"].as_i64() == parent_id)
        .map(|row| {
            (
                row["id"].as_i64().expect("an id"),
                row["position"].as_i64().expect("a position"),
            )
        })
        .collect()
}

/// The `error` of each result of a bulk step's answer, `None` for a record
/// that was taken.
fn refusal_codes(response: &TestResponse) -> Vec<Option<String>> {
    assert_eq!(response.status_code(), StatusCode::OK);
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    results
        .iter()
        .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
        .collect()
}

/// The refusal of the first result of a bulk step's answer.
fn first_refusal(response: &TestResponse) -> Value {
    assert_eq!(response.status_code(), StatusCode::OK);
    response.json::<Value>()["results"][0]["refusal"].clone()
}

#[tokio::test]
async fn the_menu_item_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "Rólunk", None).await;
        assert_trash_routes::<MenuItemRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_item_in_its_new_place_and_the_tree_stays_dense() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (editor(&ctx).await, admin(&ctx).await);
        let rolunk = create(&server, &ctx, &editor, "Rólunk", None).await;
        let hirek = create(&server, &ctx, &editor, "Hírek", None).await;
        let kapcsolat = create(&server, &ctx, &editor, "Kapcsolat", None).await;
        let tortenet = create(&server, &ctx, &editor, "Történet", Some(rolunk)).await;
        let tablok = create(&server, &ctx, &editor, "Tablók", Some(rolunk)).await;

        // The delete answers the item as it was, in the trash; the tree
        // closes the gap.
        let deleted = step(app, "delete", &editor, hirek).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        assert_eq!(deleted.header("cache-control"), "no-store");
        let deleted = unversioned(deleted.json::<Value>());
        assert_eq!(
            (&deleted["id"], &deleted["name"], &deleted["position"]),
            (&json!(hirek), &json!("Hírek"), &json!(1)),
            "{deleted}"
        );
        assert_eq!(
            tree_list(app, &editor, None).await,
            [(rolunk, 0), (kapcsolat, 1)]
        );
        done(app, "delete", &editor, tortenet).await;
        assert_eq!(tree_list(app, &editor, Some(rolunk)).await, [(tablok, 0)]);

        // The restore answers the item in its new place: last.
        let restored = step(app, "restore", &editor, hirek).await;
        assert_eq!(restored.status_code(), StatusCode::OK);
        let restored = unversioned(restored.json::<Value>());
        assert_eq!(
            (
                &restored["position"],
                &restored["parent_id"],
                restored.get("deleted")
            ),
            (&json!(2), &Value::Null, None),
            "{restored}"
        );
        assert_eq!(
            tree_list(app, &editor, None).await,
            [(rolunk, 0), (kapcsolat, 1), (hirek, 2)]
        );
        done(app, "restore", &editor, tortenet).await;
        assert_eq!(
            tree_list(app, &editor, Some(rolunk)).await,
            [(tablok, 0), (tortenet, 1)]
        );

        // The purge; the log still tells the item's whole life by its name.
        done(app, "delete", &editor, hirek).await;
        done(app, "purge", &admin, hirek).await;
        let entries = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("menu_items"))
            .filter(activity_log::Column::EntityId.eq(hirek))
            .order_by_asc(activity_log::Column::Id)
            .all(&ctx.db)
            .await
            .expect("read the entries");
        let name = Some("Hírek".to_owned());
        assert_eq!(
            entries
                .into_iter()
                .map(|entry| (entry.action().expect("an action"), entry.label))
                .collect::<Vec<_>>(),
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, name.clone()))
        );
    })
    .await;
}

#[tokio::test]
async fn items_under_an_item_refuse_its_delete_and_its_purge_with_a_409_that_names_them() {
    // ADR 0018 §3.3, ADR 0011 §3, §6.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (editor(&ctx).await, admin(&ctx).await);
        let rolunk = create(&server, &ctx, &editor, "Rólunk", None).await;
        let tortenet = create(&server, &ctx, &editor, "Történet", Some(rolunk)).await;
        let tablok = create(&server, &ctx, &editor, "Tablók", Some(rolunk)).await;
        let (before, menu) = (totals(&ctx).await, rows(&ctx).await);
        let live = json!({"count": 2, "items": "„Tablók”, „Történet”"});
        assert_envelope(
            &step(app, "delete", &editor, rolunk).await,
            StatusCode::CONFLICT,
            "menu.has_children",
            &Value::Null,
            &live,
            "delete",
        );
        // The list's bulk delete refuses it for the same reason.
        let body = json!({"ids": [rolunk]});
        let bulk = post_json(&server, &ctx, &format!("{LIST}/delete"), &editor, &body).await;
        let refusal = first_refusal(&bulk);
        assert_eq!(refusal["error"], json!("menu.has_children"), "{refusal}");
        assert_eq!(refusal["params"], live, "{refusal}");
        assert_eq!((totals(&ctx).await, rows(&ctx).await), (before, menu));

        // Items in the trash let the item follow them, and no further.
        done(app, "delete", &editor, tortenet).await;
        done(app, "delete", &editor, tablok).await;
        done(app, "delete", &editor, rolunk).await;
        let (before, menu) = (totals(&ctx).await, rows(&ctx).await);
        let any = json!({"count": 2, "items": "„Tablók”, „Történet”"});
        assert_envelope(
            &step(app, "purge", &admin, rolunk).await,
            StatusCode::CONFLICT,
            "menu.has_any_children",
            &Value::Null,
            &any,
            "purge",
        );
        // The global trash refuses it for the same reason.
        let body = json!({"records": [{"resource": "menu_items", "id": rolunk}]});
        let refusal = first_refusal(&bulk_step(&server, &ctx, "purge", &admin, &body).await);
        assert_eq!(
            refusal["error"],
            json!("menu.has_any_children"),
            "{refusal}"
        );
        assert_eq!(refusal["params"], any, "{refusal}");
        assert_eq!((totals(&ctx).await, rows(&ctx).await), (before, menu));

        done(app, "purge", &admin, tortenet).await;
        done(app, "purge", &admin, tablok).await;
        done(app, "purge", &admin, rolunk).await;
        assert_eq!(rows(&ctx).await, Vec::new());
    })
    .await;
}

/// A top-level page link „Felvételi” in the trash, whose page „Felvételi
/// tájékoztató” went to the trash after it, as the pages' delete allows once
/// no live item links the page.
///
/// - `app`: the test server and its context.
/// - `editor`: the account that creates and deletes the item.
///
/// Returns the item's id.
async fn trashed_item_whose_page_is_trashed(app: (&TestServer, &AppContext), editor: &User) -> i64 {
    let (server, ctx) = app;
    write(
        ctx,
        "INSERT INTO pages (title, slug, published) VALUES ('Felvételi tájékoztató', \
         'felveteli', true)",
    )
    .await;
    let page_id = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT id FROM pages WHERE slug = 'felveteli'",
        ))
        .await
        .expect("read the page")
        .expect("the page")
        .try_get_by_index::<i64>(0)
        .expect("its id");
    let body = json!({
        "name": "Felvételi",
        "kind": "page_link",
        "page_id": page_id,
        "link": null,
        "parent_id": null,
    });
    let created = post_json(server, ctx, LIST, editor, &body).await;
    assert_eq!(created.status_code(), StatusCode::CREATED);
    let item = created.json::<Value>()["id"].as_i64().expect("an id");
    done(app, "delete", editor, item).await;
    write(
        ctx,
        &format!("UPDATE pages SET deleted_at = now() WHERE id = {page_id}"),
    )
    .await;
    item
}

#[tokio::test]
async fn a_restore_that_the_menu_cannot_take_is_a_409_that_names_the_row_in_the_way() {
    // ADR 0011 §3, ADR 0090 "Follow-up work".
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = editor(&ctx).await;
        let admin = admin(&ctx).await;
        let rolunk = create(&server, &ctx, &editor, "Rólunk", None).await;
        let hirek = create(&server, &ctx, &editor, "Hírek", None).await;
        let tablok = create(&server, &ctx, &editor, "Tablók", Some(rolunk)).await;
        let archivum = create(&server, &ctx, &editor, "Archívum", Some(hirek)).await;

        // The parent in the trash.
        done(app, "delete", &editor, tablok).await;
        done(app, "delete", &editor, rolunk).await;
        let (before, menu) = (totals(&ctx).await, rows(&ctx).await);
        let parent = json!({"parent": "Rólunk"});
        assert_envelope(
            &step(app, "restore", &editor, tablok).await,
            StatusCode::CONFLICT,
            "menu.restore_parent_trashed",
            &Value::Null,
            &parent,
            "a trashed parent",
        );
        // The list's undo and the global trash refuse it alike.
        let body = json!({"ids": [tablok]});
        let bulk = post_json(&server, &ctx, &format!("{LIST}/restore"), &editor, &body).await;
        let refusal = first_refusal(&bulk);
        assert_eq!(
            refusal["error"],
            json!("menu.restore_parent_trashed"),
            "{refusal}"
        );
        assert_eq!(refusal["params"], parent, "{refusal}");
        // The global trash is for `view logs`, which the admin holds.
        let body = json!({"records": [{"resource": "menu_items", "id": tablok}]});
        let refusal = first_refusal(&bulk_step(&server, &ctx, "restore", &admin, &body).await);
        assert_eq!(
            refusal["error"],
            json!("menu.restore_parent_trashed"),
            "{refusal}"
        );
        assert_eq!((totals(&ctx).await, rows(&ctx).await), (before, menu));
        done(app, "restore", &editor, rolunk).await;
        done(app, "restore", &editor, tablok).await;

        // The parent under another item: Hírek, emptied, goes under Rólunk.
        done(app, "delete", &editor, archivum).await;
        let moved = post_json(
            &server,
            &ctx,
            &format!("{LIST}/{hirek}/move"),
            &editor,
            &json!({"parentId": rolunk, "index": 0}),
        )
        .await;
        assert_eq!(moved.status_code(), StatusCode::OK, "{}", moved.text());
        let (before, menu) = (totals(&ctx).await, rows(&ctx).await);
        assert_envelope(
            &step(app, "restore", &editor, archivum).await,
            StatusCode::CONFLICT,
            "menu.restore_max_depth",
            &Value::Null,
            &json!({"parent": "Hírek"}),
            "a parent too deep",
        );
        assert_eq!((totals(&ctx).await, rows(&ctx).await), (before, menu));

        // The page in the trash.
        let felveteli = trashed_item_whose_page_is_trashed(app, &editor).await;
        let (before, menu) = (totals(&ctx).await, rows(&ctx).await);
        assert_envelope(
            &step(app, "restore", &editor, felveteli).await,
            StatusCode::CONFLICT,
            "menu.restore_page_trashed",
            &Value::Null,
            &json!({"page": "Felvételi tájékoztató"}),
            "a trashed page",
        );
        assert_eq!((totals(&ctx).await, rows(&ctx).await), (before, menu));
    })
    .await;
}

/// Inserts a published page with `title` and `slug` and returns its id.
async fn page_with(ctx: &AppContext, title: &str, slug: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO pages (title, slug, published) VALUES ($1, $2, true) RETURNING id",
            [title.into(), slug.into()],
        ))
        .await
        .expect("insert the page")
        .expect("the new row")
        .try_get_by_index::<i64>(0)
        .expect("its id")
}

/// Makes every session of the app's pool begin its transactions under
/// `REPEATABLE READ`, as a default of the server, the database or the role
/// may in production, and checks that a plain transaction of the pool then
/// runs under it.
///
/// - `ctx`: the app's context; its pool is the one that the handlers use.
///
/// The database's default reaches the sessions that open later
/// (`default_isolation_level`), but the open ones keep the default that
/// they started with, so each of them sets its own: the pool holds at most
/// `database.max_connections` sessions, and as many transactions at once
/// take every one of them.
async fn repeatable_read_by_default(ctx: &AppContext) {
    default_isolation_level(&ctx.db, "repeatable read").await;
    let mut open = Vec::new();
    for _ in 0..ctx.config.database.max_connections {
        let txn = ctx.db.begin().await.expect("begin");
        txn.execute_unprepared(
            "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL REPEATABLE READ",
        )
        .await
        .expect("set the session's default");
        open.push(txn);
    }
    for txn in open {
        txn.commit().await.expect("commit");
    }
    let txn = ctx.db.begin().await.expect("begin");
    assert_eq!(
        isolation_level(&txn).await,
        "repeatable read",
        "the default of the handlers' sessions"
    );
    txn.rollback().await.expect("roll back");
}

/// Sends `request` while a delete of page `page_id`, begun on `pool`, holds
/// the page, commits that delete once the request's transaction waits for
/// it, and returns the answer.
///
/// - `ctx`: the app's context, whose pool polls for the wait.
/// - `pool`: a second pool, for the page's delete.
/// - `page_id`: the page that the request's save or restore locks.
/// - `request`: the request, not sent yet.
async fn while_its_page_goes_to_the_trash(
    ctx: &AppContext,
    pool: &DatabaseConnection,
    page_id: i64,
    request: impl Future<Output = TestResponse>,
) -> TestResponse {
    let first = pages::begin_trash_step(pool)
        .await
        .expect("begin the page's delete");
    pages::ActiveModel {
        id: ActiveValue::Unchanged(page_id),
        ..Default::default()
    }
    .move_to_trash(&first, Actor::System, None)
    .await
    .expect("no live item links the page");
    let (response, ()) = tokio::join!(request, commit_once_one_waits(&ctx.db, first));
    response
}

#[tokio::test]
async fn a_save_or_a_restore_that_waits_for_its_pages_delete_is_refused_under_repeatable_read() {
    // A create, an edit and a restore lock the item's page `FOR SHARE`,
    // which waits for a delete of the page. `menu_items::begin_write` runs
    // them at `READ COMMITTED`, so they then read the page in the trash and
    // refuse it; under `REPEATABLE READ` the wait would end in a
    // serialization error, a `500`. The handlers' sessions start under
    // `REPEATABLE READ` here, so a handler that leaves the level to the
    // server fails this test (ADR 0099 §4, proposed).
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = editor(&ctx).await;
        let created_page = page_with(&ctx, "Felvételi tájékoztató", "felveteli").await;
        let edited_page = page_with(&ctx, "Iskolatörténet", "iskolatortenet").await;
        let restored_page = page_with(&ctx, "Pályázatok", "palyazatok").await;
        let edited = create(&server, &ctx, &editor, "Hírek", None).await;
        let body = json!({
            "name": "Pályázatok",
            "kind": "page_link",
            "page_id": restored_page,
            "link": null,
            "parent_id": null,
        });
        let created = post_json(&server, &ctx, LIST, &editor, &body).await;
        assert_eq!(created.status_code(), StatusCode::CREATED);
        let restored = created.json::<Value>()["id"].as_i64().expect("an id");
        done(app, "delete", &editor, restored).await;
        let menu = rows(&ctx).await;
        repeatable_read_by_default(&ctx).await;

        let uri = ctx.config.database.uri.clone();
        let (server, ctx, editor) = (&server, &ctx, &editor);
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let create_body = json!({
                "name": "Felvételi",
                "kind": "page_link",
                "page_id": created_page,
                "link": null,
                "parent_id": null,
            });
            let refused = while_its_page_goes_to_the_trash(
                ctx,
                &pool,
                created_page,
                post_json(server, ctx, LIST, editor, &create_body),
            )
            .await;
            let (page_field, no_params) = (json!("page_id"), json!({}));
            assert_envelope(
                &refused,
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_unavailable_record",
                &page_field,
                &no_params,
                "a create",
            );

            let edit_body = json!({
                "name": "Hírek",
                "kind": "page_link",
                "page_id": edited_page,
                "link": null,
            });
            let path = format!("{LIST}/{edited}");
            let refused = while_its_page_goes_to_the_trash(
                ctx,
                &pool,
                edited_page,
                send(server, ctx, &Method::PUT, &path, editor, &edit_body),
            )
            .await;
            assert_envelope(
                &refused,
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_unavailable_record",
                &page_field,
                &no_params,
                "an edit",
            );

            let refused = while_its_page_goes_to_the_trash(
                ctx,
                &pool,
                restored_page,
                step((server, ctx), "restore", editor, restored),
            )
            .await;
            assert_envelope(
                &refused,
                StatusCode::CONFLICT,
                "menu.restore_page_trashed",
                &Value::Null,
                &json!({"page": "Pályázatok"}),
                "a restore",
            );
        }))
        .await;
        assert_eq!(rows(ctx).await, menu, "a refused step writes nothing");
    })
    .await;
}

/// `GET` of the item list with `query`, as `user`: the status and the body,
/// without the versions of a `200`.
async fn list(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
) -> (StatusCode, Value) {
    let path = format!("{LIST}?{query}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(response.header("cache-control"), "no-store", "{path}");
    let body = response.json::<Value>();
    let status = response.status_code();
    (
        status,
        if status == StatusCode::OK {
            unversioned(body)
        } else {
            body
        },
    )
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_items_with_when_and_by_whom() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = editor(&ctx).await;
        let rolunk = create(&server, &ctx, &editor, "Rólunk", None).await;
        let by_editor = create(&server, &ctx, &editor, "Tablók", Some(rolunk)).await;
        let by_system = create(&server, &ctx, &editor, "Hírek", None).await;
        done(app, "delete", &editor, by_editor).await;
        // A trashed row without `deleted_by` is the system's; fixed instants.
        write(
            &ctx,
            &format!(
                "UPDATE menu_items SET deleted_at = '2026-11-15 09:30:00+01' WHERE id <> {rolunk}"
            ),
        )
        .await;

        // The newest first, as the live list, whose rows have no `deleted`.
        let (status, body) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let at = json!("2026-11-15T08:30:00Z");
        let user = json!({"kind": "user", "name": editor.name, "active": true});
        assert_eq!(body["total"], json!(2), "{body}");
        let shown: Vec<_> = body["data"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| {
                (
                    row["id"].clone(),
                    row["name"].clone(),
                    row["parent_name"].clone(),
                    row["deleted"].clone(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    json!(by_system),
                    json!("Hírek"),
                    Value::Null,
                    json!({"at": at, "by": {"kind": "system"}}),
                ),
                (
                    json!(by_editor),
                    json!("Tablók"),
                    json!("Rólunk"),
                    json!({"at": at, "by": user}),
                ),
            ]
        );
        let (_, body) = list(&server, &ctx, &editor, "").await;
        assert_eq!(body["total"], json!(1));
        assert_eq!(body["data"][0]["id"], json!(rolunk));
        assert_eq!(body["data"][0].get("deleted"), None, "{body}");

        // The rest of the list contract holds in the trash too.
        for (query, expected, total) in [
            ("trashed=true&q=TABLOK", vec![by_editor], 1),
            ("trashed=true&q=rolunk", vec![by_editor], 1),
            (
                "trashed=true&sort=name&order=ASC",
                vec![by_system, by_editor],
                2,
            ),
            ("trashed=true&page=2", vec![], 2),
            ("trashed=true&top_level=true", vec![by_system], 1),
            // A live item is not in the trash, whatever names it.
            (
                &format!("trashed=true&id={rolunk}&id={by_editor}"),
                vec![by_editor],
                1,
            ),
        ] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::OK, "{query}: {body}");
            let rows = body["data"].as_array().expect("rows");
            let listed: Vec<Option<i64>> = rows.iter().map(|row| row["id"].as_i64()).collect();
            let expected: Vec<Option<i64>> = expected.into_iter().map(Some).collect();
            assert_eq!(listed, expected, "{query}");
            assert_eq!(body["total"], json!(total), "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_trash_is_shown_to_edit_menu_only() {
    // ADR 0011 §8: the trash of a resource needs its own permission.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditMenu)
            .collect();
        let other = account_with(&ctx, "minden-mas@example.test", &[], &others, |_| {}).await;
        let (status, _) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let (status, refused) = list(&server, &ctx, &other, "trashed=true").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(refused["error"], json!("forbidden"));
        // No value but `true`.
        for query in ["trashed=false", "trashed=", "trashed=true&trashed=true"] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
            assert_eq!(body["field"], json!("trashed"), "{query}: {body}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_takes_each_item_on_its_own_and_its_undo_brings_them_back_last() {
    // ADR 0056: each record is taken or refused on its own, in its own
    // transaction, so each closes its own gap.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = editor(&ctx).await;
        let rolunk = create(&server, &ctx, &editor, "Rólunk", None).await;
        let hirek = create(&server, &ctx, &editor, "Hírek", None).await;
        let kapcsolat = create(&server, &ctx, &editor, "Kapcsolat", None).await;
        let galeria = create(&server, &ctx, &editor, "Galéria", None).await;
        let tablok = create(&server, &ctx, &editor, "Tablók", Some(rolunk)).await;
        let ids = json!({"ids": [hirek, rolunk, galeria]});
        let deleted = post_json(&server, &ctx, &format!("{LIST}/delete"), &editor, &ids).await;
        assert_eq!(
            refusal_codes(&deleted),
            [None, Some("menu.has_children".to_owned()), None]
        );
        assert_eq!(
            tree_list(app, &editor, None).await,
            [(rolunk, 0), (kapcsolat, 1)]
        );
        // The undo: the live item is on the other side of the trash, and
        // the others come back last, in the order of the request.
        let restored = post_json(&server, &ctx, &format!("{LIST}/restore"), &editor, &ids).await;
        assert_eq!(
            refusal_codes(&restored),
            [None, Some("not_found".to_owned()), None]
        );
        assert_eq!(
            tree_list(app, &editor, None).await,
            [(rolunk, 0), (kapcsolat, 1), (hirek, 2), (galeria, 3)]
        );
        assert_eq!(tree_list(app, &editor, Some(rolunk)).await, [(tablok, 0)]);
    })
    .await;
}
