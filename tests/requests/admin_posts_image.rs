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
//! clear it. No step removes a file. What the index image's upload shares with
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
    controllers::admin::{JSON_BODY_LIMIT, media::media_uploads},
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
    admin_authors_image::{assert_uploads, files},
    admin_media_upload::{assert_refused, part, post_parts, session_cookie, use_volume},
    admin_posts_write::{
        LINKS, LIST, PUBLISH, create, fields, flagged, granted, history, post, request_id, send,
        send_raw, stored, totals, write, writer,
    },
    media_upload::BOUNDARY,
    request_log::Log,
};
use crate::support::{
    ADMIN_ORIGIN, TempMedia, admin_probe::account_with, image_fixture, time_limit, with_app,
    with_server,
};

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
            .filter(|(_, line)| line["target"] == "backend3::controllers::admin::posts")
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
