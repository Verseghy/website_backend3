//! The stale-save guard of every admin update (ADR 0064; research: DECISIONS
//! R49 (D211)): a save based on a version of the record that another save
//! replaced meanwhile is refused as `409 record_changed` and writes nothing,
//! unless it says `overwrite: true`.
//!
//! What every resource shares is checked for each of them in turn (labels,
//! authors, posts, pages, menu items, dishes, colleagues, accounts, events,
//! Diáktoll issues, partner banners, canteen days, notices):
//! the record's answers carry its stored version, a save based on it goes
//! through and answers the next one, a save based on an older one is refused,
//! a save that changes no field included, and an overwrite on purpose replaces
//! the newer version with its own revision. An update without a version is no
//! update. The image uploads of an author, a colleague and a post state their
//! version in their first part and are refused before their file is read, or
//! after it, when the record is saved while the file arrives. An account's single
//! state steps state theirs, and are compared also when they would change
//! nothing. „Fiókom” states the version of
//! `auth/me` and is refused before its password is checked. Bulk steps and the
//! trash state none, and so does a draft's new preview token, which moves no
//! version (ADR 0068). A save over a newer version is refused as such before
//! every refusal that reads the stored record, and the same request based on
//! the stored version meets that refusal (ADR 0064 §3).
//!
//! These tests send their versions themselves; the other request tests send
//! the stored one (`support::stale_save`). The site settings, whose route has
//! no id and whose first save states the version of a record that was never
//! saved, are checked in `admin_site_settings.rs`. Every account and record is
//! invented.

use std::collections::HashMap;

use axum::http::{Method, StatusCode, header::COOKIE};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::authz::{Permission, Role},
    models::users::Model as User,
};
use chrono::NaiveDate;
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};

use super::{
    account::with_own_version,
    admin_authors_image::{assert_uploads, files},
    admin_authors_write::{assert_envelope, granted, send_raw, write},
    admin_diaktoll_issues_write::place_file,
    admin_media_upload::{post_parts, session_cookie, use_volume},
    admin_posts_image::{assert_nothing_staged, still_gif, while_the_file_arrives},
    admin_posts_write::{create as create_post, writer as post_writer},
    auth_change_password::{EMAIL, PASSWORD, WRONG, account, instant, token},
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::account_with,
    session_refresh::cookie_header,
    stale_save::{NO_RECORD_VERSION, version_of},
    with_server, with_server_at,
};

/// An admin resource whose records a form edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resource {
    Labels,
    Authors,
    Posts,
    Pages,
    MenuItems,
    Dishes,
    Colleagues,
    Users,
    Events,
    DiaktollIssues,
    Banners,
    CanteenDays,
    Notices,
}

impl Resource {
    const ALL: [Self; 13] = [
        Self::Labels,
        Self::Authors,
        Self::Posts,
        Self::Pages,
        Self::MenuItems,
        Self::Dishes,
        Self::Colleagues,
        Self::Users,
        Self::Events,
        Self::DiaktollIssues,
        Self::Banners,
        Self::CanteenDays,
        Self::Notices,
    ];

    /// The resource's table.
    const fn table(self) -> &'static str {
        match self {
            Self::Labels => "labels",
            Self::Authors => "authors",
            Self::Posts => "posts",
            Self::Pages => "pages",
            Self::MenuItems => "menu_items",
            Self::Dishes => "dishes",
            Self::Colleagues => "colleagues",
            Self::Users => "users",
            Self::Events => "events",
            Self::DiaktollIssues => "diaktoll_issues",
            Self::Banners => "banners",
            Self::CanteenDays => "canteen_days",
            Self::Notices => "notices",
        }
    }

    /// The segment of its routes: the table's name, with a hyphen for an
    /// underscore.
    fn segment(self) -> String {
        self.table().replace('_', "-")
    }

    /// The member that [`Self::edited`] changes.
    const fn text_field(self) -> &'static str {
        match self {
            Self::Posts | Self::Pages | Self::Events | Self::DiaktollIssues => "title",
            Self::Banners => "alt",
            Self::CanteenDays => "date",
            Self::Notices => "message",
            _ => "name",
        }
    }

    /// The value that [`Self::edited`] gives [`Self::text_field`] for
    /// `text`: the text itself, or, for a canteen day, whose fields hold no
    /// text, a day that stands for it: one of its own for each text that the
    /// tests save, and a day for a text that is one, so that a loaded day
    /// stays as it was.
    fn text_value(self, text: &str) -> Value {
        if self != Self::CanteenDays {
            return json!(text);
        }
        let day = match text {
            "Első" => "2027-03-01",
            "Második" => "2027-03-02",
            "Mégis" => "2027-03-03",
            "Más" => "2027-03-04",
            day if NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok() => day,
            other => panic!("no canteen day stands for {other:?}"),
        };
        json!(day)
    }

    /// The route of record `id`.
    fn path(self, id: i64) -> String {
        format!("/api/admin/{}/{id}", self.segment())
    }

    /// The body of a save of `loaded`, a record as its route answered it, with
    /// [`Self::text_field`] set to `text`: every member of the resource's
    /// update and nothing else, without a version.
    fn edited(self, loaded: &Value, text: &str) -> Value {
        let members: &[&str] = match self {
            Self::Labels => &["name", "color"],
            Self::Authors => &["name", "description", "image"],
            Self::Posts => &[
                "title",
                "description",
                "date",
                "label_ids",
                "author_id",
                "color",
                "featured",
                "published",
                "index_image",
                "images",
            ],
            Self::Pages => &[
                "title",
                "slug",
                "internal_note",
                "seo_description",
                "published",
            ],
            Self::MenuItems => &["name", "kind", "page_id", "link"],
            Self::Dishes => &["name", "course"],
            Self::Colleagues => &[
                "name", "jobs", "subjects", "roles", "category", "awards", "image",
            ],
            Self::Users => &["name", "email", "roles", "extra_permissions"],
            Self::Events => &["title", "description", "color", "starts_at", "ends_at"],
            Self::DiaktollIssues => &["title", "date", "pdf", "cover_image", "published"],
            Self::Banners => &["image", "alt", "link", "height", "visible"],
            Self::CanteenDays => &["date", "dish_ids"],
            Self::Notices => &["message", "link", "priority", "visible_until"],
        };
        let mut body = serde_json::Map::new();
        for member in members {
            body.insert((*member).to_owned(), loaded[*member].clone());
        }
        body.insert(self.text_field().to_owned(), self.text_value(text));
        Value::Object(body)
    }

    /// Creates a record as `user` and returns its id.
    async fn create(self, server: &TestServer, ctx: &AppContext, user: &User) -> i64 {
        let (path, body) = match self {
            Self::Posts => return create_post(server, ctx, user, "Hír").await,
            Self::Labels => (
                "/api/admin/labels",
                json!({"name": "Hírek", "color": "#1E88E5"}),
            ),
            Self::Authors => (
                "/api/admin/authors",
                json!({"name": "Alma szakkör", "description": null}),
            ),
            Self::Pages => (
                "/api/admin/pages",
                json!({"title": "Információ", "slug": null, "published": false}),
            ),
            Self::MenuItems => (
                "/api/admin/menu-items",
                json!({"name": "Hírek", "kind": "internal_link", "page_id": null, "link": "/hirek", "parent_id": null}),
            ),
            Self::Dishes => (
                "/api/admin/dishes",
                json!({"name": "Gulyásleves", "course": "soup"}),
            ),
            Self::Colleagues => (
                "/api/admin/colleagues",
                json!({"name": "Alma Próba", "category": "teachers"}),
            ),
            Self::Users => (
                "/api/admin/users",
                json!({"name": "Próba Anna", "email": "anna@example.test"}),
            ),
            Self::Events => (
                "/api/admin/events",
                json!({"title": "Tanévnyitó", "description": null, "color": "#1E88E5",
                       "starts_at": "2026-09-01 08:00:00", "ends_at": "2026-09-01 09:00:00"}),
            ),
            // A create reads its PDF, so the file comes first.
            Self::DiaktollIssues => {
                place_file(ctx, "uploads/diaktoll/proba.pdf", b"%PDF-1.7");
                (
                    "/api/admin/diaktoll-issues",
                    json!({"title": "Ősz", "date": "2021-11-15",
                           "pdf": "uploads/diaktoll/proba.pdf", "cover_image": null,
                           "published": false}),
                )
            }
            Self::Banners => (
                "/api/admin/banners",
                json!({"image": "uploads/partnerek/logo.png", "alt": "Partner iskola",
                       "link": "/pages/partner", "height": null, "visible": true}),
            ),
            // A day names two live dishes, and takes a date that no day of
            // the test has yet.
            Self::CanteenDays => {
                let mut dishes = Vec::new();
                for (name, course) in [("Gulyásleves", "soup"), ("Palacsinta", "dessert")] {
                    let body = json!({"name": name, "course": course});
                    let created = send_raw(
                        server,
                        ctx,
                        &Method::POST,
                        "/api/admin/dishes",
                        Some(user),
                        body.to_string(),
                    )
                    .await;
                    assert_eq!(created.status_code(), StatusCode::CREATED, "{name}");
                    dishes.push(created.json::<Value>()["id"].clone());
                }
                let taken = u64::try_from(count(ctx, "canteen_days").await).expect("a count");
                let date =
                    NaiveDate::from_ymd_opt(2026, 9, 1).expect("a day") + chrono::Days::new(taken);
                (
                    "/api/admin/canteen-days",
                    json!({"date": date.format("%Y-%m-%d").to_string(), "dish_ids": dishes}),
                )
            }
            Self::Notices => (
                "/api/admin/notices",
                json!({"message": "Holnap zárva", "link": null, "priority": "low",
                       "visible_until": null}),
            ),
        };
        let response = send_raw(
            server,
            ctx,
            &Method::POST,
            path,
            Some(user),
            body.to_string(),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED, "{self:?}");
        response.json::<Value>()["id"].as_i64().expect("an id")
    }
}

/// An admin, who holds every permission (ADR 0007 §2).
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// The record at `path` as `user` reads it.
async fn read(server: &TestServer, ctx: &AppContext, user: &User, path: &str) -> Value {
    let response = server
        .get(path)
        .add_header(COOKIE, session_cookie(ctx, user))
        .await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    response.json::<Value>()
}

/// `body` with `version`, and `overwrite` when it is given.
fn based_on(body: &Value, version: &Value, overwrite: Option<bool>) -> Value {
    let mut body = body.clone();
    body["version"] = version.clone();
    if let Some(overwrite) = overwrite {
        body["overwrite"] = json!(overwrite);
    }
    body
}

/// `PUT path` with `body` as it is, as `user`.
async fn put(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    path: &str,
    body: &Value,
) -> TestResponse {
    send_raw(
        server,
        ctx,
        &Method::PUT,
        path,
        Some(user),
        body.to_string(),
    )
    .await
}

/// The number of rows of `table`.
async fn count(ctx: &AppContext, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .expect(&sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// The number of revisions and activity entries, which every save adds to.
async fn history_rows(ctx: &AppContext) -> [i64; 2] {
    [
        count(ctx, "revisions").await,
        count(ctx, "activity_log").await,
    ]
}

/// Asserts the `409 record_changed` of a save based on an older version.
fn assert_record_changed(response: &TestResponse, case: &str) {
    assert_envelope(
        response,
        StatusCode::CONFLICT,
        "record_changed",
        &Value::Null,
        &json!({}),
        case,
    );
}

#[tokio::test]
async fn every_answer_of_a_record_carries_its_stored_version_and_a_save_the_next_one() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        for resource in Resource::ALL {
            let id = resource.create(&server, &ctx, &editor).await;
            let path = resource.path(id);
            let loaded = read(&server, &ctx, &editor, &path).await;
            let stored = version_of(&ctx.db, resource.table(), id).await;
            assert_eq!(Some(&loaded["version"]), stored.as_ref(), "{resource:?}");
            // The list row too: the test has fewer records than a page.
            let list = format!("/api/admin/{}", resource.segment());
            let page = read(&server, &ctx, &editor, &list).await;
            let rows = page["data"].as_array().expect("a page");
            let row = rows
                .iter()
                .find(|row| row["id"] == json!(id))
                .expect("the row");
            assert_eq!(row["version"], loaded["version"], "{resource:?}");

            // Two saves in a row, each based on the answer of the one before.
            let mut version = loaded["version"].clone();
            for text in ["Első", "Második"] {
                let body = based_on(&resource.edited(&loaded, text), &version, None);
                let saved = put(&server, &ctx, &editor, &path, &body).await;
                assert_eq!(saved.status_code(), StatusCode::OK, "{resource:?} {text}");
                let saved = saved.json::<Value>();
                assert_ne!(saved["version"], version, "{resource:?} {text}");
                let stored = version_of(&ctx.db, resource.table(), id).await;
                assert_eq!(Some(&saved["version"]), stored.as_ref(), "{resource:?}");
                assert_eq!(saved[resource.text_field()], resource.text_value(text));
                version = saved["version"].clone();
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_save_based_on_a_version_that_changed_is_refused_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        for resource in Resource::ALL {
            let id = resource.create(&server, &ctx, &editor).await;
            let path = resource.path(id);
            // Two people read the record; the first one saves.
            let loaded = read(&server, &ctx, &editor, &path).await;
            let version = loaded["version"].clone();
            let first = based_on(&resource.edited(&loaded, "Első"), &version, None);
            let first = put(&server, &ctx, &editor, &path, &first).await;
            assert_eq!(first.status_code(), StatusCode::OK, "{resource:?}");
            let first = first.json::<Value>();

            let before = history_rows(&ctx).await;
            for (case, body) in [
                ("another value", resource.edited(&loaded, "Második")),
                // What the second person read, saved as it was: it would put
                // back what the first one changed.
                (
                    "no field changed",
                    resource.edited(
                        &loaded,
                        loaded[resource.text_field()].as_str().expect("text"),
                    ),
                ),
            ] {
                for overwrite in [None, Some(false)] {
                    let body = based_on(&body, &version, overwrite);
                    let refused = put(&server, &ctx, &editor, &path, &body).await;
                    assert_record_changed(&refused, &format!("{resource:?}: {case}"));
                }
            }
            assert_eq!(history_rows(&ctx).await, before, "{resource:?}");
            assert_eq!(
                read(&server, &ctx, &editor, &path).await,
                first,
                "{resource:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_save_over_a_newer_version_on_purpose_replaces_it_with_a_revision_of_its_own() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        for resource in Resource::ALL {
            let id = resource.create(&server, &ctx, &editor).await;
            let path = resource.path(id);
            let loaded = read(&server, &ctx, &editor, &path).await;
            let version = loaded["version"].clone();
            let first = based_on(&resource.edited(&loaded, "Első"), &version, None);
            assert_eq!(
                put(&server, &ctx, &editor, &path, &first)
                    .await
                    .status_code(),
                200
            );

            let [revisions, entries] = history_rows(&ctx).await;
            let body = based_on(&resource.edited(&loaded, "Mégis"), &version, Some(true));
            let saved = put(&server, &ctx, &editor, &path, &body).await;
            assert_eq!(saved.status_code(), StatusCode::OK, "{resource:?}");
            let saved = saved.json::<Value>();
            assert_eq!(
                saved[resource.text_field()],
                resource.text_value("Mégis"),
                "{resource:?}"
            );
            assert_eq!(
                read(&server, &ctx, &editor, &path).await,
                saved,
                "{resource:?}"
            );
            let [revisions_after, entries_after] = history_rows(&ctx).await;
            assert_eq!(
                revisions_after,
                revisions + 1,
                "{resource:?}: its own revision"
            );
            assert!(entries_after > entries, "{resource:?}: its entry");
        }
    })
    .await;
}

#[tokio::test]
async fn an_update_without_a_version_that_can_be_read_is_an_invalid_body() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        for resource in Resource::ALL {
            let id = resource.create(&server, &ctx, &editor).await;
            let path = resource.path(id);
            let loaded = read(&server, &ctx, &editor, &path).await;
            let fields = resource.edited(&loaded, "Más");
            let before = history_rows(&ctx).await;
            let mut bodies = vec![fields.clone()];
            for (member, value) in [
                ("version", json!(null)),
                ("version", json!("tegnap")),
                ("version", json!(5)),
                ("overwrite", json!("igen")),
            ] {
                let mut body = based_on(&fields, &loaded["version"], None);
                body[member] = value;
                bodies.push(body);
            }
            for body in bodies {
                assert_envelope(
                    &put(&server, &ctx, &editor, &path, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_body",
                    &Value::Null,
                    &json!({}),
                    &format!("{resource:?}: {body}"),
                );
            }
            assert_eq!(history_rows(&ctx).await, before, "{resource:?}");
            assert_eq!(read(&server, &ctx, &editor, &path).await, loaded);
        }
    })
    .await;
}

#[tokio::test]
async fn a_record_that_is_missing_or_in_the_trash_is_not_found_whatever_its_version() {
    with_server(|server, ctx| async move {
        let editor = admin(&ctx).await;
        let id = Resource::Labels.create(&server, &ctx, &editor).await;
        let path = Resource::Labels.path(id);
        let loaded = read(&server, &ctx, &editor, &path).await;
        write(
            &ctx,
            &format!("UPDATE labels SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}"),
        )
        .await;
        for (path, version) in [
            (path.as_str(), loaded["version"].clone()),
            ("/api/admin/labels/999999", json!(NO_RECORD_VERSION)),
        ] {
            let body = based_on(&Resource::Labels.edited(&loaded, "Más"), &version, None);
            assert_envelope(
                &put(&server, &ctx, &editor, path, &body).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                path,
            );
        }
    })
    .await;
}

/// The `fields` part of an image upload with `body`.
fn fields_part(body: &Value) -> Vec<u8> {
    let boundary = super::media_upload::BOUNDARY;
    format!("--{boundary}\r\nContent-Disposition: form-data; name=\"fields\"\r\n\r\n{body}\r\n")
        .into_bytes()
}

/// The image upload routes of an existing record, with the resource that owns
/// them.
const IMAGE_ROUTES: [(Resource, &str); 4] = [
    (Resource::Authors, "image"),
    (Resource::Colleagues, "image"),
    (Resource::Posts, "index_image"),
    (Resource::Posts, "images"),
];

#[tokio::test]
async fn an_image_upload_over_a_newer_version_is_refused_before_its_file_is_read() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        let mut refused = 0;
        for (resource, route) in IMAGE_ROUTES {
            let id = resource.create(&server, &ctx, &editor).await;
            let path = resource.path(id);
            let loaded = read(&server, &ctx, &editor, &path).await;
            let edited = based_on(&resource.edited(&loaded, "Más"), &loaded["version"], None);
            assert_eq!(
                put(&server, &ctx, &editor, &path, &edited)
                    .await
                    .status_code(),
                200
            );
            let saved = read(&server, &ctx, &editor, &path).await;

            let (before, stored_files) = (history_rows(&ctx).await, files(&volume));
            let upload = format!("{path}/{route}");
            let stale = json!({"version": loaded["version"]});
            for version in [
                stale.clone(),
                json!({"version": loaded["version"], "overwrite": false}),
            ] {
                let parts = [fields_part(&version), still_gif()];
                let response = post_parts((&server, &ctx), Some(&editor), &upload, &parts).await;
                assert_record_changed(&response, &upload);
                refused += 1;
            }
            assert_eq!(files(&volume), stored_files, "{upload}: no file was stored");
            assert_nothing_staged(&volume);
            assert_eq!(history_rows(&ctx).await, before, "{upload}");
            assert_eq!(read(&server, &ctx, &editor, &path).await, saved, "{upload}");

            // On purpose, and then based on the version that is stored, which
            // the upload on purpose has just changed.
            for on_purpose in [true, false] {
                let version = if on_purpose {
                    json!({"version": loaded["version"], "overwrite": true})
                } else {
                    json!({"version": read(&server, &ctx, &editor, &path).await["version"]})
                };
                let parts = [fields_part(&version), still_gif()];
                let response = post_parts((&server, &ctx), Some(&editor), &upload, &parts).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{upload} {version}");
                let answer = response.json::<Value>();
                assert_eq!(
                    read(&server, &ctx, &editor, &path).await,
                    answer,
                    "{upload}"
                );
            }
        }
        assert_uploads(&ctx, "refused", refused);
    })
    .await;
}

#[tokio::test]
async fn an_image_upload_without_its_version_first_is_an_invalid_body() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        for (resource, route) in IMAGE_ROUTES {
            let id = resource.create(&server, &ctx, &editor).await;
            let upload = format!("{}/{route}", resource.path(id));
            let stored_files = files(&volume);
            let version = read(&server, &ctx, &editor, &resource.path(id)).await["version"].clone();
            for parts in [
                // A `fields` part with something else than a version.
                vec![fields_part(&json!({"version": null})), still_gif()],
                vec![
                    fields_part(&json!({"version": version, "id": id})),
                    still_gif(),
                ],
                vec![fields_part(&json!({})), still_gif()],
                vec![fields_part(&json!([version])), still_gif()],
                // The version and no file.
                vec![fields_part(&json!({"version": version}))],
            ] {
                let response = post_parts((&server, &ctx), Some(&editor), &upload, &parts).await;
                assert_eq!(
                    response.status_code(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "{upload}"
                );
                assert_eq!(
                    response.json::<Value>()["error"],
                    "invalid_body",
                    "{upload}"
                );
            }
            assert_eq!(files(&volume), stored_files, "{upload}");
            assert_nothing_staged(&volume);
        }
    })
    .await;
}

#[tokio::test]
async fn a_record_saved_while_its_image_arrives_refuses_the_upload_on_its_locked_row() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        for (resource, route) in IMAGE_ROUTES {
            let id = resource.create(&server, &ctx, &editor).await;
            let path = resource.path(id);
            let upload = format!("{path}/{route}");
            let version = read(&server, &ctx, &editor, &path).await["version"].clone();
            let before = history_rows(&ctx).await;
            let stored_files = files(&volume).len();
            let parts = [fields_part(&json!({"version": version})), still_gif()];
            let request = post_parts((&server, &ctx), Some(&editor), &upload, &parts);
            // Another save, as far as the version tells.
            let table = resource.table();
            let save = format!(
                "UPDATE {table} SET updated_at = updated_at + interval '1 second' WHERE id = {id}"
            );
            let response = while_the_file_arrives(&ctx, &volume, request, &save).await;
            assert_record_changed(&response, &upload);
            assert_eq!(history_rows(&ctx).await, before, "{upload}");
            // The stored file is a harmless orphan (ADR 0011 §6).
            assert_eq!(files(&volume).len(), stored_files + 1, "{upload}");
        }
    })
    .await;
}

/// Takes `step` of account `id` as `editor` with `body`.
async fn step(
    server: &TestServer,
    ctx: &AppContext,
    editor: &User,
    id: i64,
    step: &str,
    body: &str,
) -> TestResponse {
    let path = format!("/api/admin/users/{id}/{step}");
    send_raw(
        server,
        ctx,
        &Method::POST,
        &path,
        Some(editor),
        body.to_owned(),
    )
    .await
}

#[tokio::test]
async fn a_state_step_over_a_newer_version_is_refused_also_when_it_would_change_nothing() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let id = Resource::Users.create(&server, &ctx, &editor).await;
        let path = Resource::Users.path(id);
        let loaded = read(&server, &ctx, &editor, &path).await;
        let stale = json!({"version": loaded["version"]});
        // Another editor corrects the name meanwhile.
        let edited = based_on(
            &Resource::Users.edited(&loaded, "Próba Anna Mária"),
            &loaded["version"],
            None,
        );
        assert_eq!(
            put(&server, &ctx, &editor, &path, &edited)
                .await
                .status_code(),
            200
        );

        let before = history_rows(&ctx).await;
        // „activate” finds the account active and would change nothing; it is
        // refused all the same, so that the page that sent it never takes the
        // other editor's version for its own step's answer (ADR 0064 §3).
        for step_name in ["deactivate", "activate"] {
            let response = step(&server, &ctx, &editor, id, step_name, &stale.to_string()).await;
            assert_record_changed(&response, step_name);
        }
        assert_eq!(history_rows(&ctx).await, before, "nothing was written");
        let current = read(&server, &ctx, &editor, &path).await;
        assert_eq!(current["active"], json!(true));

        // Based on the stored version, the step that changes nothing answers
        // that version and writes nothing.
        let shown = json!({"version": current["version"]}).to_string();
        let response = step(&server, &ctx, &editor, id, "activate", &shown).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>(), current);
        assert_eq!(history_rows(&ctx).await, before, "nothing was written");

        let mut overwrite = stale.clone();
        overwrite["overwrite"] = json!(true);
        let response = step(
            &server,
            &ctx,
            &editor,
            id,
            "deactivate",
            &overwrite.to_string(),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let deactivated = response.json::<Value>();
        assert_eq!(deactivated["active"], json!(false));
        assert_ne!(deactivated["version"], current["version"]);
        // The answer's version is the next step's.
        let next = json!({"version": deactivated["version"]}).to_string();
        let response = step(&server, &ctx, &editor, id, "activate", &next).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["active"], json!(true));
    })
    .await;
}

#[tokio::test]
async fn a_state_step_without_a_version_is_an_invalid_body_and_a_bulk_step_states_none() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let id = Resource::Users.create(&server, &ctx, &editor).await;
        let version =
            read(&server, &ctx, &editor, &Resource::Users.path(id)).await["version"].clone();
        let before = history_rows(&ctx).await;
        for body in [
            String::new(),
            "not JSON".to_owned(),
            json!({}).to_string(),
            json!({"version": null}).to_string(),
            json!({"version": version, "active": false}).to_string(),
            json!([version]).to_string(),
        ] {
            assert_envelope(
                &step(&server, &ctx, &editor, id, "deactivate", &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
                &json!({}),
                &body,
            );
        }
        assert_eq!(history_rows(&ctx).await, before);

        // The list's bulk step has no form, so no version: an account saved
        // since the list was read is deactivated all the same.
        write(
            &ctx,
            &format!(
                "UPDATE users SET updated_at = updated_at + interval '1 second' WHERE id = {id}"
            ),
        )
        .await;
        let body = json!({"ids": [id]}).to_string();
        let response = send_raw(
            &server,
            &ctx,
            &Method::POST,
            "/api/admin/users/bulk-deactivate",
            Some(&editor),
            body,
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>()["results"][0]["refusal"],
            Value::Null
        );
    })
    .await;
}

#[tokio::test]
async fn the_trash_steps_state_no_version() {
    with_server(|server, ctx| async move {
        let editor = admin(&ctx).await;
        let id = Resource::Labels.create(&server, &ctx, &editor).await;
        let path = Resource::Labels.path(id);
        let loaded = read(&server, &ctx, &editor, &path).await;
        let edited = based_on(
            &Resource::Labels.edited(&loaded, "Más"),
            &loaded["version"],
            None,
        );
        assert_eq!(
            put(&server, &ctx, &editor, &path, &edited)
                .await
                .status_code(),
            200
        );
        let current = read(&server, &ctx, &editor, &path).await;
        for (method, route) in [
            (Method::DELETE, path.clone()),
            (Method::POST, format!("{path}/restore")),
        ] {
            let response =
                send_raw(&server, &ctx, &method, &route, Some(&editor), String::new()).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{method} {route}");
        }
        // A restore is a save too (ADR 0011 §2): a form read before it is
        // stale.
        let body = based_on(
            &Resource::Labels.edited(&current, "Régi"),
            &current["version"],
            None,
        );
        assert_record_changed(
            &put(&server, &ctx, &editor, &path, &body).await,
            "after a restore",
        );
    })
    .await;
}

#[tokio::test]
async fn a_new_preview_token_moves_no_version_so_the_form_that_read_the_post_before_saves() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        let id = Resource::Posts.create(&server, &ctx, &editor).await;
        let path = Resource::Posts.path(id);
        // The post form reads the draft, and its „Közzététel” tab replaces
        // the preview link.
        let loaded = read(&server, &ctx, &editor, &path).await;
        let [revisions, entries] = history_rows(&ctx).await;
        let token = format!("{path}/preview-token");
        let replaced = send_raw(
            &server,
            &ctx,
            &Method::POST,
            &token,
            Some(&editor),
            String::new(),
        )
        .await;
        assert_eq!(replaced.status_code(), StatusCode::OK);
        // No content update (ADR 0068): the post answers as before, its
        // version included, and only the step's activity entry was written.
        assert_eq!(read(&server, &ctx, &editor, &path).await, loaded);
        assert_eq!(history_rows(&ctx).await, [revisions, entries + 1]);

        // So the form's next save, based on the version that it read, goes
        // through (ADR 0064 §4).
        let body = based_on(
            &Resource::Posts.edited(&loaded, "Új cím"),
            &loaded["version"],
            None,
        );
        let saved = put(&server, &ctx, &editor, &path, &body).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        let saved = saved.json::<Value>();
        assert_ne!(saved["version"], loaded["version"]);
        assert_eq!(saved["title"], json!("Új cím"));
    })
    .await;
}

/// `PUT /api/admin/account` with `body` as it is and the session `token`.
async fn save_account(server: &TestServer, token: &str, body: &Value) -> TestResponse {
    server
        .put("/api/admin/account")
        .add_header(COOKIE, cookie_header(token))
        .add_header(axum::http::header::ORIGIN, ADMIN_ORIGIN)
        .json(body)
        .await
}

#[tokio::test]
async fn the_own_account_over_a_newer_version_is_refused_before_its_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let page = with_own_version(&server, &session, &json!({})).await;
        let version = page["version"].clone();
        assert_eq!(Some(&version), version_of(&ctx.db, "users", user.id).await.as_ref());
        // An admin corrects the name in „Felhasználók” meanwhile.
        write(&ctx, &format!("UPDATE users SET name = 'Próba Másik', updated_at = updated_at + interval '1 second' WHERE id = {}", user.id)).await;

        let before = history_rows(&ctx).await;
        for body in [
            json!({"name": "Próba Új", "email": EMAIL, "version": version}),
            // A new address with a wrong password: refused before the
            // password, which counts no failure.
            json!({"name": "Próba Új", "email": "uj@example.test", "current_password": WRONG, "version": version}),
        ] {
            assert_record_changed(&save_account(&server, &session, &body).await, "account");
        }
        assert_eq!(history_rows(&ctx).await, before, "no entry, no failure counted");
        assert_eq!(count(&ctx, "login_throttle_accounts").await, 0);

        // Without a version, it is no save.
        let body = json!({"name": "Próba Új", "email": EMAIL});
        let response = save_account(&server, &session, &body).await;
        assert_eq!(response.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.json::<Value>()["error"], "invalid_body");

        // On purpose, with the password for a new address.
        let body = json!({
            "name": "Próba Új",
            "email": "uj@example.test",
            "current_password": PASSWORD,
            "version": version,
            "overwrite": true,
        });
        let response = save_account(&server, &session, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let saved = response.json::<Value>();
        assert_eq!((&saved["name"], &saved["email"]), (&json!("Próba Új"), &json!("uj@example.test")));
        assert_eq!(Some(&saved["version"]), version_of(&ctx.db, "users", user.id).await.as_ref());
        // The page goes on with the answer's version.
        let body = json!({"name": "Próba Újabb", "email": "uj@example.test", "version": saved["version"]});
        assert_eq!(save_account(&server, &session, &body).await.status_code(), StatusCode::OK);
    })
    .await;
}

/// One request of the order tests (ADR 0064 §3): a save that another refusal,
/// one that reads the stored record, would also stop.
struct Ordered<'a> {
    /// What the case checks, for the failure message.
    case: &'static str,
    /// The account that sends it.
    actor: &'a User,
    /// The request's method and path.
    route: (Method, String),
    /// Its JSON body, without `version`.
    body: Value,
    /// The version of the record before another save (the stale one), and
    /// the stored one.
    versions: (Value, Value),
    /// The status and the code of the refusal that the request meets when it
    /// is based on the stored version.
    later: (StatusCode, &'static str),
}

/// Asserts, for each of `cases`, that the request based on the stale version
/// is refused as `409 record_changed`, that the same request based on the
/// stored version meets the later refusal, so that only the version made the
/// difference, and that none of them writes anything.
///
/// - `server`, `ctx`: the test's server and application.
/// - `cases`: the requests.
async fn assert_changed_first(server: &TestServer, ctx: &AppContext, cases: &[Ordered<'_>]) {
    let before = history_rows(ctx).await;
    for ordered in cases {
        let (method, path) = &ordered.route;
        let (stale, stored) = &ordered.versions;
        let stale = based_on(&ordered.body, stale, None).to_string();
        let response = send_raw(server, ctx, method, path, Some(ordered.actor), stale).await;
        assert_record_changed(&response, ordered.case);
        let stored = based_on(&ordered.body, stored, None).to_string();
        let response = send_raw(server, ctx, method, path, Some(ordered.actor), stored).await;
        let (status, code) = ordered.later;
        assert_eq!(response.status_code(), status, "{}", ordered.case);
        assert_eq!(response.json::<Value>()["error"], code, "{}", ordered.case);
    }
    assert_eq!(
        history_rows(ctx).await,
        before,
        "a refused save writes nothing"
    );
}

/// Makes the record `id` of `table` look saved again, as far as its version
/// tells, and returns its version before (the stale one) and after (the
/// stored one).
///
/// - `ctx`: the test's application.
/// - `table`: the record's table, such as `labels`.
/// - `id`: the record.
async fn saved_meanwhile(ctx: &AppContext, table: &str, id: i64) -> (Value, Value) {
    let stale = version_of(&ctx.db, table, id).await.expect("a record");
    let sql =
        format!("UPDATE {table} SET updated_at = updated_at + interval '1 second' WHERE id = {id}");
    write(ctx, &sql).await;
    let stored = version_of(&ctx.db, table, id).await.expect("a record");
    assert_ne!(stale, stored);
    (stale, stored)
}

#[tokio::test]
async fn a_label_or_an_author_over_a_newer_version_is_refused_as_such_first() {
    with_server(|server, ctx| async move {
        let editor = admin(&ctx).await;
        Resource::Labels.create(&server, &ctx, &editor).await;
        let response = send_raw(
            &server,
            &ctx,
            &Method::POST,
            "/api/admin/labels",
            Some(&editor),
            json!({"name": "Sport", "color": "#1E88E5"}).to_string(),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let label = response.json::<Value>()["id"].as_i64().expect("an id");
        let author = Resource::Authors.create(&server, &ctx, &editor).await;
        let label_path = Resource::Labels.path(label);
        let author_path = Resource::Authors.path(author);
        let loaded_label = read(&server, &ctx, &editor, &label_path).await;
        let loaded_author = read(&server, &ctx, &editor, &author_path).await;
        let label_versions = saved_meanwhile(&ctx, "labels", label).await;
        let author_versions = saved_meanwhile(&ctx, "authors", author).await;

        let mut label_revert = Resource::Labels.edited(&loaded_label, "Más");
        label_revert["revert_of"] = json!(99);
        let mut unknown_image = Resource::Authors.edited(&loaded_author, "Más");
        unknown_image["image"] = json!("https://example.test/a.png");
        let mut author_revert = Resource::Authors.edited(&loaded_author, "Más");
        author_revert["revert_of"] = json!(99);
        let cases = [
            Ordered {
                case: "a label's taken name",
                actor: &editor,
                route: (Method::PUT, label_path.clone()),
                body: Resource::Labels.edited(&loaded_label, "Hírek"),
                versions: label_versions.clone(),
                later: (StatusCode::CONFLICT, "label.name_taken"),
            },
            Ordered {
                case: "a label's revision that it does not have",
                actor: &editor,
                route: (Method::PUT, label_path),
                body: label_revert,
                versions: label_versions,
                later: (StatusCode::UNPROCESSABLE_ENTITY, "invalid_revert_of"),
            },
            Ordered {
                case: "an image that the author never had",
                actor: &editor,
                route: (Method::PUT, author_path.clone()),
                body: unknown_image,
                versions: author_versions.clone(),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "field_unknown_image"),
            },
            Ordered {
                case: "an author's revision that it does not have",
                actor: &editor,
                route: (Method::PUT, author_path),
                body: author_revert,
                versions: author_versions,
                later: (StatusCode::UNPROCESSABLE_ENTITY, "invalid_revert_of"),
            },
        ];
        assert_changed_first(&server, &ctx, &cases).await;
    })
    .await;
}

#[tokio::test]
async fn a_colleague_over_a_newer_version_is_refused_as_such_first() {
    with_server(|server, ctx| async move {
        let editor = admin(&ctx).await;
        let colleague = Resource::Colleagues.create(&server, &ctx, &editor).await;
        let path = Resource::Colleagues.path(colleague);
        let loaded = read(&server, &ctx, &editor, &path).await;
        let versions = saved_meanwhile(&ctx, "colleagues", colleague).await;

        // Both refusals read the stored colleague: the image against the
        // addresses of its revisions (`kept_image`), the revert against its
        // revisions.
        let with = |member: &str, value: Value| {
            let mut body = Resource::Colleagues.edited(&loaded, "Más");
            body[member] = value;
            body
        };
        let cases = [
            Ordered {
                case: "an image that the colleague never had",
                actor: &editor,
                route: (Method::PUT, path.clone()),
                body: with("image", json!("https://example.test/a.png")),
                versions: versions.clone(),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "field_unknown_image"),
            },
            Ordered {
                case: "a colleague's revision that it does not have",
                actor: &editor,
                route: (Method::PUT, path),
                body: with("revert_of", json!(99)),
                versions,
                later: (StatusCode::UNPROCESSABLE_ENTITY, "invalid_revert_of"),
            },
        ];
        assert_changed_first(&server, &ctx, &cases).await;
    })
    .await;
}

#[tokio::test]
async fn a_canteen_day_over_a_newer_version_is_refused_as_such_first() {
    with_server(|server, ctx| async move {
        let editor = admin(&ctx).await;
        let day = Resource::CanteenDays.create(&server, &ctx, &editor).await;
        let other = Resource::CanteenDays.create(&server, &ctx, &editor).await;
        let path = Resource::CanteenDays.path(day);
        let loaded = read(&server, &ctx, &editor, &path).await;
        let other_path = Resource::CanteenDays.path(other);
        let taken = read(&server, &ctx, &editor, &other_path).await["date"].clone();
        let own = loaded["date"].as_str().expect("a date").to_owned();
        let trashed = send_raw(
            &server,
            &ctx,
            &Method::POST,
            "/api/admin/dishes",
            Some(&editor),
            json!({"name": "Lomtári főzelék", "course": "main_dish"}).to_string(),
        )
        .await
        .json::<Value>()["id"]
            .as_i64()
            .expect("a dish");
        write(
            &ctx,
            &format!("UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let versions = saved_meanwhile(&ctx, "canteen_days", day).await;

        // Each refusal comes after the day's row is locked and read: the
        // dishes are asked about in the save's transaction, the date meets the
        // live-date index there, and the revert reads the day's revisions.
        let mut with_trashed = Resource::CanteenDays.edited(&loaded, &own);
        with_trashed["dish_ids"] = json!([trashed, loaded["dish_ids"][0], loaded["dish_ids"][1]]);
        let mut revert = Resource::CanteenDays.edited(&loaded, &own);
        revert["revert_of"] = json!(99);
        let cases = [
            Ordered {
                case: "a dish in the trash",
                actor: &editor,
                route: (Method::PUT, path.clone()),
                body: with_trashed,
                versions: versions.clone(),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "field_unavailable_record"),
            },
            Ordered {
                case: "another live day's date",
                actor: &editor,
                route: (Method::PUT, path.clone()),
                body: Resource::CanteenDays.edited(&loaded, taken.as_str().expect("a date")),
                versions: versions.clone(),
                later: (StatusCode::CONFLICT, "canteen.date_taken"),
            },
            Ordered {
                case: "a canteen day's revision that it does not have",
                actor: &editor,
                route: (Method::PUT, path),
                body: revert,
                versions,
                later: (StatusCode::UNPROCESSABLE_ENTITY, "invalid_revert_of"),
            },
        ];
        assert_changed_first(&server, &ctx, &cases).await;
    })
    .await;
}

#[tokio::test]
async fn a_post_over_a_newer_version_is_refused_as_such_before_the_writer_lock_and_its_fields() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let editor = admin(&ctx).await;
        let writer = post_writer(&ctx).await;
        let published = Resource::Posts.create(&server, &ctx, &editor).await;
        let draft = Resource::Posts.create(&server, &ctx, &editor).await;
        // A live author for the published post, and one in the trash.
        write(
            &ctx,
            &format!(
                "INSERT INTO authors (id, name, deleted_at) VALUES (950, 'Őz szakkör', NULL), \
                 (952, 'Törölt szakkör', '2026-12-07 08:00+00'); \
                 UPDATE posts SET published = true, author_id = 950 WHERE id = {published}"
            ),
        )
        .await;
        let published_path = Resource::Posts.path(published);
        let draft_path = Resource::Posts.path(draft);
        let loaded_published = read(&server, &ctx, &editor, &published_path).await;
        let loaded_draft = read(&server, &ctx, &editor, &draft_path).await;
        let published_versions = saved_meanwhile(&ctx, "posts", published).await;
        let draft_versions = saved_meanwhile(&ctx, "posts", draft).await;

        let draft_with = |member: &str, value: Value| {
            let mut body = Resource::Posts.edited(&loaded_draft, "Más");
            body[member] = value;
            body
        };
        let cases = [
            Ordered {
                case: "a writer's save of a published post",
                actor: &writer,
                route: (Method::PUT, published_path.clone()),
                body: Resource::Posts.edited(&loaded_published, "Más"),
                versions: published_versions.clone(),
                later: (StatusCode::FORBIDDEN, "post.published_locked"),
            },
            Ordered {
                case: "a writer's featured draft",
                actor: &writer,
                route: (Method::PUT, draft_path.clone()),
                body: draft_with("featured", json!(true)),
                versions: draft_versions.clone(),
                later: (StatusCode::FORBIDDEN, "post.featured_requires_publish"),
            },
            Ordered {
                case: "an author in the trash",
                actor: &editor,
                route: (Method::PUT, draft_path.clone()),
                body: draft_with("author_id", json!(952)),
                versions: draft_versions.clone(),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "field_unavailable_record"),
            },
            Ordered {
                case: "an index image that the post never had",
                actor: &editor,
                route: (Method::PUT, draft_path.clone()),
                body: draft_with("index_image", json!("https://example.test/a.png")),
                versions: draft_versions.clone(),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "field_unknown_image"),
            },
            Ordered {
                case: "a post's revision that it does not have",
                actor: &editor,
                route: (Method::PUT, draft_path),
                body: draft_with("revert_of", json!(99)),
                versions: draft_versions,
                later: (StatusCode::UNPROCESSABLE_ENTITY, "invalid_revert_of"),
            },
        ];
        assert_changed_first(&server, &ctx, &cases).await;

        // An upload reads its version from its body, after the writer lock:
        // a writer's upload to a published post is refused by the lock,
        // whatever version it states, and stores no file.
        let stored_files = files(&volume);
        let (stale, stored) = published_versions;
        for route in ["index_image", "images"] {
            let upload = format!("{published_path}/{route}");
            for version in [&stale, &stored] {
                let parts = [fields_part(&json!({ "version": version })), still_gif()];
                let response = post_parts((&server, &ctx), Some(&writer), &upload, &parts).await;
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    "post.published_locked",
                    &Value::Null,
                    &json!({}),
                    &format!("{upload} {version}"),
                );
            }
        }
        assert_eq!(files(&volume), stored_files, "no file was stored");
        assert_nothing_staged(&volume);
    })
    .await;
}

/// The accounts of the order tests of the accounts' routes, each read and
/// then saved again meanwhile.
struct OrderAccounts {
    /// An admin.
    admin: User,
    /// An account with every permission but not the `admin` role.
    everything: User,
    /// A writer who may edit accounts.
    editor: User,
    /// An account that the others edit.
    user: User,
    /// Each account's answer, read before it was saved again, by id.
    loaded: HashMap<i64, Value>,
    /// Each account's stale and stored version, by id.
    versions: HashMap<i64, (Value, Value)>,
}

impl OrderAccounts {
    /// Creates the accounts, and a fifth one whose address is taken,
    /// `masik@example.test`, reads the first four and saves them again.
    ///
    /// - `server`, `ctx`: the test's server and application.
    async fn new(server: &TestServer, ctx: &AppContext) -> Self {
        let admin = admin(ctx).await;
        let everything = granted(ctx, "minden@example.test", &Permission::ALL).await;
        let editor = account_with(
            ctx,
            "iro@example.test",
            &[Role::Writer],
            &[Permission::EditUsers],
            |_| {},
        )
        .await;
        let user = account_with(ctx, "anna@example.test", &[Role::Secretary], &[], |_| {}).await;
        granted(ctx, "masik@example.test", &[]).await;
        let mut loaded = HashMap::new();
        let mut versions = HashMap::new();
        for account in [&admin, &everything, &editor, &user] {
            let path = Resource::Users.path(account.id);
            loaded.insert(account.id, read(server, ctx, &admin, &path).await);
            versions.insert(account.id, saved_meanwhile(ctx, "users", account.id).await);
        }
        Self {
            admin,
            everything,
            editor,
            user,
            loaded,
            versions,
        }
    }

    /// The update of `account` as it was read, with `member` set to `value`.
    ///
    /// - `account`: one of the accounts.
    /// - `member`: a member of the update's body.
    /// - `value`: its value.
    fn edit(&self, account: &User, member: &str, value: Value) -> Value {
        let mut body = Resource::Users.edited(&self.loaded[&account.id], &account.name);
        body[member] = value;
        body
    }

    /// The stale and the stored version of `account`.
    ///
    /// - `account`: one of the accounts.
    fn versions(&self, account: &User) -> (Value, Value) {
        self.versions[&account.id].clone()
    }
}

#[tokio::test]
async fn an_account_over_a_newer_version_is_refused_as_such_before_its_guards_and_its_fields() {
    with_server(|server, ctx| async move {
        let accounts = OrderAccounts::new(&server, &ctx).await;
        let OrderAccounts {
            admin,
            everything,
            editor,
            user,
            ..
        } = &accounts;
        let put_to = |account: &User| (Method::PUT, Resource::Users.path(account.id));
        let forbidden = StatusCode::FORBIDDEN;
        let cases = [
            Ordered {
                case: "one's own address",
                actor: editor,
                route: put_to(editor),
                body: accounts.edit(editor, "email", json!("uj@example.test")),
                versions: accounts.versions(editor),
                later: (forbidden, "user.own_email"),
            },
            Ordered {
                case: "one's own roles",
                actor: admin,
                route: put_to(admin),
                body: accounts.edit(admin, "roles", json!([])),
                versions: accounts.versions(admin),
                later: (forbidden, "user.own_grants"),
            },
            Ordered {
                case: "the admin role, given by an account without it",
                actor: everything,
                route: put_to(user),
                body: accounts.edit(user, "roles", json!(["admin"])),
                versions: accounts.versions(user),
                later: (forbidden, "user.admin_role"),
            },
            Ordered {
                case: "a role that the editor does not hold",
                actor: editor,
                route: put_to(user),
                body: accounts.edit(user, "roles", json!(["supervisor"])),
                versions: accounts.versions(user),
                later: (forbidden, "user.grant_not_held"),
            },
            // The accounts' update checks its fields after the guards.
            Ordered {
                case: "an empty name",
                actor: admin,
                route: put_to(user),
                body: accounts.edit(user, "name", json!("")),
                versions: accounts.versions(user),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "field_required"),
            },
            Ordered {
                case: "a taken address",
                actor: admin,
                route: put_to(user),
                body: accounts.edit(user, "email", json!("masik@example.test")),
                versions: accounts.versions(user),
                later: (StatusCode::CONFLICT, "user.email_taken"),
            },
            Ordered {
                case: "an account's revision that it does not have",
                actor: admin,
                route: put_to(user),
                body: accounts.edit(user, "revert_of", json!(99)),
                versions: accounts.versions(user),
                later: (StatusCode::UNPROCESSABLE_ENTITY, "invalid_revert_of"),
            },
        ];
        assert_changed_first(&server, &ctx, &cases).await;
    })
    .await;
}

#[tokio::test]
async fn a_state_step_over_a_newer_version_is_refused_as_such_before_its_guards() {
    with_server(|server, ctx| async move {
        let accounts = OrderAccounts::new(&server, &ctx).await;
        let OrderAccounts {
            admin,
            everything,
            editor,
            ..
        } = &accounts;
        let step_of = |account: &User| {
            let path = format!("{}/deactivate", Resource::Users.path(account.id));
            (Method::POST, path)
        };
        let cases = [
            Ordered {
                case: "one's own deactivation",
                actor: editor,
                route: step_of(editor),
                body: json!({}),
                versions: accounts.versions(editor),
                later: (StatusCode::FORBIDDEN, "user.own_state"),
            },
            Ordered {
                case: "an admin's deactivation by an account without the role",
                actor: everything,
                route: step_of(admin),
                body: json!({}),
                versions: accounts.versions(admin),
                later: (StatusCode::FORBIDDEN, "user.admin_account"),
            },
        ];
        assert_changed_first(&server, &ctx, &cases).await;
    })
    .await;
}
