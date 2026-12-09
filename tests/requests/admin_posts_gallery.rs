//! A post's gallery (parity POS-F02, SHR-16, MEDIA-01; ADR 0007 §5, ADR 0011
//! §4-§6, ADR 0015 §3, §6, ADR 0018 §1.2): the upload that adds an image to its
//! end, `POST /api/admin/posts/{id}/images`, and what an edit, `PUT
//! /api/admin/posts/{id}`, does with the list.
//!
//! The upload: the images keep the order in which they came, each with a
//! revision and an entry; only images are taken; the writer lock and the
//! missing posts. The edit: it keeps the list, with the PDF of an imported
//! gallery, takes images out, and brings them back from the history, and names
//! no other file. No step removes a file. `admin_posts_image.rs` runs what the
//! two uploads of a post share over both routes: a full volume, a refusal
//! before the file, a post that the path cannot name, and a save that fails
//! after its file is stored. `tests/models/posts_write.rs` covers the model.
//! Every account and post is invented, and every test has a media volume of
//! its own.

use std::path::PathBuf;

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Permission,
        media_rules::is_entity_image_name,
        revision::{REVERT_OF_KEY, Reason},
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_authors_image::{assert_uploads, files},
    admin_media_upload::{assert_refused, part, post_parts, use_volume},
    admin_posts_image::{assert_nothing_staged, still_gif, supervisor, while_the_file_arrives},
    admin_posts_write::{
        LIST, PUBLISH, create, granted, history, post, request_id, send, stored, totals, write,
        writer,
    },
};
use crate::support::{image_fixture, trash::call, with_server};

/// The folder of the gallery images, in their addresses.
const FOLDER: &str = "/storage/posts_images/";

/// A gallery as the legacy import brings it, with a file that is no image
/// (data-migration.md §6.1).
const LEGACY_GALLERY: &str = r#"UPDATE posts SET images = '["b.JPG", "0f1e.pdf", "a.png"]'"#;

/// Sends `parts` to the gallery of post `id`.
async fn upload(
    app: (&TestServer, &AppContext),
    user: Option<&User>,
    id: i64,
    parts: &[Vec<u8>],
) -> TestResponse {
    post_parts(app, user, &format!("{LIST}/{id}/images"), parts).await
}

/// The file names in the gallery of a saved post.
fn names_in(response: &TestResponse) -> Vec<String> {
    let post = response.json::<Value>();
    let images = post["images"]
        .as_array()
        .unwrap_or_else(|| panic!("no gallery: {post}"));
    images
        .iter()
        .map(|address| {
            let name = address.as_str().and_then(|text| text.strip_prefix(FOLDER));
            name.unwrap_or_else(|| panic!("{address} is no gallery image"))
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn uploads_keep_their_order_and_each_is_stored_and_recorded() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let creator = writer(&ctx).await;
        let editor = supervisor(&ctx).await;
        let id = create(&server, &ctx, &creator, "Hír").await;
        write(&ctx, LEGACY_GALLERY).await;
        let before = stored(&ctx, id).await;
        let mut names = vec![
            "b.JPG".to_owned(),
            "0f1e.pdf".to_owned(),
            "a.png".to_owned(),
        ];
        for revision_no in [2, 3, 4] {
            let response = upload((&server, &ctx), Some(&editor), id, &[still_gif()]).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            assert_eq!(response.header("cache-control"), "no-store");
            let answered = names_in(&response);
            // ADR 0015 §6: a random name. The old files stay in front.
            let name = answered.last().expect("an image");
            assert!(is_entity_image_name(name), "{name}");
            assert_eq!(name.split_once('.').map(|(_, end)| end), Some("gif"));
            names.push(name.clone());
            assert_eq!(answered, names);
            let file = PathBuf::from("posts_images").join(name);
            assert!(files(&volume).contains(&file), "{file:?}");

            let saved = stored(&ctx, id).await;
            assert_eq!(saved.images, json!(names));
            assert_eq!(saved.updated_by, Some(editor.id));
            assert!(saved.updated_at > before.updated_at);
            assert_eq!(
                (&saved.title, &saved.index_image, saved.created_by),
                (&before.title, &before.index_image, Some(creator.id))
            );
            let (revisions, entries) = history(&ctx, id).await;
            let (revision, entry) = (revisions.last(), entries.last());
            let (revision, entry) = revision.zip(entry).expect("a save");
            assert_eq!(revision.revision_no, revision_no);
            assert_eq!(revision.reason(), Ok(Reason::Update));
            assert_eq!(revision.snapshot["images"], json!(names));
            assert_eq!(entry.action(), Ok(Action::Update));
            assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
            assert_eq!(
                entry.details,
                Some(json!({ CHANGED_FIELDS_KEY: ["images"] }))
            );
            assert_eq!(entry.request_id, Some(request_id(&response)));
        }
        // The index image and the three uploads.
        assert_eq!(files(&volume).len(), 4);
        assert_nothing_staged(&volume);
        assert_uploads(&ctx, "stored", 4);
    })
    .await;
}

#[tokio::test]
async fn only_one_image_at_a_time_is_taken_and_a_refused_file_writes_nothing() {
    // ADR 0015 §6: galleries take images only, a new PDF no more.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        write(&ctx, LEGACY_GALLERY).await;
        let before = (totals(&ctx).await, stored(&ctx, id).await, files(&volume));
        let gif = image_fixture("gif/still.gif");
        let (file, none) = (json!("file"), Value::Null);
        let pdf = b"%PDF-1.7\n";
        for (parts, code, field) in [
            (
                vec![part("file", "terv.pdf", pdf)],
                "image_not_allowed",
                &file,
            ),
            // A PDF under an image's name.
            (
                vec![part("file", "terv.jpg", pdf)],
                "image_not_allowed",
                &file,
            ),
            (
                vec![part("file", "kep.png", &gif)],
                "image_type_mismatch",
                &file,
            ),
            (
                vec![part("file", "kep.gif", &gif[..20])],
                "image_corrupt",
                &file,
            ),
            (vec![], "invalid_body", &none),
            (vec![part("images", "kep.gif", &gif)], "invalid_body", &none),
            (vec![still_gif(), still_gif()], "invalid_body", &none),
        ] {
            let response = upload((&server, &ctx), Some(&user), id, &parts).await;
            assert_refused(&response, 422, code, field);
        }
        let after = (totals(&ctx).await, stored(&ctx, id).await, files(&volume));
        assert_eq!(after, before);
        assert_nothing_staged(&volume);
        assert_uploads(&ctx, "refused", 7);
    })
    .await;
}

#[tokio::test]
async fn the_writer_lock_covers_the_gallery_and_a_missing_post_is_404() {
    // ADR 0018 §1.2.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let gif = [still_gif()];
        let writer = writer(&ctx).await;
        let id = create(&server, &ctx, &writer, "Hír").await;
        let before = totals(&ctx).await;

        // Published while the file arrives, and before.
        let request = upload(app, Some(&writer), id, &gif);
        let response = while_the_file_arrives(&ctx, &volume, request, PUBLISH).await;
        assert_refused(&response, 403, "post.published_locked", &Value::Null);
        let publisher = granted(&ctx, "kozzetetel@example.test", &[Permission::PublishPosts]).await;
        for (user, status, code) in [
            (Some(&writer), 403, "post.published_locked"),
            (Some(&publisher), 403, "forbidden"),
            (None, 401, "unauthorized"),
        ] {
            let response = upload(app, user, id, &gif).await;
            assert_refused(&response, status, code, &Value::Null);
        }
        let editor = supervisor(&ctx).await;
        let response = upload(app, Some(&editor), 999_999, &gif).await;
        assert_refused(&response, 404, "not_found", &Value::Null);
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(stored(&ctx, id).await.images, json!([]));

        // One entry: the image is no publishing.
        let response = upload(app, Some(&editor), id, &gif).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(names_in(&response).len(), 1);
        assert_eq!(history(&ctx, id).await.1.len(), 2);

        write(&ctx, "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP").await;
        let response = upload(app, Some(&editor), id, &gif).await;
        assert_refused(&response, 404, "not_found", &Value::Null);
    })
    .await;
}

#[tokio::test]
async fn an_edit_keeps_a_legacy_pdf_takes_images_out_and_brings_them_back() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let other = create(&server, &ctx, &user, "Más hír").await;
        let response = upload((&server, &ctx), Some(&user), other, &[still_gif()]).await;
        let others = names_in(&response).remove(0);
        let id = create(&server, &ctx, &user, "Hír").await;
        let legacy = LEGACY_GALLERY;
        write(&ctx, &format!("{legacy} WHERE id = {id}")).await;
        let path = format!("{LIST}/{id}");
        let on_disk = files(&volume);
        let put = async |title: &str, names: &[&str], revert_of: Option<i32>| {
            let mut body = post(title);
            let addresses = names.iter().map(|name| format!("{FOLDER}{name}"));
            body["images"] = addresses.collect();
            if let Some(number) = revert_of {
                body["revert_of"] = json!(number);
            }
            send(&server, &ctx, &Method::PUT, &path, &user, &body).await
        };

        // What the form does: it sends back the gallery that it read.
        let read = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
        let all = names_in(&read);
        assert_eq!(all, ["b.JPG", "0f1e.pdf", "a.png"]);
        let all: Vec<_> = all.iter().map(String::as_str).collect();
        for (title, names, revert_of, details) in [
            // Revision 1 is from before the legacy gallery.
            (
                "Új cím",
                &all[..],
                None,
                json!({ CHANGED_FIELDS_KEY: ["images", "title"] }),
            ),
            (
                "Új cím",
                &["0f1e.pdf", "a.png"],
                None,
                json!({ CHANGED_FIELDS_KEY: ["images"] }),
            ),
            (
                "Új cím",
                &[],
                None,
                json!({ CHANGED_FIELDS_KEY: ["images"] }),
            ),
            (
                "Új cím",
                &all,
                Some(2),
                json!({ CHANGED_FIELDS_KEY: ["images"], REVERT_OF_KEY: 2 }),
            ),
        ] {
            let response = put(title, names, revert_of).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{names:?}");
            assert_eq!(names_in(&response), names);
            let (_, entries) = history(&ctx, id).await;
            let entry = entries.last().expect("an entry");
            assert_eq!(entry.details, Some(details), "{names:?}");
        }

        let before = (totals(&ctx).await, stored(&ctx, id).await);
        for refused in [others.as_str(), "soha.png", "../b.JPG", "\0"] {
            let response = put("Más cím", &["b.JPG", refused], None).await;
            assert_refused(&response, 422, "field_unknown_image", &json!("images"));
        }
        let after = (totals(&ctx).await, stored(&ctx, id).await);
        assert_eq!(after, before);
        // SHR-15: no edit removes a file.
        assert_eq!(files(&volume), on_disk);
    })
    .await;
}
