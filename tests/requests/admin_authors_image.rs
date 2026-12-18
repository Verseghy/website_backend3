//! An author's image (parity AUT-03, SHR-15, SHR-17, NEW-14; ADR 0007 §4,
//! ADR 0011 §4-§6, ADR 0015 §3, §6 and §7): the upload,
//! `POST /api/admin/authors/{id}/image`, and what an edit,
//! `PUT /api/admin/authors/{id}`, does with the image.
//!
//! The upload: who may call it, the allow-list and the size limit (SHR-17),
//! the stripped GPS position (NEW-14), the author's audit columns, revision
//! and activity entry, and the upload metrics. The edit: it keeps the image, clears it or brings an
//! earlier one back, and names no other. No step removes a file. The upload
//! path that every entity's image shares has its own tests
//! (`media_upload.rs`). Every account and author is invented, and every test
//! has a media volume of its own.

use std::{fs, path::PathBuf, time::Duration};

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
    controllers::admin::{JSON_BODY_LIMIT, media::media_uploads},
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        media_rules::is_entity_image_name,
        revision::{REVERT_OF_KEY, Reason},
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::{
    admin_authors_write::{
        LIST, assert_envelope, create, granted, history, request_id, send, send_raw, stored,
        totals, write, writer,
    },
    admin_media_upload::{assert_refused, metric, part, post_parts, session_cookie, use_volume},
    media_upload::{BOUNDARY, body_after, configured_body_limit},
};
use crate::support::{
    ADMIN_ORIGIN, TempMedia,
    admin_probe::account_with,
    image_fixture,
    stale_save::{unversioned, version_of},
    time_limit, with_app, with_server,
};

/// The folder of the authors' images on the volume and in their addresses.
pub(super) const FOLDER: &str = "authors_images";

/// Uploads `content` as `file_name` for author `id`.
async fn upload(
    app: (&TestServer, &AppContext),
    user: Option<&User>,
    id: i64,
    file_name: &str,
    content: &[u8],
) -> TestResponse {
    let parts = [part("file", file_name, content)];
    post_parts(app, user, &format!("{LIST}/{id}/image"), &parts).await
}

/// Uploads a small PNG for author `id` and returns its address.
pub(super) async fn new_image(app: (&TestServer, &AppContext), user: &User, id: i64) -> String {
    let png = image_fixture("png/rgb.png");
    let response = upload(app, Some(user), id, "kep.png", &png).await;
    assert_eq!(response.status_code(), StatusCode::OK);
    let image = response.json::<Value>()["image"].take();
    image.as_str().expect("an address").to_owned()
}

/// The file name in an author image's address.
pub(super) fn name_in(address: &str) -> &str {
    address
        .strip_prefix("/storage/authors_images/")
        .unwrap_or_else(|| panic!("{address} is no author image"))
}

/// The files of the volume's root, as paths below it.
pub(super) fn files(volume: &TempMedia) -> Vec<PathBuf> {
    TempMedia::files(&volume.settings().root)
}

/// Asserts that the uploads counter of `outcome` is `count`.
pub(super) fn assert_uploads(ctx: &AppContext, outcome: &str, count: u32) {
    let value = metric(
        ctx,
        &format!(r#"media_uploads_total{{outcome="{outcome}"}}"#),
    );
    assert!(
        (value - f64::from(count)).abs() < f64::EPSILON,
        "{outcome}: {value}"
    );
}

#[tokio::test]
async fn edit_authors_may_upload_an_authors_image_and_nobody_else() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let id = create(&server, &ctx, &writer(&ctx).await, "Alma szakkör", None).await;
        let before = totals(&ctx).await;
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditAuthors)
            .collect();
        let other = granted(&ctx, "mas@example.test", &everything_else).await;
        let png = image_fixture("png/rgb.png");
        for (user, status, code) in [
            (None, 401, "unauthorized"),
            (Some(&other), 403, "forbidden"),
        ] {
            let response = upload(app, user, id, "kep.png", &png).await;
            assert_refused(&response, status, code, &Value::Null);
        }
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());

        for user in [
            granted(&ctx, "szerzok@example.test", &[Permission::EditAuthors]).await,
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
        ] {
            new_image(app, &user, id).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_new_image_is_stored_without_its_gps_position_saved_recorded_and_counted() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let creator = writer(&ctx).await;
        let editor = account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        let id = create(&server, &ctx, &creator, "Alma szakkör", Some("Diákok")).await;
        let camera = image_fixture("jpeg/camera.jpg");
        let response = upload((&server, &ctx), Some(&editor), id, "Kép 1.JPG", &camera).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");

        // ADR 0015 §3, §6: a random name, at a root-relative address.
        let saved = response.json::<Value>();
        let address = saved["image"].as_str().expect("an address").to_owned();
        let name = name_in(&address);
        assert!(is_entity_image_name(name), "{name}");
        assert_eq!(
            unversioned(saved),
            json!({
                "id": id,
                "name": "Alma szakkör",
                "description": "Diákok",
                "image": address,
            })
        );
        assert_eq!(files(&volume), [PathBuf::from(FOLDER).join(name)]);
        let on_disk = fs::read(volume.settings().root.join(FOLDER).join(name)).expect("stored");
        // ADR 0015 §7: the corpus file's EXIF GPS pointer (big-endian tag
        // 0x8825, LONG, count 1) is gone.
        let gps = [0x88, 0x25, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01];
        let has_gps = |bytes: &[u8]| {
            let mut little = gps;
            little[..2].reverse();
            little[2..4].reverse();
            little[4..].reverse();
            bytes
                .windows(8)
                .any(|window| window == gps || window == little)
        };
        assert!(has_gps(&camera), "the fixture has a position");
        assert!(!has_gps(&on_disk), "the stored file has none");

        // ADR 0011 §2-§5: the column holds the bare name, the editor is in
        // `updated_by`, and the save has its revision and its entry.
        let author = stored(&ctx, id).await;
        assert_eq!(author.image.as_deref(), Some(name));
        assert_eq!(
            (author.created_by, author.updated_by),
            (Some(creator.id), Some(editor.id))
        );
        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        assert_eq!(
            revision.snapshot,
            json!({"name": "Alma szakkör", "description": "Diákok", "image": name})
        );
        assert_eq!(revision.created_at, author.updated_at);
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["image"] }))
        );
        assert_eq!(
            (entry.revision_id, &entry.label),
            (Some(revision.id), &None)
        );
        assert_eq!(entry.request_id, Some(request_id(&response)));

        // ADR 0023 §9: count, bytes, optimisation time and outcome.
        assert_uploads(&ctx, "stored", 1);
        for (series, value) in [
            (
                r#"media_upload_bytes_total{stage="received"}"#,
                camera.len(),
            ),
            (r#"media_upload_bytes_total{stage="stored"}"#, on_disk.len()),
            ("media_image_optimisation_seconds_count", 1),
        ] {
            let value = f64::from(u32::try_from(value).expect("small"));
            assert!(
                (metric(&ctx, series) - value).abs() < f64::EPSILON,
                "{series}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_endpoint_takes_the_allowed_image_types_and_nothing_else() {
    // ADR 0015 §6: the extension and the magic bytes decide, never the
    // client's content type, which every part here sends as `text/html`.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        for (file_name, fixture) in [
            ("a.jpg", "jpeg/baseline.jpg"),
            ("a.jpeg", "jpeg/baseline.jpg"),
            ("a.png", "png/rgb.png"),
            ("a.gif", "gif/still.gif"),
            ("a.webp", "webp/lossy.webp"),
        ] {
            let content = image_fixture(fixture);
            let response = upload(app, Some(&user), id, file_name, &content).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{file_name}");
            let address = response.json::<Value>()["image"].take();
            let name = name_in(address.as_str().expect("an address")).to_owned();
            assert!(is_entity_image_name(&name), "{file_name}: {name}");
        }
        assert_uploads(&ctx, "stored", 5);

        let before = (totals(&ctx).await, files(&volume));
        assert_eq!(before.1.len(), 5);
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script/></svg>"#.to_vec();
        let gif = image_fixture("gif/still.gif");
        for (file_name, content, code) in [
            ("a.svg", svg.clone(), "image_not_allowed"),
            ("a.png", svg, "image_not_allowed"),
            ("a.html", gif.clone(), "image_not_allowed"),
            ("a.pdf", b"%PDF-1.7\n".to_vec(), "image_not_allowed"),
            ("nev-nelkul", gif.clone(), "image_not_allowed"),
            ("a.png", gif.clone(), "image_type_mismatch"),
            ("a.gif", gif[..20].to_vec(), "image_corrupt"),
            (
                "a.gif",
                image_fixture("over-budget/camera-50mp.gif"),
                "image_too_many_pixels",
            ),
        ] {
            // At the file input (ADR 0021 §4).
            let response = upload(app, Some(&user), id, file_name, &content).await;
            assert_refused(&response, 422, code, &json!("file"));
        }
        let path = format!("{LIST}/{id}/image");
        for parts in [
            vec![],
            vec![part("image", "a.gif", &gif)],
            vec![part("file", "a.gif", &gif), part("file", "b.gif", &gif)],
        ] {
            let response = post_parts(app, Some(&user), &path, &parts).await;
            assert_refused(&response, 422, "invalid_body", &Value::Null);
        }
        let json = json!({"image": "a.gif"});
        let response = send(&server, &ctx, &Method::POST, &path, &user, &json).await;
        assert_refused(&response, 422, "invalid_body", &Value::Null);
        assert_eq!((totals(&ctx).await, files(&volume)), before);
        assert_eq!(
            TempMedia::files(&volume.settings().tmp_dir),
            Vec::<PathBuf>::new()
        );
        assert_uploads(&ctx, "refused", 12);
    })
    .await;
}

#[tokio::test]
async fn an_image_may_pass_the_json_limit_and_not_128_mib() {
    with_app(|router, ctx| async move {
        let volume = use_volume(&ctx, 0);
        write(
            &ctx,
            "INSERT INTO authors (id, name) VALUES (1, 'Alma szakkör')",
        )
        .await;
        let cookie = session_cookie(&ctx, &writer(&ctx).await);
        // The version first (ADR 0064), the stored one.
        let version = json!({"version": version_of(&ctx.db, "authors", 1).await});
        let fields = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"fields\"\r\n\r\n{version}\r\n"
        )
        .into_bytes();
        // A PNG signature and no image: what is read whole is refused for
        // what it is.
        for (total, status, code) in [
            (configured_body_limit() + 1, 413, "body_too_large"),
            (JSON_BODY_LIMIT + 1, 422, "image_corrupt"),
        ] {
            let request = Request::post(format!("{LIST}/1/image"))
                .header(ORIGIN, ADMIN_ORIGIN)
                .header(COOKIE, &cookie)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(body_after(&fields, "nagy.png", b"\x89PNG\r\n\x1a\n", total))
                .expect("a request");
            let response = router.clone().oneshot(request).await.expect("infallible");
            assert_eq!(response.status().as_u16(), status);
            let body = to_bytes(response.into_body(), 4096).await.expect("a body");
            let body: Value = serde_json::from_slice(&body).expect("the JSON envelope");
            assert_eq!(body["error"], json!(code), "{body}");
        }
        for dir in [&volume.settings().root, &volume.settings().tmp_dir] {
            assert_eq!(TempMedia::files(dir), Vec::<PathBuf>::new());
        }
        assert_uploads(&ctx, "refused", 2);
    })
    .await;
}

#[tokio::test]
async fn a_full_volume_is_507_and_changes_nothing() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, u64::MAX);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let before = totals(&ctx).await;
        let png = image_fixture("png/rgb.png");
        let response = upload((&server, &ctx), Some(&user), id, "kep.png", &png).await;
        assert_refused(&response, 507, "insufficient_storage", &Value::Null);
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_uploads(&ctx, "no_space", 1);
    })
    .await;
}

#[tokio::test]
async fn an_image_for_an_author_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let trashed = create(&server, &ctx, &user, "Lomtár", None).await;
        write(&ctx, "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP").await;
        let before = totals(&ctx).await;
        let trashed = trashed.to_string();
        let ids = [
            trashed.as_str(),
            "999999",
            "0",
            "abc",
            "9007199254740992",
            "%FF",
        ];
        for id in ids {
            let path = format!("{LIST}/{id}/image");
            let parts = [part("file", "kep.png", &image_fixture("png/rgb.png"))];
            let response = post_parts((&server, &ctx), Some(&user), &path, &parts).await;
            assert_refused(&response, 404, "not_found", &Value::Null);
            // Before the body is read: this one is no upload.
            let response = send_raw(
                &server,
                &ctx,
                &Method::POST,
                &path,
                Some(&user),
                "x".to_owned(),
            )
            .await;
            assert_refused(&response, 404, "not_found", &Value::Null);
        }
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_uploads(&ctx, "refused", 12);
    })
    .await;
}

#[tokio::test]
async fn an_author_trashed_while_its_image_arrives_is_404_and_keeps_the_old_image() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let first = new_image(app, &user, id).await;
        let before = totals(&ctx).await;
        // The upload waits for the optimiser's permit with its file staged,
        // which is after it found the author.
        let gate = media_uploads(&ctx).expect("registered").gate;
        let permit = gate.acquire().await.expect("the permit");
        let png = image_fixture("png/rgb.png");
        let trash = async {
            while TempMedia::files(&volume.settings().tmp_dir).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            write(&ctx, "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP").await;
            drop(permit);
        };
        let (response, ()) = tokio::time::timeout(time_limit(Duration::from_secs(30)), async {
            tokio::join!(upload(app, Some(&user), id, "kep.png", &png), trash)
        })
        .await
        .expect("the upload ends");
        assert_refused(&response, 404, "not_found", &Value::Null);
        assert_eq!(totals(&ctx).await, before);
        let author = stored(&ctx, id).await;
        assert_eq!(author.image.as_deref(), Some(name_in(&first)));
        // The new file is a harmless orphan (ADR 0011 §6).
        assert_eq!(files(&volume).len(), 2);
        assert_uploads(&ctx, "refused", 1);
    })
    .await;
}

#[tokio::test]
async fn a_save_that_fails_after_the_file_is_stored_is_500_and_changes_no_row() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let before = totals(&ctx).await;
        write(
            &ctx,
            "ALTER TABLE authors ADD CONSTRAINT no_image CHECK (image IS NULL)",
        )
        .await;
        let png = image_fixture("png/rgb.png");
        let response = upload((&server, &ctx), Some(&user), id, "kep.png", &png).await;
        assert_eq!(response.status_code(), 500);
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(stored(&ctx, id).await.image, None);
        // The new file is a harmless orphan (ADR 0011 §6).
        assert_eq!(files(&volume).len(), 1);
        assert_uploads(&ctx, "failed", 1);
    })
    .await;
}

#[tokio::test]
async fn an_edit_keeps_clears_or_reverts_the_image_and_no_write_removes_a_file() {
    // SHR-15, ADR 0011 §4 and §6: a replaced or cleared file stays, because
    // a revision shows it and a revert needs it.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let first = new_image(app, &user, id).await;
        let second = new_image(app, &user, id).await;
        assert_ne!(first, second);
        let both = files(&volume);
        assert_eq!(both.len(), 2);

        // What the panel shows of revision 2, and a revert sends back.
        let path = format!("{LIST}/{id}");
        let revision = format!("{path}/revisions/2");
        let empty = String::new();
        let revision = send_raw(&server, &ctx, &Method::GET, &revision, Some(&user), empty).await;
        let fields = revision.json::<Value>()["fields"].take();
        assert_eq!(
            fields[2],
            json!({"name": "image", "value": first, "purged_ids": []})
        );

        for (image, revert_of, changed) in [
            (json!(second), None, json!([])),
            (Value::Null, None, json!(["image"])),
            (json!(first), Some(2), json!(["image"])),
        ] {
            let mut body = json!({"name": "Alma szakkör", "description": null, "image": image});
            let mut details = json!({ CHANGED_FIELDS_KEY: changed });
            if let Some(revision) = revert_of {
                body["revert_of"] = json!(revision);
                details[REVERT_OF_KEY] = json!(revision);
            }
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{body}");
            assert_eq!(response.json::<Value>()["image"], image);
            let (_, entries) = history(&ctx, id).await;
            let entry = entries.last().expect("an entry");
            assert_eq!(entry.details, Some(details), "{body}");
            assert_eq!(files(&volume), both, "{body}");
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_cannot_name_an_image_that_the_author_never_had() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Alma szakkör", None).await;
        let own = new_image(app, &user, id).await;
        let other = create(&server, &ctx, &user, "Körte szakkör", None).await;
        let others = new_image(app, &user, other).await;
        let before = totals(&ctx).await;
        for image in [
            others.as_str(),
            name_in(&own),
            "/storage/authors_images/../uploads/a.png",
            "https://example.test/a.png",
            "\0",
            "",
        ] {
            let body = json!({"name": "Új név", "description": null, "image": image});
            let path = format!("{LIST}/{id}");
            assert_envelope(
                &send(&server, &ctx, &Method::PUT, &path, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_unknown_image",
                &json!("image"),
                &json!({}),
                image,
            );
        }
        assert_eq!(totals(&ctx).await, before);
        let author = stored(&ctx, id).await;
        assert_eq!(author.name, "Alma szakkör");
        assert_eq!(author.image.as_deref(), Some(name_in(&own)));
    })
    .await;
}
