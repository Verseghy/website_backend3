//! The rename, the move and the references of the media library (parity
//! FILE-01; ADR 0015 §5): `POST /api/admin/media/rename`,
//! `POST /api/admin/media/move` and `GET /api/admin/media/references?path=`.
//!
//! Who may call them (`manage media`, `401`, `403`), what they answer, the
//! `media_rename` and `media_move` entries with the old and the new path,
//! every refusal with its code and field, and that the references find a
//! post's body stored through the editor's write path with the address raw
//! and percent-encoded, live and in the trash, and a page's. The file-system
//! side has its own tests (`tests/models/media_library_relocate.rs`). Every
//! account, post and page is invented and every test has a media volume of
//! its own.

use std::{fs, os::unix::fs::symlink};

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait as _, EntityTrait as _, QueryOrder as _};
use serde_json::{Value, json};

use super::{
    admin_media_upload::use_volume,
    admin_posts_write::{LIST as POSTS, assert_envelope, post, request_id, send, write},
};
use crate::support::{
    ADMIN_ORIGIN, CLI_PUBLIC_SITE_URL,
    admin_probe::{account_with, session_token},
    with_server,
};

/// The rename.
const RENAME: &str = "/api/admin/media/rename";

/// The move.
const MOVE: &str = "/api/admin/media/move";

/// The references.
const REFERENCES: &str = "/api/admin/media/references";

/// Calls `path` with a full session of `user`, or without a session, and
/// with the JSON `body`, if any.
async fn call(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> TestResponse {
    let mut request = server.method(method, path).add_header(ORIGIN, ADMIN_ORIGIN);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    request.await
}

/// An account with `manage media` as its only grant.
async fn media_manager(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "mediatar@example.test",
        &[],
        &[Permission::ManageMedia],
        |_| {},
    )
    .await
}

/// The references of `path`, with its query encoded as a form encodes it.
fn references_of(path: &str) -> String {
    let query: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("path", path)
        .finish();
    format!("{REFERENCES}?{query}")
}

/// Every file and folder below `uploads/`, by path, folders as `/`.
fn files(root: &std::path::Path) -> Vec<(String, String)> {
    let uploads = root.join("uploads");
    let mut found = Vec::new();
    let mut stack = vec![uploads.clone()];
    while let Some(folder) = stack.pop() {
        for item in fs::read_dir(&folder).expect("read") {
            let item = item.expect("an entry").path();
            let relative = item
                .strip_prefix(&uploads)
                .expect("below")
                .to_string_lossy()
                .into_owned();
            let kind = fs::symlink_metadata(&item).expect("stat").file_type();
            if kind.is_dir() {
                stack.push(item.clone());
                found.push((relative, "/".to_owned()));
            } else if kind.is_symlink() {
                found.push((relative, "->".to_owned()));
            } else {
                found.push((relative, fs::read_to_string(&item).expect("read")));
            }
        }
    }
    found.sort();
    found
}

/// The activity entries: actor, request id, action and details, oldest
/// first.
async fn entries(ctx: &AppContext) -> Vec<(Option<i64>, Option<String>, String, Value)> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .filter(|entry| entry.action.starts_with("media_"))
        .map(|entry| {
            assert_eq!(entry.ip, None);
            assert_eq!(entry.label, None);
            (
                entry.actor_id,
                entry.request_id,
                entry.action,
                entry.details.expect("details"),
            )
        })
        .collect()
}

#[tokio::test]
async fn manage_media_may_rename_move_and_look_up_and_nobody_else() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/a.pdf"), "a").expect("write");
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::ManageMedia)
            .collect();
        let refused = account_with(&ctx, "mas@example.test", &[], &everything_else, |_| {}).await;
        let rename = json!({"path": "uploads/a.pdf", "name": "b.pdf"});
        let moved = json!({"path": "uploads/b.pdf", "folder": "uploads/docs"});
        let lookup = references_of("uploads/a.pdf");
        let calls = [
            (Method::GET, lookup.as_str(), None),
            (Method::POST, RENAME, Some(&rename)),
            (Method::POST, MOVE, Some(&moved)),
        ];
        for (method, path, body) in calls.clone() {
            let response = call(&server, &ctx, None, method.clone(), path, body).await;
            assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED, "{path}");
            let response = call(&server, &ctx, Some(&refused), method, path, body).await;
            assert_eq!(response.status_code(), StatusCode::FORBIDDEN, "{path}");
        }
        assert!(root.join("uploads/a.pdf").exists());
        // A content role has the permission (ADR 0007 §1).
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        for (method, path, body) in calls {
            let response = call(&server, &ctx, Some(&writer), method, path, body).await;
            assert_eq!(
                response.status_code(),
                StatusCode::OK,
                "{path}: {}",
                response.text()
            );
            assert_eq!(response.header("cache-control"), "no-store", "{path}");
        }
        assert_eq!(
            fs::read_to_string(root.join("uploads/docs/b.pdf")).expect("read"),
            "a"
        );
    })
    .await;
}

#[tokio::test]
async fn a_rename_and_a_move_answer_the_entry_and_record_both_paths() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::create_dir_all(root.join("uploads/Képek/2026")).expect("create");
        fs::write(root.join("uploads/docs/Meghívó.pdf"), "meghívó").expect("write");
        let user = media_manager(&ctx).await;

        let renamed = call(
            &server,
            &ctx,
            Some(&user),
            Method::POST,
            RENAME,
            Some(&json!({"path": "uploads/docs/Meghívó.pdf", "name": "  Meghívó (új).PDF "})),
        )
        .await;
        assert_eq!(renamed.status_code(), StatusCode::OK, "{}", renamed.text());
        let renamed_id = request_id(&renamed);
        let body = renamed.json::<Value>();
        assert_eq!(body["id"], "uploads/docs/Meghívó (új).PDF");
        assert_eq!(body["name"], "Meghívó (új).PDF");
        assert_eq!(body["kind"], "pdf");
        assert_eq!(body["size"], 9);
        assert_eq!(body["src"], "/storage/uploads/docs/Megh%C3%ADv%C3%B3%20%28%C3%BAj%29.PDF");
        assert_eq!(
            body["public_url"],
            format!("{CLI_PUBLIC_SITE_URL}/storage/uploads/docs/Megh%C3%ADv%C3%B3%20%28%C3%BAj%29.PDF")
        );

        let moved = call(
            &server,
            &ctx,
            Some(&user),
            Method::POST,
            MOVE,
            Some(&json!({"path": "uploads/Képek", "folder": "uploads/docs"})),
        )
        .await;
        assert_eq!(moved.status_code(), StatusCode::OK, "{}", moved.text());
        let moved_id = request_id(&moved);
        let body = moved.json::<Value>();
        assert_eq!(body["id"], "uploads/docs/Képek");
        assert_eq!(body["kind"], "folder");
        assert_eq!((&body["size"], &body["src"], &body["public_url"]), (&Value::Null, &Value::Null, &Value::Null));

        assert_eq!(
            files(&root),
            [
                ("docs", "/"),
                ("docs/Képek", "/"),
                ("docs/Képek/2026", "/"),
                ("docs/Meghívó (új).PDF", "meghívó"),
            ]
            .map(|(path, shown)| (path.to_owned(), shown.to_owned()))
        );
        assert_eq!(
            entries(&ctx).await,
            [
                (
                    Some(user.id),
                    Some(renamed_id),
                    "media_rename".to_owned(),
                    json!({
                        "old_path": "uploads/docs/Meghívó.pdf",
                        "new_path": "uploads/docs/Meghívó (új).PDF",
                        "size": 9,
                    })
                ),
                (
                    Some(user.id),
                    Some(moved_id),
                    "media_move".to_owned(),
                    json!({"old_path": "uploads/Képek", "new_path": "uploads/docs/Képek", "size": null})
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "a table, not logic: one row per refusal, each sent and checked the same way"
)]
async fn every_refusal_has_its_code_and_field_and_changes_nothing() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        let outside = volume.base().join("outside");
        fs::create_dir_all(&outside).expect("create");
        fs::write(outside.join("titok.pdf"), "titok").expect("write");
        fs::create_dir_all(root.join("posts_images")).expect("create");
        fs::write(root.join("posts_images/index.jpg"), "kép").expect("write");
        fs::write(root.join("uploads/a.pdf"), "a").expect("write");
        fs::write(root.join("uploads/b.pdf"), "b").expect("write");
        fs::create_dir_all(root.join("uploads/docs/belső")).expect("create");
        symlink(&outside, root.join("uploads/link")).expect("link");
        // A name in NFD and its NFC twin in another folder.
        fs::write(root.join("uploads/ke\u{301}p.jpg"), "kép").expect("write");
        fs::write(root.join("uploads/docs/kép.jpg"), "másik kép").expect("write");
        // The folder of the Diáktoll issues' PDFs.
        fs::create_dir_all(root.join("uploads/diaktoll")).expect("create");
        let before = files(&root);
        let user = media_manager(&ctx).await;
        let long = "a".repeat(252);
        let cases: [(&str, Value, StatusCode, &str, Value, Value); 30] = [
            // The body.
            (
                RENAME,
                json!(["uploads/a.pdf", "c.pdf"]),
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                Value::Null,
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": "c.pdf", "mode": "0777"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                Value::Null,
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/a.pdf"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                Value::Null,
                json!({}),
            ),
            // Paths outside `uploads/`: an entity image's folder, `..`, an
            // absolute path, an encoded separator.
            (
                RENAME,
                json!({"path": "posts_images/index.jpg", "name": "más.jpg"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("path"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "posts_images/index.jpg", "folder": "uploads"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("path"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/a.pdf", "folder": "posts_images"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("folder"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/a.pdf", "folder": "uploads/.."}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("folder"),
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/../posts_images/index.jpg", "name": "x.jpg"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("path"),
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "/uploads/a.pdf", "name": "c.pdf"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("path"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/a.pdf", "folder": "uploads/docs%2F..%2F.."}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("folder"),
                json!({}),
            ),
            // The new name.
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": "  "}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_required",
                json!("name"),
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": "../c.pdf"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_name",
                json!("name"),
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": ".htaccess"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_name",
                json!("name"),
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": format!("{long}é.pdf")}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.name_too_long",
                json!("name"),
                json!({"max": 255}),
            ),
            // The paths alone.
            (
                RENAME,
                json!({"path": "uploads", "name": "feltöltések"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.top_folder",
                json!("path"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads", "folder": "uploads/docs"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.top_folder",
                json!("path"),
                json!({}),
            ),
            // The folder of the Diáktoll issues' PDFs.
            (
                RENAME,
                json!({"path": "uploads/diaktoll", "name": "Diáktoll"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.fixed_folder",
                json!("path"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/diaktoll", "folder": "uploads/docs"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.fixed_folder",
                json!("path"),
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/docs", "folder": "uploads/docs/belső"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.move_into_itself",
                json!("folder"),
                json!({}),
            ),
            // Missing, or a symbolic link on the way.
            (
                RENAME,
                json!({"path": "uploads/nincs.pdf", "name": "c.pdf"}),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/a.pdf", "folder": "uploads/nincs"}),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/link/titok.pdf", "name": "c.pdf"}),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
                json!({}),
            ),
            (
                RENAME,
                json!({"path": "uploads/link", "name": "más"}),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
                json!({}),
            ),
            (
                MOVE,
                json!({"path": "uploads/a.pdf", "folder": "uploads/link"}),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
                json!({}),
            ),
            // Another extension.
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": "a.html"}),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.extension_changed",
                json!("name"),
                json!({}),
            ),
            // A name that the target folder has.
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": "b.pdf"}),
                StatusCode::CONFLICT,
                "media.name_taken",
                json!("name"),
                json!({"name": "b.pdf"}),
            ),
            (
                RENAME,
                json!({"path": "uploads/a.pdf", "name": "a.pdf"}),
                StatusCode::CONFLICT,
                "media.name_taken",
                json!("name"),
                json!({"name": "a.pdf"}),
            ),
            (
                RENAME,
                json!({"path": "uploads/docs", "name": "link"}),
                StatusCode::CONFLICT,
                "media.name_taken",
                json!("name"),
                json!({"name": "link"}),
            ),
            (
                MOVE,
                json!({"path": "uploads/docs/belső", "folder": "uploads/docs"}),
                StatusCode::CONFLICT,
                "media.name_taken",
                json!("folder"),
                json!({"name": "belső"}),
            ),
            // A moved NFD name next to its NFC twin.
            (
                MOVE,
                json!({"path": "uploads/ke\u{301}p.jpg", "folder": "uploads/docs"}),
                StatusCode::CONFLICT,
                "media.name_taken",
                json!("folder"),
                json!({"name": "ke\u{301}p.jpg"}),
            ),
        ];
        for (route, body, status, code, field, params) in cases {
            let response = call(&server, &ctx, Some(&user), Method::POST, route, Some(&body)).await;
            let case = format!("{route} {body}");
            if code == "invalid_body" || code == "not_found" {
                assert_eq!(response.status_code(), status, "{case}");
                assert_eq!(response.json::<Value>()["error"], code, "{case}");
            } else {
                assert_envelope(&response, status, code, &field, &params, &case);
            }
        }
        assert_eq!(files(&root), before);
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_change_whose_entry_cannot_be_written_is_a_server_error_and_undone() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/a.pdf"), "a").expect("write");
        let before = files(&root);
        let user = media_manager(&ctx).await;
        ctx.db
            .execute_unprepared(
                "ALTER TABLE activity_log ADD CONSTRAINT an_invented_failure \
                 CHECK (action NOT IN ('media_rename', 'media_move'))",
            )
            .await
            .expect("add the constraint");
        for (route, body) in [
            (RENAME, json!({"path": "uploads/a.pdf", "name": "b.pdf"})),
            (
                MOVE,
                json!({"path": "uploads/a.pdf", "folder": "uploads/docs"}),
            ),
        ] {
            let response = call(&server, &ctx, Some(&user), Method::POST, route, Some(&body)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{route}"
            );
            assert_eq!(
                response.json::<Value>(),
                json!({"error": "internal_server_error", "description": "Internal Server Error"})
            );
            assert_eq!(files(&root), before, "{route}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_references_find_bodies_saved_through_the_editor_in_either_encoding() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::create_dir_all(root.join("uploads/Ünnepség [PR]")).expect("create");
        fs::write(root.join("uploads/Ünnepség [PR]/Kép 1.jpg"), "kép").expect("write");
        fs::write(root.join("uploads/Ünnepség [PR]/Kép 10.jpg"), "kép").expect("write");
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;

        // The admin's address, every byte but the unreserved ones encoded,
        // and the raw path, as a hand-written link has it.
        let encoded = "/storage/uploads/%C3%9Cnneps%C3%A9g%20%5BPR%5D/K%C3%A9p%201.jpg";
        let raw = "/storage/uploads/Ünnepség [PR]/Kép 1.jpg";
        let bodies = [
            ("Kódolt kép", format!(r#"<p><img src="{encoded}" alt="Kép" width="350" height="495"></p>"#)),
            ("Nyers kép", format!(r#"<p><img src="{raw}" alt="Kép" width="350" height="495"></p>"#)),
            ("Kódolt link", format!(r#"<p><a href="{encoded}">Kép</a></p>"#)),
            ("Nyers link", format!(r#"<p><a href="{raw}">Kép</a></p>"#)),
            // Another file whose name starts with this one's.
            ("Másik kép", r#"<p><a href="/storage/uploads/Ünnepség [PR]/Kép 10.jpg">Kép</a></p>"#.to_owned()),
        ];
        let mut ids = Vec::new();
        for (title, content) in &bodies {
            let created = send(&server, &ctx, &Method::POST, POSTS, &writer, &post(title)).await;
            assert_eq!(created.status_code(), StatusCode::CREATED, "{title}");
            let id = created.json::<Value>()["id"].as_i64().expect("an id");
            let mut edit = post(title);
            edit["content"] = json!(content);
            let saved = send(&server, &ctx, &Method::PUT, &format!("{POSTS}/{id}"), &writer, &edit).await;
            assert_eq!(saved.status_code(), StatusCode::OK, "{title}: {}", saved.text());
            ids.push(id);
        }
        // One of them in the trash, and a page, which no route writes a
        // body of yet, with the sanitiser's form of the raw image.
        write(&ctx, &format!("UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}", ids[1])).await;
        write(
            &ctx,
            "INSERT INTO pages (id, title, slug, content) VALUES (900, 'Rólunk', 'rolunk', \
             '<p><img src=\"/storage/uploads/%C3%9Cnneps%C3%A9g%20[PR]/K%C3%A9p%201.jpg\" alt=\"Kép\"></p>')",
        )
        .await;

        let response = call(&server, &ctx, Some(&writer), Method::GET, &references_of("uploads/Ünnepség [PR]/Kép 1.jpg"), None).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{}", response.text());
        assert_eq!(
            response.json::<Value>(),
            json!({
                "data": [
                    {"resource": "posts", "id": ids[0], "title": "Kódolt kép", "date": null, "place": null, "trashed": false, "blocks": false},
                    {"resource": "posts", "id": ids[1], "title": "Nyers kép", "date": null, "place": null, "trashed": true, "blocks": false},
                    {"resource": "posts", "id": ids[2], "title": "Kódolt link", "date": null, "place": null, "trashed": false, "blocks": false},
                    {"resource": "posts", "id": ids[3], "title": "Nyers link", "date": null, "place": null, "trashed": false, "blocks": false},
                    {"resource": "pages", "id": 900, "title": "Rólunk", "date": null, "place": null, "trashed": false, "blocks": false},
                ],
                "total": 5,
            })
        );
        // The folder: every body that names a file in it.
        let response = call(&server, &ctx, Some(&writer), Method::GET, &references_of("uploads/Ünnepség [PR]"), None).await;
        assert_eq!(response.json::<Value>()["total"], 6);
        // A folder that no body names.
        let response = call(&server, &ctx, Some(&writer), Method::GET, &references_of("uploads/docs"), None).await;
        assert_eq!(response.json::<Value>(), json!({"data": [], "total": 0}));
    })
    .await;
}

#[tokio::test]
async fn the_references_take_one_path_of_an_entry() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        symlink(volume.base(), volume.settings().root.join("uploads/link")).expect("link");
        let user = media_manager(&ctx).await;
        for (query, status, code, field) in [
            (
                REFERENCES.to_owned(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_required",
                json!("path"),
            ),
            (
                format!("{REFERENCES}?path=uploads&path=uploads"),
                StatusCode::UNPROCESSABLE_ENTITY,
                "",
                Value::Null,
            ),
            (
                format!("{REFERENCES}?folder=uploads"),
                StatusCode::UNPROCESSABLE_ENTITY,
                "",
                Value::Null,
            ),
            (
                references_of("posts_images/a.jpg"),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                json!("path"),
            ),
            (
                references_of("uploads"),
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.top_folder",
                json!("path"),
            ),
            (
                references_of("uploads/nincs.pdf"),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
            ),
            (
                references_of("uploads/link"),
                StatusCode::NOT_FOUND,
                "not_found",
                Value::Null,
            ),
        ] {
            let response = call(&server, &ctx, Some(&user), Method::GET, &query, None).await;
            assert_eq!(
                response.status_code(),
                status,
                "{query}: {}",
                response.text()
            );
            let body = response.json::<Value>();
            if !code.is_empty() {
                assert_eq!(body["error"], code, "{query}: {body}");
                assert_eq!(body["field"], field, "{query}: {body}");
            }
        }
    })
    .await;
}
