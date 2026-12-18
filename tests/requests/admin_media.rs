//! The media library's routes (parity FILE-01; ADR 0015 §5, §6):
//! `GET /api/admin/media?path=` and `POST /api/admin/media/folders`.
//!
//! Who may call them (`manage media`, `401`, `403`), what a folder and a new
//! folder answer, the new folder's activity entry, that no path leaves
//! `uploads/`, and every refusal. The upload is in `admin_media_upload.rs`. The
//! file-system side has its own tests (`tests/models/media_library.rs`). Every
//! account is invented and every test has a media volume of its own.

use std::{fs, os::unix::fs::symlink};

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::media_library::MediaLibrary,
    domain::{
        authz::{Permission, Role},
        base_url::BaseUrl,
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, users::Model as User},
};
use loco_rs::app::AppContext;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use sea_orm::{ConnectionTrait as _, EntityTrait as _};
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN, CLI_PUBLIC_SITE_URL, TempMedia,
    admin_probe::{account_with, session_token},
    with_server,
};

/// The list.
const MEDIA: &str = "/api/admin/media";

/// The new folder.
const FOLDERS: &str = "/api/admin/media/folders";

/// Points the app's media library at a new volume with
/// `uploads/posts/Kép 1.jpg`, and the copied URLs at the production site.
fn use_volume(ctx: &AppContext) -> TempMedia {
    let volume = TempMedia::new();
    let posts = volume.settings().root.join("uploads/posts");
    fs::create_dir_all(&posts).expect("create the folder");
    fs::write(posts.join("Kép 1.jpg"), b"invented").expect("write the file");
    ctx.shared_store.insert(MediaLibrary {
        media: volume.settings().clone(),
        public_site_url: BaseUrl::parse(CLI_PUBLIC_SITE_URL).expect("a base URL"),
    });
    volume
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

/// Asserts the refusal `code` with `status` and `field`.
fn assert_refused(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    let body = response.json::<Value>();
    assert_eq!(response.status_code(), status, "{body}");
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
}

#[tokio::test]
async fn manage_media_may_browse_and_create_and_nobody_else() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx);
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::ManageMedia)
            .collect();
        let refused = account_with(&ctx, "mas@example.test", &[], &everything_else, |_| {}).await;
        let body = json!({"parent": "uploads", "name": "new"});
        let calls = [
            (Method::GET, MEDIA, None),
            (Method::POST, FOLDERS, Some(&body)),
        ];
        for (method, path, body) in calls.clone() {
            assert_refused(
                &call(&server, &ctx, None, method.clone(), path, body).await,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                &Value::Null,
            );
            assert_refused(
                &call(&server, &ctx, Some(&refused), method, path, body).await,
                StatusCode::FORBIDDEN,
                "forbidden",
                &Value::Null,
            );
        }
        assert!(!volume.settings().root.join("uploads/new").exists());
        // A content role has the permission (ADR 0007 §1).
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        for (method, path, body) in calls {
            let response = call(&server, &ctx, Some(&writer), method, path, body).await;
            assert!(response.status_code().is_success(), "{path}");
            assert_eq!(response.header("cache-control"), "no-store", "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_folder_is_listed_with_public_urls() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx);
        let user = media_manager(&ctx).await;
        let get = async |query: &str| {
            let path = format!("{MEDIA}{query}");
            let response = call(&server, &ctx, Some(&user), Method::GET, &path, None).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            let mut body = response.json::<Value>();
            // The volume's clock, checked in the model's tests.
            let modified_at = body["data"][0]["modified_at"].take();
            assert!(modified_at.is_string(), "{body}");
            body
        };
        let top = json!({
            "data": [{
                "id": "uploads/posts",
                "name": "posts",
                "kind": "folder",
                "size": null,
                "modified_at": null,
                "src": null,
                "public_url": null
            }],
            "total": 1
        });
        assert_eq!(get("").await, top);
        assert_eq!(get("?path=uploads").await, top);
        assert_eq!(
            get("?path=uploads%2Fposts").await,
            json!({
                "data": [{
                    "id": "uploads/posts/Kép 1.jpg",
                    "name": "Kép 1.jpg",
                    "kind": "image",
                    "size": 8,
                    "modified_at": null,
                    // ADR 0015 §3: what the admin loads is root-relative.
                    "src": "/storage/uploads/posts/K%C3%A9p%201.jpg",
                    "public_url":
                        "https://verseghy-gimnazium.net/storage/uploads/posts/K%C3%A9p%201.jpg"
                }],
                "total": 1
            })
        );
    })
    .await;
}

#[tokio::test]
async fn no_path_leaves_uploads() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx);
        let root = &volume.settings().root;
        fs::create_dir(root.join("posts_images")).expect("create");
        symlink(root.join("posts_images"), root.join("uploads/link")).expect("link");
        let user = media_manager(&ctx).await;
        for path in [
            "",
            "/uploads",
            "uploads/",
            "posts_images",
            "..",
            "uploads/../posts_images",
            "uploads/%2e%2e/posts_images",
            "uploads%2F..%2Fposts_images",
            "uploads/a%5C..",
            "uploads/a\0",
            "uploads/.hidden",
            "uploads\\posts",
        ] {
            // Encoded once, so the server reads `path` as written here.
            let query = form_query(path);
            assert_refused(
                &call(&server, &ctx, Some(&user), Method::GET, &query, None).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                &json!("path"),
            );
            let body = json!({"parent": path, "name": "new"});
            assert_refused(
                &call(
                    &server,
                    &ctx,
                    Some(&user),
                    Method::POST,
                    FOLDERS,
                    Some(&body),
                )
                .await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "media.invalid_path",
                &json!("parent"),
            );
        }
        // A link, a file and a missing folder look alike.
        for path in ["uploads/link", "uploads/posts/Kép 1.jpg", "uploads/missing"] {
            let body = json!({"parent": path, "name": "new"});
            for response in [
                call(
                    &server,
                    &ctx,
                    Some(&user),
                    Method::GET,
                    &form_query(path),
                    None,
                )
                .await,
                call(
                    &server,
                    &ctx,
                    Some(&user),
                    Method::POST,
                    FOLDERS,
                    Some(&body),
                )
                .await,
            ] {
                assert_refused(&response, StatusCode::NOT_FOUND, "not_found", &Value::Null);
            }
        }
        assert!(!root.join("posts_images/new").exists());
    })
    .await;
}

/// The list's path with `path` as its encoded parameter.
fn form_query(path: &str) -> String {
    let encoded = utf8_percent_encode(path, NON_ALPHANUMERIC);
    format!("{MEDIA}?path={encoded}")
}

#[tokio::test]
async fn the_list_takes_only_its_path_once() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx);
        let user = media_manager(&ctx).await;
        for (query, code, field) in [
            ("?page=1", "unknown_filter", "page"),
            ("?path=uploads&q=a", "unknown_filter", "q"),
            ("?path=uploads&path=uploads", "invalid_filter", "path"),
        ] {
            let path = format!("{MEDIA}{query}");
            assert_refused(
                &call(&server, &ctx, Some(&user), Method::GET, &path, None).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_new_folder_is_trimmed_normalised_and_answered() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx);
        let user = media_manager(&ctx).await;
        let post = async |body: Value| {
            call(
                &server,
                &ctx,
                Some(&user),
                Method::POST,
                FOLDERS,
                Some(&body),
            )
            .await
        };
        let response = post(json!({"parent": "uploads/posts", "name": " ke\u{301}pek "})).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let mut created = response.json::<Value>();
        assert!(created["modified_at"].take().is_string(), "{created}");
        assert_eq!(
            created,
            json!({
                "id": "uploads/posts/képek",
                "name": "képek",
                "kind": "folder",
                "size": null,
                "modified_at": null,
                "src": null,
                "public_url": null
            })
        );
        assert!(volume.settings().root.join("uploads/posts/képek").is_dir());
        let request_id = response.header("x-request-id");

        // The same name again, in the other spelling of its accent.
        let taken = post(json!({"parent": "uploads/posts", "name": "képek"})).await;
        assert_refused(
            &taken,
            StatusCode::CONFLICT,
            "media.name_taken",
            &json!("name"),
        );
        assert_eq!(taken.json::<Value>()["params"], json!({"name": "képek"}));

        let long = "a".repeat(256);
        for (name, code) in [
            (" ", "field_required"),
            ("..", "media.invalid_name"),
            (".git", "media.invalid_name"),
            ("a/b", "media.invalid_name"),
            ("a%2Fb", "media.invalid_name"),
            ("a\0b", "media.invalid_name"),
            (long.as_str(), "media.name_too_long"),
        ] {
            assert_refused(
                &post(json!({"parent": "uploads", "name": name})).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!("name"),
            );
        }
        for body in [
            json!({"parent": "uploads"}),
            json!(["uploads", "a"]),
            json!({"parent": "uploads", "name": "a", "mode": "0777"}),
        ] {
            assert_refused(
                &post(body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
            );
        }

        // One entry: the refused requests wrote none (ADR 0053).
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "media_folder_create");
        assert_eq!(entries[0].actor_id, Some(user.id));
        assert_eq!(entries[0].request_id.as_deref(), request_id.to_str().ok());
        assert_eq!(
            entries[0].details,
            Some(json!({"old_path": null, "new_path": "uploads/posts/képek", "size": null}))
        );
    })
    .await;
}

#[tokio::test]
async fn a_folder_whose_entry_cannot_be_written_is_a_server_error() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx);
        let user = media_manager(&ctx).await;
        ctx.db
            .execute_unprepared(
                "ALTER TABLE activity_log ADD CONSTRAINT an_invented_failure \
                 CHECK (action <> 'media_folder_create')",
            )
            .await
            .expect("add the constraint");
        let body = json!({"parent": "uploads", "name": "a"});
        let response = call(
            &server,
            &ctx,
            Some(&user),
            Method::POST,
            FOLDERS,
            Some(&body),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        // Why it failed goes to the log, never to the client.
        assert_eq!(
            response.json::<Value>(),
            json!({"error": "internal_server_error", "description": "Internal Server Error"})
        );
        // No folder without its entry (ADR 0053).
        assert!(!volume.settings().root.join("uploads/a").exists());
    })
    .await;
}

#[tokio::test]
async fn an_unmounted_or_wrong_volume_is_a_server_error() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx);
        let root = &volume.settings().root;
        let user = media_manager(&ctx).await;
        let body = json!({"parent": "uploads", "name": "a"});
        let calls = [
            (Method::GET, MEDIA, None),
            (Method::POST, FOLDERS, Some(&body)),
        ];
        // First an `uploads` that is a file, then no volume at all.
        fs::remove_dir_all(root.join("uploads")).expect("remove");
        fs::write(root.join("uploads"), b"invented").expect("write");
        for mounted in [true, false] {
            if !mounted {
                fs::remove_dir_all(root).expect("unmount");
            }
            for (method, path, body) in calls.clone() {
                let response = call(&server, &ctx, Some(&user), method, path, body).await;
                assert_eq!(
                    response.status_code(),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "{path}, mounted: {mounted}"
                );
                // The path on the server goes to the log, never to the client.
                assert!(!response.text().contains("settings.media"), "{path}");
            }
        }
        assert!(!root.exists());
    })
    .await;
}
