//! `POST /api/admin/posts` and `PUT /api/admin/posts/{id}`, the day that the
//! post form fills in, `GET /api/admin/posts/defaults`, and the history of a
//! post (parity POS-F01, POS-H04, POS-H09, POS-H11, POS-H14, POS-H16, SHR-08
//! to SHR-11, SHR-13; ADR 0005, ADR 0007 §4, §5, ADR 0009, ADR 0010, ADR 0011
//! §2-§8, ADR 0018 §1, ADR 0021 §4).
//!
//! The create is a multipart request with the post's index image in it, and
//! [`send_raw`] makes one of a JSON body and a small GIF; [`send`] adds the
//! image that a post has to the body of an edit. `admin_posts_image.rs` covers
//! the image itself.
//!
//! Who may write: `edit posts` only, and nobody without a session, before the
//! body is read; `publish posts` alone writes nothing. What a write answers:
//! the saved post, trimmed (`201` for a create, `200` for an edit), with its
//! labels, its revision and its activity entry, labelled with the title,
//! written in one transaction, so a refused entry takes all of them back;
//! `422 invalid_body` for a body with any member but the eight properties and
//! an edit's image, and `413 body_too_large` for one above the JSON limit; a
//! `422` on the first field that cannot be stored, `422 post.date_required` for
//! a save without a date, `422 field_unavailable_record` for a label or an
//! author that is missing or in the trash; and `404` for an edit of a post that
//! is missing or in the trash.
//!
//! The writer lock (ADR 0018 §1.2): without `publish posts`, `403
//! post.published_locked` for publishing a post and for every save of a
//! published one, also when it was published while the edit was under way, and
//! `403 post.featured_requires_publish` for a changed `featured`; with it,
//! each of them is saved. A published post without a live author is `422
//! post.author_required`. A save writes one activity entry, and one that
//! changes `published` a second, `publish` or `unpublish`, beside the first
//! and never in its place (research: DECISIONS R49 (D210); `models::posts`).
//!
//! A refused write writes nothing, and neither does any read: the preview
//! token is made by the create. `tests/models/posts_write.rs` covers the
//! model.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and post is invented.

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
        media_rules::EntityImageFolder,
        owned_files::column_addresses,
        revision::{REVERT_OF_KEY, Reason},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, posts, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
    TransactionTrait,
};
use serde_json::{Value, json};

use super::{
    admin_media_upload::{part, post_parts, use_volume},
    media_upload::BOUNDARY,
};
use crate::support::{
    self, ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    concurrent::{commit_once_one_waits, with_second_pool},
    history::assert_history_routes,
    image_fixture,
    stale_save::{NO_RECORD_VERSION, unversioned, versioned_body},
    trash::call,
    with_server_at,
};

/// The list route, where a create posts.
pub(super) const LIST: &str = "/api/admin/posts";

/// The route of the day that the post form fills in.
const DEFAULTS: &str = "/api/admin/posts/defaults";

/// The address of an image that a post of the tests gets by SQL: the column's
/// `index/0f1e.jpg`.
const IMAGE: &str = "/storage/posts_images/index/0f1e.jpg";

/// Publishes every post, with the author that a published post needs.
pub(super) const PUBLISH: &str = "INSERT INTO authors (id, name) VALUES (900, 'Őz szakkör'); \
     UPDATE posts SET published = true, author_id = 900";

/// [`support::with_server`] with a media volume of the test's own, for the
/// images of the creates.
async fn with_server<F, Fut>(test: F)
where
    F: FnOnce(TestServer, AppContext) -> Fut,
    Fut: Future<Output = ()>,
{
    support::with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        test(server, ctx).await;
    })
    .await;
}

/// `method path` with `body` as it is, from the admin origin, with a full
/// session of `user` or without a session: as `application/json`, or, for a
/// create, as the `fields` part in front of a small GIF.
pub(super) async fn send_raw(
    server: &TestServer,
    ctx: &AppContext,
    method: &Method,
    path: &str,
    user: Option<&User>,
    body: String,
) -> TestResponse {
    if (method, path) == (&Method::POST, LIST) {
        // Not a PNG, which the debug build needs long to optimise.
        let gif = image_fixture("gif/still.gif");
        let parts = [fields(&body), part("file", "kep.gif", &gif)];
        return post_parts((server, ctx), user, path, &parts).await;
    }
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

/// The `fields` part of a create with `json`, as a browser writes a form field:
/// without a file name.
pub(super) fn fields(json: &str) -> Vec<u8> {
    format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"fields\"\r\n\r\n{json}\r\n")
        .into_bytes()
}

/// `method path` with the JSON `body` and a full session of `user`. A body of
/// an edit that does not name the index image or the gallery gets what the
/// post has, or [`IMAGE`] for a post without an index image. An update
/// states the post's stored version unless `body` names one
/// (`support::stale_save::versioned_body`).
pub(crate) async fn send(
    server: &TestServer,
    ctx: &AppContext,
    method: &Method,
    path: &str,
    user: &User,
    body: &Value,
) -> TestResponse {
    let mut body = versioned_body(&ctx.db, method, path, body).await;
    if let (&Method::PUT, Some(members)) = (method, body.as_object_mut()) {
        let id = path.rsplit('/').next().and_then(|id| id.parse().ok());
        let post = posts::Entity::find_by_id(id.unwrap_or(0_i64))
            .one(&ctx.db)
            .await
            .expect("read the post");
        let gallery = post
            .as_ref()
            .map(|post| column_addresses(EntityImageFolder::PostImages, &post.images));
        members
            .entry("index_image")
            .or_insert_with(|| address_of(post.as_ref()));
        members
            .entry("images")
            .or_insert_with(|| gallery.unwrap_or_else(|| json!([])));
    }
    send_raw(server, ctx, method, path, Some(user), body.to_string()).await
}

/// The address of the stored image of `post`, or [`IMAGE`] without one.
fn address_of(post: Option<&posts::Model>) -> Value {
    match post.and_then(|post| post.index_image.as_deref()) {
        Some(value) => json!(format!("/storage/posts_images/{value}")),
        None => json!(IMAGE),
    }
}

/// A writer, who holds `edit posts` and not `publish posts` (ADR 0007 §2).
pub(crate) async fn writer(ctx: &AppContext) -> User {
    account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await
}

/// An account whose only grants are `extra`.
pub(super) async fn granted(ctx: &AppContext, email: &str, extra: &[Permission]) -> User {
    account_with(ctx, email, &[], extra, |_| {}).await
}

/// Writes the live labels 900 and 901 and the live author 900, and the label
/// 902 and the author 902 in the trash.
pub(super) const LINKS: &str = "INSERT INTO labels (id, name, color, deleted_at) VALUES \
     (900, 'Hírek', '#123456', NULL), (901, 'Sport', '#123456', NULL), \
     (902, 'Törölt', '#123456', '2026-12-07 08:00+00'); \
     INSERT INTO authors (id, name, deleted_at) VALUES (900, 'Őz szakkör', NULL), \
     (902, 'Törölt szakkör', '2026-12-07 08:00+00')";

/// A valid body with `title`, without labels and author.
pub(super) fn post(title: &str) -> Value {
    linked(title, &json!([]), &Value::Null)
}

/// A valid body with `title`, `label_ids` and `author_id`.
pub(super) fn linked(title: &str, label_ids: &Value, author_id: &Value) -> Value {
    json!({
        "title": title,
        "description": null,
        "date": "2026-10-24",
        "label_ids": label_ids,
        "author_id": author_id,
        "color": "#1E88E5",
        "featured": false,
        "published": false,
    })
}

/// A valid body of a post by the author 900 with the two flags.
pub(super) fn flagged(title: &str, published: bool, featured: bool) -> Value {
    let mut body = linked(title, &json!([]), &json!(900));
    body["published"] = json!(published);
    body["featured"] = json!(featured);
    body
}

/// Creates a post through the API as `user` and returns its id.
pub(super) async fn create(server: &TestServer, ctx: &AppContext, user: &User, title: &str) -> i64 {
    let response = send(server, ctx, &Method::POST, LIST, user, &post(title)).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{title}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// Runs `sql`, for the rows and columns that no route writes yet.
pub(super) async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The number of posts, links to labels, revisions and activity entries.
pub(super) async fn totals(ctx: &AppContext) -> [i64; 4] {
    let mut counts = [0; 4];
    for (total, table) in
        counts
            .iter_mut()
            .zip(["posts", "post_labels", "revisions", "activity_log"])
    {
        let sql = format!("SELECT count(*) FROM {table}");
        *total = ctx
            .db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .expect(table)
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
    }
    counts
}

/// The stored post `id`.
pub(super) async fn stored(ctx: &AppContext, id: i64) -> posts::Model {
    posts::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the post")
        .expect("the post exists")
}

/// The revisions of post `id` and its activity entries, oldest first.
pub(super) async fn history(
    ctx: &AppContext,
    id: i64,
) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("posts"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "posts", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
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
async fn edit_posts_writes_drafts_and_nobody_else_gets_past_the_guard() {
    // ADR 0007 §4, §5: the guard answers before the handler reads the body.
    with_server(|server, ctx| async move {
        let accounts = [
            writer(&ctx).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await,
        ];
        let mut id = 0;
        for user in &accounts {
            id = create(&server, &ctx, user, "Hír").await;
            let path = format!("{LIST}/{id}");
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &post("Más")).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }

        let before = totals(&ctx).await;
        let others = [Permission::PublishPosts, Permission::EditAuthors];
        let refused = [
            granted(&ctx, "kozzetetel@example.test", &others).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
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
                for body in [post("Tilos").to_string(), "not JSON".to_owned()] {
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
async fn a_create_answers_201_with_a_trimmed_draft_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        write(&ctx, LINKS).await;
        // A label that is there twice counts once, and the order not at all.
        let body = json!({
            "title": " \u{feff}Őszi hír \n",
            "description": "\tElső sor\n\nMásodik sor  ",
            "date": "2026-10-24",
            "label_ids": [901, 900, 901],
            "author_id": 900,
            "color": " #1e88E5 ",
            "featured": false,
            "published": false,
        });
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = response.json::<Value>();
        let id = saved["id"].as_i64().expect("an id");
        let post = stored(&ctx, id).await;
        // No preview token: whoever holds it reads the draft (ADR 0018 §1.5).
        assert_eq!(
            unversioned(saved.clone()),
            json!({
                "id": id,
                "title": "Őszi hír",
                "description": "Első sor\n\nMásodik sor",
                "color": "#1e88E5",
                "index_image": address_of(Some(&post)),
                "images": [],
                "label_ids": [900, 901],
                "author_id": 900,
                "author_name": "Őz szakkör",
                "featured": false,
                "date": "2026-10-24",
                "published": false,
            })
        );

        // ADR 0010 point 2: the Budapest midnight of the day.
        assert_eq!(
            post.date.map(|date| date.to_utc()),
            Some("2026-10-23T22:00:00Z".parse().expect("an instant"))
        );
        // POS-H09: 32 letters and digits.
        assert_eq!(post.preview_token.len(), 32);
        assert!(
            post.preview_token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric()),
            "{}",
            post.preview_token
        );
        assert_eq!(
            (post.created_by, post.updated_by, post.deleted_at),
            (Some(user.id), Some(user.id), None)
        );
        assert_eq!(post.created_at, post.updated_at);

        let (revisions, entries) = history(&ctx, id).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!((revision.revision_no, revision.schema_version), (1, 2));
        assert_eq!(revision.reason(), Ok(Reason::Create));
        assert_eq!(revision.created_by, Some(user.id));
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Őszi hír",
                "description": "Első sor\n\nMásodik sor",
                "date": "2026-10-24",
                "label_ids": [900, 901],
                "author_id": 900,
                "color": "#1e88E5",
                "index_image": post.index_image,
                "images": [],
                "featured": false,
                "published": false,
                "content": null,
            })
        );
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(user.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.label.as_deref(), Some("Őszi hír"));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        assert_eq!(revision.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_with_the_author_and_keeps_the_token() {
    with_server(|server, ctx| async move {
        let author = writer(&ctx).await;
        let editor = account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        let id = create(&server, &ctx, &author, "Hír").await;
        // An undated draft with an author, as the legacy import brings them.
        write(
            &ctx,
            "INSERT INTO authors (id, name) VALUES (900, 'Őz szakkör'); \
             UPDATE posts SET author_id = 900, date = NULL",
        )
        .await;
        let created = stored(&ctx, id).await;
        let path = format!("{LIST}/{id}");
        let body = json!({
            "title": "Téli hír",
            "description": "  ",
            "date": "2026-12-01",
            "label_ids": [],
            "author_id": 900,
            "color": "#FDD835",
            "featured": false,
            "published": false,
        });
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let expected = json!({
            "id": id,
            "title": "Téli hír",
            "description": null,
            "color": "#FDD835",
            "index_image": address_of(Some(&created)),
            "images": [],
            "label_ids": [],
            "author_id": 900,
            "author_name": "Őz szakkör",
            "featured": false,
            "date": "2026-12-01",
            "published": false,
        });
        assert_eq!(unversioned(response.json::<Value>()), expected);
        let read = call(&server, &ctx, Method::GET, &path, Some(&editor)).await;
        assert_eq!(unversioned(read.json::<Value>()), expected);

        let saved = stored(&ctx, id).await;
        assert_eq!(saved.preview_token, created.preview_token);
        assert_eq!(
            (saved.created_by, saved.created_at, saved.updated_by),
            (Some(author.id), created.created_at, Some(editor.id))
        );
        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        assert_eq!(revision.created_at, saved.updated_at);
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.label.as_deref(), Some("Téli hír"));
        // The names of the changed fields, never their values. The author was
        // set behind the revisions' back, so this save is the first with it.
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["author_id", "color", "date", "title"] }))
        );
        assert_eq!(entry.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn the_form_starts_with_today_in_budapest_by_the_app_clock() {
    // ADR 0018 §1.3, ADR 0010 point 7. In UTC the day changes an hour later in
    // winter and two in summer.
    let at = |instant: &str| instant.parse().expect("an instant");
    with_server_at(
        at("2026-07-14T21:59:59Z"),
        |server, ctx, clock| async move {
            let user = granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await;
            for (now, day) in [
                ("2026-07-14T21:59:59Z", "2026-07-14"),
                ("2026-07-14T22:00:00Z", "2026-07-15"),
                ("2026-12-31T22:59:59Z", "2026-12-31"),
                ("2026-12-31T23:00:00Z", "2027-01-01"),
            ] {
                clock.set(at(now));
                let response = call(&server, &ctx, Method::GET, DEFAULTS, Some(&user)).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{now}");
                assert_eq!(response.header("cache-control"), "no-store", "{now}");
                assert_eq!(response.json::<Value>(), json!({ "date": day }), "{now}");
            }

            let other = granted(&ctx, "cimkek@example.test", &[Permission::EditLabels]).await;
            for (user, status, code) in [
                (Some(&other), StatusCode::FORBIDDEN, "forbidden"),
                (None, StatusCode::UNAUTHORIZED, "unauthorized"),
            ] {
                assert_envelope(
                    &call(&server, &ctx, Method::GET, DEFAULTS, user).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    code,
                );
            }
        },
    )
    .await;
}

#[tokio::test]
async fn opening_a_form_writes_nothing() {
    // POS-H09, ADR 0018 §1.5: backend1 made a token when a form was opened.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        write(&ctx, "UPDATE posts SET date = NULL").await;
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        for path in [
            LIST.to_owned(),
            DEFAULTS.to_owned(),
            format!("{LIST}/{id}"),
            format!("{LIST}/{id}/revisions"),
            format!("{LIST}/{id}/activity"),
        ] {
            let read = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
            assert_eq!(read.status_code(), StatusCode::OK, "{path}");
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);
    })
    .await;
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let before = totals(&ctx).await;
        let required = || ("field_required", json!({}));
        let too_long = |max: usize| ("field_too_long", json!({ "max": max }));
        let no_date = || ("post.date_required", json!({}));
        let no_day = || ("field_invalid_day", json!({"max_year": 2099}));
        for (member, value, (code, params)) in [
            ("title", json!(""), required()),
            ("title", json!(" \u{a0}"), required()),
            ("title", json!("ő".repeat(256)), too_long(255)),
            (
                "title",
                json!("Hí\0r"),
                ("field_invalid_character", json!({})),
            ),
            ("description", json!("ű".repeat(1025)), too_long(1024)),
            ("date", Value::Null, no_date()),
            ("date", json!("2100-01-01"), no_day()),
            // The clocks skipped its midnight.
            ("date", json!("1981-03-29"), no_day()),
            ("color", json!(" "), required()),
            ("color", json!("kék"), ("field_invalid_color", json!({}))),
        ] {
            let mut body = post("Hír");
            body[member] = value;
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
                // Checked before the post is looked up.
                (Method::PUT, format!("{LIST}/999999")),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(member),
                    &params,
                    &format!("{method} {path} {member} {code}"),
                );
            }
        }
        // A left-out date is a missing one, also for an undated draft.
        write(&ctx, "UPDATE posts SET date = NULL").await;
        let mut body = post("Hír");
        body.as_object_mut().expect("an object").remove("date");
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
            StatusCode::UNPROCESSABLE_ENTITY,
            "post.date_required",
            &json!("date"),
            &json!({}),
            "a left-out date",
        );
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_label_or_an_author_that_is_missing_or_trashed_is_a_422_and_writes_nothing() {
    // POS-H11: backend1 took any id.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        write(&ctx, LINKS).await;
        let body = linked("Hír", &json!([900]), &json!(900));
        let created = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(created.status_code(), StatusCode::CREATED);
        let id = created.json::<Value>()["id"].as_i64().expect("an id");
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        for (label_ids, author_id, field) in [
            (json!([900, 902]), json!(900), "label_ids"),
            (json!([999_999]), Value::Null, "label_ids"),
            (json!([0]), Value::Null, "label_ids"),
            (json!([]), json!(902), "author_id"),
            (json!([901]), json!(-1), "author_id"),
        ] {
            let body = linked("Más", &label_ids, &author_id);
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "field_unavailable_record",
                    &json!(field),
                    &json!({}),
                    &format!("{method} {body}"),
                );
            }
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);
    })
    .await;
}

#[tokio::test]
async fn more_ids_than_postgresql_takes_parameters_are_refused_like_one() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let ids: Vec<i64> = (1..=70_000).collect();
        let body = linked("Hír", &json!(ids), &Value::Null);
        assert_envelope(
            &send(&server, &ctx, &Method::POST, LIST, &user, &body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "field_unavailable_record",
            &json!("label_ids"),
            &json!({}),
            "70,000 labels",
        );
    })
    .await;
}

#[tokio::test]
async fn a_labels_only_edit_is_a_save_of_the_post_and_a_revert_brings_the_labels_back() {
    // POS-H16: the row, the revision and the entry follow the labels.
    with_server(|server, ctx| async move {
        let author = writer(&ctx).await;
        let editor = account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        write(&ctx, LINKS).await;
        let body = linked("Hír", &json!([900]), &json!(900));
        let created = send(&server, &ctx, &Method::POST, LIST, &author, &body).await;
        let id = created.json::<Value>()["id"].as_i64().expect("an id");
        let before = stored(&ctx, id).await;
        let path = format!("{LIST}/{id}");

        let body = linked("Hír", &json!([901]), &json!(900));
        let edited = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(edited.status_code(), StatusCode::OK);
        assert_eq!(edited.json::<Value>()["label_ids"], json!([901]));
        let after = stored(&ctx, id).await;
        assert!(after.updated_at > before.updated_at);
        assert_eq!(after.updated_by, Some(editor.id));

        // The revision's label went to the trash meanwhile: a revert asks for
        // a label that the post no longer has.
        let mut revert = linked("Hír", &json!([900]), &json!(900));
        revert["revert_of"] = json!(1);
        write(
            &ctx,
            "UPDATE labels SET deleted_at = CURRENT_TIMESTAMP WHERE id = 900",
        )
        .await;
        assert_envelope(
            &send(&server, &ctx, &Method::PUT, &path, &editor, &revert).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "field_unavailable_record",
            &json!("label_ids"),
            &json!({}),
            "a trashed label",
        );
        write(&ctx, "UPDATE labels SET deleted_at = NULL WHERE id = 900").await;
        let reverted = send(&server, &ctx, &Method::PUT, &path, &editor, &revert).await;
        assert_eq!(reverted.status_code(), StatusCode::OK);
        assert_eq!(reverted.json::<Value>()["label_ids"], json!([900]));

        let (revisions, entries) = history(&ctx, id).await;
        let held: Vec<_> = revisions
            .iter()
            .map(|revision| &revision.snapshot["label_ids"])
            .collect();
        assert_eq!(held, [&json!([900]), &json!([901]), &json!([900])]);
        let details: Vec<_> = entries.iter().skip(1).map(|entry| &entry.details).collect();
        assert_eq!(
            details,
            [
                &Some(json!({ CHANGED_FIELDS_KEY: ["label_ids"] })),
                &Some(json!({ CHANGED_FIELDS_KEY: ["label_ids"], REVERT_OF_KEY: 1 })),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_refused_activity_entry_takes_the_row_and_its_labels_back() {
    // SHR-11: one transaction. backend1 wrote the labels after the row.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        write(&ctx, LINKS).await;
        let body = linked("Hír", &json!([900]), &json!(900));
        let created = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        let id = created.json::<Value>()["id"].as_i64().expect("an id");
        let path = format!("{LIST}/{id}");
        let read = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
        let before = (totals(&ctx).await, read.json::<Value>());
        write(
            &ctx,
            "CREATE FUNCTION refuse_entry() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'refused by the test'; END $$; \
             CREATE TRIGGER refuse_entry BEFORE INSERT ON activity_log FOR EACH ROW \
             EXECUTE FUNCTION refuse_entry()",
        )
        .await;
        let body = linked("Más", &json!([901]), &Value::Null);
        for (method, path) in [(Method::POST, LIST), (Method::PUT, path.as_str())] {
            let response = send(&server, &ctx, &method, path, &user, &body).await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{method}"
            );
        }
        let read = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
        assert_eq!((totals(&ctx).await, read.json::<Value>()), before);
    })
    .await;
}

#[tokio::test]
async fn the_texts_are_accepted_up_to_their_limit_counted_in_characters() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let (title, description) = ("Ő".repeat(255), "ű".repeat(1024));
        let mut body = post(&format!(" {title} "));
        body["description"] = json!(format!("{description}\n"));
        for (method, path, status) in [
            (Method::POST, LIST.to_owned(), StatusCode::CREATED),
            (Method::PUT, format!("{LIST}/{id}"), StatusCode::OK),
        ] {
            let response = send(&server, &ctx, &method, &path, &user, &body).await;
            assert_eq!(response.status_code(), status, "{method}");
            let saved = response.json::<Value>();
            assert_eq!(saved["title"], json!(title), "{method}");
            assert_eq!(saved["description"], json!(description), "{method}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_description_without_text_is_stored_as_null() {
    // SHR-09: left out, null, empty and white space only are all "none".
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let mut described = post("Hír");
        described["description"] = json!("Leírás");
        let mut left_out = post("Hír");
        left_out
            .as_object_mut()
            .expect("an object")
            .remove("description");
        let with = |description: Value| {
            let mut body = post("Hír");
            body["description"] = description;
            body
        };
        for body in [
            left_out,
            with(Value::Null),
            with(json!("")),
            with(json!(" \t\r\n\u{a0}\u{feff}")),
        ] {
            let created = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
            assert_eq!(created.status_code(), StatusCode::CREATED, "{body}");
            let created = created.json::<Value>();
            assert_eq!(created["description"], Value::Null, "{body}");
            let id = created["id"].as_i64().expect("an id");
            assert_eq!(stored(&ctx, id).await.description, None, "{body}");

            // An edit clears a stored one.
            let path = format!("{LIST}/{id}");
            let filled = send(&server, &ctx, &Method::PUT, &path, &user, &described).await;
            assert_eq!(filled.json::<Value>()["description"], json!("Leírás"));
            let cleared = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
            assert_eq!(cleared.status_code(), StatusCode::OK, "{body}");
            assert_eq!(
                cleared.json::<Value>()["description"],
                Value::Null,
                "{body}"
            );
            assert_eq!(stored(&ctx, id).await.description, None, "{body}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_post_request_is_refused_whole() {
    // SHR-10: nobody chooses a post's token or its id.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        let mut bodies = vec![json!([
            "Hír",
            null,
            "2026-10-24",
            [],
            null,
            "#1E88E5",
            false,
            false
        ])];
        // The labels, the author and the flags too: left out, they would come
        // off the post.
        for member in [
            "title",
            "label_ids",
            "author_id",
            "color",
            "featured",
            "published",
        ] {
            let mut body = post("Hír");
            body.as_object_mut().expect("an object").remove(member);
            bodies.push(body);
        }
        for (member, value) in [
            ("published", Value::Null),
            ("featured", json!("true")),
            ("index_image", json!(["index/0f1e.jpg"])),
            ("preview_token", json!("titok")),
            ("author_name", Value::Null),
            ("id", json!(id)),
            ("date", json!("")),
            ("date", json!("2026. 10. 24.")),
            ("date", json!("2026-10-24T00:00:00Z")),
            ("label_ids", Value::Null),
            ("label_ids", json!(["900"])),
            ("author_id", json!("900")),
        ] {
            let mut body = post("Hír");
            body[member] = value;
            bodies.push(body);
        }
        let edit = format!("{LIST}/{id}");
        let routes = [(Method::POST, LIST), (Method::PUT, edit.as_str())];
        for body in &bodies {
            for (method, path) in &routes {
                assert_envelope(
                    &send(&server, &ctx, method, path, &user, body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_body",
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {body}"),
                );
            }
        }
        // Above the admin API's 4 MiB JSON limit (ADR 0023 §5).
        let head = r#"{"title":"Hír""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        let mut with_image = post("Hír");
        with_image["index_image"] = json!(IMAGE);
        let mut with_gallery = post("Hír");
        with_gallery["images"] = json!([]);
        for (routes, body, (status, code)) in [
            (&routes[..], r#"{"title":"#.to_owned(), invalid),
            (&routes, oversized, too_large),
            // A new post's images are files, and an edit always names them all.
            (&routes, with_image.to_string(), invalid),
            (&routes, with_gallery.to_string(), invalid),
            (&routes[1..], post("Hír").to_string(), invalid),
        ] {
            for (method, path) in routes {
                assert_envelope(
                    &send_raw(&server, &ctx, method, path, Some(&user), body.clone()).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {body:.80}"),
                );
            }
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);
    })
    .await;
}

/// One save of the table of ADR 0018 §1.2: what the post is, what the save
/// makes it, and the code a writer gets, `None` for a save that every editor
/// may make. A flag pair is (published, featured).
struct LockCase {
    /// The save, as the ADR's table names it.
    row: &'static str,
    /// The stored flags, `None` for a create.
    stored: Option<(bool, bool)>,
    /// The submitted flags.
    submitted: (bool, bool),
    /// The revision that the save says it was loaded from.
    revert_of: Option<i32>,
    /// What a writer is refused with.
    writer: Option<&'static str>,
}

/// The rows of ADR 0018 §1.2 that have a route: the trash and the preview
/// link bring theirs.
const LOCK_CASES: &[LockCase] = {
    const LOCKED: Option<&str> = Some("post.published_locked");
    const FEATURED: Option<&str> = Some("post.featured_requires_publish");
    const fn case(
        row: &'static str,
        stored: Option<(bool, bool)>,
        submitted: (bool, bool),
        revert_of: Option<i32>,
        writer: Option<&'static str>,
    ) -> LockCase {
        LockCase {
            row,
            stored,
            submitted,
            revert_of,
            writer,
        }
    }
    const DRAFT: (bool, bool) = (false, false);
    const FEATURED_DRAFT: (bool, bool) = (false, true);
    const PUBLISHED: (bool, bool) = (true, false);
    const BOTH: (bool, bool) = (true, true);
    &[
        case("create a draft", None, DRAFT, None, None),
        case("edit a draft", Some(DRAFT), DRAFT, None, None),
        case(
            "edit a featured draft",
            Some(FEATURED_DRAFT),
            FEATURED_DRAFT,
            None,
            None,
        ),
        case("revert a draft", Some(DRAFT), DRAFT, Some(1), None),
        case("publish", Some(DRAFT), PUBLISHED, None, LOCKED),
        case(
            "publish with a revert",
            Some(DRAFT),
            PUBLISHED,
            Some(1),
            LOCKED,
        ),
        case("unpublish", Some(PUBLISHED), DRAFT, None, LOCKED),
        case(
            "edit a published post",
            Some(PUBLISHED),
            PUBLISHED,
            None,
            LOCKED,
        ),
        case(
            "revert a published post",
            Some(PUBLISHED),
            PUBLISHED,
            Some(1),
            LOCKED,
        ),
        case(
            "create a featured draft",
            None,
            FEATURED_DRAFT,
            None,
            FEATURED,
        ),
        case(
            "feature a draft",
            Some(DRAFT),
            FEATURED_DRAFT,
            None,
            FEATURED,
        ),
        case(
            "no longer feature a draft",
            Some(FEATURED_DRAFT),
            DRAFT,
            None,
            FEATURED,
        ),
        case(
            "feature a published post",
            Some(PUBLISHED),
            BOTH,
            None,
            LOCKED,
        ),
    ]
};

#[tokio::test]
async fn the_writer_lock_answers_each_row_and_role_of_adr_0018() {
    with_server(|server, ctx| async move {
        let writer = writer(&ctx).await;
        let id = create(&server, &ctx, &writer, "Hír").await;
        // The author that a published post needs.
        write(&ctx, PUBLISH).await;
        let both = [Permission::EditPosts, Permission::PublishPosts];
        let publish = [Permission::PublishPosts];
        let accounts = [
            (writer, false),
            (
                granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await,
                false,
            ),
            (
                account_with(&ctx, "iro2@example.test", &[Role::Writer], &publish, |_| {}).await,
                true,
            ),
            (granted(&ctx, "kozzetevo@example.test", &both).await, true),
            (
                account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
                true,
            ),
            (
                account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
                true,
            ),
        ];
        for (user, may_publish) in &accounts {
            for case in LOCK_CASES {
                let name = format!("{:?}: {}", user.email, case.row);
                let (published, featured) = case.stored.unwrap_or_default();
                write(
                    &ctx,
                    &format!(
                        "UPDATE posts SET published = {published}, featured = {featured}, \
                         title = 'Hír' WHERE id = {id}"
                    ),
                )
                .await;
                let before = (totals(&ctx).await, stored(&ctx, id).await);
                let mut body = flagged("Más", case.submitted.0, case.submitted.1);
                if let Some(revision) = case.revert_of {
                    body["revert_of"] = json!(revision);
                }
                let (method, path, success) = match case.stored {
                    None => (Method::POST, LIST.to_owned(), StatusCode::CREATED),
                    Some(_) => (Method::PUT, format!("{LIST}/{id}"), StatusCode::OK),
                };
                let response = send(&server, &ctx, &method, &path, user, &body).await;
                if let Some(code) = case.writer.filter(|_| !may_publish) {
                    assert_envelope(
                        &response,
                        StatusCode::FORBIDDEN,
                        code,
                        &Value::Null,
                        &json!({}),
                        &name,
                    );
                    let after = (totals(&ctx).await, stored(&ctx, id).await);
                    assert_eq!(after, before, "{name}: a refused write writes nothing");
                } else {
                    assert_eq!(response.status_code(), success, "{name}");
                    let saved = response.json::<Value>();
                    assert_eq!(saved["title"], json!("Más"), "{name}");
                    assert_eq!(
                        (&saved["published"], &saved["featured"]),
                        (&body["published"], &body["featured"]),
                        "{name}"
                    );
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_published_post_needs_a_live_author() {
    // ADR 0018 §1.3: a 422 on the field, never a 500 of the table's CHECK.
    with_server(|server, ctx| async move {
        let writer = writer(&ctx).await;
        let editor = account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        write(&ctx, LINKS).await;
        let id = create(&server, &ctx, &writer, "Hír").await;
        let path = format!("{LIST}/{id}");
        let published_by = |author_id: Value| {
            let mut body = flagged("Más", true, false);
            body["author_id"] = author_id;
            body
        };
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        for author_id in [Value::Null, json!(902), json!(999_999)] {
            let body = published_by(author_id);
            for (method, path) in [(Method::POST, LIST), (Method::PUT, path.as_str())] {
                let case = format!("{method} {body}");
                assert_envelope(
                    &send(&server, &ctx, &method, path, &editor, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "post.author_required",
                    &json!("author_id"),
                    &json!({}),
                    &case,
                );
                // A writer learns that the post is not theirs to publish.
                assert_envelope(
                    &send(&server, &ctx, &method, path, &writer, &body).await,
                    StatusCode::FORBIDDEN,
                    "post.published_locked",
                    &Value::Null,
                    &json!({}),
                    &case,
                );
            }
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);

        // A label that cannot be used is named before the author: the order
        // of the form.
        let mut body = published_by(Value::Null);
        body["label_ids"] = json!([902]);
        assert_envelope(
            &send(&server, &ctx, &Method::PUT, &path, &editor, &body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "field_unavailable_record",
            &json!("label_ids"),
            &json!({}),
            "a trashed label",
        );

        // A published post asks for one on every save, not only when it is
        // published; as a draft it may lose its author.
        write(&ctx, "UPDATE posts SET published = true, author_id = 900").await;
        assert_envelope(
            &send(
                &server,
                &ctx,
                &Method::PUT,
                &path,
                &editor,
                &published_by(Value::Null),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "post.author_required",
            &json!("author_id"),
            &json!({}),
            "a published post loses its author",
        );
        let draft = send(&server, &ctx, &Method::PUT, &path, &editor, &post("Más")).await;
        assert_eq!(draft.status_code(), StatusCode::OK);
        assert_eq!(draft.json::<Value>()["author_id"], Value::Null);
    })
    .await;
}

#[tokio::test]
async fn publishing_and_unpublishing_write_an_entry_of_their_own() {
    // The save's entry, then the `publish` or `unpublish` one. ADR 0011 §5
    // names the actions only; two entries are the reading of `models::posts`.
    with_server(|server, ctx| async move {
        let editor = account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        write(&ctx, LINKS).await;
        let body = linked("Hír", &json!([]), &json!(900));
        let created = send(&server, &ctx, &Method::POST, LIST, &editor, &body).await;
        let id = created.json::<Value>()["id"].as_i64().expect("an id");
        let path = format!("{LIST}/{id}");

        // What each save submits, and the actions of the entries it writes.
        let mut unpublish = flagged("Közzétett hír", false, true);
        unpublish["revert_of"] = json!(1);
        let saves = [
            (
                flagged("Hír", true, false),
                vec![Action::Update, Action::Publish],
            ),
            (flagged("Közzétett hír", true, true), vec![Action::Update]),
            (unpublish, vec![Action::Revert, Action::Unpublish]),
            (flagged("Piszkozat", false, true), vec![Action::Update]),
        ];
        let mut seen = 1;
        for (body, actions) in saves {
            let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{body}");
            let (revisions, entries) = history(&ctx, id).await;
            let written = &entries[seen..];
            seen = entries.len();
            assert_eq!(
                written
                    .iter()
                    .map(|entry| entry.action().expect("an action"))
                    .collect::<Vec<_>>(),
                actions,
                "{body}"
            );
            let revision = revisions.last().expect("a revision");
            assert_eq!(revision.snapshot["published"], body["published"], "{body}");
            assert_eq!(revision.snapshot["featured"], body["featured"], "{body}");
            for entry in written {
                assert_eq!(entry.actor(), Ok(Actor::User(editor.id)), "{body}");
                assert_eq!(entry.revision_id, Some(revision.id), "{body}");
                assert_eq!(entry.label.as_deref(), body["title"].as_str(), "{body}");
                assert_eq!(entry.request_id, Some(request_id(&response)), "{body}");
            }
            // Only the save's own entry lists the changed fields.
            assert!(written[0].details.is_some(), "{body}");
            assert!(
                written[1..].iter().all(|entry| entry.details.is_none()),
                "{body}"
            );
        }

        // One transaction (SHR-11): a refused second entry takes the save
        // back.
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        write(
            &ctx,
            "CREATE FUNCTION refuse_publish() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'refused by the test'; END $$; \
             CREATE TRIGGER refuse_publish BEFORE INSERT ON activity_log FOR EACH ROW \
             WHEN (NEW.action = 'publish') EXECUTE FUNCTION refuse_publish()",
        )
        .await;
        let body = flagged("Hír", true, true);
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_waited_for_a_publish_is_refused() {
    // ADR 0018 §1.2: the handler decides on the locked row, so a draft that is
    // published while the edit is under way is a published post.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let before = totals(&ctx).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let publish = pool.begin().await.expect("begin");
            publish.execute_unprepared(PUBLISH).await.expect("publish");
            let path = format!("{LIST}/{id}");
            let body = post("Más");
            let (response, ()) = tokio::join!(
                send(&server, &ctx, &Method::PUT, &path, &user, &body),
                commit_once_one_waits(&ctx.db, publish)
            );
            assert_envelope(
                &response,
                StatusCode::FORBIDDEN,
                "post.published_locked",
                &Value::Null,
                &json!({}),
                "published meanwhile",
            );
            let after = stored(&ctx, id).await;
            assert_eq!((after.title.as_str(), after.published), ("Hír", true));
            assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_post_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let trashed = create(&server, &ctx, &user, "Lomtár").await.to_string();
        write(&ctx, "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP").await;
        let before = totals(&ctx).await;
        let mut valid = post("Új cím");
        valid["index_image"] = json!(IMAGE);
        valid["images"] = json!([]);
        // With a version: the body is read before the record (ADR 0064).
        valid["version"] = json!(NO_RECORD_VERSION);
        let valid = valid.to_string();
        for (id, body) in [
            (trashed.as_str(), valid.as_str()),
            ("999999", &valid),
            ("0", &valid),
            ("abc", &valid),
            ("9007199254740992", &valid),
            ("%FF", &valid),
            // An id that names no post answers before the body is read.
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
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_post_has() {
    // ADR 0011 §4, "Revert": the same save, with another reason.
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        let edited = send(&server, &ctx, &Method::PUT, &path, &user, &post("Más")).await;
        assert_eq!(edited.status_code(), StatusCode::OK);
        let mut body = post("Hír");
        body["revert_of"] = json!(1);
        let reverted = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(reverted.status_code(), StatusCode::OK);
        let (revisions, entries) = history(&ctx, id).await;
        let reasons: Vec<_> = revisions.iter().map(revisions::Model::reason).collect();
        assert_eq!(
            reasons,
            [Ok(Reason::Create), Ok(Reason::Update), Ok(Reason::Revert)]
        );
        assert_eq!(
            entries.last().expect("an entry").details,
            Some(json!({ CHANGED_FIELDS_KEY: ["title"], REVERT_OF_KEY: 1 }))
        );

        let before = totals(&ctx).await;
        for (method, path, revert_of, code, field) in [
            (
                Method::PUT,
                path.as_str(),
                4,
                "invalid_revert_of",
                json!("revert_of"),
            ),
            // A new post has nothing to go back to.
            (Method::POST, LIST, 1, "invalid_body", Value::Null),
        ] {
            body["revert_of"] = json!(revert_of);
            assert_envelope(
                &send(&server, &ctx, &method, path, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &field,
                &json!({}),
                &format!("{method} {revert_of}"),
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
async fn a_posts_history_is_read_with_edit_posts_only_and_names_purged_rows() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let live = create(&server, &ctx, &editor, "Hír").await;
        let trashed = create(&server, &ctx, &editor, "Lomtár").await;
        write(
            &ctx,
            &format!(
                "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}; \
                 {LINKS}"
            ),
        )
        .await;
        let others = [
            &granted(&ctx, "kozzetetel@example.test", &[Permission::PublishPosts]).await,
            &granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await,
        ];
        assert_history_routes(&server, &ctx, LIST, &editor, &others, live, trashed).await;

        // Revision 2 has both labels, and then one is purged.
        let path = format!("{LIST}/{live}");
        let body = linked("Hír", &json!([900, 901]), &Value::Null);
        let saved = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        write(&ctx, "DELETE FROM labels WHERE id = 901").await;
        let image = stored(&ctx, live).await;
        let path = format!("{path}/revisions/2");
        let revision = call(&server, &ctx, Method::GET, &path, Some(&editor)).await;
        let field = |name: &str, value: Value, purged: Value| {
            json!({"name": name, "value": value, "purged_ids": purged})
        };
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                field("title", json!("Hír"), json!([])),
                field("description", Value::Null, json!([])),
                field("date", json!("2026-10-24"), json!([])),
                field("label_ids", json!([900, 901]), json!([901])),
                field("author_id", Value::Null, json!([])),
                field("color", json!("#1E88E5"), json!([])),
                field("index_image", address_of(Some(&image)), json!([])),
                field("images", json!([]), json!([])),
                field("featured", json!(false), json!([])),
                field("published", json!(false), json!([])),
                // A post that never had a body: its display copy is none.
                field("content", Value::Null, json!([])),
            ])
        );
    })
    .await;
}
