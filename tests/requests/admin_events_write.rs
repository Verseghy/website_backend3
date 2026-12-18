//! `POST /api/admin/events` and `PUT /api/admin/events/{id}`: the event
//! writes through the shared write contract (parity EVT-02, EVT-03, SHR-09,
//! SHR-10, SHR-13; ADR 0005, ADR 0007 §4, ADR 0009, ADR 0010, ADR 0011
//! §2-§8, ADR 0021 §4, ADR 0064), and an event's history.
//!
//! Who may write: `edit events` only, the secretary's permission; every other
//! account gets `403`, and nobody without a session gets past `401`, before
//! the body is read. What a write answers: the saved event (`201` for a
//! create, `200` for an edit), with the start and the end as the wall times
//! that were sent and the stored instants of those Europe/Budapest wall
//! times, in summer and in winter time, the first instant of the repeated
//! autumn hour, the seconds kept; a description left out, `null`, empty or
//! only white space stored as NULL; its audit columns, its revision and its one
//! activity entry written in one transaction; `422 invalid_body` for a body
//! that is not exactly the event request, a wall time of another form
//! included; a `422` on the first field that cannot be stored, with its
//! `params`, among them a time that the spring change skips
//! (`field_invalid_time`) and an end before the start
//! (`event.ends_before_start` on `ends_at`); `404` for an edit of an event
//! that is missing or in the trash; and `422 invalid_revert_of` for a revert
//! to a revision that the event does not have. A refused write writes
//! nothing. The history is `edit events`'s only, and its revision route sends
//! the wall times that the record route sends. Every answer is `no-store`.
//! The stale-save guard is `admin_stale_save.rs`'s. Every account and event
//! is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::{REVERT_OF_KEY, Reason},
    },
    models::{activity_log, events, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, send, send_raw, write};
use crate::support::{
    admin_probe::account_with,
    history::assert_history_routes,
    stale_save::{unversioned, version_of},
    with_server,
};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/events";

/// A secretary, who holds `edit events` through the role (ADR 0007 §2).
async fn secretary(ctx: &AppContext) -> User {
    account_with(ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await
}

/// The body of a save with `title` and the wall times `starts_at` and
/// `ends_at`, no description and a fixed colour.
fn body(title: &str, starts_at: &str, ends_at: &str) -> Value {
    json!({
        "title": title,
        "description": null,
        "color": "#1E88E5",
        "starts_at": starts_at,
        "ends_at": ends_at,
    })
}

/// Creates an event through the API as `user` and returns its id.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, body: &Value) -> i64 {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(
        response.status_code(),
        StatusCode::CREATED,
        "{body}: {}",
        response.text()
    );
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// `GET path` as `user`.
async fn get(server: &TestServer, ctx: &AppContext, user: &User, path: &str) -> TestResponse {
    send_raw(server, ctx, &Method::GET, path, Some(user), String::new()).await
}

/// The number of events, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let events = events::Entity::find().all(&ctx.db).await.expect("events");
    let revisions = revisions::Entity::find()
        .all(&ctx.db)
        .await
        .expect("revisions");
    let entries = activity_log::Entity::find()
        .all(&ctx.db)
        .await
        .expect("entries");
    [events.len(), revisions.len(), entries.len()].map(|count| i64::try_from(count).expect("small"))
}

/// The stored event `id`.
async fn stored(ctx: &AppContext, id: i64) -> events::Model {
    events::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the event")
        .expect("the event exists")
}

/// The stored start and end of event `id`, as RFC 3339 instants in UTC.
async fn stored_instants(ctx: &AppContext, id: i64) -> (String, String) {
    let event = stored(ctx, id).await;
    let utc = |instant: sea_orm::prelude::DateTimeWithTimeZone| {
        instant
            .to_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
    };
    (utc(event.starts_at), utc(event.ends_at))
}

/// The activity entries about event `id`, oldest first.
async fn entries(ctx: &AppContext, id: i64) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("events"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
}

/// The response's request id, which Loco made.
fn request_id(response: &TestResponse) -> String {
    response
        .header("x-request-id")
        .to_str()
        .expect("ASCII")
        .to_owned()
}

#[tokio::test]
async fn every_account_with_edit_events_may_create_and_edit_events() {
    // ADR 0007 §2, §4: create and update need `edit events`, which the
    // secretary and admin roles hold, and an extra grant gives.
    with_server(|server, ctx| async move {
        let first = secretary(&ctx).await;
        let id = create(
            &server,
            &ctx,
            &first,
            &body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        let allowed = [
            first,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(&ctx, "esemenyek@example.test", &[Permission::EditEvents]).await,
        ];
        for (index, user) in allowed.iter().enumerate() {
            let case = user.email.clone().unwrap_or_default();
            let title = format!("Esemény {index}");
            let created = send(
                &server,
                &ctx,
                &Method::POST,
                LIST,
                user,
                &body(&title, "2026-09-02 08:00:00", "2026-09-02 09:00:00"),
            )
            .await;
            assert_eq!(created.status_code(), StatusCode::CREATED, "{case}");
            let edited = send(
                &server,
                &ctx,
                &Method::PUT,
                &format!("{LIST}/{id}"),
                user,
                &body(&title, "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
            )
            .await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{case}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_events_is_refused_before_the_body_is_read() {
    // ADR 0007 §4, §5: the guard answers `403`, or `401` without a session,
    // and the handler never runs.
    with_server(|server, ctx| async move {
        let id = create(
            &server,
            &ctx,
            &secretary(&ctx).await,
            &body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        let before = totals(&ctx).await;
        let refused = [
            account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            granted(
                &ctx,
                "munkatarsak@example.test",
                &[Permission::EditColleagues, Permission::EditCanteens],
            )
            .await,
            granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let id_path = format!("{LIST}/{id}");
        let valid = body("Tilos", "2026-09-01 08:00:00", "2026-09-01 09:00:00").to_string();
        for user in &refused {
            let case = user.email.clone().unwrap_or_default();
            for (method, path) in [(Method::POST, LIST), (Method::PUT, id_path.as_str())] {
                // A valid body and one that is not even JSON: the guard
                // answers before the body is read (ADR 0007 §5).
                for sent in [valid.clone(), "not JSON".to_owned()] {
                    assert_envelope(
                        &send_raw(&server, &ctx, &method, path, Some(user), sent).await,
                        StatusCode::FORBIDDEN,
                        "forbidden",
                        &Value::Null,
                        &json!({}),
                        &format!("{case} {method} {path}"),
                    );
                }
            }
        }
        // No session: 401, also for an id that cannot name an event.
        for (method, path) in [
            (Method::POST, LIST.to_owned()),
            (Method::PUT, id_path.clone()),
            (Method::PUT, format!("{LIST}/abc")),
        ] {
            assert_envelope(
                &send_raw(&server, &ctx, &method, &path, None, valid.clone()).await,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                &Value::Null,
                &json!({}),
                &format!("{method} {path}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_with_the_wall_times_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &json!({
                "title": "  Tanévnyitó ünnepség \n",
                "description": " A tornateremben.\nUtána osztályfőnöki óra. ",
                "color": " #1e88E5\t",
                "starts_at": "2026-09-01 08:00:00",
                "ends_at": "2026-09-01 09:30:00",
            }),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(response.header("content-type"), "application/json");
        let answer = response.json::<Value>();
        let id = answer["id"].as_i64().expect("an id");
        // SHR-09: stored trimmed, otherwise as written; the wall times as
        // they were sent.
        assert_eq!(
            unversioned(answer.clone()),
            json!({
                "id": id,
                "title": "Tanévnyitó ünnepség",
                "description": "A tornateremben.\nUtána osztályfőnöki óra.",
                "color": "#1e88E5",
                "starts_at": "2026-09-01 08:00:00",
                "ends_at": "2026-09-01 09:30:00",
            })
        );
        // The record route reads the same event.
        let read = get(&server, &ctx, &user, &format!("{LIST}/{id}")).await;
        assert_eq!(read.json::<Value>(), answer);
        // ADR 0010: summer time, so 08:00 in Budapest is 06:00 UTC.
        assert_eq!(
            stored_instants(&ctx, id).await,
            (
                "2026-09-01T06:00:00Z".to_owned(),
                "2026-09-01T07:30:00Z".to_owned()
            )
        );

        // ADR 0011 §2: the actor in both audit columns, one instant.
        let event = stored(&ctx, id).await;
        assert_eq!(
            (event.created_by, event.updated_by),
            (Some(user.id), Some(user.id))
        );
        assert_eq!(event.created_at, event.updated_at);
        assert_eq!((event.deleted_at, event.deleted_by), (None, None));

        // ADR 0011 §4, §5: revision 1 and one `create` entry, in the same
        // transaction and the same request.
        let revisions = revisions::Model::for_record(&ctx.db, "events", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1);
        let revision = &revisions[0];
        assert_eq!(
            (
                revision.revision_no,
                revision.reason(),
                revision.schema_version
            ),
            (1, Ok(Reason::Create), 1)
        );
        assert_eq!(revision.created_by, Some(user.id));
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Tanévnyitó ünnepség",
                "description": "A tornateremben.\nUtána osztályfőnöki óra.",
                "color": "#1e88E5",
                "starts_at": "2026-09-01T06:00:00Z",
                "ends_at": "2026-09-01T07:30:00Z",
            })
        );
        assert_eq!(revision.created_at, event.created_at);
        let entries = entries(&ctx, id).await;
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(user.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.label.as_deref(), Some("Tanévnyitó ünnepség"));
        let request_id = request_id(&response);
        assert_eq!(entry.request_id.as_deref(), Some(request_id.as_str()));
        assert_eq!(revision.request_id.as_deref(), Some(request_id.as_str()));
        // A content entry never holds the client's address (ADR 0011 §5).
        assert_eq!(entry.client_address(), None);
    })
    .await;
}

#[tokio::test]
async fn each_wall_time_is_stored_as_its_budapest_instant_and_sent_back_as_typed() {
    // ADR 0010 points 1 and 6, EVT-03: summer time, winter time, a span
    // across the autumn change, the first instant of the repeated hour, the
    // seconds around the spring change, a whole-day event, an event that
    // ends when it starts, and a legacy picker second.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        for (starts_at, ends_at, start, end) in [
            (
                "2026-07-01 00:00:00",
                "2026-07-01 23:59:00",
                "2026-06-30T22:00:00Z",
                "2026-07-01T21:59:00Z",
            ),
            (
                "2026-12-01 08:00:00",
                "2026-12-01 10:00:00",
                "2026-12-01T07:00:00Z",
                "2026-12-01T09:00:00Z",
            ),
            (
                "2026-10-24 00:00:00",
                "2026-11-01 23:59:00",
                "2026-10-23T22:00:00Z",
                "2026-11-01T22:59:00Z",
            ),
            (
                "2026-10-25 02:30:00",
                "2026-10-25 02:45:00",
                "2026-10-25T00:30:00Z",
                "2026-10-25T00:45:00Z",
            ),
            (
                "2026-03-29 01:59:59",
                "2026-03-29 03:00:00",
                "2026-03-29T00:59:59Z",
                "2026-03-29T01:00:00Z",
            ),
            (
                "2026-09-01 08:00:00",
                "2026-09-01 08:00:00",
                "2026-09-01T06:00:00Z",
                "2026-09-01T06:00:00Z",
            ),
            (
                "2026-09-01 00:00:52",
                "2026-09-01 23:59:52",
                "2026-08-31T22:00:52Z",
                "2026-09-01T21:59:52Z",
            ),
        ] {
            let response = send(
                &server,
                &ctx,
                &Method::POST,
                LIST,
                &user,
                &body("Időpont", starts_at, ends_at),
            )
            .await;
            assert_eq!(response.status_code(), StatusCode::CREATED, "{starts_at}");
            let answer = response.json::<Value>();
            assert_eq!(
                (&answer["starts_at"], &answer["ends_at"]),
                (&json!(starts_at), &json!(ends_at)),
                "{starts_at}"
            );
            let id = answer["id"].as_i64().expect("an id");
            assert_eq!(
                stored_instants(&ctx, id).await,
                (start.to_owned(), end.to_owned()),
                "{starts_at}"
            );
            // An edit to the same times keeps the same instants.
            let edited = send(
                &server,
                &ctx,
                &Method::PUT,
                &format!("{LIST}/{id}"),
                &user,
                &body("Időpont", starts_at, ends_at),
            )
            .await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{starts_at}");
            assert_eq!(
                stored_instants(&ctx, id).await,
                (start.to_owned(), end.to_owned()),
                "{starts_at} edited"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_and_writes_the_next_revision_with_the_changed_fields() {
    with_server(|server, ctx| async move {
        let creator = secretary(&ctx).await;
        let editor = granted(&ctx, "esemenyek@example.test", &[Permission::EditEvents]).await;
        let id = create(
            &server,
            &ctx,
            &creator,
            &body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        let created = stored(&ctx, id).await;
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &format!("{LIST}/{id}"),
            &editor,
            &body(" Évnyitó ", "2026-09-01 07:45:00", "2026-09-01 09:00:00"),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": id,
                "title": "Évnyitó",
                "description": null,
                "color": "#1E88E5",
                "starts_at": "2026-09-01 07:45:00",
                "ends_at": "2026-09-01 09:00:00",
            })
        );

        // ADR 0011 §2: the editor in `updated_by`; the creation untouched.
        let event = stored(&ctx, id).await;
        assert_eq!(
            (event.created_by, event.created_at),
            (Some(creator.id), created.created_at)
        );
        assert_eq!(event.updated_by, Some(editor.id));

        let revisions = revisions::Model::for_record(&ctx.db, "events", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 2);
        let revision = &revisions[1];
        assert_eq!(
            (revision.revision_no, revision.reason()),
            (2, Ok(Reason::Update))
        );
        assert_eq!(
            revision.snapshot["starts_at"],
            json!("2026-09-01T05:45:00Z")
        );
        // PostgreSQL's clock, the start of the edit's transaction (D90).
        assert_eq!(event.updated_at, revision.created_at);

        let entry = entries(&ctx, id).await.pop().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.label.as_deref(), Some("Évnyitó"));
        // The names of the changed fields, never their values: the trimmed
        // title is the same.
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["starts_at"] }))
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_writes_a_revert_and_an_unknown_revision_is_422() {
    // ADR 0011 §4, "Revert": the same save, with another reason.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let id = create(
            &server,
            &ctx,
            &user,
            &body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        let record = format!("{LIST}/{id}");
        let changed = body("Tanévnyitó", "2026-09-01 10:00:00", "2026-09-01 11:00:00");
        let response = send(&server, &ctx, &Method::PUT, &record, &user, &changed).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // What the history's revision 1 holds, loaded and saved.
        let loaded = get(&server, &ctx, &user, &format!("{record}/revisions/1")).await;
        let mut revert = json!({"revert_of": 1});
        for field in loaded.json::<Value>()["fields"]
            .as_array()
            .expect("the fields")
        {
            revert[field["name"].as_str().expect("a name")] = field["value"].clone();
        }
        let response = send(&server, &ctx, &Method::PUT, &record, &user, &revert).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{revert}");
        assert_eq!(
            stored_instants(&ctx, id).await,
            (
                "2026-09-01T06:00:00Z".to_owned(),
                "2026-09-01T07:00:00Z".to_owned()
            )
        );
        let entry = entries(&ctx, id).await.pop().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Revert));
        assert_eq!(
            entry.details,
            Some(
                json!({ CHANGED_FIELDS_KEY: ["ends_at", "starts_at", "title"], REVERT_OF_KEY: 1 })
            )
        );

        let before = totals(&ctx).await;
        for revert_of in [4, 0, -1, i32::MAX] {
            let mut sent = changed.clone();
            sent["revert_of"] = json!(revert_of);
            assert_envelope(
                &send(&server, &ctx, &Method::PUT, &record, &user, &sent).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_revert_of",
                &json!("revert_of"),
                &json!({}),
                &format!("revision {revert_of}"),
            );
        }
        // A new event has nothing to go back to.
        let mut sent = changed.clone();
        sent["revert_of"] = json!(1);
        assert_envelope(
            &send(&server, &ctx, &Method::POST, LIST, &user, &sent).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            &Value::Null,
            &json!({}),
            "a create with revert_of",
        );
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused revert writes nothing"
        );
    })
    .await;
}

/// A valid event body with some members replaced.
///
/// - `changes`: each member's name and its new value.
fn valid_with(changes: &[(&str, Value)]) -> Value {
    let mut sent = body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00");
    for (member, value) in changes {
        sent[*member] = value.clone();
    }
    sent
}

/// Each refused field of an event save: the body, the error code, the field
/// and the params of the envelope, in the form's order: the text fields of
/// [`text_rule_cases`], then the times of [`time_rule_cases`].
fn field_rule_cases() -> Vec<(Value, &'static str, &'static str, Value)> {
    text_rule_cases()
        .into_iter()
        .chain(time_rule_cases())
        .collect()
}

/// The refused title, description and colour of an event save, as
/// [`field_rule_cases`] gives them.
fn text_rule_cases() -> [(Value, &'static str, &'static str, Value); 8] {
    let with = valid_with;
    [
        (
            with(&[("title", json!(""))]),
            "field_required",
            "title",
            json!({}),
        ),
        (
            with(&[("title", json!(" \t\n"))]),
            "field_required",
            "title",
            json!({}),
        ),
        (
            with(&[("title", json!("é".repeat(256)))]),
            "field_too_long",
            "title",
            json!({"max": 255}),
        ),
        (
            with(&[("title", json!("Év\u{0}nyitó"))]),
            "field_invalid_character",
            "title",
            json!({}),
        ),
        (
            with(&[("description", json!("ő".repeat(1025)))]),
            "field_too_long",
            "description",
            json!({"max": 1024}),
        ),
        (
            with(&[("description", json!("a\u{0}b"))]),
            "field_invalid_character",
            "description",
            json!({}),
        ),
        (
            with(&[("color", json!(""))]),
            "field_required",
            "color",
            json!({}),
        ),
        (
            with(&[("color", json!("kék"))]),
            "field_invalid_color",
            "color",
            json!({}),
        ),
    ]
}

/// The refused start and end of an event save (EVT-02, EVT-03), as
/// [`field_rule_cases`] gives them.
fn time_rule_cases() -> [(Value, &'static str, &'static str, Value); 6] {
    let with = valid_with;
    [
        // The spring change: 02:00 to 02:59:59 on 29 March 2026 never
        // happened in Budapest.
        (
            with(&[
                ("starts_at", json!("2026-03-29 02:30:00")),
                ("ends_at", json!("2026-03-29 04:00:00")),
            ]),
            "field_invalid_time",
            "starts_at",
            json!({}),
        ),
        (
            with(&[
                ("starts_at", json!("2026-03-29 01:00:00")),
                ("ends_at", json!("2026-03-29 02:00:00")),
            ]),
            "field_invalid_time",
            "ends_at",
            json!({}),
        ),
        (
            with(&[("ends_at", json!("2026-09-01 07:59:59"))]),
            "event.ends_before_start",
            "ends_at",
            json!({}),
        ),
        // In the repeated autumn hour both are summer time, so an end
        // that reads earlier is earlier.
        (
            with(&[
                ("starts_at", json!("2026-10-25 02:45:00")),
                ("ends_at", json!("2026-10-25 02:15:00")),
            ]),
            "event.ends_before_start",
            "ends_at",
            json!({}),
        ),
        // The first refused field in the form's order.
        (
            with(&[
                ("title", json!("")),
                ("starts_at", json!("2026-03-29 02:30:00")),
            ]),
            "field_required",
            "title",
            json!({}),
        ),
        (
            with(&[
                ("starts_at", json!("2026-03-29 02:30:00")),
                ("ends_at", json!("2026-03-29 01:00:00")),
            ]),
            "field_invalid_time",
            "starts_at",
            json!({}),
        ),
    ]
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    // SHR-13, EVT-02, EVT-03: every limit of the table is a field error,
    // never a 500, in the form's order.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let id = create(
            &server,
            &ctx,
            &user,
            &body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        let cases = field_rule_cases();
        let before = totals(&ctx).await;
        let record = format!("{LIST}/{id}");
        for (sent, code, field, params) in &cases {
            for (method, path) in [(Method::POST, LIST), (Method::PUT, record.as_str())] {
                assert_envelope(
                    &send(&server, &ctx, &method, path, &user, sent).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    params,
                    &format!("{method} {sent}"),
                );
            }
        }
        // The fields are checked before the event is looked up: a missing
        // event with a refused field is the field's 422.
        assert_envelope(
            &send(
                &server,
                &ctx,
                &Method::PUT,
                &format!("{LIST}/999999"),
                &user,
                &valid_with(&[("ends_at", json!("2026-09-01 07:00:00"))]),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "event.ends_before_start",
            &json!("ends_at"),
            &json!({}),
            "a missing event",
        );
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(
            stored_instants(&ctx, id).await,
            (
                "2026-09-01T06:00:00Z".to_owned(),
                "2026-09-01T07:00:00Z".to_owned()
            )
        );
        // The longest title and description fit, counted in characters.
        let longest = valid_with(&[
            ("title", json!("é".repeat(255))),
            ("description", json!("ő".repeat(1024))),
        ]);
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &longest).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
    })
    .await;
}

/// Whether the description column of event `id` is NULL, asked in SQL, so
/// that an empty text cannot pass for none.
async fn description_is_null(ctx: &AppContext, id: i64) -> bool {
    let matching = events::Entity::find_by_id(id)
        .filter(events::Column::Description.is_null())
        .count(&ctx.db)
        .await
        .expect("count the event");
    matching == 1
}

#[tokio::test]
async fn an_empty_description_is_stored_as_null_by_both_writes() {
    // SHR-09, end to end: a description left out, `null`, empty or only
    // white space is no description, in the column, in the answer and in
    // the revision, and an edit clears one that the event had.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let mut left_out = valid_with(&[]);
        left_out
            .as_object_mut()
            .expect("an object")
            .remove("description");
        for sent in [
            left_out,
            valid_with(&[("description", Value::Null)]),
            valid_with(&[("description", json!(""))]),
            valid_with(&[("description", json!(" \t\r\n"))]),
            valid_with(&[("description", json!("\u{a0}\u{feff}"))]),
        ] {
            let edited = create(
                &server,
                &ctx,
                &user,
                &valid_with(&[("description", json!("A tornateremben."))]),
            )
            .await;
            assert!(!description_is_null(&ctx, edited).await, "{sent}");
            for (method, path, status) in [
                (Method::POST, LIST.to_owned(), StatusCode::CREATED),
                (Method::PUT, format!("{LIST}/{edited}"), StatusCode::OK),
            ] {
                let response = send(&server, &ctx, &method, &path, &user, &sent).await;
                assert_eq!(response.status_code(), status, "{method} {sent}");
                let saved = response.json::<Value>();
                assert_eq!(saved["description"], Value::Null, "{method} {sent}");
                let id = saved["id"].as_i64().expect("an id");
                assert!(description_is_null(&ctx, id).await, "{method} {sent}");
                let revisions = revisions::Model::for_record(&ctx.db, "events", id)
                    .await
                    .expect("revisions");
                let snapshot = &revisions.last().expect("a revision").snapshot;
                assert_eq!(
                    snapshot.get("description"),
                    Some(&Value::Null),
                    "{method} {sent}"
                );
            }
        }
    })
    .await;
}

/// The text `sent` as an update sends it, with `version` as the first member
/// of an object, as the form states it, so that only the fields are refused;
/// any other text as it is.
///
/// - `sent`: the body's text, as the test wrote it.
/// - `version`: the stored version of the edited event.
///
/// The member is spliced into the text, never added through a `Value`: a
/// `Value` keeps only the last of two members with the same name, so a body
/// with a repeated member would reach the server as a valid one.
fn with_version(sent: &str, version: &Value) -> String {
    match sent.strip_prefix('{') {
        Some(rest) if rest.trim_start().starts_with('}') => format!("{{\"version\":{version}}}"),
        Some(rest) => format!("{{\"version\":{version},{rest}"),
        None => sent.to_owned(),
    }
}

#[test]
fn the_version_is_spliced_into_the_text_and_keeps_a_repeated_member() {
    let version = json!("2026-12-09T08:00:00.000001Z");
    assert_eq!(
        with_version(r#"{"title":"A","title":"B"}"#, &version),
        r#"{"version":"2026-12-09T08:00:00.000001Z","title":"A","title":"B"}"#
    );
    assert_eq!(
        with_version("{}", &version),
        r#"{"version":"2026-12-09T08:00:00.000001Z"}"#
    );
    for other in [r#"["Évnyitó"]"#, "Évnyitó", ""] {
        assert_eq!(with_version(other, &version), other);
    }
}

#[tokio::test]
async fn a_body_that_is_not_exactly_the_event_request_is_invalid_body() {
    // SHR-10: only the declared, writable fields are read, and a wall time
    // only in the wire's one form (ADR 0010); anything else is refused whole,
    // before anything is checked or written.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let valid = body("Évnyitó", "2026-09-01 08:00:00", "2026-09-01 09:00:00");
        let id = create(&server, &ctx, &user, &valid).await;
        let record = format!("{LIST}/{id}");
        let mut bodies = Vec::new();
        for (member, value) in [
            ("id", json!(id)),
            ("created_by", json!(1)),
            ("deleted_at", json!(null)),
            ("colour", json!("#123456")),
            ("all_day", json!(true)),
            ("title", json!(null)),
            ("title", json!(5)),
            ("starts_at", json!(null)),
            ("starts_at", json!("2026-09-01T06:00:00Z")),
            ("starts_at", json!("2026-09-01T08:00:00")),
            ("starts_at", json!("2026-09-01 08:00")),
            ("starts_at", json!("2026-09-01 08:00:00+02:00")),
            ("ends_at", json!("2026-09-01 09:00:00.000")),
            ("ends_at", json!("2026. 09. 01. 09:00")),
            ("ends_at", json!("2026-02-30 09:00:00")),
            ("ends_at", json!("2026-09-01 24:00:00")),
            ("ends_at", json!(1_788_253_200)),
        ] {
            let mut body = valid.clone();
            body[member] = value;
            bodies.push(body.to_string());
        }
        for member in ["title", "color", "starts_at", "ends_at"] {
            let mut body = valid.clone();
            body.as_object_mut().expect("an object").remove(member);
            bodies.push(body.to_string());
        }
        bodies.extend(
            [
                r##"{"title":"A","title":"B","color":"#123456","starts_at":"2026-09-01 08:00:00","ends_at":"2026-09-01 09:00:00"}"##,
                r#"["Évnyitó"]"#,
                "{}",
                "Évnyitó",
                "",
            ]
            .map(str::to_owned),
        );
        let before = totals(&ctx).await;
        // A refused body writes nothing, so the stored version holds for
        // every case below.
        let version = version_of(&ctx.db, "events", id)
            .await
            .expect("the event's version");
        for sent in &bodies {
            for (method, path) in [(Method::POST, LIST), (Method::PUT, record.as_str())] {
                let sent = if method == Method::PUT {
                    with_version(sent, &version)
                } else {
                    sent.clone()
                };
                assert_envelope(
                    &send_raw(&server, &ctx, &method, path, Some(&user), sent.clone()).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_body",
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {sent}"),
                );
            }
        }
        // Above the admin API's 4 MiB JSON limit (ADR 0023 §5).
        let head = r##"{"title":"Évnyitó","color":"#123456""##;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        for (method, path) in [(Method::POST, LIST), (Method::PUT, record.as_str())] {
            assert_envelope(
                &send_raw(&server, &ctx, &method, path, Some(&user), oversized.clone()).await,
                StatusCode::PAYLOAD_TOO_LARGE,
                "body_too_large",
                &Value::Null,
                &json!({}),
                &format!("{method} oversized"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused body writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_an_event_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let trashed = create(
            &server,
            &ctx,
            &user,
            &body("Lomtár", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        write(
            &ctx,
            &format!("UPDATE events SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let before = totals(&ctx).await;
        let valid = body("Új cím", "2026-09-02 08:00:00", "2026-09-02 09:00:00");
        for id in [
            trashed.to_string(),
            "999999".to_owned(),
            "0".to_owned(),
            "-1".to_owned(),
            "abc".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &format!("{LIST}/{id}"),
                    &user,
                    &valid,
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        // An id that cannot name an event is read before the body.
        assert_envelope(
            &send_raw(
                &server,
                &ctx,
                &Method::PUT,
                &format!("{LIST}/abc"),
                Some(&user),
                "not JSON".to_owned(),
            )
            .await,
            StatusCode::NOT_FOUND,
            "not_found",
            &Value::Null,
            &json!({}),
            "abc with a bad body",
        );
        assert_eq!(totals(&ctx).await, before, "a refused edit writes nothing");
        assert_eq!(stored(&ctx, trashed).await.title, "Lomtár");
    })
    .await;
}

#[tokio::test]
async fn an_events_history_is_read_with_edit_events_only_and_holds_wall_times() {
    // ADR 0007 §4, ADR 0011 §8: neither another resource's permission nor
    // the global log's `view logs`.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let live = create(
            &server,
            &ctx,
            &user,
            &body("Őszi szünet", "2026-10-24 00:00:00", "2026-11-01 23:59:00"),
        )
        .await;
        let trashed = create(
            &server,
            &ctx,
            &user,
            &body("Lomtár", "2026-09-01 08:00:00", "2026-09-01 09:00:00"),
        )
        .await;
        write(
            &ctx,
            &format!("UPDATE events SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let colleagues = granted(
            &ctx,
            "munkatarsak@example.test",
            &[Permission::EditColleagues],
        )
        .await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(
            &server,
            &ctx,
            LIST,
            &user,
            &[&colleagues, &logs],
            live,
            trashed,
        )
        .await;

        // What a revert loads into the form (recipe 14 step 4): the wall
        // times that the record route sends, never the stored instants.
        let revision = get(&server, &ctx, &user, &format!("{LIST}/{live}/revisions/1")).await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "title", "value": "Őszi szünet", "purged_ids": []},
                {"name": "description", "value": null, "purged_ids": []},
                {"name": "color", "value": "#1E88E5", "purged_ids": []},
                {"name": "starts_at", "value": "2026-10-24 00:00:00", "purged_ids": []},
                {"name": "ends_at", "value": "2026-11-01 23:59:00", "purged_ids": []},
            ])
        );
        let activity = get(&server, &ctx, &user, &format!("{LIST}/{live}/activity")).await;
        assert_eq!(activity.json::<Value>()["total"], json!(1));
    })
    .await;
}
