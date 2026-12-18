//! `POST /api/admin/authors` and `PUT /api/admin/authors/{id}`, and the
//! history of an author (parity AUT-02, SHR-09, SHR-10, SHR-13; ADR 0005,
//! ADR 0007 §4, ADR 0009, ADR 0011 §2-§8, ADR 0021 §4).
//!
//! Who may write: `edit authors` only; `edit posts`, which reads authors for
//! the post form's picker, gets `403` like any other account without it, and
//! nobody without a session gets past `401`, before the body is read. What a
//! write answers: the saved author, trimmed (`201` for a create, `200` for an
//! edit), with its audit columns, its revision and its one activity entry,
//! without a label, written in one transaction; `422 invalid_body` for a body
//! with any member but `name` and `description`, and for an edit `image`,
//! which it must have; a `422` on the first field
//! that cannot be stored, with its `params`; and `404` for an edit of an
//! author that is missing or in the trash. A refused write writes nothing.
//!
//! **SHR-09 is pinned here, on the first optional text column**: text is
//! stored trimmed, and an empty description as SQL NULL, never as `''`.
//!
//! What an edit does with the image is in `admin_authors_image.rs`, with the
//! upload.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and author is invented.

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
    models::{activity_log, authors, revisions, users::Model as User},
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
    stale_save::{unversioned, versioned_body},
    with_server,
};

/// The list route, where a create posts.
pub(super) const LIST: &str = "/api/admin/authors";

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
/// or a state step states the record's stored version unless `body` names one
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

/// A writer, who holds `edit authors` through the role (ADR 0007 §2).
pub(super) async fn writer(ctx: &AppContext) -> User {
    account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await
}

/// An account whose only grants are `extra`.
pub(super) async fn granted(ctx: &AppContext, email: &str, extra: &[Permission]) -> User {
    account_with(ctx, email, &[], extra, |_| {}).await
}

/// Creates an author through the API as `user` and returns its id.
pub(super) async fn create(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    name: &str,
    description: Option<&str>,
) -> i64 {
    let body = json!({"name": name, "description": description});
    let response = send(server, ctx, &Method::POST, LIST, user, &body).await;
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

/// The number of authors, revisions and activity entries.
pub(super) async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["authors", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored author `id`.
pub(super) async fn stored(ctx: &AppContext, id: i64) -> authors::Model {
    authors::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the author")
        .expect("the author exists")
}

/// The revisions of author `id`, oldest first, and its activity entries,
/// oldest first.
pub(super) async fn history(
    ctx: &AppContext,
    id: i64,
) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("authors"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "authors", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

/// `body` as `method` sends it: an edit also has an image, here none.
fn for_method(method: &Method, body: &Value) -> Value {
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
async fn every_account_with_edit_authors_may_create_and_edit_authors() {
    // ADR 0007 §2, §4: the writer, supervisor and admin roles hold it.
    with_server(|server, ctx| async move {
        let accounts = [
            writer(&ctx).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(&ctx, "szerzok@example.test", &[Permission::EditAuthors]).await,
        ];
        for user in &accounts {
            // Two authors may share a name: ADR 0009 sets no rule.
            let id = create(&server, &ctx, user, "Alma szakkör", None).await;
            let path = format!("{LIST}/{id}");
            let body = json!({"name": "Körte szakkör", "description": "Diákok", "image": null});
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &body).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_authors_is_refused_before_the_body_is_read() {
    // ADR 0007 §4, §5: the picker's `edit posts` reads authors but never
    // writes one; the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let id = create(&server, &ctx, &writer(&ctx).await, "Alma szakkör", None).await;
        let before = totals(&ctx).await;
        let picker = [Permission::EditPosts, Permission::PublishPosts];
        let refused = [
            granted(&ctx, "bejegyzesek@example.test", &picker).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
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
                for body in [r#"{"name":"Tilos","description":null}"#, "not JSON"] {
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
async fn a_create_answers_201_with_the_trimmed_author_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let body = json!({
            "name": " \u{feff}Alma szakkör \n",
            "description": "\tElső sor\n\nMásodik sor  ",
        });
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = response.json::<Value>();
        let id = saved["id"].as_i64().expect("an id");
        // SHR-09: trimmed, the inner line breaks kept.
        assert_eq!(
            unversioned(saved),
            json!({
                "id": id,
                "name": "Alma szakkör",
                "description": "Első sor\n\nMásodik sor",
                "image": null,
            })
        );

        // ADR 0011 §2: the actor in both audit columns, one instant.
        let author = stored(&ctx, id).await;
        assert_eq!(
            (author.created_by, author.updated_by, author.deleted_at),
            (Some(user.id), Some(user.id), None)
        );
        assert_eq!(author.created_at, author.updated_at);

        // ADR 0011 §4, §5: revision 1 and one `create` entry, which has no
        // label and no client address, in the same transaction and request.
        let (revisions, entries) = history(&ctx, id).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!((revision.revision_no, revision.schema_version), (1, 1));
        assert_eq!(revision.reason(), Ok(Reason::Create));
        assert_eq!(revision.created_by, Some(user.id));
        assert_eq!(revision.created_at, author.created_at);
        assert_eq!(
            revision.snapshot,
            json!({
                "name": "Alma szakkör",
                "description": "Első sor\n\nMásodik sor",
                "image": null,
            })
        );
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
        let author = writer(&ctx).await;
        let editor = account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        let id = create(&server, &ctx, &author, "Alma szakkör", Some("Diákok")).await;
        write(&ctx, "UPDATE authors SET image = '0f1e.png'").await;
        let created = stored(&ctx, id).await;
        let path = format!("{LIST}/{id}");
        let body = json!({
            "name": " Körte szakkör ",
            "description": "Diákok",
            "image": "/storage/authors_images/0f1e.png",
        });
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": id,
                "name": "Körte szakkör",
                "description": "Diákok",
                "image": "/storage/authors_images/0f1e.png",
            })
        );

        // ADR 0011 §2: the editor in `updated_by`; the creation untouched.
        let saved = stored(&ctx, id).await;
        assert_eq!(
            (saved.created_by, saved.created_at, saved.updated_by),
            (Some(author.id), created.created_at, Some(editor.id))
        );
        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        // PostgreSQL's clock, the start of the edit's transaction (D90).
        assert_eq!(revision.created_at, saved.updated_at);
        assert_eq!(
            revision.snapshot,
            json!({"name": "Körte szakkör", "description": "Diákok", "image": "0f1e.png"})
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
            Some(json!({ CHANGED_FIELDS_KEY: ["image", "name"] }))
        );
        assert_eq!(entry.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn an_empty_description_is_stored_as_null_by_both_writes() {
    // SHR-09, end to end: the column is read in SQL, so that `''` cannot
    // pass for NULL.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        for body in [
            json!({"name": "Alma szakkör"}),
            json!({"name": "Alma szakkör", "description": null}),
            json!({"name": "Alma szakkör", "description": ""}),
            json!({"name": "Alma szakkör", "description": " \t\r\n"}),
            json!({"name": "Alma szakkör", "description": "\u{a0}\u{feff}"}),
        ] {
            let edited = create(&server, &ctx, &user, "Alma szakkör", Some("Diákok")).await;
            for (method, path, status) in [
                (Method::POST, LIST.to_owned(), StatusCode::CREATED),
                (Method::PUT, format!("{LIST}/{edited}"), StatusCode::OK),
            ] {
                let body = for_method(&method, &body);
                let response = send(&server, &ctx, &method, &path, &user, &body).await;
                assert_eq!(response.status_code(), status, "{method} {body}");
                let saved = response.json::<Value>();
                assert_eq!(saved["description"], Value::Null, "{method} {body}");
                let id = saved["id"].as_i64().expect("an id");
                let null =
                    format!("SELECT count(*) FROM authors WHERE id = {id} AND description IS NULL");
                assert_eq!(count(&ctx, &null).await, 1, "{method} {body}");
                let (revisions, _) = history(&ctx, id).await;
                let snapshot = &revisions.last().expect("a revision").snapshot;
                assert_eq!(snapshot["description"], Value::Null, "{method} {body}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn both_fields_are_accepted_up_to_their_limit_counted_in_characters() {
    // AUT-02: 255 and 1024 two-byte letters fit, also inside white space.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let (name, description) = ("Ő".repeat(255), "ű".repeat(1024));
        let body = json!({"name": format!(" {name} "), "description": format!(" {description}\n")});
        let id = create(&server, &ctx, &user, "x", None).await;
        for (method, path, status) in [
            (Method::POST, LIST.to_owned(), StatusCode::CREATED),
            (Method::PUT, format!("{LIST}/{id}"), StatusCode::OK),
        ] {
            let body = for_method(&method, &body);
            let response = send(&server, &ctx, &method, &path, &user, &body).await;
            assert_eq!(response.status_code(), status, "{method}");
            let saved = response.json::<Value>();
            assert_eq!(saved["name"], json!(name), "{method}");
            assert_eq!(saved["description"], json!(description), "{method}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let before = totals(&ctx).await;
        let (long_name, long_description) = ("ő".repeat(256), "ű".repeat(1025));
        for (name, description, code, field, params) in [
            ("", None, "field_required", "name", json!({})),
            (" \t\n", None, "field_required", "name", json!({})),
            (
                long_name.as_str(),
                None,
                "field_too_long",
                "name",
                json!({"max": 255}),
            ),
            ("Al\0ma", None, "field_invalid_character", "name", json!({})),
            (
                "Alma",
                Some(long_description.as_str()),
                "field_too_long",
                "description",
                json!({"max": 1024}),
            ),
            (
                "Alma",
                Some("Di\0ákok"),
                "field_invalid_character",
                "description",
                json!({}),
            ),
            // The name is checked first: the envelope names one field.
            (
                "",
                Some(long_description.as_str()),
                "field_required",
                "name",
                json!({}),
            ),
        ] {
            let body = json!({"name": name, "description": description});
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
                // Checked before the author is looked up.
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
        assert_eq!(stored(&ctx, id).await.name, "Alma szakkör");
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_author_request_is_refused_whole() {
    // SHR-10: the id and the audit and trash columns are not writable, and
    // neither is a create's image.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        // Above the admin API's 4 MiB JSON limit (ADR 0023 §5).
        let head = r#"{"name":"Alma""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        for (body, (status, code)) in [
            (
                json!({"id": id, "name": "Alma", "description": null}).to_string(),
                invalid,
            ),
            (
                json!({"name": "Alma", "deleted_at": null}).to_string(),
                invalid,
            ),
            (json!({"description": "Diákok"}).to_string(), invalid),
            (json!({"name": null}).to_string(), invalid),
            (
                json!({"name": "Alma", "description": 5}).to_string(),
                invalid,
            ),
            (json!(["Alma", "Diákok"]).to_string(), invalid),
            (r#"{"name":"Alma","name":"Körte"}"#.to_owned(), invalid),
            (r#"{"name":"#.to_owned(), invalid),
            (String::new(), invalid),
            (oversized, too_large),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                // With its image, an edit is refused for what the case says.
                let body = if method == Method::PUT {
                    body.replacen('{', r#"{"image":null,"#, 1)
                } else {
                    body.clone()
                };
                let start: String = body.chars().take(60).collect();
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
        let text = json!({"name": "Alma", "description": null});
        for (method, path, body) in [
            (
                Method::POST,
                LIST.to_owned(),
                for_method(&Method::PUT, &text),
            ),
            (Method::PUT, format!("{LIST}/{id}"), text),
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
async fn an_edit_of_an_author_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let trashed = create(&server, &ctx, &user, "Lomtár", None).await;
        write(&ctx, "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP").await;
        let before = totals(&ctx).await;
        let trashed = trashed.to_string();
        // With a version: the body is read before the record (ADR 0064).
        let valid =
            r#"{"name":"Új név","description":null,"image":null,"version":"2000-01-01T00:00:00Z"}"#;
        for (id, body) in [
            (trashed.as_str(), valid),
            ("999999", valid),
            ("0", valid),
            ("-1", valid),
            ("abc", valid),
            ("9007199254740992", valid),
            ("%FF", valid),
            // An id that names no author answers before the body is read.
            ("abc", "not JSON"),
        ] {
            let path = format!("{LIST}/{id}");
            let body = body.to_owned();
            assert_envelope(
                &send_raw(&server, &ctx, &Method::PUT, &path, Some(&user), body).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                id,
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_author_has() {
    // ADR 0011 §4, "Revert": the same save, with another reason.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", Some("Diákok")).await;
        // Another author's revisions do not count.
        let other = create(&server, &ctx, &user, "Körte szakkör", None).await;
        let path = format!("{LIST}/{id}");
        let edit = json!({"name": "Szilva szakkör", "description": null, "image": null});
        for path in [format!("{LIST}/{other}"), path.clone()] {
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        }
        let body = |revert_of: Value| {
            json!({"name": "Alma szakkör", "description": "Diákok", "revert_of": revert_of})
        };
        let revert = for_method(&Method::PUT, &body(json!(1)));
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &revert).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (revisions, entries) = history(&ctx, id).await;
        let reasons: Vec<_> = revisions.iter().map(revisions::Model::reason).collect();
        assert_eq!(
            reasons,
            [
                Ok(Reason::Create),
                Ok(Reason::Update),
                Ok(Reason::Revert)
            ]
        );
        let entry = entries.last().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Revert));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["description", "name"], REVERT_OF_KEY: 1 }))
        );

        let before = totals(&ctx).await;
        let unknown = ("invalid_revert_of", json!("revert_of"));
        let invalid = ("invalid_body", Value::Null);
        for (method, path, revert_of, (code, field)) in [
            (Method::PUT, path.as_str(), json!(4), &unknown),
            (Method::PUT, path.as_str(), json!(0), &unknown),
            (Method::PUT, path.as_str(), json!("1"), &invalid),
            // A new author has nothing to go back to.
            (Method::POST, LIST, json!(1), &invalid),
        ] {
            let body = for_method(&method, &body(revert_of));
            assert_envelope(
                &send(&server, &ctx, &method, path, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                field,
                &json!({}),
                &format!("{method} {body}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused revert writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_authors_history_is_read_with_edit_authors_only() {
    // ADR 0007 §4, ADR 0011 §8: neither the picker's `edit posts` nor the
    // global log's `view logs`.
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let live = create(&server, &ctx, &editor, "Alma szakkör", Some("Diákok")).await;
        let trashed = create(&server, &ctx, &editor, "Lomtár", None).await;
        write(
            &ctx,
            &format!("UPDATE authors SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let picker = granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        let others = [&picker, &logs];
        assert_history_routes(&server, &ctx, LIST, &editor, &others, live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4).
        let path = format!("{LIST}/{live}/revisions/1");
        let empty = String::new();
        let revision = send_raw(&server, &ctx, &Method::GET, &path, Some(&editor), empty).await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "name", "value": "Alma szakkör", "purged_ids": []},
                {"name": "description", "value": "Diákok", "purged_ids": []},
                {"name": "image", "value": null, "purged_ids": []},
            ])
        );
    })
    .await;
}
