//! `POST /api/admin/media/files?path=&conflict=`, the media library's upload
//! (parity FILE-01; ADR 0015 §3, §5, §6): who may call it, what it answers,
//! the editor's choice on a name conflict, every refusal with its code, the
//! activity entry and the upload metrics. The file-system side has its own
//! tests (`tests/models/media_library_upload.rs`). Every account and file is
//! invented and every test has a media volume of its own.

use std::{fs, net::SocketAddr, path::PathBuf, time::Duration};

use axum::{
    body::to_bytes,
    extract::Request,
    http::{
        Method, StatusCode,
        header::{CONTENT_TYPE, COOKIE, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::trim_trailing_slash,
    controllers::{
        admin::{JSON_BODY_LIMIT, media::MediaUploads, media_library::MediaLibrary},
        metrics::Metrics,
    },
    domain::{
        authz::{Permission, Role},
        base_url::BaseUrl,
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::EntityTrait as _;
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt as _,
    net::{TcpListener, TcpStream},
};
use tower::ServiceExt as _;

use super::media_upload::{BOUNDARY, body_of, configured_body_limit};
use crate::support::{
    ADMIN_ORIGIN, CLI_PUBLIC_SITE_URL, TempMedia,
    admin_probe::{account_with, session_token},
    image_fixture,
    office_files::zip_file,
    stale_save::image_upload_version,
    time_limit, with_app, with_server,
};

/// The route.
pub(super) const FILES: &str = "/api/admin/media/files";

/// How a multipart part named `fields` starts its name.
const FIELDS_NAME: &[u8] = b"name=\"fields\"";

/// An invented PDF, by its first bytes.
const PDF: &[u8] = b"%PDF-1.7\nan invented document";

/// Points the app's library and uploads at a new volume with an empty
/// `uploads/docs/`, and keeps `min_free_bytes` free on it.
pub(super) fn use_volume(ctx: &AppContext, min_free_bytes: u64) -> TempMedia {
    let volume = TempMedia::new();
    fs::create_dir_all(volume.settings().root.join("uploads/docs")).expect("create the folder");
    let media = volume.settings_with_reserve(min_free_bytes);
    let mut uploads = ctx.shared_store.get::<MediaUploads>().expect("registered");
    uploads.media = media.clone();
    ctx.shared_store.insert(uploads);
    ctx.shared_store.insert(MediaLibrary {
        media,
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

/// One multipart part with its leading boundary, declared as HTML: what a
/// client declares decides nothing.
pub(super) fn part(name: &str, file_name: &str, content: &[u8]) -> Vec<u8> {
    part_declared_as("text/html", name, file_name, content)
}

/// [`part`] with the content type that the client declares.
pub(super) fn part_declared_as(
    content_type: &str,
    name: &str,
    file_name: &str,
    content: &[u8],
) -> Vec<u8> {
    let head = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"; \
         filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n"
    );
    [head.as_bytes(), content, b"\r\n"].concat()
}

/// The session cookie of `user`.
pub(super) fn session_cookie(ctx: &AppContext, user: &User) -> String {
    let token = session_token(ctx, user, SessionScope::Admin);
    format!("{SESSION_COOKIE_NAME}={token}")
}

/// POSTs `parts` to [`FILES`] with `query`, as `user` or without a session.
async fn send(
    app: (&TestServer, &AppContext),
    user: Option<&User>,
    query: &str,
    parts: &[Vec<u8>],
) -> TestResponse {
    post_parts(app, user, &format!("{FILES}{query}"), parts).await
}

/// POSTs `parts` to `path`, as `user` or without a session. An image upload of
/// an existing record whose parts do not start with `fields` gets the record's
/// stored version as that first part, as the admin sends it
/// (`support::stale_save::image_upload_version`, ADR 0064).
pub(super) async fn post_parts(
    (server, ctx): (&TestServer, &AppContext),
    user: Option<&User>,
    path: &str,
    parts: &[Vec<u8>],
) -> TestResponse {
    let mut parts = parts.to_vec();
    let named_fields = |part: &Vec<u8>| {
        part.windows(FIELDS_NAME.len())
            .any(|window| window == FIELDS_NAME)
    };
    if !parts.first().is_some_and(named_fields)
        && let Some(version) = image_upload_version(&ctx.db, path).await
    {
        let fields = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"fields\"\r\n\r\n{version}\r\n"
        );
        parts.insert(0, fields.into_bytes());
    }
    let mut request = server
        .method(Method::POST, path)
        .add_header(ORIGIN, ADMIN_ORIGIN);
    if let Some(user) = user {
        request = request.add_header(COOKIE, session_cookie(ctx, user));
    }
    let end = format!("--{BOUNDARY}--\r\n");
    let content_type = format!("multipart/form-data; boundary={BOUNDARY}");
    request
        .bytes([parts.concat(), end.into_bytes()].concat().into())
        .content_type(&content_type)
        .await
}

/// Asserts the refusal `code` with `status` and `field`, and returns its
/// `params`.
pub(super) fn assert_refused(
    response: &TestResponse,
    status: u16,
    code: &str,
    field: &Value,
) -> Value {
    let body = response.json::<Value>();
    assert_eq!(response.status_code().as_u16(), status, "{body}");
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
    body["params"].clone()
}

/// The value of a series of the app's metrics.
pub(super) fn metric(ctx: &AppContext, series: &str) -> f64 {
    let metrics = ctx.shared_store.get::<Metrics>().expect("registered");
    let text = metrics.render().expect("renders");
    text.lines()
        .find_map(|line| line.strip_prefix(series)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("no {series} in\n{text}"))
        .parse()
        .expect("a number")
}

#[tokio::test]
async fn manage_media_may_upload_and_nobody_else() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::ManageMedia)
            .collect();
        let other = account_with(&ctx, "mas@example.test", &[], &everything_else, |_| {}).await;
        let parts = [part("file", "a.pdf", PDF)];
        for (user, status, code) in [
            (None, 401, "unauthorized"),
            (Some(&other), 403, "forbidden"),
        ] {
            let response = send(app, user, "?path=uploads", &parts).await;
            assert_refused(&response, status, code, &Value::Null);
        }
        assert_eq!(
            TempMedia::files(&volume.settings().root),
            Vec::<PathBuf>::new()
        );
        // A content role has the permission (ADR 0007 §1).
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let response = send(app, Some(&writer), "?path=uploads", &parts).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
    })
    .await;
}

#[tokio::test]
async fn a_stored_file_is_answered_recorded_and_counted() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = media_manager(&ctx).await;
        let camera = image_fixture("jpeg/camera.jpg");
        let response = send(
            (&server, &ctx),
            Some(&user),
            "?path=uploads%2Fdocs",
            &[part("file", "ke\u{301}p; 1.jpg", &camera)],
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let on_disk =
            fs::read(volume.settings().root.join("uploads/docs/kép; 1.jpg")).expect("stored");
        assert!(on_disk.len() < camera.len());
        let mut body = response.json::<Value>();
        assert!(body["modified_at"].take().is_string(), "{body}");
        assert_eq!(
            body,
            json!({
                "id": "uploads/docs/kép; 1.jpg",
                "name": "kép; 1.jpg",
                "kind": "image",
                "size": on_disk.len(),
                "modified_at": null,
                // ADR 0015 §3: what the admin loads is root-relative.
                "src": "/storage/uploads/docs/k%C3%A9p%3B%201.jpg",
                "public_url":
                    "https://verseghy-gimnazium.net/storage/uploads/docs/k%C3%A9p%3B%201.jpg"
            })
        );

        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "media_upload");
        assert_eq!(entries[0].actor_id, Some(user.id));
        assert_eq!(
            entries[0].request_id.as_deref(),
            response.header("x-request-id").to_str().ok()
        );
        assert_eq!(
            entries[0].details,
            Some(json!({
                "old_path": null,
                "new_path": "uploads/docs/kép; 1.jpg",
                "size": on_disk.len()
            }))
        );

        for (series, value) in [
            (r#"media_uploads_total{outcome="stored"}"#, 1),
            (
                r#"media_upload_bytes_total{stage="received"}"#,
                camera.len(),
            ),
            (r#"media_upload_bytes_total{stage="stored"}"#, on_disk.len()),
            ("media_image_optimisation_seconds_count", 1),
        ] {
            let expected = f64::from(u32::try_from(value).expect("small"));
            assert!(
                (metric(&ctx, series) - expected).abs() < f64::EPSILON,
                "{series}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_quote_in_a_file_name_survives_the_browsers_encoding() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = media_manager(&ctx).await;
        let response = send(
            (&server, &ctx),
            Some(&user),
            "?path=uploads",
            &[part("file", "Terv %22A%22.pdf", PDF)],
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let body = response.json::<Value>();
        assert_eq!(body["name"], json!("Terv \"A\".pdf"));
        assert_eq!(body["src"], json!("/storage/uploads/Terv%20%22A%22.pdf"));
        assert_eq!(
            TempMedia::files(&volume.settings().root),
            [PathBuf::from("uploads/Terv \"A\".pdf")]
        );
    })
    .await;
}

#[tokio::test]
async fn a_conflict_asks_then_replaces_or_keeps_both() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = media_manager(&ctx).await;
        let upload = async |query: &str, name: &str, version: &[u8]| {
            let content = [PDF, version].concat();
            send(
                (&server, &ctx),
                Some(&user),
                &format!("?path=uploads{query}"),
                &[part("file", name, &content)],
            )
            .await
        };
        for (query, status, name) in [
            ("", 201, "terv.pdf"),
            ("&conflict=keep_both", 201, "terv (1).pdf"),
            ("&conflict=replace", 200, "terv.pdf"),
        ] {
            let response = upload(query, "terv.pdf", query.as_bytes()).await;
            assert_eq!(response.status_code().as_u16(), status, "{query}");
            assert_eq!(response.json::<Value>()["name"], json!(name), "{query}");
            assert_eq!(
                fs::read(volume.settings().root.join("uploads").join(name)).expect("stored"),
                [PDF, query.as_bytes()].concat()
            );
        }
        let exists = upload("", "terv.pdf", b"").await;
        assert_eq!(
            assert_refused(&exists, 409, "media.file_exists", &json!("file")),
            json!({"name": "terv.pdf"})
        );
        // A folder of the name cannot be replaced, whatever the choice.
        fs::create_dir(volume.settings().root.join("uploads/mappa.pdf")).expect("create");
        for query in ["", "&conflict=replace"] {
            let taken = upload(query, "mappa.pdf", b"").await;
            assert_eq!(
                assert_refused(&taken, 409, "media.name_taken", &json!("file")),
                json!({"name": "mappa.pdf"})
            );
        }
        assert!(
            (metric(&ctx, r#"media_uploads_total{outcome="conflict"}"#) - 3.0).abs() < f64::EPSILON
        );
    })
    .await;
}

#[tokio::test]
async fn each_refusal_has_its_code_and_stores_nothing() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = media_manager(&ctx).await;
        let long = format!("{}.pdf", "a".repeat(252));
        let archive = zip_file(&["program.exe"]);
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".as_slice();
        let file = json!("file");
        let upload = async |query: &str, parts: &[Vec<u8>]| {
            send((&server, &ctx), Some(&user), query, parts).await
        };
        for (name, content, code) in [
            ("a.svg", svg, "media.type_not_allowed"),
            ("a.zip", &archive, "media.type_not_allowed"),
            ("a.docx", &archive, "media.type_not_allowed"),
            ("a.png", svg, "media.type_not_allowed"),
            ("a.pdf", svg, "media.type_not_allowed"),
            ("a", PDF, "media.type_not_allowed"),
            ("", PDF, "field_required"),
            (".pdf", PDF, "media.invalid_name"),
            ("../a.pdf", PDF, "media.invalid_name"),
            ("a%2Fb.pdf", PDF, "media.invalid_name"),
            // A line break, as a browser sends it.
            ("a%0Ab.pdf", PDF, "media.invalid_name"),
            (&long, PDF, "media.name_too_long"),
            ("a.gif", b"GIF89a", "image_corrupt"),
        ] {
            let response = upload("?path=uploads", &[part("file", name, content)]).await;
            assert_refused(&response, 422, code, &file);
        }
        let pdf = part("file", "a.pdf", PDF);
        for (query, parts, code, field) in [
            ("", vec![pdf.clone()], "invalid_body", Value::Null),
            (
                "?path=uploads&conflict=overwrite",
                vec![pdf.clone()],
                "invalid_body",
                Value::Null,
            ),
            (
                "?path=uploads&path=uploads",
                vec![pdf.clone()],
                "invalid_body",
                Value::Null,
            ),
            (
                "?path=uploads&mode=0777",
                vec![pdf.clone()],
                "invalid_body",
                Value::Null,
            ),
            ("?path=uploads", vec![], "invalid_body", Value::Null),
            (
                "?path=uploads",
                vec![pdf.clone(), pdf.clone()],
                "invalid_body",
                Value::Null,
            ),
            (
                "?path=uploads/../posts_images",
                vec![pdf.clone()],
                "media.invalid_path",
                json!("path"),
            ),
            (
                "?path=posts_images",
                vec![pdf.clone()],
                "media.invalid_path",
                json!("path"),
            ),
        ] {
            assert_refused(&upload(query, &parts).await, 422, code, &field);
        }
        let missing = upload("?path=uploads/missing", &[pdf]).await;
        assert_refused(&missing, 404, "not_found", &Value::Null);

        for dir in [&volume.settings().root, &volume.settings().tmp_dir] {
            assert_eq!(TempMedia::files(dir), Vec::<PathBuf>::new());
        }
        let entries = activity_log::Entity::find().all(&ctx.db).await;
        assert_eq!(entries.expect("read the entries").len(), 0);
        assert!(
            (metric(&ctx, r#"media_uploads_total{outcome="refused"}"#) - 22.0).abs() < f64::EPSILON
        );
    })
    .await;
}

#[tokio::test]
async fn a_file_may_pass_the_json_limit_and_not_128_mib() {
    with_app(|router, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let cookie = session_cookie(&ctx, &media_manager(&ctx).await);
        let upload = async |total: usize| {
            let request = Request::post(format!("{FILES}?path=uploads"))
                .header(ORIGIN, ADMIN_ORIGIN)
                .header(COOKIE, &cookie)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(body_of("nagy.pdf", PDF, total))
                .expect("a request");
            let response = router.clone().oneshot(request).await.expect("infallible");
            let status = response.status().as_u16();
            let body = to_bytes(response.into_body(), 4096).await.expect("a body");
            let body: Value = serde_json::from_slice(&body).expect("JSON");
            (status, body)
        };

        let (status, body) = upload(configured_body_limit() + 1).await;
        assert_eq!(status, 413, "{body}");
        assert_eq!(body["error"], json!("body_too_large"));
        for dir in [&volume.settings().root, &volume.settings().tmp_dir] {
            assert_eq!(TempMedia::files(dir), Vec::<PathBuf>::new());
        }
        let entries = activity_log::Entity::find().all(&ctx.db).await;
        assert_eq!(entries.expect("read the entries").len(), 0);
        assert!(
            (metric(&ctx, r#"media_uploads_total{outcome="refused"}"#) - 1.0).abs() < f64::EPSILON
        );

        let (status, body) = upload(JSON_BODY_LIMIT + 1).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(body["name"], json!("nagy.pdf"));
    })
    .await;
}

/// Over a real connection, because it is the server that turns the closed
/// connection into an error of the body.
#[tokio::test]
async fn an_upload_cancelled_while_it_is_sent_is_abandoned() {
    with_app(|router, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let cookie = session_cookie(&ctx, &media_manager(&ctx).await);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("an address");
        let service = axum::ServiceExt::<Request>::into_make_service_with_connect_info::<SocketAddr>(
            trim_trailing_slash(router),
        );
        let staged = || TempMedia::files(&volume.settings().tmp_dir).len();
        let client = async {
            let head = format!(
                "POST {FILES}?path=uploads HTTP/1.1\r\nHost: localhost\r\nOrigin: {ADMIN_ORIGIN}\r\n\
                 Cookie: {cookie}\r\nContent-Type: multipart/form-data; boundary={BOUNDARY}\r\n\
                 Content-Length: 1000000\r\n\r\n"
            );
            let mut connection = TcpStream::connect(address).await.expect("connect");
            connection
                .write_all(&[head.as_bytes(), &part("file", "a.pdf", PDF)].concat())
                .await
                .expect("send");
            while staged() == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            drop(connection);
            while metric(&ctx, r#"media_uploads_total{outcome="abandoned"}"#) < 1.0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            ended = axum::serve(listener, service).into_future() => panic!("{ended:?}"),
            cancelled = tokio::time::timeout(time_limit(Duration::from_secs(60)), client) => {
                cancelled.expect("counted as abandoned");
            }
        }
        assert!(metric(&ctx, r#"media_uploads_total{outcome="refused"}"#) < 1.0);
        assert_eq!(staged(), 0);
        assert_eq!(
            TempMedia::files(&volume.settings().root),
            Vec::<PathBuf>::new()
        );
    })
    .await;
}

#[tokio::test]
async fn a_full_or_missing_volume_stores_nothing() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, u64::MAX);
        let user = media_manager(&ctx).await;
        let parts = [part("file", "a.pdf", PDF)];
        let full = send((&server, &ctx), Some(&user), "?path=uploads", &parts).await;
        assert_refused(&full, 507, "insufficient_storage", &Value::Null);

        fs::remove_dir_all(&volume.settings().root).expect("unmount");
        let missing = send((&server, &ctx), Some(&user), "?path=uploads", &parts).await;
        assert_eq!(missing.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!missing.text().contains("settings.media"));
        assert!(!volume.settings().root.exists());
        for outcome in ["no_space", "failed"] {
            let series = format!(r#"media_uploads_total{{outcome="{outcome}"}}"#);
            assert!(
                (metric(&ctx, &series) - 1.0).abs() < f64::EPSILON,
                "{outcome}"
            );
        }
    })
    .await;
}
