//! `POST /api/admin/colleagues` and `PUT /api/admin/colleagues/{id}`, and the
//! history of a colleague (parity COL-02, COL-04, SHR-09, SHR-10, SHR-13;
//! ADR 0005, ADR 0007 §4, ADR 0009, ADR 0011 §2-§8, ADR 0064).
//!
//! Who may write: `edit colleagues` only, the secretary's permission; the
//! writer and the supervisor get `403` like any other account without it,
//! and nobody without a session gets past `401`, before the body is read.
//! What a write answers: the saved colleague, trimmed, with the line breaks
//! of its free texts kept (`201` for a create, `200` for an edit), with its
//! audit columns, its revision and its one activity entry, without a label,
//! written in one transaction; `422 invalid_body` for a body with any member
//! but the six fields, without `name` or `category`, or with a category that
//! is none of the five; a `422` on the first field that cannot be stored,
//! with its `params`, `field_required` on `category` for a `null` one among
//! them; `404` for an edit of a colleague that is missing or in the trash;
//! and `422 invalid_revert_of` for a revision that the colleague does not
//! have. A refused write writes nothing. An edit also sends the image, which
//! a create does not: what an edit does with it is in
//! `admin_colleagues_image.rs`, with the upload.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and colleague is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::{REVERT_OF_KEY, Reason},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, colleagues, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    history::assert_history_routes,
    stale_save::{unversioned, version_of, versioned_body},
    with_server,
};

/// The list route, where a create posts.
pub(super) const LIST: &str = "/api/admin/colleagues";

/// The free texts of a save, in the form's order.
const TEXT_FIELDS: [&str; 4] = ["jobs", "subjects", "roles", "awards"];

/// `method path` with `body` as it is, sent as `application/json` from the
/// admin origin, with a full session of `user` or without a session.
pub(super) async fn send_raw(
    server: &TestServer,
    ctx: &AppContext,
    method: &Method,
    path: &str,
    user: Option<&User>,
    body: String,
) -> TestResponse {
    let mut request = server
        .method(method.clone(), path)
        .add_header(ORIGIN, ADMIN_ORIGIN);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    request
        .bytes(body.into())
        .content_type("application/json")
        .await
}

/// `method path` with the JSON `body` and a full session of `user`. An update
/// states the record's stored version unless `body` names one
/// (`support::stale_save::versioned_body`).
pub(super) async fn send(
    server: &TestServer,
    ctx: &AppContext,
    method: &Method,
    path: &str,
    user: &User,
    body: &Value,
) -> TestResponse {
    let body = versioned_body(&ctx.db, method, path, body).await;
    send_raw(server, ctx, method, path, Some(user), body.to_string()).await
}

/// A secretary, who holds `edit colleagues` through the role (ADR 0007 §2).
pub(super) async fn secretary(ctx: &AppContext) -> User {
    account_with(ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await
}

/// An account whose only grants are `extra`.
pub(super) async fn granted(ctx: &AppContext, email: &str, extra: &[Permission]) -> User {
    account_with(ctx, email, &[], extra, |_| {}).await
}

/// The body of a save of `name` as a teacher, with no free text.
pub(super) fn teacher(name: &str) -> Value {
    json!({"name": name, "category": "teachers"})
}

/// Creates a colleague through the API as `user` and returns its id.
pub(super) async fn create(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    body: &Value,
) -> i64 {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// Runs `sql`, for the rows that no route writes yet.
pub(super) async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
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

/// The number of colleagues, revisions and activity entries.
pub(super) async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["colleagues", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored colleague `id`.
pub(super) async fn stored(ctx: &AppContext, id: i64) -> colleagues::Model {
    colleagues::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the colleague")
        .expect("the colleague exists")
}

/// The revisions of colleague `id`, oldest first, and its activity entries,
/// oldest first.
pub(super) async fn history(
    ctx: &AppContext,
    id: i64,
) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("colleagues"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "colleagues", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

/// `body` as `method` sends it: an edit also has an image, here none.
///
/// - `method`: `PUT` for an edit; any other method sends `body` as it is.
/// - `body`: the colleague's fields.
pub(super) fn for_method(method: &Method, body: &Value) -> Value {
    let mut body = body.clone();
    if method == Method::PUT {
        body["image"] = Value::Null;
    }
    body
}

/// The response's request id, which Loco made.
pub(super) fn request_id(response: &TestResponse) -> String {
    let id = response.header("x-request-id");
    id.to_str().expect("ASCII").to_owned()
}

/// Asserts an admin error envelope of `code` on `field` with `params`,
/// `no-store`.
pub(super) fn assert_envelope(
    response: &TestResponse,
    status: StatusCode,
    code: &str,
    field: &Value,
    params: &Value,
    case: &str,
) {
    assert_eq!(response.status_code(), status, "{case}");
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{case}: {body}");
    assert_eq!(&body["field"], field, "{case}: {body}");
    assert_eq!(&body["params"], params, "{case}: {body}");
}

#[tokio::test]
async fn every_account_with_edit_colleagues_may_create_and_edit_colleagues() {
    // ADR 0007 §2, §4: the secretary and admin roles hold it.
    with_server(|server, ctx| async move {
        let accounts = [
            secretary(&ctx).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(
                &ctx,
                "munkatarsak@example.test",
                &[Permission::EditColleagues],
            )
            .await,
        ];
        for user in &accounts {
            // Two colleagues may share a name: ADR 0009 sets no rule.
            let id = create(&server, &ctx, user, &teacher("Alma Próba")).await;
            let path = format!("{LIST}/{id}");
            let body = json!({
                "name": "Körte Próba",
                "category": "management",
                "jobs": "Igazgató",
                "image": null,
            });
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &body).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_colleagues_is_refused_before_the_body_is_read() {
    // ADR 0007 §4, §5: the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let id = create(
            &server,
            &ctx,
            &secretary(&ctx).await,
            &teacher("Alma Próba"),
        )
        .await;
        let before = totals(&ctx).await;
        let refused = [
            account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            granted(
                &ctx,
                "esemenyek@example.test",
                &[Permission::EditEvents, Permission::EditCanteens],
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
                for body in [r#"{"name":"Tilos","category":"teachers"}"#, "not JSON"] {
                    let body = body.to_owned();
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
async fn a_create_answers_201_with_the_trimmed_colleague_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let body = json!({
            "name": " \u{feff}Dr. Alma Próba \n",
            "jobs": "Igazgató\nOsztályfőnök ",
            "subjects": "  Matematika, fizika",
            "roles": null,
            "category": "management",
            "awards": "\nElső díj\nMásodik díj\r\n\nHarmadik díj\n",
        });
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = response.json::<Value>();
        let id = saved["id"].as_i64().expect("an id");
        // Trimmed at the ends; COL-04: the line breaks inside kept.
        let fields = json!({
            "name": "Dr. Alma Próba",
            "jobs": "Igazgató\nOsztályfőnök",
            "subjects": "Matematika, fizika",
            "roles": null,
            "category": "management",
            "awards": "Első díj\nMásodik díj\r\n\nHarmadik díj",
        });
        let mut expected = fields.clone();
        expected["id"] = json!(id);
        expected["image"] = Value::Null;
        assert_eq!(unversioned(saved.clone()), expected);
        assert_eq!(
            Some(&saved["version"]),
            version_of(&ctx.db, "colleagues", id).await.as_ref()
        );

        // ADR 0011 §2: the actor in both audit columns, one instant; the
        // category as its code.
        let colleague = stored(&ctx, id).await;
        assert_eq!(
            (
                colleague.created_by,
                colleague.updated_by,
                colleague.deleted_at,
                colleague.category
            ),
            (Some(user.id), Some(user.id), None, 0)
        );
        assert_eq!(colleague.created_at, colleague.updated_at);

        // ADR 0011 §4, §5: revision 1 and one `create` entry, which has no
        // label and no client address, in the same transaction and request.
        let (revisions, entries) = history(&ctx, id).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!((revision.revision_no, revision.schema_version), (1, 1));
        assert_eq!(revision.reason(), Ok(Reason::Create));
        assert_eq!(revision.created_by, Some(user.id));
        assert_eq!(revision.created_at, colleague.created_at);
        let mut snapshot = fields;
        snapshot["image"] = Value::Null;
        assert_eq!(revision.snapshot, snapshot);
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(user.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!((&entry.label, entry.client_address()), (&None, None));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        assert_eq!(revision.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_keeps_the_image_and_writes_the_next_revision() {
    with_server(|server, ctx| async move {
        let author = secretary(&ctx).await;
        let editor = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let first = json!({"name": "Alma Próba", "category": "teachers", "subjects": "Kémia"});
        let id = create(&server, &ctx, &author, &first).await;
        // Set in SQL, as the seed writes its image: no revision knows it.
        write(&ctx, "UPDATE colleagues SET image = '0f1e.png'").await;
        let created = stored(&ctx, id).await;
        let path = format!("{LIST}/{id}");
        let body = json!({
            "name": " Körte Próba ",
            "jobs": null,
            "subjects": "Kémia",
            "roles": "Diákönkormányzat",
            "category": "administration",
            "awards": "Első díj\nMásodik díj",
            "image": "/storage/colleagues_images/0f1e.png",
        });
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": id,
                "name": "Körte Próba",
                "jobs": null,
                "subjects": "Kémia",
                "roles": "Diákönkormányzat",
                "awards": "Első díj\nMásodik díj",
                "image": "/storage/colleagues_images/0f1e.png",
                "category": "administration",
            })
        );

        // ADR 0011 §2: the editor in `updated_by`; the creation untouched.
        let saved = stored(&ctx, id).await;
        assert_eq!(
            (saved.created_by, saved.created_at, saved.updated_by),
            (Some(author.id), created.created_at, Some(editor.id))
        );
        assert_eq!(saved.image.as_deref(), Some("0f1e.png"));
        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        // PostgreSQL's clock, the start of the edit's transaction (D90).
        assert_eq!(revision.created_at, saved.updated_at);
        assert_eq!(
            revision.snapshot,
            json!({
                "name": "Körte Próba",
                "jobs": null,
                "subjects": "Kémia",
                "roles": "Diákönkormányzat",
                "category": "administration",
                "awards": "Első díj\nMásodik díj",
                "image": "0f1e.png",
            })
        );
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(
            (entry.revision_id, &entry.label),
            (Some(revision.id), &None)
        );
        // The names of the changed fields, never their values. The image was
        // set behind the revisions' back, so this save is the first with it.
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["awards", "category", "image", "name", "roles"] }))
        );
        assert_eq!(entry.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn an_empty_free_text_is_stored_as_null_by_both_writes() {
    // SHR-09, end to end: the columns are read in SQL, so that `''` cannot
    // pass for NULL.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let full = json!({
            "name": "Alma Próba",
            "jobs": "Tanár",
            "subjects": "Fizika",
            "roles": "Ügyelet",
            "category": "teachers",
            "awards": "Díj",
        });
        for empty in [
            None,
            Some(json!(null)),
            Some(json!("")),
            Some(json!(" \t\r\n")),
            Some(json!("\u{a0}\u{feff}")),
        ] {
            let mut body = teacher("Alma Próba");
            if let Some(empty) = &empty {
                for field in TEXT_FIELDS {
                    body[field] = empty.clone();
                }
            }
            let edited = create(&server, &ctx, &user, &full).await;
            for (method, path, status) in [
                (Method::POST, LIST.to_owned(), StatusCode::CREATED),
                (Method::PUT, format!("{LIST}/{edited}"), StatusCode::OK),
            ] {
                let body = for_method(&method, &body);
                let response = send(&server, &ctx, &method, &path, &user, &body).await;
                assert_eq!(response.status_code(), status, "{method} {body}");
                let saved = response.json::<Value>();
                let id = saved["id"].as_i64().expect("an id");
                let null = format!(
                    "SELECT count(*) FROM colleagues WHERE id = {id} AND jobs IS NULL \
                     AND subjects IS NULL AND roles IS NULL AND awards IS NULL"
                );
                assert_eq!(count(&ctx, &null).await, 1, "{method} {body}");
                let (revisions, _) = history(&ctx, id).await;
                let snapshot = &revisions.last().expect("a revision").snapshot;
                for field in TEXT_FIELDS {
                    assert_eq!(saved[field], Value::Null, "{method} {body} {field}");
                    assert_eq!(snapshot[field], Value::Null, "{method} {body} {field}");
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn every_field_is_accepted_up_to_its_limit_counted_in_characters() {
    // COL-02: 255 and 2,048 two-byte letters fit, also inside white space.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let (name, text) = ("Ő".repeat(255), "ű".repeat(2048));
        let mut body = json!({"name": format!(" {name} "), "category": "maintenance"});
        for field in TEXT_FIELDS {
            body[field] = json!(format!("\n{text} "));
        }
        let id = create(&server, &ctx, &user, &teacher("x")).await;
        for (method, path, status) in [
            (Method::POST, LIST.to_owned(), StatusCode::CREATED),
            (Method::PUT, format!("{LIST}/{id}"), StatusCode::OK),
        ] {
            let body = for_method(&method, &body);
            let response = send(&server, &ctx, &method, &path, &user, &body).await;
            assert_eq!(response.status_code(), status, "{method}");
            let saved = response.json::<Value>();
            assert_eq!(saved["name"], json!(name), "{method}");
            for field in TEXT_FIELDS {
                assert_eq!(saved[field], json!(text), "{method} {field}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let before = totals(&ctx).await;
        let long_name = "ő".repeat(256);
        let long_text = "ű".repeat(2049);
        let mut cases = vec![
            (teacher(""), "field_required", "name", json!({})),
            (teacher(" \t\n"), "field_required", "name", json!({})),
            (
                teacher(&long_name),
                "field_too_long",
                "name",
                json!({"max": 255}),
            ),
            (
                teacher("Al\0ma"),
                "field_invalid_character",
                "name",
                json!({}),
            ),
            // COL-02: every colleague is listed under one heading.
            (
                json!({"name": "Alma", "category": null}),
                "field_required",
                "category",
                json!({}),
            ),
        ];
        for field in TEXT_FIELDS {
            let mut long = teacher("Alma");
            long[field] = json!(long_text);
            cases.push((long, "field_too_long", field, json!({"max": 2048})));
            let mut nul = teacher("Alma");
            nul[field] = json!("Első\0díj");
            cases.push((nul, "field_invalid_character", field, json!({})));
        }
        // The fields are checked in the form's order: the envelope names
        // the first refused one.
        let mut all = json!({"name": "", "category": null});
        for field in TEXT_FIELDS {
            all[field] = json!(long_text);
        }
        cases.push((all.clone(), "field_required", "name", json!({})));
        all["name"] = json!("Alma");
        cases.push((all.clone(), "field_too_long", "jobs", json!({"max": 2048})));
        all["jobs"] = Value::Null;
        all["subjects"] = Value::Null;
        all["roles"] = Value::Null;
        cases.push((all, "field_required", "category", json!({})));
        for (body, code, field, params) in cases {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
                // Checked before the colleague is looked up.
                (Method::PUT, format!("{LIST}/999999")),
            ] {
                let body = for_method(&method, &body);
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {path} {code} {field}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(stored(&ctx, id).await.name, "Alma Próba");
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_colleague_request_is_refused_whole() {
    // SHR-10: the id and the audit and trash columns are not writable, and
    // neither is a create's image; ADR 0005: a category is one of five names.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let version = version_of(&ctx.db, "colleagues", id)
            .await
            .expect("a version");
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        // Above the admin API's 4 MiB JSON limit (ADR 0023 §5).
        let head = r#"{"name":"Alma""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        let refused = [
            r#"{"id":1,"name":"Alma","category":"teachers"}"#,
            r#"{"name":"Alma","category":"teachers","deleted_at":null}"#,
            r#"{"name":"Alma","category":"teachers","award":"Díj"}"#,
            // Without a name or a category: the member is required, so a
            // client that does not know it cannot clear it.
            r#"{"category":"teachers"}"#,
            r#"{"name":"Alma","jobs":"Tanár"}"#,
            r#"{"name":null,"category":"teachers"}"#,
            // A category that is none of the five names.
            r#"{"name":"Alma","category":"Teachers"}"#,
            r#"{"name":"Alma","category":"igazgatosag"}"#,
            r#"{"name":"Alma","category":""}"#,
            r#"{"name":"Alma","category":1}"#,
            r#"{"name":"Alma","category":"teachers","awards":["Díj"]}"#,
            r#"{"name":"Alma","category":"teachers","jobs":5}"#,
            r#"{"name":"Alma","name":"Körte","category":"teachers"}"#,
            r#"{"name":"#,
        ];
        let cases = refused
            .into_iter()
            .map(|body| (body.to_owned(), invalid))
            .chain([
                (
                    json!(["Alma", null, null, null, "teachers", null]).to_string(),
                    invalid,
                ),
                (String::new(), invalid),
                (oversized, too_large),
            ]);
        for (body, (status, code)) in cases {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                // With its version and its image, an edit is refused for
                // what the case says, not for a missing member.
                let body = if method == Method::PUT && body.starts_with('{') {
                    body.replacen('{', &format!(r#"{{"version":{version},"image":null,"#), 1)
                } else {
                    body.clone()
                };
                let start: String = body.chars().take(70).collect();
                assert_envelope(
                    &send_raw(&server, &ctx, &method, &path, Some(&user), body).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {start}"),
                );
            }
        }
        // A create has no image yet. An edit must send it: a client that does
        // not know the member must not clear the image by leaving it out.
        let fields = teacher("Alma");
        for (method, path, body) in [
            (
                Method::POST,
                LIST.to_owned(),
                for_method(&Method::PUT, &fields),
            ),
            (Method::PUT, format!("{LIST}/{id}"), fields),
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
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_colleague_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let trashed = create(&server, &ctx, &user, &teacher("Lomtár Próba")).await;
        write(&ctx, "UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP").await;
        let before = totals(&ctx).await;
        let trashed = trashed.to_string();
        let valid = for_method(&Method::PUT, &teacher("Új Próba"));
        for id in [
            trashed.as_str(),
            "999999",
            "0",
            "-1",
            "abc",
            "9007199254740992",
            "%FF",
        ] {
            let path = format!("{LIST}/{id}");
            assert_envelope(
                &send(&server, &ctx, &Method::PUT, &path, &user, &valid).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                id,
            );
        }
        // An id that names no colleague answers before the body is read.
        let path = format!("{LIST}/abc");
        let body = "not JSON".to_owned();
        assert_envelope(
            &send_raw(&server, &ctx, &Method::PUT, &path, Some(&user), body).await,
            StatusCode::NOT_FOUND,
            "not_found",
            &Value::Null,
            &json!({}),
            "abc, not JSON",
        );
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_colleague_has() {
    // ADR 0011 §4, "Revert": the same save, with another reason.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let first = json!({"name": "Alma Próba", "category": "teachers", "awards": "Díj"});
        let id = create(&server, &ctx, &user, &first).await;
        // Another colleague's revisions do not count.
        let other = create(&server, &ctx, &user, &teacher("Körte Próba")).await;
        let path = format!("{LIST}/{id}");
        let edit = json!({"name": "Szilva Próba", "category": "lecturers", "image": null});
        for path in [format!("{LIST}/{other}"), path.clone()] {
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        }
        let body = |method: &Method, revert_of: Value| {
            let mut body = for_method(method, &first);
            body["revert_of"] = revert_of;
            body
        };
        let revert = body(&Method::PUT, json!(1));
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &revert).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["category"], json!("teachers"));
        let (revisions, entries) = history(&ctx, id).await;
        let reasons: Vec<_> = revisions.iter().map(revisions::Model::reason).collect();
        assert_eq!(
            reasons,
            [Ok(Reason::Create), Ok(Reason::Update), Ok(Reason::Revert)]
        );
        let entry = entries.last().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Revert));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["awards", "category", "name"], REVERT_OF_KEY: 1 }))
        );

        let before = totals(&ctx).await;
        let unknown = ("invalid_revert_of", json!("revert_of"));
        let invalid = ("invalid_body", Value::Null);
        for (method, path, revert_of, (code, field)) in [
            (Method::PUT, path.as_str(), json!(4), &unknown),
            (Method::PUT, path.as_str(), json!(0), &unknown),
            (Method::PUT, path.as_str(), json!("1"), &invalid),
            // A new colleague has nothing to go back to.
            (Method::POST, LIST, json!(1), &invalid),
        ] {
            let body = body(&method, revert_of);
            assert_envelope(
                &send(&server, &ctx, &method, path, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                field,
                &json!({}),
                &format!("{method} {body}"),
            );
        }
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused revert writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn a_colleagues_history_is_read_with_edit_colleagues_only() {
    // ADR 0007 §4, ADR 0011 §8: not with the global log's `view logs`, nor
    // with the secretary's other permissions alone.
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let first = json!({
            "name": "Alma Próba",
            "jobs": "Tanár",
            "category": "lecturers",
            "awards": "Első díj\nMásodik díj",
        });
        let live = create(&server, &ctx, &editor, &first).await;
        let trashed = create(&server, &ctx, &editor, &teacher("Lomtár Próba")).await;
        write(
            &ctx,
            &format!("UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let events = granted(&ctx, "esemenyek@example.test", &[Permission::EditEvents]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        let others = [&events, &logs];
        assert_history_routes(&server, &ctx, LIST, &editor, &others, live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4): the category
        // by its name, the awards with their line break.
        let path = format!("{LIST}/{live}/revisions/1");
        let empty = String::new();
        let revision = send_raw(&server, &ctx, &Method::GET, &path, Some(&editor), empty).await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "name", "value": "Alma Próba", "purged_ids": []},
                {"name": "jobs", "value": "Tanár", "purged_ids": []},
                {"name": "subjects", "value": null, "purged_ids": []},
                {"name": "roles", "value": null, "purged_ids": []},
                {"name": "category", "value": "lecturers", "purged_ids": []},
                {"name": "awards", "value": "Első díj\nMásodik díj", "purged_ids": []},
                {"name": "image", "value": null, "purged_ids": []},
            ])
        );
    })
    .await;
}
