//! What the activity log, `GET /api/admin/activity`, and a menu item's
//! history, `GET /api/admin/menu-items/{id}/activity`, send of a menu item's
//! move to another parent (ADR 0090 §2, ADR 0098; research: DECISIONS R63
//! (D285)): `parent_change`, the parent that the item left and the one that
//! it joined, each `{id, name}`, `null` for the top level. Every other entry
//! sends `null` there: a move among the siblings, the item's other entries,
//! and another type's `reorder` entry with the same members in its details.
//!
//! A parent's name is the one it has now, read when the entry is read, also
//! for a parent that no entry names, as an imported one; the last one it had
//! in the trash; and once it is deleted for good the label of the newest
//! menu item entry about it, its purge's, which is how the log goes on
//! naming a purged record (ADR 0011 §5), never another type's label for the
//! same id. A parent whose row went without any entry that names it, which
//! only a removal by hand leaves, is sent with `name: null`.
//!
//! The moves go through the API, as the tree screen sends them; the trash
//! steps through the menu's own steps, `menu_items::ActiveModel::move_to_trash`
//! and `purge`, which its trash routes call, so a parent's delete also closes
//! its gap, which writes no `reorder` entry. Every account and item is
//! invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{activity::Actor, authz::Permission},
    models::{menu_items, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue, ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{granted, send, send_raw, write},
    admin_menu_items_move::{create, menu, move_item},
};
use crate::support::with_server;

/// The activity log's path, narrowed to the `reorder` entries, oldest first.
const LOG_MOVES: &str = "/api/admin/activity?action=reorder&sort=id&order=ASC";

/// An account that may move menu items (`edit menu`, which also opens their
/// history) and read the log (`view logs`).
async fn editor(ctx: &AppContext) -> User {
    granted(
        ctx,
        "menu-naplo@example.test",
        &[Permission::EditMenu, Permission::ViewLogs],
    )
    .await
}

/// The body of `GET path` as `user`, after a `200`.
async fn get(server: &TestServer, ctx: &AppContext, user: &User, path: &str) -> Value {
    let response = send_raw(server, ctx, &Method::GET, path, Some(user), String::new()).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    response.json()
}

/// Moves item `id` as `user` and asserts that the move was taken.
async fn moved(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    id: i64,
    parent_id: Option<i64>,
    index: i64,
) {
    let response = move_item(server, ctx, user, id, parent_id, index).await;
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{id} to {parent_id:?}"
    );
}

/// Renames item `id`, an internal link, to `name` through the API as `user`.
async fn rename(server: &TestServer, ctx: &AppContext, user: &User, id: i64, name: &str) {
    let body = json!({
        "name": name,
        "kind": "internal_link",
        "page_id": null,
        "link": format!("/menu-{id}"),
    });
    let path = format!("/api/admin/menu-items/{id}");
    let response = send(server, ctx, &Method::PUT, &path, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{body}");
}

/// Moves item `id` to the trash as `user`, and, with `purge`, deletes it for
/// good, each step in a transaction of its own from
/// `menu_items::begin_write`, as the menu's trash routes take them.
async fn trash_item(ctx: &AppContext, user: &User, id: i64, purge: bool) {
    let record = || menu_items::ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    };
    let txn = menu_items::begin_write(&ctx.db).await.expect("begin");
    record()
        .move_to_trash(&txn, Actor::User(user.id), None)
        .await
        .expect("trashed");
    txn.commit().await.expect("commit");
    if purge {
        let txn = menu_items::begin_write(&ctx.db).await.expect("begin");
        record()
            .purge(&txn, Actor::User(user.id), None)
            .await
            .expect("purged");
        txn.commit().await.expect("commit");
    }
}

/// A parent as the wire names it.
fn parent(id: i64, name: Option<&str>) -> Value {
    json!({"id": id, "name": name})
}

/// The `parent_change` of a move from `old_parent` to `new_parent`, each
/// [`parent`] or `null` for the top level.
fn change(old_parent: Value, new_parent: Value) -> Value {
    Value::Object(serde_json::Map::from_iter([
        ("old_parent".to_owned(), old_parent),
        ("new_parent".to_owned(), new_parent),
    ]))
}

/// The `(entity_type, entity_id, parent_change)` of each `reorder` entry of
/// the log, oldest first.
async fn log_moves(server: &TestServer, ctx: &AppContext, user: &User) -> Vec<Value> {
    let body = get(server, ctx, user, LOG_MOVES).await;
    body["data"]
        .as_array()
        .expect("data is a list")
        .iter()
        .map(|row| json!([row["entity_type"], row["entity_id"], row["parent_change"]]))
        .collect()
}

/// The `(action, parent_change)` of each entry in item `id`'s history,
/// newest first.
async fn history(server: &TestServer, ctx: &AppContext, user: &User, id: i64) -> Vec<Value> {
    let path = format!("/api/admin/menu-items/{id}/activity");
    let body = get(server, ctx, user, &path).await;
    body["data"]
        .as_array()
        .expect("data is a list")
        .iter()
        .map(|row| json!([row["action"], row["parent_change"]]))
        .collect()
}

#[tokio::test]
async fn both_routes_name_the_parents_of_a_move_to_another_parent_and_of_no_other_entry() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        // Rólunk (Történet, Tablók), Hírek, Kapcsolat.
        let menu = menu(&server, &ctx, &user).await;
        // „Kijjebb” on Történet: from Rólunk to the top level.
        moved(&server, &ctx, &user, menu.tortenet, None, 1).await;
        // „Beljebb” on Hírek: from the top level into Rólunk.
        moved(&server, &ctx, &user, menu.hirek, Some(menu.rolunk), 9).await;
        // From one menücsoport to another.
        moved(&server, &ctx, &user, menu.tablok, Some(menu.kapcsolat), 0).await;
        // „Fel” on Történet, among its siblings: no parent changes.
        moved(&server, &ctx, &user, menu.tortenet, None, 0).await;
        // Another type's `reorder` entry with the same members, which no
        // move of a menu item wrote: the log sends nothing of them.
        write(
            &ctx,
            &format!(
                "INSERT INTO activity_log (actor_kind, action, entity_type, entity_id, label, details)
                 VALUES ('system', 'reorder', 'banners', 5, 'Partner',
                         '{{\"old_parent_id\": {rolunk}, \"new_parent_id\": null}}')",
                rolunk = menu.rolunk
            ),
        )
        .await;
        // Renamed after the moves: an entry names a parent as it is now,
        // not as it was then.
        rename(&server, &ctx, &user, menu.rolunk, "Rólunk és mi").await;

        let rolunk = || parent(menu.rolunk, Some("Rólunk és mi"));
        let kapcsolat = parent(menu.kapcsolat, Some("Kapcsolat"));
        assert_eq!(
            log_moves(&server, &ctx, &user).await,
            [
                json!(["menu_items", menu.tortenet, change(rolunk(), Value::Null)]),
                json!(["menu_items", menu.hirek, change(Value::Null, rolunk())]),
                json!(["menu_items", menu.tablok, change(rolunk(), kapcsolat.clone())]),
                json!(["menu_items", menu.tortenet, Value::Null]),
                json!(["banners", 5, Value::Null]),
            ]
        );
        // The item's own history says the same, and no other entry of it
        // names a parent.
        assert_eq!(
            history(&server, &ctx, &user, menu.tortenet).await,
            [
                json!(["reorder", Value::Null]),
                json!(["reorder", change(rolunk(), Value::Null)]),
                json!(["create", Value::Null]),
            ]
        );
        assert_eq!(
            history(&server, &ctx, &user, menu.tablok).await,
            [
                json!(["reorder", change(rolunk(), kapcsolat)]),
                json!(["create", Value::Null]),
            ]
        );
        assert_eq!(
            history(&server, &ctx, &user, menu.rolunk).await,
            [json!(["update", Value::Null]), json!(["create", Value::Null])]
        );
        // The log's other entries of the menu send `null` too.
        let body = get(&server, &ctx, &user, "/api/admin/activity?entity_type=menu_items").await;
        let others: Vec<&Value> = body["data"]
            .as_array()
            .expect("data is a list")
            .iter()
            .filter(|row| row["action"] != json!("reorder"))
            .collect();
        assert_eq!(others.len(), 6, "{body}");
        assert!(
            others.iter().all(|row| row["parent_change"].is_null()),
            "{body}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_parent_in_the_trash_or_deleted_for_good_keeps_its_last_name() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let galeria = create(&server, &ctx, &user, "Galéria", None).await;
        let kepek = create(&server, &ctx, &user, "Képek", Some(galeria)).await;
        let archivum = create(&server, &ctx, &user, "Archívum", None).await;
        let regi = create(&server, &ctx, &user, "Régiek", Some(archivum)).await;
        // Both items leave their menücsoport for the top level.
        moved(&server, &ctx, &user, kepek, None, 0).await;
        moved(&server, &ctx, &user, regi, None, 0).await;
        // Galéria is renamed, then deleted for good: the log keeps its last
        // name in the label of its purge, not the one its create stored.
        rename(&server, &ctx, &user, galeria, "Képtár").await;
        trash_item(&ctx, &user, galeria, true).await;
        // A newer labelled entry of another type whose record has the same
        // id: only the menu items' own entries name a purged menu item.
        write(
            &ctx,
            &format!(
                "INSERT INTO activity_log (actor_kind, action, entity_type, entity_id, label)
                 VALUES ('system', 'update', 'banners', {galeria}, 'Más partner')"
            ),
        )
        .await;
        // Archívum is renamed, then moved to the trash, where its row keeps
        // that name.
        rename(&server, &ctx, &user, archivum, "Régi archívum").await;
        trash_item(&ctx, &user, archivum, false).await;

        assert_eq!(
            log_moves(&server, &ctx, &user).await,
            [
                json!([
                    "menu_items",
                    kepek,
                    change(parent(galeria, Some("Képtár")), Value::Null)
                ]),
                json!([
                    "menu_items",
                    regi,
                    change(parent(archivum, Some("Régi archívum")), Value::Null)
                ]),
            ]
        );
        assert_eq!(
            history(&server, &ctx, &user, kepek).await[0],
            json!([
                "reorder",
                change(parent(galeria, Some("Képtár")), Value::Null)
            ])
        );
        assert_eq!(
            history(&server, &ctx, &user, regi).await[0],
            json!([
                "reorder",
                change(parent(archivum, Some("Régi archívum")), Value::Null)
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn a_parent_without_an_entry_is_named_by_its_row_and_sent_without_a_name_once_removed() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        // A menücsoport as an import leaves it, with no entry of its own
        // (the importer writes one entry per table), and an item under it.
        let row = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "INSERT INTO menu_items (name, kind, link, position)
                 VALUES ('Régi menü', 'internal_link', '/regi', 0) RETURNING id",
            ))
            .await
            .expect("insert")
            .expect("a row");
        let old: i64 = row.try_get_by_index(0).expect("an id");
        let item = create(&server, &ctx, &user, "Megmaradt", Some(old)).await;
        moved(&server, &ctx, &user, item, None, 0).await;

        // While its row is there, the row alone names it: no entry has its
        // id, so the labels cannot (`menu_items::Model::stored_names`). Every
        // imported menücsoport reads so until an editor changes it.
        let named = change(parent(old, Some("Régi menü")), Value::Null);
        assert_eq!(
            log_moves(&server, &ctx, &user).await,
            [json!(["menu_items", item, named.clone()])]
        );
        assert_eq!(
            history(&server, &ctx, &user, item).await[0],
            json!(["reorder", named])
        );

        // Removed by hand: no purge entry names it.
        write(&ctx, &format!("DELETE FROM menu_items WHERE id = {old}")).await;

        let expected = json!(["menu_items", item, change(parent(old, None), Value::Null)]);
        assert_eq!(log_moves(&server, &ctx, &user).await, [expected]);
        assert_eq!(
            history(&server, &ctx, &user, item).await[0],
            json!(["reorder", change(parent(old, None), Value::Null)])
        );
    })
    .await;
}
