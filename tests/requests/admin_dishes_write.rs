//! `POST /api/admin/dishes` and `PUT /api/admin/dishes/{id}` (parity DSH-02,
//! DSH-03, SHR-09, SHR-10, SHR-13; ADR 0007 §4, ADR 0011 §2-§7, ADR 0018 §4,
//! ADR 0021 §4, ADR 0064).
//!
//! Who may write: `edit canteens` only, which the secretary and admin roles
//! hold; any other account gets `403`, and nobody without a session gets
//! past `401`, before the body is read. What a write answers: the saved
//! dish, trimmed (`201` for a create, `200` for an edit), with its audit
//! columns, its revision and its one activity entry, labelled with its name,
//! written in one transaction; `422 invalid_body` for a body that is not the
//! request, one without the course or with an unknown course among them; a
//! `422` on the first field that breaks a rule, a `null` course among them;
//! and `404` for an edit of a dish that is
//! missing or in the trash. A refused write writes nothing. A name that
//! another dish has is saved like any other (DSH-03). A dish's history, the
//! routes of the „Előzmények” panel, is read with `edit canteens` only
//! (`assert_history_routes`), and its revision holds the two fields that a
//! revert loads into the form (ADR 0011 §4, §8).
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and dish is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, dishes, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{admin_probe::account_with, history::assert_history_routes, with_server};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/dishes";

/// An account with `edit canteens` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "menza@example.test", &[Permission::EditCanteens]).await
}

/// A save body of `name` and `course`.
fn dish(name: &str, course: &str) -> Value {
    json!({"name": name, "course": course})
}

/// Creates a dish through the API as `user` and returns its answer.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, body: &Value) -> Value {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()
}

/// The id of a dish answer.
fn id_of(dish: &Value) -> i64 {
    dish["id"].as_i64().expect("an id")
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

/// The number of dishes, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["dishes", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored dish `id`.
async fn stored(ctx: &AppContext, id: i64) -> dishes::Model {
    dishes::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the dish")
        .expect("the dish exists")
}

/// The revisions of dish `id`, oldest first, and its activity entries,
/// oldest first.
async fn history(ctx: &AppContext, id: i64) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("dishes"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "dishes", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn every_account_with_edit_canteens_may_create_and_edit_dishes() {
    // ADR 0007 §2: the secretary and admin roles hold it.
    with_server(|server, ctx| async move {
        let accounts = [
            editor(&ctx).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for user in &accounts {
            let created = create(&server, &ctx, user, &dish("Gulyásleves", "soup")).await;
            let path = format!("{LIST}/{}", id_of(&created));
            let edit = dish("Babgulyás", "main_dish");
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &edit).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_canteens_is_refused_before_the_body_is_read() {
    // ADR 0007 §5: the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let created = create(
            &server,
            &ctx,
            &editor(&ctx).await,
            &dish("Gulyásleves", "soup"),
        )
        .await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        let refused = [
            granted(&ctx, "esemeny@example.test", &[Permission::EditEvents]).await,
            granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await,
            account_with(
                &ctx,
                "iro@example.test",
                &[Role::Writer, Role::Supervisor],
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
                for body in [dish("Tilos", "dessert").to_string(), "not JSON".to_owned()] {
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
async fn a_create_answers_201_with_the_trimmed_dish_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &dish("  Rántott sajt\t", "main_dish"),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let created = response.json::<Value>();
        let id = id_of(&created);
        let row = stored(&ctx, id).await;
        let version = serde_json::to_value(row.updated_at.to_utc()).expect("an instant");
        assert_eq!(
            created,
            json!({
                "id": id,
                "name": "Rántott sajt",
                "course": "main_dish",
                "version": version,
            })
        );
        assert_eq!(
            (row.course, row.created_by, row.updated_by, row.deleted_at),
            (1, Some(user.id), Some(user.id), None)
        );
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        assert_eq!(
            revisions[0].snapshot,
            json!({"name": "Rántott sajt", "course": "main_dish"})
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].actor(), Ok(Actor::User(user.id)));
        assert_eq!(entries[0].label.as_deref(), Some("Rántott sajt"));
        assert_eq!(entries[0].revision_id, Some(revisions[0].id));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
    })
    .await;
}

#[tokio::test]
async fn each_course_is_saved_and_a_name_may_repeat() {
    // DSH-02: the three courses; DSH-03: names are not unique, in one
    // course or across courses. ADR 0018 §4.3 refuses a folded duplicate
    // only in the dish picker's inline create, never on these routes.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let mut ids = Vec::new();
        for (name, course, code) in [
            ("Gulyásleves", "soup", 0),
            ("Gulyásleves", "soup", 0),
            ("gulyásleves", "main_dish", 1),
            ("Gulyásleves", "dessert", 2),
        ] {
            let created = create(&server, &ctx, &user, &dish(name, course)).await;
            assert_eq!(
                (created["name"].clone(), created["course"].clone()),
                (json!(name), json!(course))
            );
            assert_eq!(stored(&ctx, id_of(&created)).await.course, code);
            ids.push(id_of(&created));
        }
        // An edit takes another dish's name and course, and writes the next
        // revision and an `update` entry that lists both.
        let path = format!("{LIST}/{}", ids[3]);
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &dish(" gulyásleves ", "main_dish"),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let edited = response.json::<Value>();
        assert_eq!(
            (edited["name"].clone(), edited["course"].clone()),
            (json!("gulyásleves"), json!("main_dish"))
        );
        let (revisions, entries) = history(&ctx, ids[3]).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Update));
        assert_eq!(entries[1].action(), Ok(Action::Update));
        assert_eq!(entries[1].label.as_deref(), Some("gulyásleves"));
        assert_eq!(
            entries[1]
                .details
                .as_ref()
                .map(|details| &details["changed_fields"]),
            Some(&json!(["course", "name"]))
        );
    })
    .await;
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &dish("Palacsinta", "dessert")).await;
        let before = totals(&ctx).await;
        let longest = "ő".repeat(64);
        let too_long = format!("{longest}x");
        let no_course = |name: &str| json!({"name": name, "course": null});
        for (body, code, field, params) in [
            (dish("", "soup"), "field_required", "name", json!({})),
            (dish(" \t\n", "soup"), "field_required", "name", json!({})),
            (
                dish(&too_long, "soup"),
                "field_too_long",
                "name",
                json!({"max": 64}),
            ),
            (
                dish("Pala\u{0}csinta", "soup"),
                "field_invalid_character",
                "name",
                json!({}),
            ),
            // DSH-02: the course is required; `null` names none.
            (
                no_course("Palacsinta"),
                "field_required",
                "course",
                json!({}),
            ),
            // The name first, as the form shows it.
            (no_course(" "), "field_required", "name", json!({})),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{}", id_of(&created))),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {code} {body}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        let kept = stored(&ctx, id_of(&created)).await;
        assert_eq!((kept.name.as_str(), kept.course), ("Palacsinta", 2));
        // 64 characters, trimmed, are within the limit.
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &dish(&format!(" {longest} "), "soup"),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.json::<Value>()["name"], json!(longest));
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_dish_request_is_refused_whole() {
    // SHR-10: the id and the audit and trash columns are not writable; the
    // course is one of the three or `null`, never a code or backend1's
    // English, and the member itself is required.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &dish("Palacsinta", "dessert")).await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"name":"Palacsinta""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        let valid = dish("Palacsinta", "dessert");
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
            (with("deleted_at", Value::Null), invalid),
            (with("type", json!(2)), invalid),
            (with("menu", json!("Palacsinta")), invalid),
            (with("course", json!(2)), invalid),
            (with("course", json!("Dessert")), invalid),
            (with("course", json!("desszert")), invalid),
            (with("name", json!(5)), invalid),
            (with("name", Value::Null), invalid),
            (without("course"), invalid),
            (without("name"), invalid),
            (json!(["Palacsinta", "dessert"]).to_string(), invalid),
            (r#"{"name":"#.to_owned(), invalid),
            (String::new(), invalid),
            (oversized, too_large),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                let start: String = body.chars().take(60).collect();
                // An edit that is a JSON object below the limit states the
                // stored version, so the case is its only fault.
                let response = match serde_json::from_str::<Value>(&body) {
                    Ok(object @ Value::Object(_))
                        if method == Method::PUT && body.len() < JSON_BODY_LIMIT =>
                    {
                        send(&server, &ctx, &method, &path, &user, &object).await
                    }
                    _ => send_raw(&server, &ctx, &method, &path, Some(&user), body.clone()).await,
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
        assert_eq!(totals(&ctx).await, before, "a refused body writes nothing");
        assert_eq!(stored(&ctx, id).await.course, 2);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_dish_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &dish("Lomtár", "soup")).await;
        write(
            &ctx,
            &format!(
                "UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                id_of(&created)
            ),
        )
        .await;
        let before = totals(&ctx).await;
        let body = dish("Új", "dessert");
        for id in [
            id_of(&created).to_string(),
            "999".to_owned(),
            "0".to_owned(),
            "palacsinta".to_owned(),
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
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_dish_has() {
    // ADR 0011 §4: a revert writes a revision and a `revert` entry.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &dish("Palacsinta", "dessert")).await;
        let path = format!("{LIST}/{}", id_of(&created));
        let mut body = dish("Palacsinta", "dessert");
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
        let (revisions, entries) = history(&ctx, id_of(&created)).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Revert));
        assert_eq!(entries[1].action(), Ok(Action::Revert));
    })
    .await;
}

#[tokio::test]
async fn a_dishs_history_is_read_with_edit_canteens_only() {
    // ADR 0007 §4, ADR 0011 §8: `edit canteens`, which the list asks for;
    // neither `edit menu` nor the global log's `view logs`.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let live = id_of(&create(&server, &ctx, &user, &dish("Rántott sajt", "main_dish")).await);
        let trashed = id_of(&create(&server, &ctx, &user, &dish("Almaleves", "soup")).await);
        write(
            &ctx,
            &format!("UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let menu = granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&menu, &logs], live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4): both fields,
        // the course as the form's input takes it.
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
                {"name": "name", "value": "Rántott sajt", "purged_ids": []},
                {"name": "course", "value": "main_dish", "purged_ids": []},
            ])
        );
    })
    .await;
}
