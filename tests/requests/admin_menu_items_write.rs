//! `POST /api/admin/menu-items` and `PUT /api/admin/menu-items/{id}` (parity
//! MENU-01, MENU-02, SHR-09, SHR-10, SHR-13; ADR 0007 §4, ADR 0011 §2-§7,
//! ADR 0018 §3, ADR 0021 §4, ADR 0064).
//!
//! Who may write: `edit menu` only; `edit pages` gets `403` like any other
//! account without it, and nobody without a session gets past `401`, before
//! the body is read. What a write answers: the saved item, trimmed, with its
//! page and its parent as the list shows them (`201` for a create, `200` for
//! an edit), with its audit columns, its revision and its one activity
//! entry, labelled with its name, written in one transaction; `422
//! invalid_body` for a body that is not the request, an edit's `parent_id`
//! among them; a `422` on the first field that breaks a rule, the menu's own
//! codes included; and `404` for an edit of an item that is missing or in
//! the trash. A refused write writes nothing.
//!
//! Each kind is saved with its one target: a `page_link` with a live page,
//! a hidden one included and flagged, an `internal_link` with a path of the
//! site and an `external_link` with an `http` or `https` address. A create
//! appends the item last among the items of its parent, which must be a live
//! top-level item; an edit never moves it (ADR 0018 §3.3). An item's
//! history, the routes of the „Előzmények” panel, is read with `edit menu`
//! only (`assert_history_routes`), and its revision holds the four fields
//! that a revert loads into the form (ADR 0011 §4, §8).
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and item is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, menu_items, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{admin_probe::account_with, history::assert_history_routes, with_server};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/menu-items";

/// An account with `edit menu` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "menu@example.test", &[Permission::EditMenu]).await
}

/// Writes the pages of the tests: 1 published, 2 hidden, 3 in the trash.
async fn insert_pages(ctx: &AppContext) {
    write(
        ctx,
        "INSERT INTO pages (id, title, slug, published, deleted_at) VALUES \
         (1, 'Az iskola története', 'tortenet', true, NULL), \
         (2, 'Felvételi tájékoztató', 'felveteli', false, NULL), \
         (3, 'Régi oldal', 'regi', true, '2026-12-07 08:00+00')",
    )
    .await;
}

/// A create body of an internal link named `name` to `link` under
/// `parent_id`.
fn internal(name: &str, link: &str, parent_id: Option<i64>) -> Value {
    json!({"name": name, "kind": "internal_link", "page_id": null, "link": link, "parent_id": parent_id})
}

/// `body` without its `parent_id`, as an edit sends it.
fn edit_body(body: &Value) -> Value {
    let mut body = body.clone();
    body.as_object_mut().expect("an object").remove("parent_id");
    body
}

/// Creates an item through the API as `user` and returns its answer.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, body: &Value) -> Value {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()
}

/// The id of an item answer.
fn id_of(item: &Value) -> i64 {
    item["id"].as_i64().expect("an id")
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

/// The number of menu items, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["menu_items", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored item `id`.
async fn stored(ctx: &AppContext, id: i64) -> menu_items::Model {
    menu_items::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the item")
        .expect("the item exists")
}

/// The revisions of item `id`, oldest first, and its activity entries,
/// oldest first.
async fn history(ctx: &AppContext, id: i64) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("menu_items"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "menu_items", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn every_account_with_edit_menu_may_create_and_edit_menu_items() {
    // ADR 0007 §2: only the admin role holds it among the roles.
    with_server(|server, ctx| async move {
        let accounts = [
            editor(&ctx).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for (number, user) in accounts.iter().enumerate() {
            let item = create(
                &server,
                &ctx,
                user,
                &internal(&format!("Hírek {number}"), "/hirek", None),
            )
            .await;
            let path = format!("{LIST}/{}", id_of(&item));
            let edit = edit_body(&internal("Új név", "/uj", None));
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &edit).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_menu_is_refused_before_the_body_is_read() {
    // ADR 0018 §3.3; ADR 0007 §5: the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let item = create(
            &server,
            &ctx,
            &editor(&ctx).await,
            &internal("Hírek", "/hirek", None),
        )
        .await;
        let id = id_of(&item);
        let before = totals(&ctx).await;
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
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                for body in [
                    internal("Tilos", "/tilos", None).to_string(),
                    "not JSON".to_owned(),
                ] {
                    assert_envelope(
                        &send_raw(&server, &ctx, &method, &path, user, body).await,
                        status,
                        code,
                        &Value::Null,
                        &json!({}),
                        &format!("{:?} {method}", user.map(|user| &user.email)),
                    );
                }
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_appends_the_item_last_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        let group = create(
            &server,
            &ctx,
            &user,
            &internal(" Rólunk ", " /rolunk ", None),
        )
        .await;
        assert_eq!(group["position"], json!(0));
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &json!({
                "name": "  Iskolatörténet\t",
                "kind": "page_link",
                "page_id": 1,
                "link": "",
                "parent_id": id_of(&group),
            }),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let item = response.json::<Value>();
        let id = id_of(&item);
        let row = stored(&ctx, id).await;
        let version = serde_json::to_value(row.updated_at.to_utc()).expect("an instant");
        assert_eq!(
            item,
            json!({
                "id": id,
                "name": "Iskolatörténet",
                "kind": "page_link",
                "page_id": 1,
                "page_title": "Az iskola története",
                "page_hidden": false,
                "link": null,
                "parent_id": id_of(&group),
                "parent_name": "Rólunk",
                "position": 0,
                "version": version,
                "updated_at": version,
            })
        );
        assert_eq!(
            (row.created_by, row.updated_by, row.deleted_at),
            (Some(user.id), Some(user.id), None)
        );
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        assert_eq!(
            revisions[0].snapshot,
            json!({"name": "Iskolatörténet", "kind": "page_link", "page_id": 1, "link": null})
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].actor(), Ok(Actor::User(user.id)));
        assert_eq!(entries[0].label.as_deref(), Some("Iskolatörténet"));
        assert_eq!(entries[0].revision_id, Some(revisions[0].id));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
        // The next items of the group and of the top level come last.
        let next = create(
            &server,
            &ctx,
            &user,
            &internal("Csengetés", "/csengetes", Some(id_of(&group))),
        )
        .await;
        assert_eq!(next["position"], json!(1));
        let top = create(&server, &ctx, &user, &internal("Hírek", "/hirek", None)).await;
        assert_eq!(
            (top["position"].clone(), top["parent_id"].clone()),
            (json!(1), Value::Null)
        );
    })
    .await;
}

#[tokio::test]
async fn each_kind_is_saved_with_its_one_target_and_a_hidden_page_is_flagged() {
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        let external = create(
            &server,
            &ctx,
            &user,
            &json!({
                "name": "Partner",
                "kind": "external_link",
                "page_id": null,
                "link": " https://example.org/hirek?a=1 ",
                "parent_id": null,
            }),
        )
        .await;
        assert_eq!(
            (
                external["kind"].clone(),
                external["link"].clone(),
                external["page_id"].clone(),
                external["page_title"].clone(),
            ),
            (
                json!("external_link"),
                json!("https://example.org/hirek?a=1"),
                Value::Null,
                Value::Null,
            )
        );
        // A hidden page is allowed, and the answer says that the public menu
        // leaves the item out until the page is published (ADR 0018 §3.5).
        let hidden = create(
            &server,
            &ctx,
            &user,
            &json!({
                "name": "Felvételi",
                "kind": "page_link",
                "page_id": 2,
                "link": null,
                "parent_id": null,
            }),
        )
        .await;
        assert_eq!(
            (hidden["page_title"].clone(), hidden["page_hidden"].clone()),
            (json!("Felvételi tájékoztató"), json!(true))
        );
        // An edit changes the kind and the target, and never the place.
        let path = format!("{LIST}/{}", id_of(&hidden));
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &json!({"name": "Felvételi", "kind": "internal_link", "page_id": null, "link": "/felveteli"}),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let edited = response.json::<Value>();
        assert_eq!(
            (
                edited["kind"].clone(),
                edited["page_id"].clone(),
                edited["page_hidden"].clone(),
                edited["link"].clone(),
                edited["position"].clone(),
            ),
            (
                json!("internal_link"),
                Value::Null,
                json!(false),
                json!("/felveteli"),
                hidden["position"].clone(),
            )
        );
        let (revisions, entries) = history(&ctx, id_of(&hidden)).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Update));
        assert_eq!(entries[1].action(), Ok(Action::Update));
    })
    .await;
}

/// A create body of `name`, of `kind`, with `page_id` and `link`, at the top
/// level.
fn item(name: &str, kind: &str, page_id: Option<i64>, link: Option<&str>) -> Value {
    json!({"name": name, "kind": kind, "page_id": page_id, "link": link, "parent_id": null})
}

/// The create bodies that break one field rule each, with the code, the
/// field and the params of their refusal. Page 3 of `insert_pages` is in the
/// trash, and page 99 does not exist.
fn field_refusals() -> Vec<(Value, &'static str, &'static str, Value)> {
    let (page, internal, external) = ("page_link", "internal_link", "external_link");
    let long_name = "ő".repeat(101);
    let long_link = format!("/{}", "a".repeat(255));
    let none = json!({});
    vec![
        (
            item(" ", internal, None, Some("/x")),
            "field_required",
            "name",
            none.clone(),
        ),
        (
            item(&long_name, internal, None, Some("/x")),
            "field_too_long",
            "name",
            json!({"max": 100}),
        ),
        (
            item("Rólunk\u{0}", internal, None, Some("/x")),
            "field_invalid_character",
            "name",
            none.clone(),
        ),
        (
            item("Rólunk", page, None, None),
            "field_required",
            "page_id",
            none.clone(),
        ),
        (
            item("Rólunk", page, Some(1), Some("/rolunk")),
            "menu.kind_mismatch",
            "link",
            none.clone(),
        ),
        (
            item("Rólunk", internal, None, Some("  ")),
            "field_required",
            "link",
            none.clone(),
        ),
        (
            item("Rólunk", internal, Some(1), Some("/rolunk")),
            "menu.kind_mismatch",
            "page_id",
            none.clone(),
        ),
        (
            item("Rólunk", internal, None, Some(&long_link)),
            "field_too_long",
            "link",
            json!({"max": 255}),
        ),
        (
            item("Rólunk", internal, None, Some("//example.org")),
            "menu.internal_link_invalid",
            "link",
            none.clone(),
        ),
        (
            item("Rólunk", internal, None, Some("rolunk")),
            "menu.internal_link_invalid",
            "link",
            none.clone(),
        ),
        (
            item("Partner", external, None, Some("example.org")),
            "menu.external_link_invalid",
            "link",
            none.clone(),
        ),
        (
            item("Partner", external, None, Some("javascript:alert(1)")),
            "menu.external_link_invalid",
            "link",
            none.clone(),
        ),
        (
            item("Régi", page, Some(3), None),
            "field_unavailable_record",
            "page_id",
            none.clone(),
        ),
        (
            item("Nincs", page, Some(99), None),
            "field_unavailable_record",
            "page_id",
            none,
        ),
    ]
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        let item = create(&server, &ctx, &user, &internal("Rólunk", "/rolunk", None)).await;
        let before = totals(&ctx).await;
        for (body, code, field, params) in field_refusals() {
            let case = format!("{code} {body}");
            for (method, path, body) in [
                (Method::POST, LIST.to_owned(), body.clone()),
                (
                    Method::PUT,
                    format!("{LIST}/{}", id_of(&item)),
                    edit_body(&body),
                ),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {case}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(stored(&ctx, id_of(&item)).await.name, "Rólunk");
    })
    .await;
}

#[tokio::test]
async fn a_parent_that_is_missing_trashed_or_below_the_top_level_is_a_422() {
    // ADR 0018 §3.2: the parent is a live item, and the new item stays
    // within the menu's two levels.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let group = create(&server, &ctx, &user, &internal("Rólunk", "/rolunk", None)).await;
        let child = create(
            &server,
            &ctx,
            &user,
            &internal("Hírek", "/hirek", Some(id_of(&group))),
        )
        .await;
        let trashed = create(&server, &ctx, &user, &internal("Régi", "/regi", None)).await;
        write(
            &ctx,
            &format!(
                "UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                id_of(&trashed)
            ),
        )
        .await;
        let before = totals(&ctx).await;
        for (parent_id, code) in [
            (id_of(&child), "menu.max_depth"),
            (id_of(&trashed), "field_unavailable_record"),
            (99, "field_unavailable_record"),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &Method::POST,
                    LIST,
                    &user,
                    &internal("Új", "/uj", Some(parent_id)),
                )
                .await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!("parent_id"),
                &json!({}),
                &format!("parent {parent_id}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_menu_item_request_is_refused_whole() {
    // SHR-10: the id, the place and the audit and trash columns are not
    // writable, and an edit never moves an item (ADR 0018 §3.3).
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let item = create(&server, &ctx, &user, &internal("Hírek", "/hirek", None)).await;
        let id = id_of(&item);
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"name":"Hírek""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        let valid = edit_body(&internal("Hírek", "/hirek", None));
        let with = |member: &str, value: Value| {
            let mut body = valid.clone();
            body[member] = value;
            body.to_string()
        };
        let without = |member: &str| {
            let mut body = valid.clone();
            body.as_object_mut().expect("an object").remove(member);
            body.to_string()
        };
        for (body, (status, code)) in [
            (with("id", json!(id)), invalid),
            (with("position", json!(0)), invalid),
            (with("deleted_at", Value::Null), invalid),
            (with("type", json!("internal_link")), invalid),
            (with("kind", json!("link")), invalid),
            (with("kind", Value::Null), invalid),
            (with("page_id", json!("1")), invalid),
            (with("name", json!(5)), invalid),
            (without("page_id"), invalid),
            (without("link"), invalid),
            (without("kind"), invalid),
            (json!(["Hírek", "internal_link"]).to_string(), invalid),
            (r#"{"name":"#.to_owned(), invalid),
            (String::new(), invalid),
            (oversized, too_large),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                // A create also states its parent, so it is refused for what
                // the case says.
                let body = if method == Method::POST {
                    body.replacen('{', r#"{"parent_id":null,"#, 1)
                } else {
                    body.clone()
                };
                let start: String = body.chars().take(60).collect();
                // An edit that is a JSON object below the limit states the
                // stored version, so the case is its only fault.
                let response = match serde_json::from_str::<Value>(&body) {
                    Ok(object @ Value::Object(_))
                        if method == Method::PUT && body.len() < JSON_BODY_LIMIT =>
                    {
                        send(&server, &ctx, &method, &path, &user, &object).await
                    }
                    _ => send_raw(&server, &ctx, &method, &path, Some(&user), body).await,
                };
                assert_envelope(
                    &response,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {start}"),
                );
            }
        }
        // A create must state its parent, and an edit must not.
        for (method, path, body) in [
            (Method::POST, LIST.to_owned(), valid.clone()),
            (
                Method::PUT,
                format!("{LIST}/{id}"),
                internal("Hírek", "/hirek", None),
            ),
        ] {
            assert_envelope(
                &send(&server, &ctx, &method, &path, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
                &json!({}),
                &format!("{method} {body}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused body writes nothing");
        assert_eq!(stored(&ctx, id).await.position, 0);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_an_item_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let item = create(&server, &ctx, &user, &internal("Lomtár", "/lomtar", None)).await;
        write(
            &ctx,
            &format!(
                "UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                id_of(&item)
            ),
        )
        .await;
        let before = totals(&ctx).await;
        let body = edit_body(&internal("Új", "/uj", None));
        for id in [
            id_of(&item).to_string(),
            "999".to_owned(),
            "0".to_owned(),
            "hirek".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &format!("{LIST}/{id}"),
                    &user,
                    &body,
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_item_has() {
    // ADR 0011 §4: a revert writes a revision and a `revert` entry.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let item = create(&server, &ctx, &user, &internal("Hírek", "/hirek", None)).await;
        let path = format!("{LIST}/{}", id_of(&item));
        let mut body = edit_body(&internal("Hírek", "/hirek", None));
        body["revert_of"] = json!(2);
        assert_envelope(
            &send(&server, &ctx, &Method::PUT, &path, &user, &body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_revert_of",
            &json!("revert_of"),
            &json!({}),
            "no revision 2",
        );
        body["revert_of"] = json!(1);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (revisions, entries) = history(&ctx, id_of(&item)).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Revert));
        assert_eq!(entries[1].action(), Ok(Action::Revert));
    })
    .await;
}

#[tokio::test]
async fn a_menu_items_history_is_read_with_edit_menu_only() {
    // ADR 0007 §4, ADR 0011 §8: `edit menu`, which the list asks for;
    // neither `edit pages` nor the global log's `view logs`.
    with_server(|server, ctx| async move {
        insert_pages(&ctx).await;
        let user = editor(&ctx).await;
        let page_link = json!({
            "name": "Iskolatörténet",
            "kind": "page_link",
            "page_id": 1,
            "link": null,
            "parent_id": null,
        });
        let live = id_of(&create(&server, &ctx, &user, &page_link).await);
        let trashed = id_of(
            &create(
                &server,
                &ctx,
                &user,
                &internal("Archívum", "/archive", None),
            )
            .await,
        );
        write(
            &ctx,
            &format!("UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let pages = granted(&ctx, "oldalak@example.test", &[Permission::EditPages]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&pages, &logs], live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4): every field
        // of the snapshot, the page by its id, which the form's picker takes.
        let path = format!("{LIST}/{live}/revisions/1");
        let revision = send_raw(
            &server,
            &ctx,
            &Method::GET,
            &path,
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(revision.status_code(), StatusCode::OK, "{path}");
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "name", "value": "Iskolatörténet", "purged_ids": []},
                {"name": "kind", "value": "page_link", "purged_ids": []},
                {"name": "page_id", "value": 1, "purged_ids": []},
                {"name": "link", "value": null, "purged_ids": []},
            ])
        );
    })
    .await;
}
