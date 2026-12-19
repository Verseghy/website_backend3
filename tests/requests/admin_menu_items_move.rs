//! `POST /api/admin/menu-items/{id}/move` (parity MENU-03; ADR 0007 §4, ADR
//! 0011 §4, §5, ADR 0018 §3.2, §3.3, §3.4, ADR 0021 §4, ADR 0080, ADR 0090).
//!
//! Who may move: `edit menu` only, as every menu route; `edit pages` gets
//! `403` like any other account without it, and nobody without a session
//! gets past `401`, before the body is read. What a move answers: `200` with
//! the whole tree, exactly as `GET /api/admin/menu-items/tree` answers it
//! right after, in which the item's list has the positions `0..n-1` in its
//! new order, with the item at the index, clamped to the list; one
//! `reorder` entry that names the item, its actor and the request, and no
//! revision. A move to another parent answers the same way, with both lists
//! renumbered, and its entry names the old and the new parent in its
//! details, null for the top level. `422 invalid_body` for a body that is not
//! `{parentId, index}`; a `422` on `parentId` for a parent that is missing
//! or in the trash (`field_unavailable_record`), that is the item or one of
//! the items under it (`menu.cycle`) or under which they would be deeper
//! than two levels (`menu.max_depth`); and `404` for an item that is
//! missing, in the trash or unnamable; a refused move writes nothing. The
//! model tests (`tests/models/menu_items_move.rs`) cover the locks and two
//! moves at the same moment. Every request carries the admin origin in
//! `Origin`, as the admin UI's does (ADR 0044). Every account and item is
//! invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::Action,
        authz::{Permission, Role},
    },
    models::{activity_log, menu_items, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{admin_probe::account_with, with_server};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/menu-items";

/// An account with `edit menu` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "menu@example.test", &[Permission::EditMenu]).await
}

/// The ids of the test's menu: Rólunk (with Történet and Tablók), Hírek and
/// Kapcsolat on the top level, in that order.
pub(super) struct Menu {
    pub(super) rolunk: i64,
    pub(super) hirek: i64,
    pub(super) kapcsolat: i64,
    pub(super) tortenet: i64,
    pub(super) tablok: i64,
}

/// Creates an internal link named `name` under `parent_id` through the API
/// as `user`, and returns its id.
pub(super) async fn create(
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
    let response = send(server, ctx, &Method::POST, LIST, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// Creates [`Menu`] through the API as `user`.
pub(super) async fn menu(server: &TestServer, ctx: &AppContext, user: &User) -> Menu {
    let rolunk = create(server, ctx, user, "Rólunk", None).await;
    let hirek = create(server, ctx, user, "Hírek", None).await;
    let kapcsolat = create(server, ctx, user, "Kapcsolat", None).await;
    let tortenet = create(server, ctx, user, "Történet", Some(rolunk)).await;
    let tablok = create(server, ctx, user, "Tablók", Some(rolunk)).await;
    Menu {
        rolunk,
        hirek,
        kapcsolat,
        tortenet,
        tablok,
    }
}

/// The move route of item `id`, which may be any text.
fn move_path(id: impl std::fmt::Display) -> String {
    format!("{LIST}/{id}/move")
}

/// Posts the move `{parentId, index}` of item `id` as `user`.
pub(super) async fn move_item(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    id: i64,
    parent_id: Option<i64>,
    index: i64,
) -> TestResponse {
    let body = json!({"parentId": parent_id, "index": index});
    send(server, ctx, &Method::POST, &move_path(id), user, &body).await
}

/// The tree as `GET /tree` answers it to `user`.
async fn tree(server: &TestServer, ctx: &AppContext, user: &User) -> Value {
    let response = send_raw(
        server,
        ctx,
        &Method::GET,
        &format!("{LIST}/tree"),
        Some(user),
        String::new(),
    )
    .await;
    assert_eq!(response.status_code(), StatusCode::OK);
    response.json::<Value>()
}

/// The `(id, position)` of the items under `parent_id` in `tree`, in the
/// tree's order.
fn list(tree: &Value, parent_id: Option<i64>) -> Vec<(i64, i64)> {
    tree["data"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|item| item["parent_id"] == json!(parent_id))
        .map(|item| {
            (
                item["id"].as_i64().expect("an id"),
                item["position"].as_i64().expect("a position"),
            )
        })
        .collect()
}

/// What the scalar query `sql` answers.
async fn count(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// The number of revisions and activity entries, and every item by id,
/// trashed ones and audit columns included: what a refused move must leave
/// as it was.
async fn snapshot(ctx: &AppContext) -> (i64, i64, Vec<menu_items::Model>) {
    (
        count(ctx, "SELECT count(*) FROM revisions").await,
        count(ctx, "SELECT count(*) FROM activity_log").await,
        menu_items::Entity::find()
            .order_by_asc(menu_items::Column::Id)
            .all(&ctx.db)
            .await
            .expect("read the menu"),
    )
}

/// The `reorder` entries, oldest first.
async fn reorder_entries(ctx: &AppContext) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::Action.eq(Action::Reorder.as_str()))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
}

#[tokio::test]
async fn every_account_with_edit_menu_may_move_menu_items() {
    // ADR 0007 §2: only the admin role holds it among the roles.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for account in [&user, &admin] {
            let response = move_item(&server, &ctx, account, menu.kapcsolat, None, 0).await;
            assert_eq!(
                response.status_code(),
                StatusCode::OK,
                "{:?}",
                account.email
            );
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_menu_is_refused_before_the_body_is_read() {
    // ADR 0018 §3.3: "Every menu operation requires `edit menu`"; ADR 0007
    // §5: the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let menu = menu(&server, &ctx, &editor(&ctx).await).await;
        let before = snapshot(&ctx).await;
        let refused = [
            granted(&ctx, "oldal@example.test", &[Permission::EditPages]).await,
            account_with(
                &ctx,
                "iro@example.test",
                &[Role::Writer, Role::Supervisor, Role::Secretary],
                &[],
                |_| {},
            )
            .await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for body in [
                json!({"parentId": null, "index": 0}).to_string(),
                "not JSON".to_owned(),
            ] {
                assert_envelope(
                    &send_raw(
                        &server,
                        &ctx,
                        &Method::POST,
                        &move_path(menu.kapcsolat),
                        user,
                        body,
                    )
                    .await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{:?}", user.map(|user| &user.email)),
                );
            }
        }
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused move writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_answers_the_whole_tree_with_its_list_renumbered_and_writes_one_reorder_entry() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        let revisions = count(&ctx, "SELECT count(*) FROM revisions").await;
        // „Fel” on Kapcsolat.
        let response = move_item(&server, &ctx, &user, menu.kapcsolat, None, 1).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let answer = response.json::<Value>();
        // The answer is the tree as its own route answers it now.
        assert_eq!(answer, tree(&server, &ctx, &user).await);
        assert_eq!(answer["total"], json!(5));
        assert_eq!(
            list(&answer, None),
            [(menu.rolunk, 0), (menu.kapcsolat, 1), (menu.hirek, 2)]
        );
        assert_eq!(
            list(&answer, Some(menu.rolunk)),
            [(menu.tortenet, 0), (menu.tablok, 1)]
        );
        // A place is no property: no revision (ADR 0080 §2).
        assert_eq!(
            count(&ctx, "SELECT count(*) FROM revisions").await,
            revisions
        );
        let entries = reorder_entries(&ctx).await;
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(
            (
                entry.entity_type.as_deref(),
                entry.entity_id,
                entry.label.as_deref(),
                entry.actor_id,
                entry.revision_id,
            ),
            (
                Some("menu_items"),
                Some(menu.kapcsolat),
                Some("Kapcsolat"),
                Some(user.id),
                None
            )
        );
        assert_eq!(
            entry.request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
        // Among the siblings, the entry holds no details (ADR 0080 §2): only
        // a move to another parent names parents.
        assert_eq!(entry.details, None);

        // „Le” on Történet, within Rólunk.
        let response = move_item(&server, &ctx, &user, menu.tortenet, Some(menu.rolunk), 1).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let answer = response.json::<Value>();
        assert_eq!(
            list(&answer, Some(menu.rolunk)),
            [(menu.tablok, 0), (menu.tortenet, 1)]
        );
        assert_eq!(
            list(&answer, None),
            [(menu.rolunk, 0), (menu.kapcsolat, 1), (menu.hirek, 2)]
        );
        assert_eq!(reorder_entries(&ctx).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn the_index_is_clamped_to_the_list_at_both_ends() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        for (index, expected) in [
            (99, [menu.hirek, menu.kapcsolat, menu.rolunk]),
            (-1, [menu.rolunk, menu.hirek, menu.kapcsolat]),
            (i64::MAX, [menu.hirek, menu.kapcsolat, menu.rolunk]),
            (i64::MIN, [menu.rolunk, menu.hirek, menu.kapcsolat]),
        ] {
            let response = move_item(&server, &ctx, &user, menu.rolunk, None, index).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{index}");
            let ids: Vec<i64> = list(&response.json::<Value>(), None)
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            assert_eq!(ids, expected, "{index}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_move_to_the_items_own_place_answers_the_tree_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        let before = snapshot(&ctx).await;
        for (id, parent, index) in [
            (menu.hirek, None, 1),
            (menu.rolunk, None, -1),
            (menu.tablok, Some(menu.rolunk), 5),
        ] {
            let response = move_item(&server, &ctx, &user, id, parent, index).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{id}");
            assert_eq!(response.json::<Value>()["total"], json!(5), "{id}");
        }
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_move_to_another_parent_answers_the_tree_with_both_lists_renumbered() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        let revisions = count(&ctx, "SELECT count(*) FROM revisions").await;
        // „Beljebb” on Hírek: last under Rólunk, the item above it.
        let response = move_item(&server, &ctx, &user, menu.hirek, Some(menu.rolunk), 2).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let answer = response.json::<Value>();
        assert_eq!(answer, tree(&server, &ctx, &user).await);
        assert_eq!(answer["total"], json!(5));
        assert_eq!(list(&answer, None), [(menu.rolunk, 0), (menu.kapcsolat, 1)]);
        assert_eq!(
            list(&answer, Some(menu.rolunk)),
            [(menu.tortenet, 0), (menu.tablok, 1), (menu.hirek, 2)]
        );
        // „Kijjebb” on Történet: on the top level right after Rólunk.
        let response = move_item(&server, &ctx, &user, menu.tortenet, None, 1).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let answer = response.json::<Value>();
        assert_eq!(
            list(&answer, None),
            [(menu.rolunk, 0), (menu.tortenet, 1), (menu.kapcsolat, 2)]
        );
        assert_eq!(
            list(&answer, Some(menu.rolunk)),
            [(menu.tablok, 0), (menu.hirek, 1)]
        );
        // One entry each, and no revision (ADR 0080 §2, ADR 0090 §2). Each
        // entry names the parent that the item left and the one that it
        // joined, null for the top level (research: DECISIONS R61 (D277)).
        assert_eq!(
            count(&ctx, "SELECT count(*) FROM revisions").await,
            revisions
        );
        let entries = reorder_entries(&ctx).await;
        assert_eq!(
            entries
                .iter()
                .map(|entry| (
                    entry.entity_id,
                    entry.actor_id,
                    entry.revision_id,
                    entry.details.clone()
                ))
                .collect::<Vec<_>>(),
            [
                (
                    Some(menu.hirek),
                    Some(user.id),
                    None,
                    Some(json!({"old_parent_id": null, "new_parent_id": menu.rolunk}))
                ),
                (
                    Some(menu.tortenet),
                    Some(user.id),
                    None,
                    Some(json!({"old_parent_id": menu.rolunk, "new_parent_id": null}))
                )
            ]
        );
        assert_eq!(
            entries[1].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
    })
    .await;
}

#[tokio::test]
async fn a_parent_that_the_menu_refuses_is_a_422_on_parent_id_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE menu_items SET deleted_at = now() WHERE id = {}",
                menu.kapcsolat
            ))
            .await
            .expect("trash Kapcsolat");
        let before = snapshot(&ctx).await;
        for (id, parent, code) in [
            (menu.hirek, Some(999_999), "field_unavailable_record"),
            (menu.hirek, Some(menu.kapcsolat), "field_unavailable_record"),
            (menu.rolunk, Some(menu.rolunk), "menu.cycle"),
            (menu.rolunk, Some(menu.tablok), "menu.cycle"),
            (menu.rolunk, Some(menu.hirek), "menu.max_depth"),
            (menu.hirek, Some(menu.tortenet), "menu.max_depth"),
        ] {
            assert_envelope(
                &move_item(&server, &ctx, &user, id, parent, 0).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!("parentId"),
                &json!({}),
                &format!("{id} under {parent:?}"),
            );
        }
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_move_request_is_refused_whole() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        let before = snapshot(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"parentId":null"#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        for (body, (status, code)) in [
            (r#"{"index":0}"#.to_owned(), invalid),
            (r#"{"parentId":null}"#.to_owned(), invalid),
            (r#"{"parent_id":null,"index":0}"#.to_owned(), invalid),
            (
                r#"{"parentId":null,"index":0,"version":"x"}"#.to_owned(),
                invalid,
            ),
            (r#"{"parentId":null,"index":0,"id":4}"#.to_owned(), invalid),
            (r#"{"parentId":null,"index":1.5}"#.to_owned(), invalid),
            (r#"{"parentId":null,"index":"1"}"#.to_owned(), invalid),
            (r#"{"parentId":null,"index":null}"#.to_owned(), invalid),
            (r#"{"parentId":"7","index":0}"#.to_owned(), invalid),
            (
                r#"{"parentId":null,"index":0,"index":1}"#.to_owned(),
                invalid,
            ),
            ("[null, 0]".to_owned(), invalid),
            ("{}".to_owned(), invalid),
            ("not JSON".to_owned(), invalid),
            (String::new(), invalid),
            (oversized, (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        ] {
            let start: String = body.chars().take(60).collect();
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::POST,
                    &move_path(menu.kapcsolat),
                    Some(&user),
                    body,
                )
                .await,
                status,
                code,
                &Value::Null,
                &json!({}),
                &start,
            );
        }
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused body writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_of_an_item_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let menu = menu(&server, &ctx, &user).await;
        write(
            &ctx,
            &format!(
                "UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                menu.tablok
            ),
        )
        .await;
        let before = snapshot(&ctx).await;
        let body = json!({"parentId": menu.rolunk, "index": 0}).to_string();
        for id in [
            menu.tablok.to_string(),
            "999999".to_owned(),
            "0".to_owned(),
            "hirek".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::POST,
                    &move_path(&id),
                    Some(&user),
                    body.clone(),
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}
