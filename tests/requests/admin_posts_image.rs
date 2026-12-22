//! A post's index image (parity POS-H13, POS-F02, MEDIA-01; ADR 0007 §5, ADR
//! 0009, "Post index image", ADR 0011 §4-§6, ADR 0015 §3, §6, ADR 0018 §1.2):
//! the file that a create brings, `POST /api/admin/posts`, the upload that
//! replaces it, `POST /api/admin/posts/{id}/index_image`, and what an edit,
//! `PUT /api/admin/posts/{id}`, does with it.
//!
//! The create: one multipart request of `fields` and `file`. Without a file it
//! is `422 post.index_image_required`, and a refused field is answered before
//! the file is read, so that no file is stored for it. The upload: the writer
//! lock, also for a post that is published while the file arrives. The edit: it
//! keeps the image or brings an earlier one back, names no other and cannot
//! clear it. A stored value that names no file, the index image or an entry of
//! the gallery, is answered as no image, with warnings logged once per post
//! and process within the once-log's bound (research: DECISIONS R77 (D358)),
//! apart from the public post's own about the same row, and a context without
//! that log answers `500` on every route that answers a post and writes
//! nothing. No step removes a file. What the index image's upload shares with
//! the gallery's, `POST /api/admin/posts/{id}/images`, runs here over both
//! routes (`UPLOAD_ROUTES`): a full volume, a refusal before the file, a post
//! that the path cannot name, and a save that fails after its file is stored;
//! `admin_posts_gallery.rs` has the rest of the gallery.
//! `admin_authors_image.rs` covers what every entity's image upload shares,
//! and `admin_posts_write.rs` the other fields.
//! Every account and post is invented, and every test has a media volume of its
//! own.

use std::{
    convert::Infallible,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::Request,
    http::{
        Method, StatusCode,
        header::{CONTENT_TYPE, COOKIE, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::{
        admin::{JSON_BODY_LIMIT, media::media_uploads},
        row_warnings::{ROW_WARNING_CAPACITY, RowWarnings},
        v1::posts::ROUTE as POST_ROUTE,
    },
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        media_rules::is_entity_image_name,
        revision::{REVERT_OF_KEY, Reason},
    },
    models::{activity_log, users::Model as User},
};
use futures_util::{StreamExt as _, stream};
use loco_rs::app::AppContext;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::{
    admin_authors_image::{
        PUBLIC_TARGET, assert_internal_error, assert_no_uploads, assert_uploads, files, warnings_of,
    },
    admin_colleagues_image::WARNINGS_TARGET,
    admin_media_upload::{assert_refused, part, post_parts, session_cookie, use_volume},
    admin_posts_write::{
        LINKS, LIST, PUBLISH, create, fields, flagged, granted, history, post, request_id, send,
        send_raw, stored, totals, write, writer,
    },
    media_upload::BOUNDARY,
    request_log::Log,
};
use crate::support::{
    ADMIN_ORIGIN, TempMedia,
    admin_probe::account_with,
    fixtures::{self, posts::GALLERY},
    image_fixture, public_get, time_limit,
    trash::{bulk_step, call, post_json},
    with_app, with_server,
};

/// The module whose log lines the admin's warnings are.
const TARGET: &str = "backend3::controllers::admin::posts";

/// The folder of the posts' images on the volume and in their addresses.
const FOLDER: &str = "posts_images";

/// The last segment of a post's two upload routes, the index image's and the
/// gallery's, with the folder below `media.root` that each stores its file in.
/// They share their handler's body, so each shared test runs over both.
const UPLOAD_ROUTES: [(&str, &str); 2] = [
    ("index_image", "posts_images/index"),
    ("images", "posts_images"),
];

/// Writes post 900, a draft without an image, as the seed and the legacy
/// import bring one.
const IMAGELESS_DRAFT: &str = "INSERT INTO posts (id, title, color, content_text, preview_token, \
     published, featured) VALUES (900, 'Hír', '#1E88E5', '', 'a', false, false)";

/// A small GIF as the `file` part: the debug build needs long for a PNG.
pub(super) fn still_gif() -> Vec<u8> {
    part("file", "kep.gif", &image_fixture("gif/still.gif"))
}

/// A supervisor, who holds `publish posts` too (ADR 0007 §2).
pub(super) async fn supervisor(ctx: &AppContext) -> User {
    account_with(ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await
}

/// Uploads a small GIF for post `id`.
async fn upload(app: (&TestServer, &AppContext), user: Option<&User>, id: i64) -> TestResponse {
    let path = format!("{LIST}/{id}/index_image");
    post_parts(app, user, &path, &[still_gif()]).await
}

/// The image's address in a saved post.
fn address_in(response: &TestResponse) -> String {
    let post = response.json::<Value>();
    let address = post["index_image"].as_str();
    address
        .unwrap_or_else(|| panic!("no image: {post}"))
        .to_owned()
}

/// The stored value in an index image's address, `index/<name>`.
fn value_in(address: &str) -> &str {
    let value = address.strip_prefix("/storage/posts_images/");
    value.unwrap_or_else(|| panic!("{address} is no post image"))
}

/// Asserts that no upload left a file in the staging directory.
pub(super) fn assert_nothing_staged(volume: &TempMedia) {
    let staged = TempMedia::files(&volume.settings().tmp_dir);
    assert_eq!(staged, Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_create_stores_its_file_and_may_publish_the_post_at_once() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let editor = supervisor(&ctx).await;
        write(&ctx, LINKS).await;
        let parts = [
            fields(&flagged("Hír", true, false).to_string()),
            still_gif(),
        ];
        let response = post_parts((&server, &ctx), Some(&editor), LIST, &parts).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");

        // ADR 0015 §3, §6: a random name below `posts_images/index/`.
        let address = address_in(&response);
        let value = value_in(&address);
        let name = value.strip_prefix("index/").expect("an index image");
        assert!(is_entity_image_name(name), "{name}");
        assert_eq!(files(&volume), [PathBuf::from(FOLDER).join(value)]);
        assert_nothing_staged(&volume);

        // One save: revision 1 has the image already.
        let saved = response.json::<Value>();
        assert_eq!(saved["published"], json!(true));
        let id = saved["id"].as_i64().expect("an id");
        assert_eq!(stored(&ctx, id).await.index_image.as_deref(), Some(value));
        let (revisions, entries) = history(&ctx, id).await;
        let [revision] = &revisions[..] else {
            panic!("{revisions:?}");
        };
        assert_eq!(revision.snapshot["index_image"], json!(value));
        let actions: Vec<_> = entries.iter().map(activity_log::Model::action).collect();
        assert_eq!(actions, [Ok(Action::Create), Ok(Action::Publish)]);
        assert_uploads(&ctx, "stored", 1);
    })
    .await;
}

#[tokio::test]
async fn a_create_without_a_file_or_with_a_refused_one_writes_nothing() {
    // POS-H13.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let valid = fields(&post("Hír").to_string());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script/></svg>"#;
        let gif = image_fixture("gif/still.gif");
        let (required, image) = ("post.index_image_required", json!("index_image"));
        let (invalid, none) = ("invalid_body", Value::Null);
        let file = json!("file");
        for (case, parts, code, field) in [
            ("no file", vec![valid.clone()], required, &image),
            // What a form sends for a file input without a choice.
            (
                "an empty file",
                vec![valid.clone(), part("file", "", b"")],
                "image_not_allowed",
                &file,
            ),
            (
                "an SVG",
                vec![valid.clone(), part("file", "a.svg", svg)],
                "image_not_allowed",
                &file,
            ),
            (
                "a wrong extension",
                vec![valid.clone(), part("file", "a.png", &gif)],
                "image_type_mismatch",
                &file,
            ),
            (
                "a cut-off image",
                vec![valid.clone(), part("file", "a.gif", &gif[..20])],
                "image_corrupt",
                &file,
            ),
            ("no part", vec![], invalid, &none),
            (
                "the file first",
                vec![still_gif(), valid.clone()],
                invalid,
                &none,
            ),
            (
                "another file part",
                vec![valid.clone(), part("image", "a.gif", &gif)],
                invalid,
                &none,
            ),
            (
                "a part too many",
                vec![valid.clone(), still_gif(), valid.clone()],
                invalid,
                &none,
            ),
        ] {
            let response = post_parts(app, Some(&user), LIST, &parts).await;
            assert_eq!(response.status_code(), 422, "{case}");
            assert_refused(&response, 422, code, field);
        }
        // Another create's JSON body.
        let json = server
            .post(LIST)
            .add_header(ORIGIN, ADMIN_ORIGIN)
            .add_header(COOKIE, session_cookie(&ctx, &user))
            .json(&post("Hír"))
            .await;
        assert_refused(&json, 422, invalid, &none);
        assert_eq!(totals(&ctx).await, [0; 4]);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_nothing_staged(&volume);
        // Those whose fields were in order.
        assert_uploads(&ctx, "refused", 7);
    })
    .await;
}

#[tokio::test]
async fn a_create_on_a_full_volume_is_507_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, u64::MAX);
        let user = writer(&ctx).await;
        let body = post("Hír");
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_refused(&response, 507, "insufficient_storage", &Value::Null);
        assert_eq!(totals(&ctx).await, [0; 4]);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_uploads(&ctx, "no_space", 1);
    })
    .await;
}

#[tokio::test]
async fn an_upload_to_a_full_volume_is_507_and_writes_nothing() {
    with_server(|server, ctx| async move {
        // The post and its index image need room.
        let _roomy = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        let full = use_volume(&ctx, u64::MAX);
        for (route, _) in UPLOAD_ROUTES {
            let path = format!("{LIST}/{id}/{route}");
            let response = post_parts((&server, &ctx), Some(&user), &path, &[still_gif()]).await;
            assert_refused(&response, 507, "insufficient_storage", &Value::Null);
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);
        assert_eq!(files(&full), Vec::<PathBuf>::new());
        assert_nothing_staged(&full);
        assert_uploads(&ctx, "no_space", 2);
    })
    .await;
}

/// A multipart body of `head` and 4 MiB after it, and whether it was read to
/// its end.
fn long_body(head: Vec<u8>) -> (Body, Arc<AtomicBool>) {
    let read = Arc::new(AtomicBool::new(false));
    let end = Arc::clone(&read);
    let rest = stream::repeat(Bytes::from(vec![0; 64 * 1024])).take(64);
    let last = stream::once(async move {
        end.store(true, Ordering::SeqCst);
        Bytes::from(format!("\r\n--{BOUNDARY}--\r\n"))
    });
    let chunks = stream::iter([Bytes::from(head)]).chain(rest).chain(last);
    (Body::from_stream(chunks.map(Ok::<_, Infallible>)), read)
}

#[tokio::test]
async fn a_refusal_before_the_file_stores_nothing_and_reads_the_request_to_its_end() {
    // A browser that cannot send its whole request shows no answer.
    with_app(|router, ctx| async move {
        let volume = use_volume(&ctx, 0);
        write(&ctx, IMAGELESS_DRAFT).await;
        write(
            &ctx,
            "UPDATE posts SET index_image = 'index/0f1e.jpg', date = '2026-10-23 22:00+00'",
        )
        .await;
        write(&ctx, PUBLISH).await;
        let before = totals(&ctx).await;
        let cookie = session_cookie(&ctx, &writer(&ctx).await);
        let mut undated = post("Hír");
        undated["date"] = Value::Null;
        let mut labelled = post("Hír");
        labelled["label_ids"] = json!([999]);
        // The fields are a JSON body, with its limit.
        let huge = " ".repeat(JSON_BODY_LIMIT + 1);
        let mut cases = vec![
            (
                LIST.to_owned(),
                undated.to_string(),
                422,
                "post.date_required",
            ),
            (
                LIST.to_owned(),
                labelled.to_string(),
                422,
                "field_unavailable_record",
            ),
            (
                LIST.to_owned(),
                flagged("Hír", true, false).to_string(),
                403,
                "post.published_locked",
            ),
            (LIST.to_owned(), "{".to_owned(), 422, "invalid_body"),
            (LIST.to_owned(), huge, 413, "body_too_large"),
        ];
        for (route, _) in UPLOAD_ROUTES {
            let published = format!("{LIST}/900/{route}");
            cases.push((published, String::new(), 403, "post.published_locked"));
            let missing = format!("{LIST}/999999/{route}");
            cases.push((missing, String::new(), 404, "not_found"));
        }
        for (path, json, status, code) in cases {
            let mut head = if path == LIST {
                fields(&json)
            } else {
                Vec::new()
            };
            head.extend(part("file", "kep.png", b"\x89PNG\r\n\x1a\n"));
            // The file goes on after its first bytes.
            head.truncate(head.len() - 2);
            let (body, read) = long_body(head);
            let request = Request::post(&path)
                .header(ORIGIN, ADMIN_ORIGIN)
                .header(COOKIE, &cookie)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(body)
                .expect("a request");
            let response = router.clone().oneshot(request).await.expect("infallible");
            assert_eq!(response.status().as_u16(), status, "{path} {code}");
            let body = to_bytes(response.into_body(), 4096).await.expect("a body");
            let body: Value = serde_json::from_slice(&body).expect("the JSON envelope");
            assert_eq!(body["error"], json!(code), "{body}");
            assert!(read.load(Ordering::SeqCst), "{path} {code}");
        }
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_nothing_staged(&volume);
        // A create that is refused for its fields is no upload; the four
        // requests to the upload routes are.
        assert_uploads(&ctx, "refused", 4);
    })
    .await;
}

#[tokio::test]
async fn a_label_trashed_while_a_new_posts_image_arrives_is_refused() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        write(&ctx, LINKS).await;
        let before = totals(&ctx).await;
        let mut body = post("Hír");
        body["label_ids"] = json!([900]);
        let create = send(&server, &ctx, &Method::POST, LIST, &user, &body);
        let sql = "UPDATE labels SET deleted_at = CURRENT_TIMESTAMP WHERE id = 900";
        let response = while_the_file_arrives(&ctx, &volume, create, sql).await;
        let field = json!("label_ids");
        assert_refused(&response, 422, "field_unavailable_record", &field);
        assert_eq!(totals(&ctx).await, before);
        // The file is a harmless orphan (ADR 0011 §6).
        assert_eq!(files(&volume).len(), 1);
        assert_uploads(&ctx, "refused", 1);
    })
    .await;
}

/// The answer to `request`, with `sql` run while its file is staged: the
/// upload waits for the optimiser's permit then, after its first checks.
pub(super) async fn while_the_file_arrives(
    ctx: &AppContext,
    volume: &TempMedia,
    request: impl Future<Output = TestResponse>,
    sql: &str,
) -> TestResponse {
    let gate = media_uploads(ctx).expect("registered").gate;
    let permit = gate.acquire().await.expect("the permit");
    let change = async {
        while TempMedia::files(&volume.settings().tmp_dir).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        write(ctx, sql).await;
        drop(permit);
    };
    let (response, ()) = tokio::time::timeout(time_limit(Duration::from_secs(30)), async {
        tokio::join!(request, change)
    })
    .await
    .expect("the upload ends");
    response
}

#[tokio::test]
async fn a_new_image_replaces_the_old_one_is_recorded_and_keeps_the_old_file() {
    // POS-F02, SHR-15.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let creator = writer(&ctx).await;
        let editor = supervisor(&ctx).await;
        let id = create(&server, &ctx, &creator, "Hír").await;
        let before = stored(&ctx, id).await;
        let old = files(&volume);
        let response = upload((&server, &ctx), Some(&editor), id).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let address = address_in(&response);
        let value = value_in(&address);
        assert_ne!(before.index_image.as_deref(), Some(value));
        let saved = stored(&ctx, id).await;
        assert_eq!(saved.index_image.as_deref(), Some(value));
        assert_eq!(
            (&saved.title, saved.created_by, saved.updated_by),
            (&before.title, Some(creator.id), Some(editor.id))
        );

        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        assert_eq!(revision.snapshot["index_image"], json!(value));
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["index_image"] }))
        );
        assert_eq!(entry.label.as_deref(), Some("Hír"));
        assert_eq!(entry.request_id, Some(request_id(&response)));

        let both = files(&volume);
        assert_eq!(both.len(), 2);
        assert!(both.contains(&old[0]), "{both:?}");
        assert!(both.contains(&PathBuf::from(FOLDER).join(value)));
        for file in both {
            let file = volume.settings().root.join(file);
            assert!(fs::metadata(file).expect("a file").len() > 0);
        }
        assert_uploads(&ctx, "stored", 2);
    })
    .await;
}

#[tokio::test]
async fn the_writer_lock_covers_the_image_of_a_published_post() {
    // ADR 0018 §1.2.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let writer = writer(&ctx).await;
        let id = create(&server, &ctx, &writer, "Hír").await;
        assert_eq!(upload(app, Some(&writer), id).await.status_code(), 200);
        let before = (totals(&ctx).await, stored(&ctx, id).await.index_image);

        // Published while the file arrives, which leaves a harmless orphan.
        let path = format!("{LIST}/{id}/index_image");
        let parts = [still_gif()];
        let request = post_parts(app, Some(&writer), &path, &parts);
        let response = while_the_file_arrives(&ctx, &volume, request, PUBLISH).await;
        assert_refused(&response, 403, "post.published_locked", &Value::Null);
        assert_eq!(files(&volume).len(), 3);
        // Published before.
        let response = upload(app, Some(&writer), id).await;
        assert_refused(&response, 403, "post.published_locked", &Value::Null);
        assert_eq!(files(&volume).len(), 3);

        let publisher = granted(&ctx, "kozzetetel@example.test", &[Permission::PublishPosts]).await;
        for (user, status, code) in [
            (Some(&publisher), 403, "forbidden"),
            (None, 401, "unauthorized"),
        ] {
            let response = upload(app, user, id).await;
            assert_refused(&response, status, code, &Value::Null);
        }
        let after = (totals(&ctx).await, stored(&ctx, id).await.index_image);
        assert_eq!(after, before);

        let response = upload(app, Some(&supervisor(&ctx).await), id).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["published"], json!(true));
        let (_, entries) = history(&ctx, id).await;
        // The image is no publishing: one entry.
        assert_eq!(entries.len(), 3);
    })
    .await;
}

#[tokio::test]
async fn an_image_for_a_post_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let parts = [still_gif()];
        let trash = "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP";
        let mut trashed = Vec::new();
        for (route, _) in UPLOAD_ROUTES {
            let id = create(&server, &ctx, &user, "Lomtár").await;
            let before = totals(&ctx).await;
            // To the trash while the file arrives.
            let path = format!("{LIST}/{id}/{route}");
            let request = post_parts(app, Some(&user), &path, &parts);
            let response = while_the_file_arrives(&ctx, &volume, request, trash).await;
            assert_refused(&response, 404, "not_found", &Value::Null);
            assert_eq!(totals(&ctx).await, before, "{route}");
            trashed.push(id.to_string());
        }
        let (before, left) = (totals(&ctx).await, files(&volume));
        let unnamable = ["999999", "0", "abc", "9007199254740992", "%FF"];
        for (route, _) in UPLOAD_ROUTES {
            for id in trashed.iter().map(String::as_str).chain(unnamable) {
                let path = format!("{LIST}/{id}/{route}");
                let response = post_parts(app, Some(&user), &path, &parts).await;
                assert_refused(&response, 404, "not_found", &Value::Null);
                // Whatever the body is.
                let text = "x".to_owned();
                let response =
                    send_raw(&server, &ctx, &Method::POST, &path, Some(&user), text).await;
                assert_refused(&response, 404, "not_found", &Value::Null);
            }
        }
        assert_eq!((totals(&ctx).await, files(&volume)), (before, left));
    })
    .await;
}

#[tokio::test]
async fn a_save_that_fails_after_the_file_is_stored_is_500_and_changes_no_row() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        // The post has an index image, so the rule refuses every update of its
        // row, the gallery's append included, and every new post.
        write(
            &ctx,
            "ALTER TABLE posts ADD CONSTRAINT no_image CHECK (index_image IS NULL) NOT VALID",
        )
        .await;
        let (log, guard) = Log::capture();
        let body = post("Hír");
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(response.status_code(), 500);
        for (route, _) in UPLOAD_ROUTES {
            let path = format!("{LIST}/{id}/{route}");
            let response = post_parts((&server, &ctx), Some(&user), &path, &[still_gif()]).await;
            assert_eq!(response.status_code(), 500, "{route}");
        }
        drop(guard);
        // Each warning names the file that may be left and the broken rule,
        // and no value of the row.
        let warnings: Vec<_> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["target"] == TARGET)
            .collect();
        let posts: Vec<_> = warnings
            .iter()
            .map(|(_, line)| line["fields"]["post_id"].as_i64())
            .collect();
        assert_eq!(posts, [None, Some(id), Some(id)]);
        let folders = ["posts_images/index"]
            .into_iter()
            .chain(UPLOAD_ROUTES.map(|(_, folder)| folder));
        for ((text, line), folder) in warnings.iter().zip(folders) {
            assert_eq!(line["level"], "WARN", "{text}");
            let path = line["fields"]["path"].as_str().expect("a path");
            let path = PathBuf::from(path);
            assert_eq!(path.parent(), Some(Path::new(folder)), "{text}");
            assert!(files(&volume).contains(&path), "{text}");
            let error = line["fields"]["error"].as_str().expect("an error");
            assert!(error.contains("no_image"), "{text}");
            assert!(!text.contains("Hír"), "{text}");
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, id).await), before);
        // The new files are harmless orphans (ADR 0011 §6).
        assert_eq!(files(&volume).len(), 4);
        assert_uploads(&ctx, "failed", 3);
    })
    .await;
}

#[tokio::test]
async fn an_edit_keeps_or_reverts_the_image_and_can_neither_clear_it_nor_name_another() {
    // POS-H13, SHR-15.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let other = create(&server, &ctx, &user, "Más hír").await;
        let others = stored(&ctx, other).await.index_image.expect("an image");
        let others = format!("/storage/posts_images/{others}");
        let id = create(&server, &ctx, &user, "Hír").await;
        let first = stored(&ctx, id).await.index_image.expect("an image");
        let first = format!("/storage/posts_images/{first}");
        let second = address_in(&upload(app, Some(&user), id).await);
        let path = format!("{LIST}/{id}");
        let with = |title: &str, image: Value| {
            let mut body = post(title);
            body["index_image"] = image;
            body
        };

        let before = (totals(&ctx).await, stored(&ctx, id).await, files(&volume));
        assert_eq!(before.2.len(), 3);
        let unknown = "field_unknown_image";
        for (image, code) in [
            (Value::Null, "post.index_image_required"),
            (json!(""), unknown),
            (json!(others), unknown),
            (json!(value_in(&first)), unknown),
            (json!("/storage/posts_images/index/../a.png"), unknown),
            (json!("https://example.test/a.png"), unknown),
            (json!("\0"), unknown),
        ] {
            let body = with("Új cím", image);
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
            assert_refused(&response, 422, code, &json!("index_image"));
        }
        // The other fields come first, and the post itself last.
        let untitled = with("", Value::Null);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &untitled).await;
        assert_refused(&response, 422, "field_required", &json!("title"));
        let missing = format!("{LIST}/999999");
        let cleared = with("Hír", Value::Null);
        let response = send(&server, &ctx, &Method::PUT, &missing, &user, &cleared).await;
        let field = json!("index_image");
        assert_refused(&response, 422, "post.index_image_required", &field);
        let after = (totals(&ctx).await, stored(&ctx, id).await, files(&volume));
        assert_eq!(after, before);

        let mut revert = with("Hír", json!(first));
        revert["revert_of"] = json!(1);
        for (body, details) in [
            (
                with("Hír", json!(second)),
                json!({ CHANGED_FIELDS_KEY: [] }),
            ),
            (
                revert,
                json!({ CHANGED_FIELDS_KEY: ["index_image"], REVERT_OF_KEY: 1 }),
            ),
        ] {
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{body}");
            assert_eq!(response.json::<Value>()["index_image"], body["index_image"]);
            let (_, entries) = history(&ctx, id).await;
            let entry = entries.last().expect("an entry");
            assert_eq!(entry.details, Some(details), "{body}");
            assert_eq!(files(&volume), before.2, "{body}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_draft_that_came_without_an_image_needs_one_at_its_next_save() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        write(&ctx, IMAGELESS_DRAFT).await;
        let path = format!("{LIST}/900");
        let mut body = post("Más");
        body["index_image"] = Value::Null;
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        let field = json!("index_image");
        assert_refused(&response, 422, "post.index_image_required", &field);

        // What the form does: the upload, and then the save with its address.
        let response = upload((&server, &ctx), Some(&user), 900).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        body["index_image"] = json!(address_in(&response));
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["title"], json!("Más"));
    })
    .await;
}

/// Stores `index_image` and the JSON array `images` as post `id`'s images in
/// SQL, as a row changed outside backend3 holds them.
async fn store_images(ctx: &AppContext, id: i64, index_image: &str, images: &str) {
    write(
        ctx,
        &format!(
            "UPDATE posts SET index_image = '{index_image}', images = '{images}' WHERE id = {id}"
        ),
    )
    .await;
}

/// `GET path` as `user`.
async fn read(server: &TestServer, ctx: &AppContext, user: &User, path: &str) -> TestResponse {
    send_raw(server, ctx, &Method::GET, path, Some(user), String::new()).await
}

/// Reads each of `paths` as `user`, each answered `200`, and returns the
/// warnings of the admin's post handlers that the reads logged.
async fn warnings_of_reads(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    paths: &[&str],
) -> Vec<(String, Value)> {
    let (log, guard) = Log::capture();
    for path in paths {
        let response = read(server, ctx, user, path).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    }
    drop(guard);
    warnings_of(&log, TARGET)
}

#[tokio::test]
async fn a_stored_image_that_names_no_file_warns_once_per_post_and_process() {
    // A legacy value that no address can name (ADR 0015 §3) is answered as no
    // image, with a warning that names the post and no value of the row, logged
    // the first time that the process answers the row and never again until it
    // restarts, however often a list or a record shows it (research: DECISIONS
    // R77 (D358)). A post has several images under its one key: the answer that
    // is the first to meet the row logs a line for each bad one.
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma hír").await;
        let other = create(&server, &ctx, &user, "Körte hír").await;
        store_images(&ctx, id, "../uploads/kep.png", "[]").await;
        let path = format!("{LIST}/{id}");
        let other_path = format!("{LIST}/{other}");

        // The record, then the list twice and the record again: one warning.
        let paths = [path.as_str(), LIST, LIST, path.as_str()];
        let lines = warnings_of_reads(&server, &ctx, &user, &paths).await;
        let [(text, line)] = &lines[..] else {
            panic!("one warning for the row: {lines:?}");
        };
        assert_eq!(line["fields"]["post_id"], json!(id), "{text}");
        assert_eq!(line["fields"]["folder"], "posts_images/index", "{text}");
        assert!(text.contains("names no file"), "{text}");
        assert!(!text.contains("Alma"), "{text}");
        assert!(!text.contains("kep.png"), "{text}");

        // The other row, answered without a warning so far, gets several bad
        // values: each has its line in the list that shows them first, and
        // neither row is logged again, whatever the route.
        let index = stored(&ctx, other).await.index_image.expect("an image");
        let gallery = r#"["a.png", "/kep.png", 7, ""]"#;
        store_images(&ctx, other, &index, gallery).await;
        let lines = warnings_of_reads(&server, &ctx, &user, &[LIST]).await;
        assert_eq!(lines.len(), 3, "{lines:?}");
        for (text, line) in &lines {
            assert_eq!(line["fields"]["post_id"], json!(other), "{text}");
            assert!(!text.contains("Körte"), "{text}");
            assert!(!text.contains("kep.png"), "{text}");
        }
        let entries = lines
            .iter()
            .filter(|(_, line)| line["fields"]["folder"] == "posts_images");
        assert_eq!(entries.count(), 2, "{lines:?}");
        let items: Vec<_> = lines
            .iter()
            .filter_map(|(_, line)| line["fields"]["items"].as_u64())
            .collect();
        assert_eq!(items, [1], "{lines:?}");
        let (log, guard) = Log::capture();
        for (method, path) in [
            (Method::GET, other_path.clone()),
            (Method::GET, LIST.to_owned()),
            (Method::GET, path.clone()),
            (Method::DELETE, other_path.clone()),
            (Method::GET, format!("{LIST}?trashed=true")),
            (Method::POST, format!("{other_path}/restore")),
        ] {
            let response = call(&server, &ctx, method, &path, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        }
        // An upload to the gallery saves the first row and answers it with its
        // index image still bad, so it asks the same once-log as the reads.
        let gallery = format!("{path}/images");
        let response = post_parts(app, Some(&user), &gallery, &[still_gif()]).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let answered = response.json::<Value>();
        assert_eq!(answered["index_image"], Value::Null, "{answered}");
        drop(guard);
        assert_eq!(warnings_of(&log, TARGET), [], "logged once already");

        // A new index image fixes the first row and an edit the other's
        // gallery; after a restart, which forgets what was logged, neither
        // fixed row logs anything.
        assert_eq!(upload(app, Some(&user), id).await.status_code(), 200);
        let body = post("Körte hír");
        let response = send(&server, &ctx, &Method::PUT, &other_path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>()["images"],
            json!(["/storage/posts_images/a.png"])
        );
        ctx.shared_store
            .insert(RowWarnings::new(ROW_WARNING_CAPACITY));
        let paths = [LIST, path.as_str(), other_path.as_str()];
        let lines = warnings_of_reads(&server, &ctx, &user, &paths).await;
        assert_eq!(lines, [], "the rows are fixed");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_and_a_global_step_log_a_posts_bad_image_once_too() {
    // They take the same step as the post's own routes, which makes the
    // post's answer before its commit, and drop that answer. The global trash
    // asks for `view logs` besides the post's own permission.
    with_server(|server, ctx| async move {
        let permissions = [Permission::EditPosts, Permission::ViewLogs];
        let user = granted(&ctx, "lomtaros@example.test", &permissions).await;
        write(&ctx, IMAGELESS_DRAFT).await;
        store_images(&ctx, 900, "../uploads/kep.png", "[]").await;
        let bulk = json!({"ids": [900]});
        let global = json!({"records": [{"resource": "posts", "id": 900}]});
        for expected in [1, 0] {
            let (log, guard) = Log::capture();
            let path = format!("{LIST}/delete");
            for response in [
                post_json(&server, &ctx, &path, &user, &bulk).await,
                bulk_step(&server, &ctx, "restore", &user, &global).await,
            ] {
                assert_eq!(response.status_code(), StatusCode::OK);
                let done = json!([{"resource": "posts", "id": 900, "refusal": null}]);
                assert_eq!(response.json::<Value>()["results"], done);
            }
            drop(guard);
            let lines = warnings_of(&log, TARGET);
            assert_eq!(lines.len(), expected, "{lines:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_image_warnings_are_bounded_on_the_record_the_list_and_the_trash() {
    // The once-log remembers at most its capacity of rows: here one, so the
    // first row's warning is logged, the next row finds the log full, which
    // the log says once in place of that warning, and nothing more is logged
    // until the process restarts. The trash filter's list answers through
    // the same log. The server's own capacity is the unit tests'
    // (`controllers::row_warnings`).
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        write(
            &ctx,
            "INSERT INTO posts (id, title, color, content_text, preview_token, published, \
             featured, index_image, deleted_at) VALUES \
             (901, 'Alma', '#1E88E5', '', 'a', false, false, '../a.png', NULL), \
             (902, 'Körte', '#1E88E5', '', 'b', false, false, '../a.png', NULL), \
             (903, 'Szilva', '#1E88E5', '', 'c', false, false, '../a.png', CURRENT_TIMESTAMP)",
        )
        .await;
        ctx.shared_store.insert(RowWarnings::new(1));
        let (log, guard) = Log::capture();
        for path in [
            format!("{LIST}/901"),
            format!("{LIST}/902"),
            LIST.to_owned(),
            format!("{LIST}?trashed=true"),
        ] {
            let response = read(&server, &ctx, &user, &path).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        }
        drop(guard);
        let lines: Vec<_> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["level"] == "WARN")
            .collect();
        let [(row, row_line), (full, full_line)] = &lines[..] else {
            panic!("the first row's warning and the full log's: {lines:?}");
        };
        assert_eq!(row_line["target"], TARGET, "{row}");
        assert_eq!(row_line["fields"]["post_id"], json!(901), "{row}");
        assert_eq!(full_line["target"], WARNINGS_TARGET, "{full}");
        assert_eq!(full_line["fields"]["capacity"], json!(1), "{full}");
    })
    .await;
}

#[tokio::test]
async fn a_context_without_the_once_log_answers_500_and_writes_nothing() {
    // Every context that Loco builds has the once-log (`App::after_context`).
    // One without it answers the admin's 500 on every route that answers a
    // post and on the trash's bulk steps, rather than an answer that might log
    // without a bound. Each handler takes the log before it writes anything or
    // reads an upload's body, so no row, revision, activity entry, file or
    // upload count changes.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        write(&ctx, IMAGELESS_DRAFT).await;
        write(
            &ctx,
            "INSERT INTO posts (id, title, color, content_text, preview_token, published, \
             featured, deleted_at) \
             VALUES (901, 'Lomtár', '#1E88E5', '', 'b', false, false, CURRENT_TIMESTAMP)",
        )
        .await;
        let before = totals(&ctx).await;
        let rows = [stored(&ctx, 900).await, stored(&ctx, 901).await];
        assert!(ctx.shared_store.remove::<RowWarnings>().is_some());

        let record = format!("{LIST}/900");
        for path in [
            LIST.to_owned(),
            format!("{LIST}?trashed=true"),
            record.clone(),
        ] {
            assert_internal_error(&read(&server, &ctx, &user, &path).await, &path);
        }
        let body = post("Új hír");
        for (method, path) in [(Method::POST, LIST), (Method::PUT, record.as_str())] {
            let response = send(&server, &ctx, &method, path, &user, &body).await;
            assert_internal_error(&response, path);
        }
        for (route, _) in UPLOAD_ROUTES {
            let path = format!("{record}/{route}");
            let response = post_parts(app, Some(&user), &path, &[still_gif()]).await;
            assert_internal_error(&response, &path);
        }
        for (method, path) in [
            (Method::DELETE, record.clone()),
            (Method::POST, format!("{LIST}/901/restore")),
        ] {
            let response = call(&server, &ctx, method, &path, Some(&user)).await;
            assert_internal_error(&response, &path);
        }
        for (step, id) in [("delete", 900), ("restore", 901)] {
            let path = format!("{LIST}/{step}");
            let body = json!({ "ids": [id] });
            let response = post_json(&server, &ctx, &path, &user, &body).await;
            assert_internal_error(&response, &path);
        }

        assert_eq!(totals(&ctx).await, before);
        let after = [stored(&ctx, 900).await, stored(&ctx, 901).await];
        assert_eq!(after, rows);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_nothing_staged(&volume);
        assert_no_uploads(&ctx);
    })
    .await;
}

#[tokio::test]
async fn the_public_post_and_the_admin_each_log_a_posts_bad_image_once() {
    // The public post logs its own warning about its index image, under a kind
    // of its own, and the admin's answer its own about the same row: each line
    // once per process, whichever comes first.
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        store_images(&ctx, GALLERY, "../uploads/kep.png", "[]").await;
        let user = writer(&ctx).await;
        let public = POST_ROUTE.replace("{id}", &GALLERY.to_string());
        let record = format!("{LIST}/{GALLERY}");
        for expected in [1, 0] {
            let (log, guard) = Log::capture();
            let response = public_get(&server, &public).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            assert_eq!(response.json::<Value>()["index_image"], Value::Null);
            for path in [record.as_str(), LIST] {
                let response = read(&server, &ctx, &user, path).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            }
            drop(guard);
            let lines = log.take();
            for target in [PUBLIC_TARGET, TARGET] {
                let warned = lines
                    .iter()
                    .filter(|(_, line)| line["target"] == target && line["level"] == "WARN")
                    .count();
                assert_eq!(warned, expected, "{target}: {lines:?}");
            }
        }
    })
    .await;
}
