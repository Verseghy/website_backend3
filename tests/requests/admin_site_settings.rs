//! `GET` and `PUT /api/admin/site-settings` and the record's history (parity
//! NEW-03, SHR-09, SHR-10, SHR-13; ADR 0007 §4, ADR 0011 §2-§8, ADR 0019 §5,
//! ADR 0021 §4, ADR 0064).
//!
//! Who may read and save: `edit site settings` only, which the admin role
//! holds; any other account gets `403`, and nobody without a session gets
//! past `401`, before the body is read. What the read answers: the empty
//! record (every text `null`, no phone, the never-saved version) until the
//! first save, then the stored record with its version. What a save answers:
//! the saved record, trimmed, `200`, with its audit columns, its revision and
//! its one activity entry, without a label, in one transaction: revision 1
//! and a `create` entry for the first save, the next revision and an `update`
//! (or `revert`) entry with the changed fields after it. Refused: a body that
//! is not the request (`422 invalid_body`), the first field that breaks a
//! rule (a `422` on that field, a phone's by its path), a save based on a
//! version that changed (`409 record_changed`, the never-saved version after
//! the first save included) unless it overwrites, and a `revert_of` that
//! names no revision (`422 invalid_revert_of`). A refused save writes
//! nothing. There is no create and no delete route. The history routes show
//! record 1 only (`assert_single_record_history_routes`), and a revision
//! holds the five fields that a revert loads into the form.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and value is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, revisions, site_settings, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send_raw};
use crate::support::{
    admin_probe::account_with, history::assert_single_record_history_routes,
    stale_save::wire_version, trash::call, with_server,
};

/// The record's route.
const PATH: &str = "/api/admin/site-settings";

/// The version of the record before its first save, as the API writes it.
const NEVER_SAVED: &str = "1970-01-01T00:00:00Z";

/// An account with `edit site settings` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(
        ctx,
        "beallitas@example.test",
        &[Permission::EditSiteSettings],
    )
    .await
}

/// An account with the admin role, which holds every permission.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// A filled save body, without a version.
fn filled() -> Value {
    json!({
        "address": " 6000 Kecskemét, Próba utca 1. ",
        "phones": [
            {"number": " 56/514-953 ", "label": " Titkárság "},
            {"number": "20/540-4896", "label": null},
        ],
        "contact_email": "iroda@example.test",
        "footer_email": " ",
        "om_identifier": "035992",
    })
}

/// The empty record's save body, without a version.
fn empty() -> Value {
    json!({
        "address": null,
        "phones": [],
        "contact_email": null,
        "footer_email": null,
        "om_identifier": null,
    })
}

/// The record's stored version as the API writes it, or the never-saved one.
async fn stored_version(ctx: &AppContext) -> Value {
    match site_settings::Model::find_record(&ctx.db)
        .await
        .expect("read the record")
    {
        Some(record) => wire_version(record.updated_at.to_utc()),
        None => json!(NEVER_SAVED),
    }
}

/// `body` with `version`, unless it has one.
fn with_version(body: &Value, version: &Value) -> Value {
    let mut body = body.clone();
    if body.get("version").is_none() {
        body["version"] = version.clone();
    }
    body
}

/// `PUT` of `body` as `user`, based on the stored version unless `body`
/// states one, as the admin's form sends it when nobody saved meanwhile.
async fn save(server: &TestServer, ctx: &AppContext, user: &User, body: &Value) -> TestResponse {
    let body = with_version(body, &stored_version(ctx).await);
    send_raw(
        server,
        ctx,
        &Method::PUT,
        PATH,
        Some(user),
        body.to_string(),
    )
    .await
}

/// `GET` of the record as `user`.
async fn read(server: &TestServer, ctx: &AppContext, user: Option<&User>) -> TestResponse {
    call(server, ctx, Method::GET, PATH, user).await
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

/// The number of settings records, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["site_settings", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The record's revisions and its activity entries, oldest first.
async fn history(ctx: &AppContext) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("site_settings"))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "site_settings", 1)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn the_empty_record_is_answered_until_the_first_save() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let response = read(&server, &ctx, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            response.json::<Value>(),
            json!({
                "id": 1,
                "address": null,
                "phones": [],
                "contact_email": null,
                "footer_email": null,
                "om_identifier": null,
                "version": NEVER_SAVED,
            })
        );
        // The read writes nothing: the table stays empty.
        assert_eq!(totals(&ctx).await[0], 0);
    })
    .await;
}

#[tokio::test]
async fn every_account_with_edit_site_settings_may_read_and_save() {
    // ADR 0007 §2, ADR 0019 §5: the admin role, or the extra grant.
    with_server(|server, ctx| async move {
        for user in [editor(&ctx).await, admin(&ctx).await] {
            let response = read(&server, &ctx, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{:?}", user.email);
            let response = save(&server, &ctx, &user, &filled()).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_site_settings_is_refused_before_the_body_is_read() {
    // ADR 0007 §5: the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let others = [
            account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await,
            granted(&ctx, "hirdetes@example.test", &[Permission::EditNotices]).await,
        ];
        for user in &others {
            let case = format!("{:?}", user.email);
            let response = read(&server, &ctx, Some(user)).await;
            assert_envelope(
                &response,
                StatusCode::FORBIDDEN,
                "forbidden",
                &Value::Null,
                &json!({}),
                &case,
            );
            // Not a body: a refused account's body is never read.
            let response = send_raw(
                &server,
                &ctx,
                &Method::PUT,
                PATH,
                Some(user),
                "x".to_owned(),
            )
            .await;
            assert_eq!(response.status_code(), StatusCode::FORBIDDEN, "{case}");
        }
        let response = read(&server, &ctx, None).await;
        assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED);
        let body = with_version(&filled(), &json!(NEVER_SAVED)).to_string();
        let response = send_raw(&server, &ctx, &Method::PUT, PATH, None, body).await;
        assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED);
        assert_eq!(totals(&ctx).await, [0, 0, 0]);
    })
    .await;
}

#[tokio::test]
async fn the_first_save_writes_record_one_with_revision_one_and_a_create_entry() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let response = save(&server, &ctx, &user, &filled()).await;
        assert_eq!(
            response.status_code(),
            StatusCode::OK,
            "{}",
            response.text()
        );
        let saved = response.json::<Value>();
        let version = stored_version(&ctx).await;
        assert_eq!(
            saved,
            json!({
                "id": 1,
                "address": "6000 Kecskemét, Próba utca 1.",
                "phones": [
                    {"number": "56/514-953", "label": "Titkárság"},
                    {"number": "20/540-4896", "label": null},
                ],
                "contact_email": "iroda@example.test",
                "footer_email": null,
                "om_identifier": "035992",
                "version": version,
            })
        );
        // The read answers the same record.
        assert_eq!(
            read(&server, &ctx, Some(&user)).await.json::<Value>(),
            saved
        );
        let stored = site_settings::Model::find_record(&ctx.db)
            .await
            .expect("read")
            .expect("record 1");
        assert_eq!(
            (stored.created_by, stored.updated_by),
            (Some(user.id), Some(user.id))
        );
        let (revisions, entries) = history(&ctx).await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        assert_eq!(revisions[0].created_by, Some(user.id));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].label, None);
        assert_eq!(entries[0].actor(), Ok(Actor::User(user.id)));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
    })
    .await;
}

#[tokio::test]
async fn a_later_save_writes_the_next_revision_and_an_update_entry_with_the_changed_fields() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let first = save(&server, &ctx, &user, &filled()).await;
        assert_eq!(first.status_code(), StatusCode::OK);
        let mut body = filled();
        body["phones"] = json!([{"number": "20/540-4896"}]);
        body["footer_email"] = json!("web@example.test");
        let second = save(&server, &ctx, &user, &body).await;
        assert_eq!(second.status_code(), StatusCode::OK, "{}", second.text());
        let second = second.json::<Value>();
        assert_eq!(
            second["phones"],
            json!([{"number": "20/540-4896", "label": null}])
        );
        assert_ne!(second["version"], first.json::<Value>()["version"]);
        // Clearing every field leaves the empty record's values.
        let cleared = save(&server, &ctx, &user, &empty()).await;
        let cleared = cleared.json::<Value>();
        assert_eq!(
            (
                &cleared["address"],
                &cleared["phones"],
                &cleared["om_identifier"]
            ),
            (&Value::Null, &json!([]), &Value::Null)
        );
        let (revisions, entries) = history(&ctx).await;
        assert_eq!(revisions.len(), 3);
        assert_eq!(revisions[1].reason(), Ok(Reason::Update));
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.details.clone())
                .collect::<Vec<_>>(),
            [
                None,
                Some(json!({ CHANGED_FIELDS_KEY: ["footer_email", "phones"] })),
                Some(json!({
                    CHANGED_FIELDS_KEY: [
                        "address",
                        "contact_email",
                        "footer_email",
                        "om_identifier",
                        "phones",
                    ]
                })),
            ]
        );
        assert_eq!(totals(&ctx).await, [1, 3, 3]);
    })
    .await;
}

#[tokio::test]
async fn each_rule_is_a_422_on_its_field_and_a_refused_save_writes_nothing() {
    // SHR-13: every limit and format of the record (ADR 0021 §4).
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let phone = |number: &str, label: Value| json!({"number": number, "label": label});
        let eleven: Vec<Value> = (0..11).map(|_| phone("1", Value::Null)).collect();
        let cases = [
            (
                "address",
                json!("a".repeat(256)),
                "field_too_long",
                json!("address"),
                json!({"max": 255}),
            ),
            (
                "address",
                json!("a\u{0}"),
                "field_invalid_character",
                json!("address"),
                json!({}),
            ),
            (
                "phones",
                json!(eleven),
                "site_settings.too_many_phones",
                json!("phones"),
                json!({"max": 10}),
            ),
            (
                "phones",
                json!([phone("1", Value::Null), phone(" ", json!("Titkárság"))]),
                "field_required",
                json!("phones.1.number"),
                json!({}),
            ),
            (
                "phones",
                json!([phone(&"1".repeat(33), Value::Null)]),
                "field_too_long",
                json!("phones.0.number"),
                json!({"max": 32}),
            ),
            (
                "phones",
                json!([phone("56.514.953", Value::Null)]),
                "site_settings.phone_invalid",
                json!("phones.0.number"),
                json!({}),
            ),
            (
                "phones",
                json!([phone("1", json!("é".repeat(65)))]),
                "field_too_long",
                json!("phones.0.label"),
                json!({"max": 64}),
            ),
            (
                "contact_email",
                json!("iroda"),
                "field_invalid_email",
                json!("contact_email"),
                json!({}),
            ),
            (
                "footer_email",
                json!(format!("{}@example.test", "a".repeat(242))),
                "field_too_long",
                json!("footer_email"),
                json!({"max": 254}),
            ),
            (
                "om_identifier",
                json!("35992"),
                "site_settings.om_identifier_invalid",
                json!("om_identifier"),
                json!({}),
            ),
            (
                "om_identifier",
                json!("0359921"),
                "field_too_long",
                json!("om_identifier"),
                json!({"max": 6}),
            ),
        ];
        for (member, value, code, field, params) in cases {
            let mut body = filled();
            body[member] = value;
            let case = format!("{member}: {code} at {field}");
            assert_envelope(
                &save(&server, &ctx, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &field,
                &params,
                &case,
            );
        }
        assert_eq!(totals(&ctx).await, [0, 0, 0]);
    })
    .await;
}

#[tokio::test]
async fn a_phone_number_without_a_digit_is_a_422_at_its_place_and_writes_nothing() {
    // Research: DECISIONS R59 (D267): the allowed punctuation and spaces
    // alone are no number. The format's one code, at the number's own path
    // (ADR 0021 §4), after a valid phone and alone.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let phone = |number: &str, label: Value| json!({"number": number, "label": label});
        for (phones, field) in [
            (
                json!([
                    phone("56/514-953", Value::Null),
                    phone(" ( ) ", json!("Porta"))
                ]),
                json!("phones.1.number"),
            ),
            (json!([phone("-", Value::Null)]), json!("phones.0.number")),
            (
                json!([phone("+ / -", Value::Null)]),
                json!("phones.0.number"),
            ),
        ] {
            let mut body = filled();
            body["phones"] = phones;
            assert_envelope(
                &save(&server, &ctx, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "site_settings.phone_invalid",
                &field,
                &json!({}),
                &format!("no digit at {field}"),
            );
        }
        assert_eq!(totals(&ctx).await, [0, 0, 0]);
        // One digit is enough.
        let mut body = filled();
        body["phones"] = json!([phone("( 9 )", Value::Null)]);
        let saved = save(&server, &ctx, &user, &body).await;
        saved.assert_status_ok();
        assert_eq!(
            saved.json::<Value>()["phones"],
            json!([{"number": "( 9 )", "label": null}])
        );
        assert_eq!(totals(&ctx).await, [1, 1, 1]);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_request_is_refused_whole() {
    // SHR-10, ADR 0064: only the declared members, the version among them.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let version = json!(NEVER_SAVED);
        let mut bodies = vec![
            filled().to_string(),
            "[]".to_owned(),
            "null".to_owned(),
            "x".to_owned(),
        ];
        for (member, value) in [
            ("id", json!(1)),
            ("created_by", json!(1)),
            ("contactEmail", json!("iroda@example.test")),
            ("phones", Value::Null),
            ("phones", json!([{"label": "Titkárság"}])),
            ("phones", json!([{"number": "1", "position": 0}])),
            ("om_identifier", json!(35992)),
            ("version", json!("tegnap")),
        ] {
            let mut body = with_version(&filled(), &version);
            body[member] = value;
            bodies.push(body.to_string());
        }
        let mut without_phones = with_version(&filled(), &version);
        without_phones
            .as_object_mut()
            .expect("an object")
            .remove("phones");
        bodies.push(without_phones.to_string());
        for body in bodies {
            let response =
                send_raw(&server, &ctx, &Method::PUT, PATH, Some(&user), body.clone()).await;
            assert_eq!(
                response.status_code(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{body}"
            );
            assert_eq!(response.json::<Value>()["error"], "invalid_body", "{body}");
        }
        assert_eq!(totals(&ctx).await, [0, 0, 0]);
    })
    .await;
}

#[tokio::test]
async fn a_save_over_a_newer_version_is_refused_and_an_overwrite_replaces_it() {
    // ADR 0064: the never-saved version is current only while the table is
    // empty.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let stale = with_version(&filled(), &json!("2026-12-01T08:00:00Z"));
        let refused = save(&server, &ctx, &user, &stale).await;
        assert_envelope(
            &refused,
            StatusCode::CONFLICT,
            "record_changed",
            &Value::Null,
            &json!({}),
            "a version before the first save",
        );
        let first = save(&server, &ctx, &user, &filled()).await;
        assert_eq!(first.status_code(), StatusCode::OK);
        let before = totals(&ctx).await;
        let never = with_version(&empty(), &json!(NEVER_SAVED));
        assert_envelope(
            &save(&server, &ctx, &user, &never).await,
            StatusCode::CONFLICT,
            "record_changed",
            &Value::Null,
            &json!({}),
            "the never-saved version after the first save",
        );
        assert_eq!(totals(&ctx).await, before);
        let mut overwrite = never.clone();
        overwrite["overwrite"] = json!(true);
        let replaced = save(&server, &ctx, &user, &overwrite).await;
        assert_eq!(
            replaced.status_code(),
            StatusCode::OK,
            "{}",
            replaced.text()
        );
        assert_eq!(replaced.json::<Value>()["address"], Value::Null);
        assert_eq!(totals(&ctx).await, [1, 2, 2]);
    })
    .await;
}

#[tokio::test]
async fn a_save_with_revert_of_is_a_revert_to_a_revision_the_record_has() {
    // ADR 0011 §4: a revert writes a revision and a `revert` entry; before
    // the first save there is no revision to revert to.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let mut body = filled();
        body["revert_of"] = json!(1);
        let none_yet = save(&server, &ctx, &user, &body).await;
        assert_envelope(
            &none_yet,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_revert_of",
            &json!("revert_of"),
            &json!({}),
            "no revision before the first save",
        );
        assert_eq!(totals(&ctx).await, [0, 0, 0]);
        let first = save(&server, &ctx, &user, &filled()).await;
        assert_eq!(first.status_code(), StatusCode::OK);
        body["revert_of"] = json!(2);
        assert_envelope(
            &save(&server, &ctx, &user, &body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_revert_of",
            &json!("revert_of"),
            &json!({}),
            "no revision 2",
        );
        body["revert_of"] = json!(1);
        let reverted = save(&server, &ctx, &user, &body).await;
        assert_eq!(reverted.status_code(), StatusCode::OK);
        let (revisions, entries) = history(&ctx).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Revert));
        assert_eq!(entries[1].action(), Ok(Action::Revert));
    })
    .await;
}

#[tokio::test]
async fn the_record_has_no_create_and_no_delete_route() {
    // ADR 0007 §4, ADR 0011 §1: the record cannot be deleted, and the first
    // save writes it.
    with_server(|server, ctx| async move {
        let user = admin(&ctx).await;
        let first = save(&server, &ctx, &user, &filled()).await;
        assert_eq!(first.status_code(), StatusCode::OK);
        for method in [Method::POST, Method::DELETE, Method::PATCH] {
            let response = call(&server, &ctx, method.clone(), PATH, Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method}"
            );
            assert_eq!(response.header("cache-control"), "no-store", "{method}");
        }
        for (method, path) in [
            (Method::GET, format!("{PATH}/1")),
            (Method::PUT, format!("{PATH}/1")),
            (Method::DELETE, format!("{PATH}/1")),
            (Method::POST, format!("{PATH}/1/restore")),
            (Method::DELETE, format!("{PATH}/1/purge")),
            (Method::GET, "/api/admin/site_settings".to_owned()),
        ] {
            let response = call(&server, &ctx, method.clone(), &path, Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::NOT_FOUND,
                "{method} {path}"
            );
        }
        assert_eq!(totals(&ctx).await, [1, 1, 1]);
    })
    .await;
}

#[tokio::test]
async fn the_history_shows_record_one_to_edit_site_settings_only() {
    // ADR 0007 §4, ADR 0011 §8: `edit site settings`, which the screen asks
    // for; not the global log's `view logs`.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        // Before the first save, an empty history.
        for route in ["revisions", "activity"] {
            let path = format!("{PATH}/1/{route}");
            let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert_eq!(
                response.json::<Value>(),
                json!({"data": [], "total": 0}),
                "{path}"
            );
        }
        let saved = save(&server, &ctx, &user, &filled()).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        let notices = granted(&ctx, "hirdetes@example.test", &[Permission::EditNotices]).await;
        assert_single_record_history_routes(&server, &ctx, PATH, &user, &[&logs, &notices], 1)
            .await;

        // What a revert loads into the form (recipe 14 step 4): the five
        // fields, the phones as the form's list takes them.
        let path = format!("{PATH}/1/revisions/1");
        let revision = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
        assert_eq!(revision.status_code(), StatusCode::OK, "{path}");
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "address", "value": "6000 Kecskemét, Próba utca 1.", "purged_ids": []},
                {
                    "name": "phones",
                    "value": [
                        {"number": "56/514-953", "label": "Titkárság"},
                        {"number": "20/540-4896", "label": null},
                    ],
                    "purged_ids": [],
                },
                {"name": "contact_email", "value": "iroda@example.test", "purged_ids": []},
                {"name": "footer_email", "value": null, "purged_ids": []},
                {"name": "om_identifier", "value": "035992", "purged_ids": []},
            ])
        );
    })
    .await;
}
