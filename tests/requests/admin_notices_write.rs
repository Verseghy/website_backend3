//! `POST /api/admin/notices` and `PUT /api/admin/notices/{id}`: the notice
//! writes through the shared write contract (parity NEW-01, SHR-09, SHR-10,
//! SHR-13; ADR 0005, ADR 0007 §4, ADR 0009, ADR 0010, ADR 0011 §2-§8, ADR
//! 0019 §5, ADR 0021 §4, ADR 0064), and a notice's history.
//!
//! Who may write: `edit notices` only, which in release 1 the `admin` role
//! holds and an extra grant gives; every other account gets `403`, and
//! nobody without a session gets past `401`, before the body is read. What
//! a write answers: the saved notice (`201` for a create, `200` for an
//! edit), with the end of the visibility as the Europe/Budapest wall time
//! `YYYY-MM-DD HH:MM:SS` that was sent, which the server stores as its
//! instant by ADR 0010 point 6, as an event's start and end (ADR 0097 §3,
//! which amends ADR 0010's "Wire formats" for it; research: DECISIONS R62
//! (D279)): the first one in the repeated autumn hour; a link left out,
//! `null`, empty or only white space stored as NULL; its audit columns, its
//! revision and its one activity entry written in one transaction;
//! `422 invalid_body` for a body that is not exactly the notice request, an
//! end of the visibility in another form than the wall time (an RFC 3339
//! instant among them) or a priority outside the three included; a `422` on
//! the first field that cannot be stored, with its `params`, among them a
//! link that is neither a path of the site nor an `http` or `https` address
//! (`field_invalid_link`), a `null` priority (`field_required`) and an end
//! that the spring change skips (`field_invalid_time`, an event's code);
//! `404` for an edit of a notice that is missing or in the trash; and
//! `422 invalid_revert_of` for a revert to a revision that the notice does
//! not have. A refused write writes nothing. The history is `edit notices`'s
//! only, and its revision route sends the wall time that the record route
//! sends, so a revert could load every field (ADR 0073 §2); the admin's form
//! keeps the current end instead (ADR 0097, research: DECISIONS R62 (D280)).
//! Every answer is `no-store`. The stale-save guard is
//! `admin_stale_save.rs`'s. Every account and notice is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::{REVERT_OF_KEY, Reason},
    },
    models::{activity_log, notices, revisions, users::Model as User},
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
const LIST: &str = "/api/admin/notices";

/// An admin, who holds `edit notices` through the role (ADR 0007 §2).
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// The body of a save with `message`, no link, the `low` priority and no
/// end of the visibility.
fn body(message: &str) -> Value {
    json!({
        "message": message,
        "link": null,
        "priority": "low",
        "visible_until": null,
    })
}

/// A valid notice body with some members replaced.
///
/// - `changes`: each member's name and its new value.
fn valid_with(changes: &[(&str, Value)]) -> Value {
    let mut sent = body("Holnap zárva");
    for (member, value) in changes {
        sent[*member] = value.clone();
    }
    sent
}

/// Creates a notice through the API as `user` and returns its id.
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

/// The number of notices, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [u64; 3] {
    [
        notices::Entity::find()
            .count(&ctx.db)
            .await
            .expect("notices"),
        revisions::Entity::find()
            .count(&ctx.db)
            .await
            .expect("revisions"),
        activity_log::Entity::find()
            .count(&ctx.db)
            .await
            .expect("entries"),
    ]
}

/// The stored notice `id`.
async fn stored(ctx: &AppContext, id: i64) -> notices::Model {
    notices::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the notice")
        .expect("the notice exists")
}

/// The stored end of the visibility of notice `id`, as an RFC 3339 instant
/// in UTC, or `None` for never.
async fn stored_end(ctx: &AppContext, id: i64) -> Option<String> {
    stored(ctx, id).await.visible_until.map(|instant| {
        instant
            .to_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
    })
}

/// The activity entries about notice `id`, oldest first.
async fn entries(ctx: &AppContext, id: i64) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("notices"))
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
async fn every_account_with_edit_notices_may_create_and_edit_notices() {
    // ADR 0007 §2, §4: create and update need `edit notices`, which the
    // admin role holds, and an extra grant gives.
    with_server(|server, ctx| async move {
        let first = admin(&ctx).await;
        let id = create(&server, &ctx, &first, &body("Zárva")).await;
        let allowed = [
            first,
            granted(&ctx, "ertesitesek@example.test", &[Permission::EditNotices]).await,
        ];
        for (index, user) in allowed.iter().enumerate() {
            let case = user.email.clone().unwrap_or_default();
            let message = format!("Értesítés {index}");
            let created = send(&server, &ctx, &Method::POST, LIST, user, &body(&message)).await;
            assert_eq!(created.status_code(), StatusCode::CREATED, "{case}");
            let edited = send(
                &server,
                &ctx,
                &Method::PUT,
                &format!("{LIST}/{id}"),
                user,
                &body(&message),
            )
            .await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{case}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_notices_is_refused_before_the_body_is_read() {
    // ADR 0007 §4, §5: the guard answers `403`, or `401` without a session,
    // and the handler never runs.
    with_server(|server, ctx| async move {
        let id = create(&server, &ctx, &admin(&ctx).await, &body("Zárva")).await;
        let before = totals(&ctx).await;
        let refused = [
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
            account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            granted(
                &ctx,
                "beallitasok@example.test",
                &[Permission::EditSiteSettings, Permission::EditEvents],
            )
            .await,
            granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let id_path = format!("{LIST}/{id}");
        let valid = body("Tilos").to_string();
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
        // No session: 401, also for an id that cannot name a notice.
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
async fn a_create_answers_201_with_the_wall_time_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &json!({
                "message": "  Holnap tanítás nélküli munkanap.\nA kollégium nyitva. \n",
                "link": " /pages/munkanap\t",
                "priority": "high",
                // 12:00 on Christmas Eve in Budapest, winter time.
                "visible_until": "2026-12-24 12:00:00",
            }),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(response.header("content-type"), "application/json");
        let answer = response.json::<Value>();
        let id = answer["id"].as_i64().expect("an id");
        // SHR-09: stored trimmed, otherwise as written; the end as the wall
        // time that was sent, stored as its instant, 11:00 in UTC.
        assert_eq!(
            unversioned(answer.clone()),
            json!({
                "id": id,
                "message": "Holnap tanítás nélküli munkanap.\nA kollégium nyitva.",
                "link": "/pages/munkanap",
                "priority": "high",
                "visible_until": "2026-12-24 12:00:00",
            })
        );
        // The record route reads the same notice.
        let read = get(&server, &ctx, &user, &format!("{LIST}/{id}")).await;
        assert_eq!(read.json::<Value>(), answer);
        assert_eq!(
            stored_end(&ctx, id).await.as_deref(),
            Some("2026-12-24T11:00:00Z")
        );

        // ADR 0011 §2: the actor in both audit columns, one instant.
        let notice = stored(&ctx, id).await;
        assert_eq!(
            (notice.created_by, notice.updated_by),
            (Some(user.id), Some(user.id))
        );
        assert_eq!(notice.created_at, notice.updated_at);
        assert_eq!((notice.deleted_at, notice.deleted_by), (None, None));

        // ADR 0011 §4, §5: revision 1 and one `create` entry, in the same
        // transaction and the same request.
        let revisions = revisions::Model::for_record(&ctx.db, "notices", id)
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
                "message": "Holnap tanítás nélküli munkanap.\nA kollégium nyitva.",
                "link": "/pages/munkanap",
                "priority": "high",
                "visible_until": "2026-12-24T11:00:00Z",
            })
        );
        assert_eq!(revision.created_at, notice.created_at);
        let entries = entries(&ctx, id).await;
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(user.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(
            entry.label.as_deref(),
            Some("Holnap tanítás nélküli munkanap.\nA kollégium nyitva.")
        );
        let request_id = request_id(&response);
        assert_eq!(entry.request_id.as_deref(), Some(request_id.as_str()));
        assert_eq!(revision.request_id.as_deref(), Some(request_id.as_str()));
        // A content entry never holds the client's address (ADR 0011 §5).
        assert_eq!(entry.client_address(), None);
    })
    .await;
}

#[tokio::test]
async fn each_link_shape_each_priority_and_each_end_are_stored_as_sent() {
    // ADR 0019 §5: a path of the site or an absolute address; the three
    // priorities of the Angular enum; and ends around the changes of the
    // clocks and at the bounds of the wire's four-digit years.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        for (link, priority) in [
            ("/", "low"),
            ("/information/felveteli?ev=2027#hatarido", "medium"),
            ("https://example.org/ürlap?a=1&b=2", "high"),
            ("http://example.org", "low"),
        ] {
            let id = create(
                &server,
                &ctx,
                &user,
                &valid_with(&[("link", json!(link)), ("priority", json!(priority))]),
            )
            .await;
            let notice = stored(&ctx, id).await;
            assert_eq!(
                (notice.link.as_deref(), notice.priority.as_str()),
                (Some(link), priority)
            );
        }
        // ADR 0010 point 6, as an event's times: each wall time is stored
        // as its instant, and the record route sends it back as it was
        // sent.
        for (sent, instant) in [
            // Summer time, +02:00, and winter time, +01:00.
            ("2026-07-01 08:00:00", "2026-07-01T06:00:00Z"),
            ("2026-12-24 12:00:00", "2026-12-24T11:00:00Z"),
            // Either side of the spring change.
            ("2026-03-29 01:59:59", "2026-03-29T00:59:59Z"),
            ("2026-03-29 03:00:00", "2026-03-29T01:00:00Z"),
            // The repeated autumn hour: its first occurrence, summer time.
            ("2026-10-25 02:30:00", "2026-10-25T00:30:00Z"),
            ("2026-10-25 03:00:00", "2026-10-25T02:00:00Z"),
            // The bounds of the wire's form: the local mean time that
            // Budapest kept before 1890, and winter time at the end of 9999.
            ("0001-01-01 00:00:00", "0000-12-31T22:43:40Z"),
            ("9999-12-31 23:59:59", "9999-12-31T22:59:59Z"),
        ] {
            let id = create(
                &server,
                &ctx,
                &user,
                &valid_with(&[("visible_until", json!(sent))]),
            )
            .await;
            assert_eq!(
                stored_end(&ctx, id).await.as_deref(),
                Some(instant),
                "{sent}"
            );
            let read = get(&server, &ctx, &user, &format!("{LIST}/{id}")).await;
            assert_eq!(read.json::<Value>()["visible_until"], json!(sent), "{sent}");
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_and_writes_the_next_revision_with_the_changed_fields() {
    with_server(|server, ctx| async move {
        let creator = admin(&ctx).await;
        let editor = granted(&ctx, "ertesitesek@example.test", &[Permission::EditNotices]).await;
        let id = create(&server, &ctx, &creator, &body("Zárva")).await;
        let created = stored(&ctx, id).await;
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &format!("{LIST}/{id}"),
            &editor,
            &valid_with(&[
                ("message", json!(" Zárva ")),
                ("visible_until", json!("2026-12-31 23:59:00")),
            ]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": id,
                "message": "Zárva",
                "link": null,
                "priority": "low",
                "visible_until": "2026-12-31 23:59:00",
            })
        );

        // ADR 0011 §2: the editor in `updated_by`; the creation untouched.
        let notice = stored(&ctx, id).await;
        assert_eq!(
            (notice.created_by, notice.created_at),
            (Some(creator.id), created.created_at)
        );
        assert_eq!(notice.updated_by, Some(editor.id));

        let revisions = revisions::Model::for_record(&ctx.db, "notices", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 2);
        let revision = &revisions[1];
        assert_eq!(
            (revision.revision_no, revision.reason()),
            (2, Ok(Reason::Update))
        );
        // PostgreSQL's clock, the start of the edit's transaction (D90).
        assert_eq!(notice.updated_at, revision.created_at);

        let entry = entries(&ctx, id).await.pop().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.label.as_deref(), Some("Zárva"));
        // The names of the changed fields, never their values: the trimmed
        // message is the same.
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["visible_until"] }))
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_writes_a_revert_and_an_unknown_revision_is_422() {
    // ADR 0011 §4, "Revert": the same save, with another reason. The
    // revision route sends every field as the record route does, so each
    // one can be saved back as it is (ADR 0073 §2); that the admin's form
    // keeps the current end instead of the revision's (ADR 0097; research:
    // DECISIONS R62 (D280)) is the form's, and its tests show it.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let id = create(
            &server,
            &ctx,
            &user,
            &valid_with(&[("visible_until", json!("2026-12-24 12:00:00"))]),
        )
        .await;
        let record = format!("{LIST}/{id}");
        // Every field changed, the end of the visibility cleared.
        let changed = valid_with(&[
            ("message", json!("Mégis nyitva")),
            ("link", json!("/pages/nyitva")),
            ("priority", json!("high")),
        ]);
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
            unversioned(response.json::<Value>()),
            json!({
                "id": id,
                "message": "Holnap zárva",
                "link": null,
                "priority": "low",
                "visible_until": "2026-12-24 12:00:00",
            })
        );
        let entry = entries(&ctx, id).await.pop().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Revert));
        assert_eq!(
            entry.details,
            Some(json!({
                CHANGED_FIELDS_KEY: ["link", "message", "priority", "visible_until"],
                REVERT_OF_KEY: 1,
            }))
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
        // A new notice has nothing to go back to.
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

/// Each refused field of a notice save: the body, the error code, the
/// field and the params of the envelope, in the form's order.
fn field_rule_cases() -> Vec<(Value, &'static str, &'static str, Value)> {
    let with = valid_with;
    let mut cases = vec![
        (
            with(&[("message", json!(""))]),
            "field_required",
            "message",
            json!({}),
        ),
        (
            with(&[("message", json!(" \t\n"))]),
            "field_required",
            "message",
            json!({}),
        ),
        (
            with(&[("message", json!("é".repeat(1025)))]),
            "field_too_long",
            "message",
            json!({"max": 1024}),
        ),
        (
            with(&[("message", json!("Zár\u{0}va"))]),
            "field_invalid_character",
            "message",
            json!({}),
        ),
        (
            with(&[("link", json!(format!("/{}", "ő".repeat(2048))))]),
            "field_too_long",
            "link",
            json!({"max": 2048}),
        ),
        (
            with(&[("link", json!("/a\u{0}"))]),
            "field_invalid_character",
            "link",
            json!({}),
        ),
        (
            with(&[("priority", Value::Null)]),
            "field_required",
            "priority",
            json!({}),
        ),
        // The first refused field in the form's order.
        (
            with(&[
                ("message", json!("")),
                ("link", json!("zarva")),
                ("priority", Value::Null),
            ]),
            "field_required",
            "message",
            json!({}),
        ),
        (
            with(&[
                ("link", json!("zarva")),
                ("priority", Value::Null),
                ("visible_until", json!("2026-03-29 02:30:00")),
            ]),
            "field_invalid_link",
            "link",
            json!({}),
        ),
    ];
    // ADR 0019 §5: neither a path of the site that starts with one `/` nor
    // an absolute `http` or `https` address.
    for link in [
        "pages/zarva",
        "//example.org/a",
        "www.example.org",
        "mailto:titkarsag@example.org",
        "javascript:alert(1)",
        "ftp://example.org/a",
        "https://",
        "/két szó",
    ] {
        cases.push((
            with(&[("link", json!(link))]),
            "field_invalid_link",
            "link",
            json!({}),
        ));
    }
    // ADR 0010 point 6: a time that the clocks skip when summer time starts
    // is refused on its field, with an event's code and Hungarian message.
    for end in [
        "2026-03-29 02:00:00",
        "2026-03-29 02:30:00",
        "2026-03-29 02:59:59",
        "2027-03-28 02:15:00",
    ] {
        cases.push((
            with(&[("visible_until", json!(end))]),
            "field_invalid_time",
            "visible_until",
            json!({}),
        ));
    }
    cases
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    // SHR-13: every limit of the table is a field error, never a 500, in the
    // form's order.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let id = create(
            &server,
            &ctx,
            &user,
            &valid_with(&[("link", json!("/pages/zarva"))]),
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
        // The fields are checked before the notice is looked up: a missing
        // notice with a refused field is the field's 422.
        assert_envelope(
            &send(
                &server,
                &ctx,
                &Method::PUT,
                &format!("{LIST}/999999"),
                &user,
                &valid_with(&[("link", json!("zarva"))]),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "field_invalid_link",
            &json!("link"),
            &json!({}),
            "a missing notice",
        );
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(stored(&ctx, id).await.link.as_deref(), Some("/pages/zarva"));
        // The longest message and link fit, counted in characters.
        let longest = valid_with(&[
            ("message", json!("é".repeat(1024))),
            ("link", json!(format!("/{}", "ő".repeat(2047)))),
        ]);
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &longest).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
    })
    .await;
}

/// Whether the link column of notice `id` is NULL, asked in SQL, so that an
/// empty text cannot pass for none.
async fn link_is_null(ctx: &AppContext, id: i64) -> bool {
    let matching = notices::Entity::find_by_id(id)
        .filter(notices::Column::Link.is_null())
        .count(&ctx.db)
        .await
        .expect("count the notice");
    matching == 1
}

#[tokio::test]
async fn an_empty_link_and_a_missing_end_are_stored_as_null_by_both_writes() {
    // SHR-09, end to end: a link or an end left out, `null`, or a link empty
    // or only white space, is none, in the column, in the answer and in the
    // revision, and an edit clears one that the notice had.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let mut left_out = valid_with(&[]);
        let members = left_out.as_object_mut().expect("an object");
        members.remove("link");
        members.remove("visible_until");
        for sent in [
            left_out,
            valid_with(&[("link", Value::Null)]),
            valid_with(&[("link", json!(""))]),
            valid_with(&[("link", json!(" \t\r\n"))]),
            valid_with(&[("link", json!("\u{a0}\u{feff}"))]),
        ] {
            let edited = create(
                &server,
                &ctx,
                &user,
                &valid_with(&[
                    ("link", json!("/pages/zarva")),
                    ("visible_until", json!("2026-12-24 12:00:00")),
                ]),
            )
            .await;
            assert!(!link_is_null(&ctx, edited).await, "{sent}");
            for (method, path, status) in [
                (Method::POST, LIST.to_owned(), StatusCode::CREATED),
                (Method::PUT, format!("{LIST}/{edited}"), StatusCode::OK),
            ] {
                let response = send(&server, &ctx, &method, &path, &user, &sent).await;
                assert_eq!(response.status_code(), status, "{method} {sent}");
                let saved = response.json::<Value>();
                assert_eq!(saved["link"], Value::Null, "{method} {sent}");
                assert_eq!(saved["visible_until"], Value::Null, "{method} {sent}");
                let id = saved["id"].as_i64().expect("an id");
                assert!(link_is_null(&ctx, id).await, "{method} {sent}");
                assert_eq!(stored_end(&ctx, id).await, None, "{method} {sent}");
                let revisions = revisions::Model::for_record(&ctx.db, "notices", id)
                    .await
                    .expect("revisions");
                let snapshot = &revisions.last().expect("a revision").snapshot;
                assert_eq!(snapshot.get("link"), Some(&Value::Null), "{method} {sent}");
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
/// - `version`: the stored version of the edited notice.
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
    let version = json!("2026-12-18T08:00:00.000001Z");
    assert_eq!(
        with_version(r#"{"message":"A","message":"B"}"#, &version),
        r#"{"version":"2026-12-18T08:00:00.000001Z","message":"A","message":"B"}"#
    );
    assert_eq!(
        with_version("{}", &version),
        r#"{"version":"2026-12-18T08:00:00.000001Z"}"#
    );
    for other in [r#"["Zárva"]"#, "Zárva", ""] {
        assert_eq!(with_version(other, &version), other);
    }
}

#[tokio::test]
async fn a_body_that_is_not_exactly_the_notice_request_is_invalid_body() {
    // SHR-10: only the declared, writable fields are read, the end only as
    // the Budapest wall time of an event's times (ADR 0010, "Wire formats",
    // as ADR 0097 §3 amends it; research: DECISIONS R62 (D279)) and a
    // priority only as one of the three codes; anything else is refused
    // whole, before anything is checked or written.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let valid = body("Zárva");
        let id = create(&server, &ctx, &user, &valid).await;
        let record = format!("{LIST}/{id}");
        let mut bodies = Vec::new();
        for (member, value) in [
            ("id", json!(id)),
            ("created_by", json!(1)),
            ("deleted_at", json!(null)),
            ("url", json!("/a")),
            ("visibleUntil", json!(null)),
            ("message", json!(null)),
            ("message", json!(5)),
            ("link", json!(["/a"])),
            ("priority", json!("urgent")),
            ("priority", json!("High")),
            ("priority", json!(2)),
            // The Budapest wall time of the events' form, and no other: no
            // RFC 3339 instant, no `T`, no fraction, no minutes alone.
            ("visible_until", json!("2026-12-24T11:00:00Z")),
            ("visible_until", json!("2026-12-24T12:00:00+01:00")),
            ("visible_until", json!("2026-12-24T12:00:00")),
            ("visible_until", json!("2026-12-24 12:00:00.5")),
            ("visible_until", json!("2026-12-24 12:00")),
            ("visible_until", json!("2026-12-24")),
            ("visible_until", json!("2026. 12. 24. 12:00")),
            ("visible_until", json!("2026-02-30 12:00:00")),
            ("visible_until", json!(1_798_109_200)),
        ] {
            let mut body = valid.clone();
            body[member] = value;
            bodies.push(body.to_string());
        }
        for member in ["message", "priority"] {
            let mut body = valid.clone();
            body.as_object_mut().expect("an object").remove(member);
            bodies.push(body.to_string());
        }
        bodies.extend(
            [
                r#"{"message":"A","message":"B","priority":"low"}"#,
                r#"["Zárva"]"#,
                "{}",
                "Zárva",
                "",
            ]
            .map(str::to_owned),
        );
        let before = totals(&ctx).await;
        // A refused body writes nothing, so the stored version holds for
        // every case below.
        let version = version_of(&ctx.db, "notices", id)
            .await
            .expect("the notice's version");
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
        let head = r#"{"message":"Zárva","priority":"low""#;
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
async fn an_edit_of_a_notice_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let trashed = create(&server, &ctx, &user, &body("Lomtár")).await;
        write(
            &ctx,
            &format!("UPDATE notices SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let before = totals(&ctx).await;
        let valid = body("Új szöveg");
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
        // An id that cannot name a notice is read before the body.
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
        assert_eq!(stored(&ctx, trashed).await.message, "Lomtár");
    })
    .await;
}

#[tokio::test]
async fn a_notices_history_is_read_with_edit_notices_only_and_holds_the_wall_time() {
    // ADR 0007 §4, ADR 0011 §8: neither another resource's permission nor
    // the global log's `view logs`.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let live = create(
            &server,
            &ctx,
            &user,
            &json!({
                "message": "Téli szünet",
                "link": "/pages/szunet",
                "priority": "medium",
                "visible_until": "2027-01-04 07:00:00",
            }),
        )
        .await;
        let trashed = create(&server, &ctx, &user, &body("Lomtár")).await;
        write(
            &ctx,
            &format!("UPDATE notices SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let events = granted(&ctx, "esemenyek@example.test", &[Permission::EditEvents]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&events, &logs], live, trashed).await;

        // What a revert could load into the form (recipe 14 step 4): the
        // Budapest wall time that the record route sends.
        let revision = get(&server, &ctx, &user, &format!("{LIST}/{live}/revisions/1")).await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "message", "value": "Téli szünet", "purged_ids": []},
                {"name": "link", "value": "/pages/szunet", "purged_ids": []},
                {"name": "priority", "value": "medium", "purged_ids": []},
                {"name": "visible_until", "value": "2027-01-04 07:00:00", "purged_ids": []},
            ])
        );
        let record = get(&server, &ctx, &user, &format!("{LIST}/{live}")).await;
        assert_eq!(
            record.json::<Value>()["visible_until"],
            json!("2027-01-04 07:00:00")
        );
        let activity = get(&server, &ctx, &user, &format!("{LIST}/{live}/activity")).await;
        assert_eq!(activity.json::<Value>()["total"], json!(1));
    })
    .await;
}
