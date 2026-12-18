//! The partner banners in the admin API, but the move (parity NEW-02,
//! SHR-09, SHR-10, SHR-12, SHR-13; ADR 0007 §4, ADR 0011 §2-§8, ADR 0015 §3,
//! ADR 0019 §5, ADR 0056, ADR 0064, ADR 0082): `GET /api/admin/banners`,
//! `GET`, `POST` and `PUT` of one banner, its history and its trash.
//!
//! Who may call them: `edit banners` only, which no role but `admin` holds;
//! `manage media`, the image picker's permission, gets `403` like any other
//! account without it, and nobody without a session gets past `401`, before
//! the body is read; the purge asks for the `admin` role. What the list
//! answers: the live banners by position, the place on the home page, with
//! the image's address on the admin's host, searched over the texts and the
//! image's path. What a write answers: the saved banner (`201` for a create,
//! last in the list, `200` for an edit, in its place), with its revision and
//! its one activity entry, labelled with the alternative text; `422
//! invalid_body` for a body that is not the request, a missing height or a
//! position among them; a `422` on the first field that breaks a rule, with
//! the codes of the admin's Hungarian messages; `409 record_changed` for an
//! edit based on an old version; and `404` for a banner that is missing, in
//! the trash or unnamable. A refused write writes nothing. The trash routes
//! pass the shared checks (`assert_trash_routes`), a delete closes its gap
//! and a restore puts the banner last; the bulk delete and its undo take the
//! list's selected banners one by one (ADR 0056). The move is
//! `admin_banners_move.rs`'s.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and banner is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::Action,
        authz::{Permission, Role},
        banners::BannerRevision,
        revision::Reason,
    },
    models::{activity_log, banners, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{
    admin_probe::account_with,
    history::assert_history_routes,
    trash::{assert_trash_routes, call, post_json},
    with_server,
};

/// The list route, where a create posts.
pub(super) const LIST: &str = "/api/admin/banners";

/// An account with `edit banners` as its only grant.
pub(super) async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "bannerek@example.test", &[Permission::EditBanners]).await
}

/// A save body of `alt` that links `link`, with a library image, the
/// natural height and shown.
pub(super) fn banner(alt: &str, link: &str) -> Value {
    json!({
        "image": "uploads/partnerek/logó.png",
        "alt": alt,
        "link": link,
        "height": null,
        "visible": true,
    })
}

/// Creates a banner through the API as `user` and returns its answer.
pub(super) async fn create(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    body: &Value,
) -> Value {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()
}

/// Creates a banner of `alt` through the API as `user` and returns its id.
pub(super) async fn create_named(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    alt: &str,
) -> i64 {
    id_of(&create(server, ctx, user, &banner(alt, "/pages/partner")).await)
}

/// The id of a banner answer.
pub(super) fn id_of(banner: &Value) -> i64 {
    banner["id"].as_i64().expect("an id")
}

/// What the scalar query `sql` answers.
pub(super) async fn count(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// The number of revisions and activity entries, and every banner by id,
/// trashed ones and audit columns included: what a refused request must
/// leave as it was.
pub(super) async fn snapshot(ctx: &AppContext) -> (i64, i64, Vec<banners::Model>) {
    (
        count(ctx, "SELECT count(*) FROM revisions").await,
        count(ctx, "SELECT count(*) FROM activity_log").await,
        banners::Entity::find()
            .order_by_asc(banners::Column::Id)
            .all(&ctx.db)
            .await
            .expect("read the banners"),
    )
}

/// The list as `user` reads it with `query`: its status and its body.
async fn list(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
) -> (StatusCode, Value) {
    let path = format!("{LIST}?{query}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(response.header("cache-control"), "no-store", "{path}");
    (response.status_code(), response.json::<Value>())
}

/// The ids and positions of a list answer, in its order.
fn ids_and_positions(answer: &Value) -> Vec<(i64, i64)> {
    answer["data"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|banner| {
            (
                id_of(banner),
                banner["position"].as_i64().expect("a position"),
            )
        })
        .collect()
}

/// The activity entries of banner `id`, oldest first.
async fn entries(ctx: &AppContext, id: i64) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("banners"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
}

#[tokio::test]
async fn every_account_with_edit_banners_may_read_and_write_banners() {
    // ADR 0007 §2: the admin role holds it, no other role does.
    with_server(|server, ctx| async move {
        let accounts = [
            editor(&ctx).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for user in &accounts {
            let created = create(&server, &ctx, user, &banner("Partner", "/")).await;
            let path = format!("{LIST}/{}", id_of(&created));
            let edited = send(
                &server,
                &ctx,
                &Method::PUT,
                &path,
                user,
                &banner("Más", "/"),
            )
            .await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
            for path in [LIST.to_owned(), path] {
                let read = call(&server, &ctx, Method::GET, &path, Some(user)).await;
                assert_eq!(read.status_code(), StatusCode::OK, "{path}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_banners_is_refused_before_the_body_is_read() {
    // ADR 0007 §5: the guard answers before the handler runs. The image
    // picker's `manage media` is not enough (ADR 0007 §4).
    with_server(|server, ctx| async move {
        let id = id_of(&create(&server, &ctx, &editor(&ctx).await, &banner("Partner", "/")).await);
        let before = snapshot(&ctx).await;
        let refused = [
            granted(&ctx, "media@example.test", &[Permission::ManageMedia]).await,
            account_with(
                &ctx,
                "mindenki@example.test",
                &[Role::Writer, Role::Supervisor, Role::Secretary],
                &[],
                |_| {},
            )
            .await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let record = format!("{LIST}/{id}");
        let routes = [
            (Method::GET, LIST.to_owned()),
            (Method::POST, LIST.to_owned()),
            (Method::GET, record.clone()),
            (Method::PUT, record.clone()),
            (Method::DELETE, record.clone()),
            (Method::POST, format!("{record}/restore")),
            (Method::GET, format!("{record}/revisions")),
            (Method::GET, format!("{record}/activity")),
            (Method::POST, format!("{LIST}/delete")),
            (Method::POST, format!("{LIST}/restore")),
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for (method, path) in &routes {
                let body = if *method == Method::GET {
                    String::new()
                } else {
                    "not JSON".to_owned()
                };
                assert_envelope(
                    &send_raw(&server, &ctx, method, path, user, body).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {path} as {:?}", user.map(|user| &user.email)),
                );
            }
        }
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused request writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_comes_by_position_with_each_images_address() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let first = create_named(&server, &ctx, &user, "Zöld iskola").await;
        let second = create_named(&server, &ctx, &user, "Alma alapítvány").await;
        let third = id_of(
            &create(
                &server,
                &ctx,
                &user,
                &json!({
                    "image": "uploads/régi képek/Csillag logó.webp",
                    "alt": "Csillag egyesület",
                    "link": "https://example.org/csillag",
                    "height": 90,
                    "visible": false,
                }),
            )
            .await,
        );
        let (status, answer) = list(&server, &ctx, &user, "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(answer["total"], json!(3));
        assert_eq!(
            ids_and_positions(&answer),
            [(first, 0), (second, 1), (third, 2)]
        );
        let shown = &answer["data"][2];
        assert_eq!(
            shown["image_src"],
            json!("/storage/uploads/r%C3%A9gi%20k%C3%A9pek/Csillag%20log%C3%B3.webp")
        );
        assert_eq!(
            (&shown["height"], &shown["visible"], &shown["link"]),
            (
                &json!(90),
                &json!(false),
                &json!("https://example.org/csillag")
            )
        );
        assert!(shown.get("deleted").is_none(), "{shown}");

        let ids = async |query: &str| ids_and_positions(&list(&server, &ctx, &user, query).await.1);
        assert_eq!(
            ids("sort=alt&order=ASC").await,
            [(second, 1), (third, 2), (first, 0)]
        );
        assert_eq!(ids("q=zold").await, [(first, 0)]);
        assert_eq!(ids("q=example.org").await, [(third, 2)]);
        assert_eq!(ids("q=regi%20kepek").await, [(third, 2)]);
        assert_eq!(ids(&format!("id={second}")).await, [(second, 1)]);
        for query in ["sort=image", "sort=created_at", "perPage=0", "visible=true"] {
            let (status, body) = list(&server, &ctx, &user, query).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}: {body}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_banner_is_read_by_id_and_a_missing_trashed_or_unnamable_one_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &banner("Partner", "/pages/partner")).await;
        let id = id_of(&created);
        let path = format!("{LIST}/{id}");
        let read = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
        assert_eq!(read.status_code(), StatusCode::OK);
        assert_eq!(read.json::<Value>(), created);
        let trashed = create_named(&server, &ctx, &user, "Lomtár").await;
        write(
            &ctx,
            &format!("UPDATE banners SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        for id in [
            trashed.to_string(),
            "999999".to_owned(),
            "0".to_owned(),
            "partner".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &call(
                    &server,
                    &ctx,
                    Method::GET,
                    &format!("{LIST}/{id}"),
                    Some(&user),
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_last_in_the_list_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        create_named(&server, &ctx, &user, "Első").await;
        let body = json!({
            "image": "uploads/partnerek/logó.png",
            "alt": "  Partner iskola ",
            "link": " /pages/partner ",
            "height": 120,
            "visible": false,
        });
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let answer = response.json::<Value>();
        let id = id_of(&answer);
        let stored = banners::Entity::find_by_id(id)
            .one(&ctx.db)
            .await
            .expect("read")
            .expect("the banner");
        assert_eq!(
            answer,
            json!({
                "id": id,
                "image": "uploads/partnerek/logó.png",
                "image_src": "/storage/uploads/partnerek/log%C3%B3.png",
                "alt": "Partner iskola",
                "link": "/pages/partner",
                "height": 120,
                "visible": false,
                "position": 1,
                "version": serde_json::to_value(stored.updated_at.to_utc()).expect("an instant"),
            })
        );
        assert_eq!(
            (stored.created_by, stored.updated_by),
            (Some(user.id), Some(user.id))
        );
        let revisions = revisions::Model::for_record(&ctx.db, "banners", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        let entries = entries(&ctx, id).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].label.as_deref(), Some("Partner iskola"));
        assert_eq!(entries[0].actor_id, Some(user.id));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_in_the_banners_place_and_writes_the_next_revision() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = create_named(&server, &ctx, &user, "Első").await;
        create_named(&server, &ctx, &user, "Második").await;
        let path = format!("{LIST}/{id}");
        let edit = json!({
            "image": "uploads/b.jpeg",
            "alt": "Első partner",
            "link": "https://example.org/",
            "height": 1000,
            "visible": false,
        });
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let answer = response.json::<Value>();
        assert_eq!(
            answer["position"],
            json!(0),
            "an edit never moves the banner"
        );
        assert_eq!(answer["alt"], json!("Első partner"));
        let revisions = revisions::Model::for_record(&ctx.db, "banners", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 2);
        assert_eq!(
            revisions[1].snapshot,
            json!({
                "image": "uploads/b.jpeg",
                "alt": "Első partner",
                "link": "https://example.org/",
                "height": 1000,
                "visible": false,
            })
        );
        let entries = entries(&ctx, id).await;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].action(), Ok(Action::Update));
        assert_eq!(
            entries[1].details,
            Some(json!({"changed_fields": ["alt", "height", "image", "link", "visible"]}))
        );
    })
    .await;
}

/// The field rules of a banner's create and update, each as the field, a
/// value that breaks a rule, the refusal's code and its `params`.
fn field_rules() -> Vec<(&'static str, Value, &'static str, Value)> {
    let range = json!({"min": 1, "max": 1000});
    let none = json!({});
    vec![
        ("image", json!(""), "field_required", none.clone()),
        (
            "image",
            json!("uploads/a\u{0}.png"),
            "field_invalid_character",
            none.clone(),
        ),
        (
            "image",
            json!(format!("uploads/{}.png", "a".repeat(4092))),
            "field_too_long",
            json!({"max": 4096}),
        ),
        (
            "image",
            json!("uploads/dokumentum.pdf"),
            "field_invalid_library_image",
            none.clone(),
        ),
        (
            "image",
            json!("posts_images/a.png"),
            "field_invalid_library_image",
            none.clone(),
        ),
        (
            "image",
            json!("uploads/../a.png"),
            "field_invalid_library_image",
            none.clone(),
        ),
        (
            "image",
            json!("https://example.org/a.png"),
            "field_invalid_library_image",
            none.clone(),
        ),
        (
            "image",
            json!("uploads"),
            "field_invalid_library_image",
            none.clone(),
        ),
        ("alt", json!("   "), "field_required", none.clone()),
        (
            "alt",
            json!("a".repeat(256)),
            "field_too_long",
            json!({"max": 255}),
        ),
        ("link", json!(""), "field_required", none.clone()),
        (
            "link",
            json!(format!("/{}", "a".repeat(2048))),
            "field_too_long",
            json!({"max": 2048}),
        ),
        (
            "link",
            json!("pages/partner"),
            "field_invalid_link",
            none.clone(),
        ),
        (
            "link",
            json!("//example.org"),
            "field_invalid_link",
            none.clone(),
        ),
        (
            "link",
            json!("javascript:alert(1)"),
            "field_invalid_link",
            none.clone(),
        ),
        (
            "link",
            json!("ftp://example.org/"),
            "field_invalid_link",
            none,
        ),
        ("height", json!(0), "field_out_of_range", range.clone()),
        ("height", json!(1001), "field_out_of_range", range.clone()),
        ("height", json!(-5), "field_out_of_range", range.clone()),
        ("height", json!(i64::MAX), "field_out_of_range", range),
    ]
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = create_named(&server, &ctx, &user, "Partner").await;
        let before = snapshot(&ctx).await;
        let valid = banner("Partner", "/pages/partner");
        let mut cases: Vec<(Value, &str, &str, Value)> = field_rules()
            .into_iter()
            .map(|(field, value, code, params)| {
                let mut body = valid.clone();
                body[field] = value;
                (body, field, code, params)
            })
            .collect();
        // The first refused field in the order of the form.
        cases.push((
            json!({"image": "x", "alt": "", "link": "", "height": 0, "visible": true}),
            "image",
            "field_invalid_library_image",
            json!({}),
        ));
        for (body, field, code, params) in cases {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {body}"),
                );
            }
        }
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused write writes nothing"
        );
        // Every text up to its limit, the texts counted in characters. The
        // image's path is 4096 characters, in segments of at most 255 bytes,
        // the media library's limit of a name (`domain::media_paths`).
        let folders = format!("{}/", "a".repeat(255)).repeat(15);
        let longest = json!({
            "image": format!("uploads/{folders}{}.png", "a".repeat(244)),
            "alt": "é".repeat(255),
            "link": format!("/{}", "é".repeat(2047)),
            "height": 1,
            "visible": true,
        });
        create(&server, &ctx, &user, &longest).await;
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_banner_request_is_refused_whole() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = create_named(&server, &ctx, &user, "Partner").await;
        let before = snapshot(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let full = r#""image":"uploads/a.png","alt":"A","link":"/","height":null,"visible":true"#;
        let head = r#"{"image":"uploads/a.png""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        for (body, (status, code)) in [
            // The height is required, if only as null.
            (
                r#"{"image":"uploads/a.png","alt":"A","link":"/","visible":true}"#.to_owned(),
                invalid,
            ),
            (
                r#"{"image":"uploads/a.png","alt":"A","link":"/","height":null}"#.to_owned(),
                invalid,
            ),
            (format!("{{{full},\"position\":0}}"), invalid),
            (format!("{{{full},\"id\":4}}"), invalid),
            (
                format!("{{{full},\"image_src\":\"/storage/uploads/a.png\"}}"),
                invalid,
            ),
            (
                r#"{"image":"uploads/a.png","alt":"A","link":"/","height":1.5,"visible":true}"#
                    .to_owned(),
                invalid,
            ),
            (
                r#"{"image":"uploads/a.png","alt":"A","link":"/","height":"90","visible":true}"#
                    .to_owned(),
                invalid,
            ),
            (
                r#"{"image":"uploads/a.png","alt":"A","link":"/","height":null,"visible":"true"}"#
                    .to_owned(),
                invalid,
            ),
            (
                r#"{"image":null,"alt":"A","link":"/","height":null,"visible":true}"#.to_owned(),
                invalid,
            ),
            (format!("{{{full},\"alt\":\"B\"}}"), invalid),
            ("[]".to_owned(), invalid),
            ("not JSON".to_owned(), invalid),
            (String::new(), invalid),
            (oversized, (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        ] {
            let start: String = body.chars().take(60).collect();
            assert_envelope(
                &send_raw(&server, &ctx, &Method::POST, LIST, Some(&user), body).await,
                status,
                code,
                &Value::Null,
                &json!({}),
                &start,
            );
        }
        // An edit states the version that the form read (ADR 0064).
        let path = format!("{LIST}/{id}");
        let unversioned = format!("{{{full}}}");
        assert_envelope(
            &send_raw(&server, &ctx, &Method::PUT, &path, Some(&user), unversioned).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            &Value::Null,
            &json!({}),
            "an edit without its version",
        );
        assert_eq!(
            snapshot(&ctx).await,
            before,
            "a refused body writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_banner_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let trashed = create_named(&server, &ctx, &user, "Lomtár").await;
        write(
            &ctx,
            &format!("UPDATE banners SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let before = snapshot(&ctx).await;
        let body = json!({
            "image": "uploads/a.png",
            "alt": "Partner",
            "link": "/",
            "height": null,
            "visible": true,
            "version": "2026-01-01T00:00:00Z",
        })
        .to_string();
        for id in [
            trashed.to_string(),
            "999999".to_owned(),
            "0".to_owned(),
            "partner".to_owned(),
        ] {
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &format!("{LIST}/{id}"),
                    Some(&user),
                    body.clone(),
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_based_on_an_old_version_is_a_409_and_a_move_keeps_the_version() {
    // ADR 0064; ADR 0082: a move changes no field, so it moves no version and
    // an open form still saves after it.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let first = create(&server, &ctx, &user, &banner("Első", "/")).await;
        create_named(&server, &ctx, &user, "Második").await;
        let id = id_of(&first);
        let path = format!("{LIST}/{id}");
        let moved = send(
            &server,
            &ctx,
            &Method::POST,
            &format!("{path}/move"),
            &user,
            &json!({"index": 1}),
        )
        .await;
        assert_eq!(moved.status_code(), StatusCode::OK);
        assert_eq!(moved.json::<Value>()["version"], first["version"]);
        let mut edit = banner("Első partner", "/");
        edit["version"] = first["version"].clone();
        let saved = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        // The form that read the first version is now out of date.
        let before = snapshot(&ctx).await;
        edit["alt"] = json!("Régi űrlap");
        let stale = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
        assert_eq!(stale.status_code(), StatusCode::CONFLICT);
        assert_eq!(stale.json::<Value>()["error"], json!("record_changed"));
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_banner_has() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = create_named(&server, &ctx, &user, "Első").await;
        let other = create_named(&server, &ctx, &user, "Más").await;
        let path = format!("{LIST}/{id}");
        let mut revert = banner("Első", "/pages/partner");
        revert["revert_of"] = json!(1);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &revert).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let revisions = revisions::Model::for_record(&ctx.db, "banners", id)
            .await
            .expect("revisions");
        assert_eq!(revisions[1].reason(), Ok(Reason::Revert));
        let before = snapshot(&ctx).await;
        for revert_of in [json!(9), json!(0)] {
            revert["revert_of"] = revert_of.clone();
            assert_envelope(
                &send(&server, &ctx, &Method::PUT, &path, &user, &revert).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_revert_of",
                &json!("revert_of"),
                &json!({}),
                &format!("{revert_of}"),
            );
        }
        // Another banner's revision is no revision of this one.
        let mut foreign = banner("Más", "/pages/partner");
        foreign["revert_of"] = json!(2);
        let path = format!("{LIST}/{other}");
        assert_eq!(
            send(&server, &ctx, &Method::PUT, &path, &user, &foreign)
                .await
                .status_code(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(snapshot(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_banners_history_is_read_with_edit_banners_only() {
    // ADR 0007 §4, ADR 0011 §8: neither the picker's `manage media` nor the
    // global log's `view logs`.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let live = create(
            &server,
            &ctx,
            &user,
            &json!({
                "image": "uploads/partnerek/logó.png",
                "alt": "Partner iskola",
                "link": "/pages/partner",
                "height": 80,
                "visible": false,
            }),
        )
        .await;
        let live = id_of(&live);
        let trashed = create_named(&server, &ctx, &user, "Lomtár").await;
        write(
            &ctx,
            &format!("UPDATE banners SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let media = granted(&ctx, "media@example.test", &[Permission::ManageMedia]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&media, &logs], live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4): no position.
        let path = format!("{LIST}/{live}/revisions/1");
        let revision = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "image", "value": "uploads/partnerek/logó.png", "purged_ids": []},
                {"name": "alt", "value": "Partner iskola", "purged_ids": []},
                {"name": "link", "value": "/pages/partner", "purged_ids": []},
                {"name": "height", "value": 80, "purged_ids": []},
                {"name": "visible", "value": false, "purged_ids": []},
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn the_banner_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = create_named(&server, &ctx, &user, "Partner").await;
        assert_trash_routes::<BannerRevision>(&server, &ctx, LIST, &user, id).await;
    })
    .await;
}

#[tokio::test]
async fn a_delete_closes_its_gap_and_a_restore_puts_the_banner_last() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let first = create_named(&server, &ctx, &user, "Első").await;
        let second = create_named(&server, &ctx, &user, "Második").await;
        let third = create_named(&server, &ctx, &user, "Harmadik").await;
        let deleted = call(
            &server,
            &ctx,
            Method::DELETE,
            &format!("{LIST}/{first}"),
            Some(&user),
        )
        .await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        assert_eq!(id_of(&deleted.json::<Value>()), first);
        let (_, answer) = list(&server, &ctx, &user, "").await;
        assert_eq!(ids_and_positions(&answer), [(second, 0), (third, 1)]);
        // The others got no revision and no entry from the delete.
        for id in [second, third] {
            assert_eq!(entries(&ctx, id).await.len(), 1, "{id}: the create's only");
        }
        let restored = call(
            &server,
            &ctx,
            Method::POST,
            &format!("{LIST}/{first}/restore"),
            Some(&user),
        )
        .await;
        assert_eq!(restored.status_code(), StatusCode::OK);
        assert_eq!(restored.json::<Value>()["position"], json!(2));
        let (_, answer) = list(&server, &ctx, &user, "").await;
        assert_eq!(
            ids_and_positions(&answer),
            [(second, 0), (third, 1), (first, 2)]
        );
    })
    .await;
}

/// The ids and actions of the entries that request `request_id` wrote, in
/// order.
async fn entries_of(ctx: &AppContext, request_id: &str) -> Vec<(Option<i64>, Action)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::RequestId.eq(request_id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.entity_id, entry.action().expect("an action")))
        .collect()
}

#[tokio::test]
async fn a_bulk_delete_moves_each_selected_banner_and_its_undo_brings_them_back_last() {
    // ADR 0056: each banner on its own, an entry for each, no revision; the
    // live ones close up after each delete.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let first = create_named(&server, &ctx, &user, "Első").await;
        let second = create_named(&server, &ctx, &user, "Második").await;
        let third = create_named(&server, &ctx, &user, "Harmadik").await;
        let fourth = create_named(&server, &ctx, &user, "Negyedik").await;
        let delete = format!("{LIST}/delete");
        let response = post_json(
            &server,
            &ctx,
            &delete,
            &user,
            &json!({"ids": [first, 999_999, third]}),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let answer = response.json::<Value>();
        assert_eq!(answer["results"][0]["refusal"], Value::Null, "{answer}");
        assert_eq!(answer["results"][1]["refusal"]["error"], json!("not_found"));
        let request = request_id(&response);
        assert_eq!(
            entries_of(&ctx, &request).await,
            [(Some(first), Action::Delete), (Some(third), Action::Delete)]
        );
        let (_, answer) = list(&server, &ctx, &user, "").await;
        assert_eq!(ids_and_positions(&answer), [(second, 0), (fourth, 1)]);

        let restore = format!("{LIST}/restore");
        let response = post_json(
            &server,
            &ctx,
            &restore,
            &user,
            &json!({"ids": [third, first]}),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (_, answer) = list(&server, &ctx, &user, "").await;
        assert_eq!(
            ids_and_positions(&answer),
            [(second, 0), (fourth, 1), (third, 2), (first, 3)]
        );
        let banner = banners::Model::find_live_by_id(&ctx.db, first)
            .await
            .expect("live again");
        assert_eq!(banner.deleted_by, None);
        assert_eq!(
            revisions::Model::for_record(&ctx.db, "banners", first)
                .await
                .expect("revisions")
                .len(),
            1,
            "the create's only"
        );
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_lists_restores_and_purges_a_banner() {
    // ADR 0011 §6, §8: a banner joins „Lomtár”, which `view logs` reads, with
    // its alternative text; the admin role holds both permissions.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        create_named(&server, &ctx, &user, "Első").await;
        let id = create_named(&server, &ctx, &user, "Partner iskola").await;
        call(
            &server,
            &ctx,
            Method::DELETE,
            &format!("{LIST}/{id}"),
            Some(&user),
        )
        .await;
        let listed = call(
            &server,
            &ctx,
            Method::GET,
            "/api/admin/trash?resource=banners",
            Some(&admin),
        )
        .await;
        assert_eq!(listed.status_code(), StatusCode::OK);
        let listed = listed.json::<Value>();
        assert_eq!(listed["total"], json!(1), "{listed}");
        assert_eq!(listed["data"][0]["resource"], json!("banners"), "{listed}");
        assert_eq!(
            listed["data"][0]["label"],
            json!("Partner iskola"),
            "{listed}"
        );
        let record = json!({"records": [{"resource": "banners", "id": id}]});
        let restored = post_json(&server, &ctx, "/api/admin/trash/restore", &admin, &record).await;
        assert_eq!(
            restored.status_code(),
            StatusCode::OK,
            "{}",
            restored.text()
        );
        assert_eq!(
            banners::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("live again")
                .position,
            1
        );
        call(
            &server,
            &ctx,
            Method::DELETE,
            &format!("{LIST}/{id}"),
            Some(&user),
        )
        .await;
        let purged = post_json(&server, &ctx, "/api/admin/trash/purge", &admin, &record).await;
        assert_eq!(purged.status_code(), StatusCode::OK, "{}", purged.text());
        assert!(
            banners::Entity::find_by_id(id)
                .one(&ctx.db)
                .await
                .expect("read")
                .is_none()
        );
    })
    .await;
}
