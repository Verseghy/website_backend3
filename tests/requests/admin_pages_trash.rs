//! `DELETE /api/admin/pages/{id}`, `POST /api/admin/pages/{id}/restore`,
//! `POST /api/admin/pages/{id}/purge` and `GET
//! /api/admin/pages/{id}/menu-items`: the page trash and the menu items that
//! link a page (parity PAGE-01, NEW-05, MENU-01; ADR 0007 §2, §4, ADR 0011 §3
//! to §6, §8, ADR 0018 §2.5, ADR 0021 §4).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s. The rest is the pages' own: the `409` of a
//! delete while a live menu item links the page and of a purge while any item
//! does, which name the items, also in the bulk steps and the global trash;
//! the `409` of a restore whose slug a live page has taken, which names that
//! page; the list of the trash, which the menu form's page picker may not
//! read, with „Menüpont” and „Nincs menüpontja”; and the read of the items
//! that the page form's warning names before the page is hidden, those under
//! the linking ones included. Every account, page and menu item is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        pages::PageRevision,
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, send};
use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/pages";

/// An account with `edit pages` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "oldalak@example.test",
        &[],
        &[Permission::EditPages],
        |_| {},
    )
    .await
}

/// An account with the `admin` role, which may purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// Creates a published page called `title` through the API, with the slug
/// that the title gives, and returns its id.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, title: &str) -> i64 {
    create_with_slug(server, ctx, user, title, None).await
}

/// Creates a published page called `title` through the API, with `slug`, or
/// the one that the title gives when it is `None`, and returns its id. A
/// typed slug may be one that a trashed page has; a made one never is
/// (ADR 0018 §2.1, §2.3).
async fn create_with_slug(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    title: &str,
    slug: Option<&str>,
) -> i64 {
    let body = json!({
        "title": title,
        "slug": slug,
        "internal_note": null,
        "seo_description": null,
        "published": true,
    });
    let response = post_json(server, ctx, LIST, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{title}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// Runs `sql`, panicking on an error.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Writes a top-level menu item called `name` that links page `page_id`,
/// in the trash when `trashed`.
async fn link(ctx: &AppContext, name: &str, page_id: i64, trashed: bool) {
    let deleted_at = if trashed { "now()" } else { "NULL" };
    let sql = format!(
        "INSERT INTO menu_items (name, kind, page_id, position, deleted_at) \
         VALUES ('{name}', 'page_link', {page_id}, \
         (SELECT COALESCE(max(position), -1) + 1 FROM menu_items), {deleted_at})"
    );
    write(ctx, &sql).await;
}

/// The number of pages, revisions and activity entries, to show that a
/// refused step wrote none.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (count, table) in counts
        .iter_mut()
        .zip(["pages", "revisions", "activity_log"])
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

/// Takes `step` of page `id` as `user`: `delete`, `restore` or `purge`.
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

/// Takes `name` of page `id` and asserts that it was done.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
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

#[tokio::test]
async fn the_page_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "Felvételi tájékoztató").await;
        assert_trash_routes::<PageRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn menu_items_refuse_the_delete_and_the_purge_with_a_409_that_names_them() {
    // ADR 0018 §2.5, ADR 0011 §6.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (editor(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, "Felvételi tájékoztató").await;
        link(&ctx, "Felvételi", id, false).await;
        link(&ctx, "Jelentkezés", id, false).await;
        link(&ctx, "Régi felvételi", id, true).await;
        let before = totals(&ctx).await;
        let live = json!({"count": 2, "items": "„Jelentkezés”, „Felvételi”"});
        assert_envelope(
            &step(app, "delete", &editor, id).await,
            StatusCode::CONFLICT,
            "page.has_live_menu_items",
            &Value::Null,
            &live,
            "delete",
        );
        assert_eq!(totals(&ctx).await, before);
        // The bulk delete refuses it for the same reason.
        let body = json!({"ids": [id]});
        let bulk = post_json(&server, &ctx, &format!("{LIST}/delete"), &editor, &body).await;
        let refusal = &bulk.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["error"], json!("page.has_live_menu_items"));
        assert_eq!(refusal["params"], live, "{refusal}");
        assert_eq!(totals(&ctx).await, before);

        // Items in the trash let the page follow them, and no further.
        write(&ctx, "UPDATE menu_items SET deleted_at = now()").await;
        done(app, "delete", &editor, id).await;
        let before = totals(&ctx).await;
        let any = json!({
            "count": 3,
            "items": "„Régi felvételi”, „Jelentkezés”, „Felvételi”",
        });
        assert_envelope(
            &step(app, "purge", &admin, id).await,
            StatusCode::CONFLICT,
            "page.has_menu_items",
            &Value::Null,
            &any,
            "purge",
        );
        // The global trash refuses it for the same reason.
        let body = json!({"records": [{"resource": "pages", "id": id}]});
        let bulk = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        let refusal = &bulk.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["error"], json!("page.has_menu_items"), "{refusal}");
        assert_eq!(refusal["params"], any, "{refusal}");
        assert_eq!(totals(&ctx).await, before);

        write(&ctx, "DELETE FROM menu_items").await;
        done(app, "purge", &admin, id).await;
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_leaves_the_linked_pages_and_takes_the_others() {
    // ADR 0056: each record is taken or refused on its own.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let mut ids = Vec::new();
        for title in ["Felvételi", "Csengetési rend", "Menza"] {
            ids.push(create(&server, &ctx, &editor, title).await);
        }
        link(&ctx, "Csengetés", ids[1], false).await;
        let codes = async |step: &str| {
            let path = format!("{LIST}/{step}");
            let response = post_json(&server, &ctx, &path, &editor, &json!({"ids": ids})).await;
            refusal_codes(&response)
        };
        let refused = |code: &str| [None, Some(code.to_owned()), None];
        assert_eq!(codes("delete").await, refused("page.has_live_menu_items"));
        // The undo: the live page is on the other side of the trash.
        assert_eq!(codes("restore").await, refused("not_found"));
    })
    .await;
}

#[tokio::test]
async fn a_restore_whose_slug_a_live_page_has_is_a_409_that_names_the_live_page() {
    // ADR 0011 §3: "a live row already holds a value that must be unique";
    // ADR 0018 §2.1: the 409 "names the live page".
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (editor(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, "Felvételi").await;
        let other = create(&server, &ctx, &editor, "Menza").await;
        done(app, "delete", &editor, id).await;
        done(app, "delete", &editor, other).await;
        // A trashed page's slug is free for a new one that types it
        // (ADR 0018 §2.1).
        let taker =
            create_with_slug(&server, &ctx, &editor, "Új felvételi", Some("felveteli")).await;
        let before = totals(&ctx).await;
        let params = json!({"slug": "felveteli", "title": "Új felvételi"});
        assert_envelope(
            &step(app, "restore", &editor, id).await,
            StatusCode::CONFLICT,
            "page.restore_slug_taken",
            &Value::Null,
            &params,
            "restore",
        );
        assert_eq!(totals(&ctx).await, before);
        // The bulk restore and the global trash refuse it alike, with the
        // same page named, and take the other page.
        let path = format!("{LIST}/restore");
        let body = json!({"ids": [id]});
        let bulk = post_json(&server, &ctx, &path, &editor, &body).await;
        assert_eq!(
            refusal_codes(&bulk),
            [Some("page.restore_slug_taken".to_owned())]
        );
        let refusal = &bulk.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["params"], params, "{refusal}");
        let body = json!({"records": [
            {"resource": "pages", "id": id},
            {"resource": "pages", "id": other},
        ]});
        let global = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        assert_eq!(
            refusal_codes(&global),
            [Some("page.restore_slug_taken".to_owned()), None]
        );
        let refusal = &global.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["params"], params, "{refusal}");
        // Once the live page is in the trash, the first one comes back.
        done(app, "delete", &editor, taker).await;
        let restored = step(app, "restore", &editor, id).await;
        assert_eq!(restored.status_code(), StatusCode::OK);
        assert_eq!(restored.json::<Value>()["slug"], json!("felveteli"));
    })
    .await;
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_pages_to_edit_pages_only() {
    // ADR 0011 §8: `edit menu` reads pages as a picker, which offers live
    // rows only.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let picker = account_with(
            &ctx,
            "menu@example.test",
            &[],
            &[Permission::EditMenu],
            |_| {},
        )
        .await;
        let live = create(&server, &ctx, &editor, "Felvételi").await;
        let trashed = create(&server, &ctx, &editor, "Őszi menza").await;
        let unlinked = create(&server, &ctx, &editor, "Régi menza").await;
        // An item in the trash may link a page in the trash.
        link(&ctx, "Ebéd", trashed, false).await;
        write(&ctx, "UPDATE menu_items SET deleted_at = now()").await;
        for id in [trashed, unlinked] {
            done((&server, &ctx), "delete", &editor, id).await;
        }
        let at = "UPDATE pages SET deleted_at = '2026-11-15 09:30:00+01' \
                  WHERE deleted_at IS NOT NULL";
        write(&ctx, at).await;
        let list = async |user: &User, query: &str| {
            let path = format!("{LIST}?{query}");
            let response = call(&server, &ctx, Method::GET, &path, Some(user)).await;
            let status = response.status_code();
            (status, response.json::<Value>())
        };
        let (status, body) = list(&editor, "trashed=true&q=oszi").await;
        assert_eq!(status, StatusCode::OK);
        let row = &body["data"][0];
        assert_eq!(
            unversioned(row.clone()),
            json!({
                "id": trashed,
                "title": "Őszi menza",
                "slug": "oszi-menza",
                "internal_note": null,
                "seo_description": null,
                "published": true,
                "public_url": "http://localhost/information/oszi-menza",
                "updated_at": row["updated_at"],
                "has_menu_item": false,
                "deleted": {
                    "at": "2026-11-15T08:30:00Z",
                    "by": {"kind": "user", "name": editor.name, "active": true},
                },
            })
        );
        for (query, ids, total) in [
            ("trashed=true", json!([unlinked, trashed]), 2),
            (
                "trashed=true&q=menza&without_menu_item=true",
                json!([unlinked, trashed]),
                2,
            ),
            ("trashed=true&q=felveteli", json!([]), 0),
            ("trashed=true&page=2", json!([]), 2),
        ] {
            let (status, body) = list(&editor, query).await;
            assert_eq!(status, StatusCode::OK, "{query}");
            let rows = body["data"].as_array().expect("rows");
            let listed: Vec<&Value> = rows.iter().map(|row| &row["id"]).collect();
            assert_eq!(
                (json!(listed), &body["total"]),
                (ids, &json!(total)),
                "{query}"
            );
        }
        for user in [&editor, &picker] {
            let (status, body) = list(user, "").await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["total"], json!(1));
            assert_eq!(body["data"][0]["id"], json!(live));
            assert_eq!(body["data"][0].get("deleted"), None);
        }
        let (status, body) = list(&picker, "trashed=true").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], json!("forbidden"));
    })
    .await;
}

#[tokio::test]
async fn every_answer_says_whether_a_live_item_links_the_page() {
    // „Menüpont” (ADR 0018 §2.5), also in the answers of the writes, which
    // read the row again in their transaction.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "Felvételi").await;
        link(&ctx, "Felvételi", id, false).await;
        let record = format!("{LIST}/{id}");
        let shown = call(&server, &ctx, Method::GET, &record, Some(&editor)).await;
        let shown = shown.json::<Value>();
        assert_eq!(shown["has_menu_item"], json!(true));
        // Hiding a linked page is allowed; the form warns first.
        let hide = json!({
            "title": "Felvételi",
            "slug": "felveteli",
            "internal_note": null,
            "seo_description": null,
            "published": false,
            "version": shown["version"],
        });
        let hidden = send(&server, &ctx, &Method::PUT, &record, &editor, &hide).await;
        assert_eq!(hidden.status_code(), StatusCode::OK, "{}", hidden.text());
        let hidden = hidden.json::<Value>();
        assert_eq!(
            (&hidden["published"], &hidden["has_menu_item"]),
            (&json!(false), &json!(true))
        );
        // The page's own answers: a restore's too, once the item is gone.
        write(&ctx, "UPDATE menu_items SET deleted_at = now()").await;
        let deleted = step(app, "delete", &editor, id).await;
        assert_eq!(deleted.json::<Value>()["has_menu_item"], json!(false));
        // A live item may link a trashed page (the public menu leaves it out,
        // ADR 0018 §3.5): the restore's answer says what the menu holds.
        link(&ctx, "Új felvételi", id, false).await;
        let restored = step(app, "restore", &editor, id).await;
        assert_eq!(restored.status_code(), StatusCode::OK);
        assert_eq!(restored.json::<Value>()["has_menu_item"], json!(true));
    })
    .await;
}

#[tokio::test]
async fn the_menu_items_of_a_page_are_read_with_edit_pages_for_a_live_page_only() {
    // ADR 0018 §2.5: the warning before a page is hidden names the items
    // that disappear from the site, those under the linking ones included
    // (§3.5).
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "Felvételi").await;
        let path = |id: &str| format!("{LIST}/{id}/menu-items");
        let read = async |user: Option<&User>, id: &str| {
            call(&server, &ctx, Method::GET, &path(id), user).await
        };
        let answer = read(Some(&editor), &id.to_string()).await;
        assert_eq!(answer.status_code(), StatusCode::OK);
        assert_eq!(answer.header("cache-control"), "no-store");
        assert_eq!(
            answer.json::<Value>(),
            json!({"count": 0, "items": "", "under_count": 0, "under_items": ""})
        );
        link(&ctx, "Felvételi", id, false).await;
        link(&ctx, "Jelentkezés", id, false).await;
        link(&ctx, "Régi felvételi", id, true).await;
        let under = "INSERT INTO menu_items (name, kind, link, parent_id, position) \
                     SELECT 'Tájékoztató', 'internal_link', '/e2e', id, 0 \
                     FROM menu_items WHERE name = 'Felvételi'";
        write(&ctx, under).await;
        let before = totals(&ctx).await;
        let answer = read(Some(&editor), &id.to_string()).await;
        assert_eq!(
            answer.json::<Value>(),
            json!({
                "count": 2,
                "items": "„Jelentkezés”, „Felvételi”",
                "under_count": 1,
                "under_items": "„Tájékoztató”",
            })
        );
        assert_eq!(totals(&ctx).await, before, "it writes nothing");

        // Only `edit pages`, which hides a page (ADR 0007 §4).
        let picker = account_with(
            &ctx,
            "menu@example.test",
            &[],
            &[Permission::EditMenu],
            |_| {},
        )
        .await;
        let id = id.to_string();
        assert_eq!(
            read(Some(&picker), &id).await.status_code(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            read(None, &id).await.status_code(),
            StatusCode::UNAUTHORIZED
        );
        write(&ctx, "UPDATE menu_items SET deleted_at = now()").await;
        write(&ctx, "UPDATE pages SET deleted_at = now()").await;
        for id in [id.as_str(), "999", "0", "felveteli", "9007199254740992"] {
            let refused = read(Some(&editor), id).await;
            assert_envelope(
                &refused,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                id,
            );
        }
    })
    .await;
}
