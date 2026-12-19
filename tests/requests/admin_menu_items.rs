//! `GET /api/admin/menu-items`, `GET /api/admin/menu-items/tree` and
//! `GET /api/admin/menu-items/{id}` (parity MENU-01, MENU-03, SHR-02 to
//! SHR-04; ADR 0007 §4, ADR 0018 §3).
//!
//! Who may read: `edit menu`; nobody else (`403`), not even `edit pages`,
//! and nobody without a session (`401`). What the list answers: the live
//! menu items as `{data, total}`, the newest first, each with its page's
//! title and whether the public menu hides it for its page, and its
//! menücsoport's name. The tree answers every live item, the top level
//! first, then each menücsoport's items in the public menu's order, and takes
//! no query. The record route answers a live item, and `404` for anything
//! else. `tests/models/menu_items.rs` covers every sort,
//! `admin_menu_items_write.rs` the writes and `admin_menu_items_trash.rs` the
//! trash. Every account and item is invented.

use axum::http::{Method, StatusCode, header::COOKIE};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use crate::{
    models::menu_items::insert_menu,
    support::{
        ADMIN_ORIGIN,
        admin_probe::{account_with, session_token},
        with_server,
    },
};

/// The list route.
const LIST: &str = "/api/admin/menu-items";

/// `GET path` with a full session of `user`, or without a session.
async fn get(
    server: &TestServer,
    ctx: &AppContext,
    path: &str,
    user: Option<&User>,
) -> TestResponse {
    let request = server.get(path);
    match user {
        Some(user) => {
            let token = session_token(ctx, user, SessionScope::Admin);
            request
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .await
        }
        None => request.await,
    }
}

/// Asserts the admin error envelope of `code` on `field`, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    assert_eq!(response.status_code(), status, "{code}");
    assert_eq!(response.header("cache-control"), "no-store", "{code}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
}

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

/// Item 5 of `insert_menu`, a page link to a hidden page in a menücsoport,
/// as the API answers it.
fn admissions() -> Value {
    json!({
        "id": 5,
        "name": "Beiskolázás",
        "kind": "page_link",
        "page_id": 2,
        "page_title": "Felvételi tájékoztató",
        "page_hidden": true,
        "link": null,
        "parent_id": 2,
        "parent_name": "További információk",
        "position": 0,
        "version": "2026-12-05T08:00:00Z",
        "updated_at": "2026-12-05T08:00:00Z",
    })
}

#[tokio::test]
async fn edit_menu_may_read_the_menu_items_and_nobody_else() {
    // ADR 0018 §3.3: "Every menu operation requires `edit menu`".
    with_server(|server, ctx| async move {
        insert_menu(&ctx.db).await;
        let paths = [LIST.to_owned(), format!("{LIST}/tree"), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("admin@example.test", &[Role::Admin][..], &[][..], true),
            ("menu@example.test", &[], &[Permission::EditMenu], true),
            ("oldal@example.test", &[], &[Permission::EditPages], false),
            (
                "iro@example.test",
                &[Role::Writer, Role::Supervisor, Role::Secretary],
                &[],
                false,
            ),
            ("senki@example.test", &[], &[], false),
        ] {
            let user = account_with(&ctx, email, roles, extra, |_| {}).await;
            for path in &paths {
                let response = get(&server, &ctx, path, Some(&user)).await;
                if reads {
                    assert_eq!(response.status_code(), StatusCode::OK, "{email} {path}");
                } else {
                    // Never `[]` and never a 404 (ADR 0007 §5).
                    assert_envelope(&response, StatusCode::FORBIDDEN, "forbidden", &Value::Null);
                }
            }
            let me = get(&server, &ctx, "/api/admin/auth/me", Some(&user)).await;
            // The trash: delete and restore with `edit menu`, the purge with the
            // `admin` role alone (ADR 0011 §6).
            let offered = if !reads {
                Value::Null
            } else if roles.contains(&Role::Admin) {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "purge", "history"
                ])
            } else {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "history"
                ])
            };
            assert_eq!(
                me.json::<Value>()["access"]["menu_items"],
                offered,
                "{email}"
            );
        }
        for path in &paths {
            assert_envelope(
                &get(&server, &ctx, path, None).await,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                &Value::Null,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_list_answers_the_live_items_the_newest_first_with_their_page_and_parent() {
    with_server(|server, ctx| async move {
        insert_menu(&ctx.db).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let body = response.json::<Value>();
        assert_eq!(body["total"], json!(6));
        let rows = body["data"].as_array().expect("data is a list");
        assert_eq!(
            rows.iter().map(|row| row["id"].clone()).collect::<Vec<_>>(),
            [6, 5, 4, 3, 2, 1].map(|id| json!(id))
        );
        // Exactly the menu item DTO.
        assert_eq!(rows[1], admissions());
        assert_eq!(
            rows[4],
            json!({
                "id": 2,
                "name": "További információk",
                "kind": "external_link",
                "page_id": null,
                "page_title": null,
                "page_hidden": false,
                "link": "https://example.org/",
                "parent_id": null,
                "parent_name": null,
                "position": 1,
                "version": "2026-12-02T08:00:00Z",
                "updated_at": "2026-12-02T08:00:00Z",
            })
        );
        // A page in the trash is flagged as hidden too.
        assert_eq!(rows[0]["page_hidden"], json!(true));
        assert_eq!(rows[3]["page_hidden"], json!(false));
    })
    .await;
}

#[tokio::test]
async fn the_list_searches_filters_and_refuses_as_the_contract_says() {
    with_server(|server, ctx| async move {
        insert_menu(&ctx.db).await;
        let user = editor(&ctx).await;
        for (query, ids) in [
            // The requests of ra-core's list reads and of scripts: the
            // default order, by name, one menücsoport in its order, and the
            // top level, which no admin screen asks for since the create
            // form's parent picker reads the tree route (ADR 0018 §3.4).
            (
                "page=1&perPage=25&sort=id&order=DESC",
                json!([6, 5, 4, 3, 2, 1]),
            ),
            (
                "page=1&perPage=25&sort=name&order=ASC",
                json!([6, 5, 4, 3, 1, 2]),
            ),
            (
                "page=1&perPage=25&sort=position&order=ASC&parent_id=1",
                json!([4, 3]),
            ),
            (
                "page=1&perPage=25&sort=name&order=ASC&top_level=true",
                json!([1, 2]),
            ),
            ("q=ISKOLA", json!([5, 3])),
            ("q=regi", json!([6])),
            ("perPage=100&id=7&id=2", json!([2])),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            let body = response.json::<Value>();
            let rows = body["data"].as_array().expect("data is a list");
            let answered: Vec<&Value> = rows.iter().map(|row| &row["id"]).collect();
            assert_eq!(json!(answered), ids, "{query}");
            assert_eq!(body["total"], json!(rows.len()), "{query}");
        }
        for (query, code, field) in [
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=link", "invalid_sort", "sort"),
            ("kind=page_link", "unknown_filter", "kind"),
            ("top_level=false", "invalid_filter", "top_level"),
            ("parent_id=abc", "invalid_filter", "parent_id"),
            ("q=a%00b", "search.invalid_term", "q"),
        ] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_record_route_answers_a_live_item_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        insert_menu(&ctx.db).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/5"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(response.json::<Value>(), admissions());
        for id in ["7", "8", "0", "-1", "rolunk", "9007199254740992", "%FF"] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}/{id}"), Some(&user)).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_tree_answers_every_live_item_the_top_level_first_in_the_menus_order() {
    // ADR 0018 §3.4: the tree screen reads the whole menu in one answer.
    with_server(|server, ctx| async move {
        insert_menu(&ctx.db).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/tree"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let body = response.json::<Value>();
        assert_eq!(body["total"], json!(6));
        let rows = body["data"].as_array().expect("data is a list");
        // The two menücsoportok, then the items of 1 and of 2, each list in
        // `position` order; 7 is in the trash.
        assert_eq!(
            rows.iter().map(|row| row["id"].clone()).collect::<Vec<_>>(),
            [1, 2, 4, 3, 5, 6].map(|id| json!(id))
        );
        // Exactly the list's item, with its page and its menücsoport.
        assert_eq!(rows[4], admissions());
        // A page in the trash is flagged as hidden too.
        assert_eq!(rows[5]["page_hidden"], json!(true));
        assert_eq!(rows[3]["page_hidden"], json!(false));
    })
    .await;
}

#[tokio::test]
async fn the_tree_takes_no_query_and_is_empty_without_live_items() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let tree = format!("{LIST}/tree");
        let response = get(&server, &ctx, &tree, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>(), json!({ "data": [], "total": 0 }));
        insert_menu(&ctx.db).await;
        // Answered whole, so a parameter that would page, sort, filter or
        // search it is refused by its name, never ignored (recipe 11).
        for (query, field) in [
            ("page=1&perPage=25", "page"),
            ("sort=position&order=ASC", "sort"),
            ("parent_id=1", "parent_id"),
            ("top_level=true", "top_level"),
            ("q=iskola", "q"),
            ("id=1", "id"),
            ("x", "x"),
        ] {
            assert_envelope(
                &get(&server, &ctx, &format!("{tree}?{query}"), Some(&user)).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "unknown_filter",
                &json!(field),
            );
        }
        // An empty query is no parameter.
        let response = get(&server, &ctx, &format!("{tree}?"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["total"], json!(6));
    })
    .await;
}

#[tokio::test]
async fn the_tree_is_read_only_and_a_move_and_the_trash_steps_take_their_own_methods() {
    // The tree is only read (ADR 0018 §3.4), a move is a `POST` alone
    // (`admin_menu_items_move.rs`), and so are a restore and a purge
    // (`admin_menu_items_trash.rs`); an item has no `PATCH`.
    with_server(|server, ctx| async move {
        insert_menu(&ctx.db).await;
        let token = session_token(&ctx, &editor(&ctx).await, SessionScope::Admin);
        for (method, path) in [
            (Method::PATCH, format!("{LIST}/1")),
            (Method::POST, format!("{LIST}/tree")),
            (Method::PUT, format!("{LIST}/tree")),
            (Method::DELETE, format!("{LIST}/tree")),
            (Method::GET, format!("{LIST}/1/move")),
            (Method::PUT, format!("{LIST}/1/move")),
            (Method::DELETE, format!("{LIST}/1/move")),
            (Method::GET, format!("{LIST}/1/restore")),
            (Method::DELETE, format!("{LIST}/1/restore")),
            (Method::GET, format!("{LIST}/1/purge")),
            (Method::DELETE, format!("{LIST}/1/purge")),
        ] {
            let response = server
                .method(method.clone(), &path)
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .add_header("origin", ADMIN_ORIGIN)
                .await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}"
            );
        }
    })
    .await;
}
