//! A colleague's image (parity COL-03, MEDIA-01, SHR-15, SHR-17, NEW-14; ADR
//! 0007 §4, ADR 0011 §4-§6, ADR 0015 §3, §6 and §7): the upload,
//! `POST /api/admin/colleagues/{id}/image`, and what an edit,
//! `PUT /api/admin/colleagues/{id}`, does with the image.
//!
//! The upload: who may call it, the allow-list and the size limit (SHR-17),
//! the stripped GPS position (NEW-14), the colleague's audit columns,
//! revision and activity entry, the upload metrics, and the warning that
//! names the file of a save that failed. The edit: it keeps the image, clears
//! it or brings an earlier one back, and names no other; a stored value that
//! names no file is answered as no image until a save clears it, with a
//! warning logged once per colleague and process within the once-log's bound
//! (research: DECISIONS R77 (D358)), and a context without that log answers
//! `500` on every route that answers a colleague and writes nothing. No step
//! here removes a file: the colleague's permanent delete does
//! (`admin_colleagues_trash.rs`). The upload path that every entity's image
//! shares has its own tests (`media_upload.rs`), and so has the version that
//! an upload states (`admin_stale_save.rs`). Every account and colleague is
//! invented, and every test has a media volume of its own.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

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
    controllers::{
        admin::{JSON_BODY_LIMIT, media::media_uploads},
        row_warnings::RowWarnings,
    },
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
    admin_authors_image::{assert_internal_error, assert_no_uploads, assert_uploads, files},
    admin_colleagues_write::{
        LIST, assert_envelope, create, for_method, granted, history, request_id, secretary, send,
        send_raw, stored, teacher, totals, write,
    },
    admin_media_upload::{assert_refused, metric, part, post_parts, session_cookie, use_volume},
    media_upload::{BOUNDARY, body_after, configured_body_limit},
    request_log::Log,
};
use crate::support::{
    ADMIN_ORIGIN, TempMedia,
    admin_probe::account_with,
    image_fixture,
    stale_save::{unversioned, version_of},
    time_limit,
    trash::call,
    with_app, with_server,
};

/// The folder of the colleagues' images on the volume and in their addresses.
pub(super) const FOLDER: &str = "colleagues_images";

/// The module whose log lines the warnings are.
const TARGET: &str = "backend3::controllers::admin::colleagues";

/// The module of the once-log, which says when it is full.
pub(super) const WARNINGS_TARGET: &str = "backend3::controllers::row_warnings";

/// Uploads `content` as `file_name` for colleague `id`.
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

/// Uploads a small PNG for colleague `id` and returns its address.
pub(super) async fn new_image(app: (&TestServer, &AppContext), user: &User, id: i64) -> String {
    let png = image_fixture("png/rgb.png");
    let response = upload(app, Some(user), id, "kep.png", &png).await;
    assert_eq!(response.status_code(), StatusCode::OK);
    let image = response.json::<Value>()["image"].take();
    image.as_str().expect("an address").to_owned()
}

/// The file name in a colleague image's address.
pub(super) fn name_in(address: &str) -> &str {
    address
        .strip_prefix("/storage/colleagues_images/")
        .unwrap_or_else(|| panic!("{address} is no colleague image"))
}

/// `GET path` as `user`.
async fn read(server: &TestServer, ctx: &AppContext, user: &User, path: &str) -> TestResponse {
    send_raw(server, ctx, &Method::GET, path, Some(user), String::new()).await
}

/// Whether `bytes` hold an EXIF GPS pointer (tag 0x8825, LONG, count 1) in
/// either byte order, as the corpus file `jpeg/camera.jpg` does.
fn has_gps(bytes: &[u8]) -> bool {
    let big = [0x88, 0x25, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01];
    let mut little = big;
    little[..2].reverse();
    little[2..4].reverse();
    little[4..].reverse();
    bytes
        .windows(8)
        .any(|window| window == big || window == little)
}

/// The warnings of this module that `log` holds, with their parsed forms.
fn warnings(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["target"] == TARGET && line["level"] == "WARN")
        .collect()
}

#[tokio::test]
async fn edit_colleagues_may_upload_a_colleagues_image_and_nobody_else() {
    // ADR 0007 §4: the secretary's permission, as for the other writes.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let creator = secretary(&ctx).await;
        let id = create(&server, &ctx, &creator, &teacher("Alma Próba")).await;
        let before = totals(&ctx).await;
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditColleagues)
            .collect();
        let other = granted(&ctx, "mas@example.test", &everything_else).await;
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let png = image_fixture("png/rgb.png");
        for (user, status, code) in [
            (None, 401, "unauthorized"),
            (Some(&other), 403, "forbidden"),
            (Some(&writer), 403, "forbidden"),
        ] {
            let response = upload(app, user, id, "kep.png", &png).await;
            assert_refused(&response, status, code, &Value::Null);
        }
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());

        for user in [
            granted(
                &ctx,
                "munkatarsak@example.test",
                &[Permission::EditColleagues],
            )
            .await,
            creator,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ] {
            new_image(app, &user, id).await;
        }
        assert_eq!(files(&volume).len(), 3);
    })
    .await;
}

#[tokio::test]
async fn a_new_image_is_stored_without_its_gps_position_saved_recorded_and_counted() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let creator = secretary(&ctx).await;
        let editor = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let fields = json!({
            "name": "Dr. Alma Próba",
            "jobs": "Igazgató",
            "category": "management",
            "awards": "Első díj\nMásodik díj",
        });
        let id = create(&server, &ctx, &creator, &fields).await;
        let camera = image_fixture("jpeg/camera.jpg");
        let response = upload((&server, &ctx), Some(&editor), id, "Kép 1.JPG", &camera).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");

        // ADR 0015 §3, §6: a random name, at a root-relative address; the
        // other fields as they were.
        let saved = response.json::<Value>();
        let address = saved["image"].as_str().expect("an address").to_owned();
        let name = name_in(&address);
        assert!(is_entity_image_name(name), "{name}");
        assert_eq!(Path::new(name).extension(), Some("jpg".as_ref()), "{name}");
        assert_eq!(
            unversioned(saved.clone()),
            json!({
                "id": id,
                "name": "Dr. Alma Próba",
                "jobs": "Igazgató",
                "subjects": null,
                "roles": null,
                "awards": "Első díj\nMásodik díj",
                "image": address,
                "category": "management",
            })
        );
        assert_eq!(
            Some(&saved["version"]),
            version_of(&ctx.db, "colleagues", id).await.as_ref()
        );
        assert_eq!(files(&volume), [PathBuf::from(FOLDER).join(name)]);
        let on_disk = fs::read(volume.settings().root.join(FOLDER).join(name)).expect("stored");
        // ADR 0015 §7: the position is gone.
        assert!(has_gps(&camera), "the fixture has a position");
        assert!(!has_gps(&on_disk), "the stored file has none");

        // ADR 0011 §2-§5: the column holds the bare name, the editor is in
        // `updated_by`, and the save has its revision and its entry.
        let colleague = stored(&ctx, id).await;
        assert_eq!(colleague.image.as_deref(), Some(name));
        assert_eq!(
            (colleague.created_by, colleague.updated_by),
            (Some(creator.id), Some(editor.id))
        );
        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        assert_eq!(
            revision.snapshot,
            json!({
                "name": "Dr. Alma Próba",
                "jobs": "Igazgató",
                "subjects": null,
                "roles": null,
                "category": "management",
                "awards": "Első díj\nMásodik díj",
                "image": name,
            })
        );
        assert_eq!(revision.created_at, colleague.updated_at);
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["image"] }))
        );
        // A colleague is a person: the entry has no label (ADR 0011 §5).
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
async fn the_endpoint_takes_jpeg_png_gif_and_webp_and_nothing_else() {
    // COL-03, ADR 0015 §6: the extension and the magic bytes decide, never
    // the client's content type, which every part here sends as `text/html`.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        for (file_name, fixture, extension) in [
            ("a.jpg", "jpeg/baseline.jpg", ".jpg"),
            ("a.JPEG", "jpeg/baseline.jpg", ".jpeg"),
            ("a.png", "png/rgb.png", ".png"),
            ("a.gif", "gif/still.gif", ".gif"),
            ("a.webp", "webp/lossy.webp", ".webp"),
        ] {
            let content = image_fixture(fixture);
            let response = upload(app, Some(&user), id, file_name, &content).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{file_name}");
            let address = response.json::<Value>()["image"].take();
            let name = name_in(address.as_str().expect("an address")).to_owned();
            assert!(is_entity_image_name(&name), "{file_name}: {name}");
            assert!(name.ends_with(extension), "{file_name}: {name}");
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
    // COL-03: no size rule beyond the global upload limit (SHR-17).
    with_app(|router, ctx| async move {
        let volume = use_volume(&ctx, 0);
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, category) VALUES (1, 'Alma Próba', 1)",
        )
        .await;
        let cookie = session_cookie(&ctx, &secretary(&ctx).await);
        // The version first (ADR 0064), the stored one.
        let version = json!({"version": version_of(&ctx.db, "colleagues", 1).await});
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
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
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
async fn an_image_for_a_colleague_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = secretary(&ctx).await;
        let trashed = create(&server, &ctx, &user, &teacher("Lomtár Próba")).await;
        write(&ctx, "UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP").await;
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
async fn a_colleague_trashed_while_its_image_arrives_is_404_and_keeps_the_old_image() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let first = new_image(app, &user, id).await;
        let before = totals(&ctx).await;
        // The upload waits for the optimiser's permit with its file staged,
        // which is after it found the colleague.
        let gate = media_uploads(&ctx).expect("registered").gate;
        let permit = gate.acquire().await.expect("the permit");
        let png = image_fixture("png/rgb.png");
        let trash = async {
            while TempMedia::files(&volume.settings().tmp_dir).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            write(&ctx, "UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP").await;
            drop(permit);
        };
        let (response, ()) = tokio::time::timeout(time_limit(Duration::from_secs(30)), async {
            tokio::join!(upload(app, Some(&user), id, "kep.png", &png), trash)
        })
        .await
        .expect("the upload ends");
        assert_refused(&response, 404, "not_found", &Value::Null);
        assert_eq!(totals(&ctx).await, before);
        let colleague = stored(&ctx, id).await;
        assert_eq!(colleague.image.as_deref(), Some(name_in(&first)));
        // The new file is a harmless orphan (ADR 0011 §6).
        assert_eq!(files(&volume).len(), 2);
        assert_uploads(&ctx, "refused", 1);
    })
    .await;
}

#[tokio::test]
async fn a_save_that_fails_after_the_file_is_stored_is_500_warns_and_changes_no_row() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let before = totals(&ctx).await;
        write(
            &ctx,
            "ALTER TABLE colleagues ADD CONSTRAINT no_image CHECK (image IS NULL)",
        )
        .await;
        let png = image_fixture("png/rgb.png");
        let (log, guard) = Log::capture();
        let response = upload((&server, &ctx), Some(&user), id, "kep.png", &png).await;
        drop(guard);
        assert_eq!(response.status_code(), 500);
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(stored(&ctx, id).await.image, None);
        // The new file is a harmless orphan (ADR 0011 §6), and the warning
        // names it, the colleague and the broken rule, and no value of the
        // row (ADR 0023 §9, "Logs").
        let [stored_file] = &files(&volume)[..] else {
            panic!("one file: {:?}", files(&volume));
        };
        let [(text, line)] = &warnings(&log)[..] else {
            panic!("one warning");
        };
        assert_eq!(line["fields"]["colleague_id"], json!(id), "{text}");
        let path = line["fields"]["path"].as_str().expect("a path");
        assert_eq!(&PathBuf::from(path), stored_file, "{text}");
        let error = line["fields"]["error"].as_str().expect("an error");
        assert!(error.contains("no_image"), "{text}");
        assert!(!text.contains("Alma"), "{text}");
        assert_uploads(&ctx, "failed", 1);
    })
    .await;
}

#[tokio::test]
async fn an_edit_keeps_clears_or_reverts_the_image_and_no_write_removes_a_file() {
    // SHR-15, MEDIA-01, ADR 0011 §4 and §6: a replaced or cleared file stays,
    // because a revision shows it and a revert needs it. Only the colleague's
    // permanent delete removes it (`admin_colleagues_trash.rs`).
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let first = new_image(app, &user, id).await;
        let second = new_image(app, &user, id).await;
        assert_ne!(first, second);
        let both = files(&volume);
        assert_eq!(both.len(), 2, "the replaced file stays");

        // What the panel shows of revision 2, and a revert sends back.
        let path = format!("{LIST}/{id}");
        let revision = format!("{path}/revisions/2");
        let fields = read(&server, &ctx, &user, &revision).await.json::<Value>()["fields"].take();
        assert_eq!(
            fields[6],
            json!({"name": "image", "value": first, "purged_ids": []})
        );

        for (image, revert_of, changed) in [
            (json!(second), None, json!([])),
            (Value::Null, None, json!(["image"])),
            (json!(first), Some(2), json!(["image"])),
        ] {
            let mut body = for_method(&Method::PUT, &teacher("Alma Próba"));
            body["image"] = image.clone();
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
async fn an_edit_cannot_name_an_image_that_the_colleague_never_had() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let own = new_image(app, &user, id).await;
        let other = create(&server, &ctx, &user, &teacher("Körte Próba")).await;
        let others = new_image(app, &user, other).await;
        let before = totals(&ctx).await;
        let author_image = format!("/storage/authors_images/{}", name_in(&own));
        for image in [
            others.as_str(),
            name_in(&own),
            author_image.as_str(),
            "/storage/colleagues_images/../uploads/a.png",
            "https://example.test/a.png",
            "\0",
            "",
        ] {
            let mut body = for_method(&Method::PUT, &teacher("Új Próba"));
            body["image"] = json!(image);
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
        let colleague = stored(&ctx, id).await;
        assert_eq!(colleague.name, "Alma Próba");
        assert_eq!(colleague.image.as_deref(), Some(name_in(&own)));
    })
    .await;
}

/// Stores `value` as colleague `id`'s image in SQL, as a row changed outside
/// backend3 holds it.
async fn store_image(ctx: &AppContext, id: i64, value: &str) {
    write(
        ctx,
        &format!("UPDATE colleagues SET image = '{value}' WHERE id = {id}"),
    )
    .await;
}

/// Reads each of `paths` as `user`, each answered `200`, and returns the
/// warnings of this module that the reads logged.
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
    warnings(&log)
}

#[tokio::test]
async fn a_stored_image_that_names_no_file_warns_once_per_colleague_and_process() {
    // A legacy value that no address can name (ADR 0015 §3) is answered as no
    // image, with a warning that names the colleague and no value of the row,
    // logged the first time that the process answers the row and never again
    // until it restarts, however often a list or a record shows it (research:
    // DECISIONS R77 (D358)); another colleague's is logged once too. The form
    // then sends no image, so its next save clears the column; a revision
    // that held the value, such as the legacy import's, would keep it. Here
    // none did: it was set in SQL.
    with_server(|server, ctx| async move {
        let user = secretary(&ctx).await;
        let id = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let other = create(&server, &ctx, &user, &teacher("Körte Próba")).await;
        store_image(&ctx, id, "../uploads/kep.png").await;
        let path = format!("{LIST}/{id}");
        let other_path = format!("{LIST}/{other}");

        // The record, then the list twice and the record again: one warning.
        let paths = [path.as_str(), LIST, LIST, path.as_str()];
        let lines = warnings_of_reads(&server, &ctx, &user, &paths).await;
        let [(text, line)] = &lines[..] else {
            panic!("one warning for the row: {lines:?}");
        };
        assert_eq!(line["fields"]["colleague_id"], json!(id), "{text}");
        assert!(text.contains("names no file"), "{text}");
        assert!(!text.contains("Alma"), "{text}");
        assert!(!text.contains("kep.png"), "{text}");

        // Another row with such a value is logged once, by the list that
        // shows it first, and the first row is not logged again.
        store_image(&ctx, other, "/kep.png").await;
        let paths = [LIST, other_path.as_str(), LIST, path.as_str()];
        let lines = warnings_of_reads(&server, &ctx, &user, &paths).await;
        let [(text, line)] = &lines[..] else {
            panic!("one warning for the other row: {lines:?}");
        };
        assert_eq!(line["fields"]["colleague_id"], json!(other), "{text}");
        assert!(!text.contains("Körte"), "{text}");

        // What the form loaded, sent back.
        let loaded = read(&server, &ctx, &user, &path).await.json::<Value>();
        assert_eq!(loaded["image"], Value::Null);
        let body = for_method(&Method::PUT, &teacher("Alma Próba"));
        let (log, guard) = Log::capture();
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["image"], Value::Null);
        for path in [path.as_str(), LIST] {
            let response = read(&server, &ctx, &user, path).await;
            assert_eq!(response.status_code(), StatusCode::OK);
        }
        drop(guard);
        assert_eq!(warnings(&log), [], "the save cleared it, and none repeats");
        assert_eq!(stored(&ctx, id).await.image, None);
        let (revisions, entries) = history(&ctx, id).await;
        let entry = entries.last().expect("an entry");
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: [] })),
            "revision 1 had no image either"
        );
        assert_eq!(revisions.len(), 2);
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
        let user = secretary(&ctx).await;
        let first = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let second = create(&server, &ctx, &user, &teacher("Körte Próba")).await;
        let third = create(&server, &ctx, &user, &teacher("Szilva Próba")).await;
        for id in [first, second, third] {
            store_image(&ctx, id, "../uploads/kep.png").await;
        }
        write(
            &ctx,
            &format!("UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP WHERE id = {third}"),
        )
        .await;
        ctx.shared_store.insert(RowWarnings::new(1));
        let (log, guard) = Log::capture();
        for path in [
            format!("{LIST}/{first}"),
            format!("{LIST}/{second}"),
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
        assert_eq!(row_line["fields"]["colleague_id"], json!(first), "{row}");
        assert_eq!(full_line["target"], WARNINGS_TARGET, "{full}");
        assert_eq!(full_line["fields"]["capacity"], json!(1), "{full}");
    })
    .await;
}

#[tokio::test]
async fn a_context_without_the_once_log_answers_500_and_writes_nothing() {
    // Every context that Loco builds has the once-log (`App::after_context`).
    // One without it answers the admin's 500 on every route that answers a
    // colleague, rather than an answer that might log without a bound. Each
    // handler takes the log before it writes anything or reads an upload's
    // body, so no row, revision, activity entry, file or upload count
    // changes.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = secretary(&ctx).await;
        let live = create(&server, &ctx, &user, &teacher("Alma Próba")).await;
        let trashed = create(&server, &ctx, &user, &teacher("Körte Próba")).await;
        write(
            &ctx,
            &format!("UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let before = totals(&ctx).await;
        let rows = [stored(&ctx, live).await, stored(&ctx, trashed).await];
        let histories = [history(&ctx, live).await, history(&ctx, trashed).await];
        assert!(ctx.shared_store.remove::<RowWarnings>().is_some());

        let record = format!("{LIST}/{live}");
        for path in [
            LIST.to_owned(),
            format!("{LIST}?trashed=true"),
            record.clone(),
        ] {
            assert_internal_error(&read(&server, &ctx, &user, &path).await, &path);
        }
        let body = teacher("Új Próba");
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_internal_error(&response, "create");
        let edit = for_method(&Method::PUT, &body);
        let response = send(&server, &ctx, &Method::PUT, &record, &user, &edit).await;
        assert_internal_error(&response, "edit");
        let png = image_fixture("png/rgb.png");
        let response = upload((&server, &ctx), Some(&user), live, "kep.png", &png).await;
        assert_internal_error(&response, "image upload");
        let response = call(&server, &ctx, Method::DELETE, &record, Some(&user)).await;
        assert_internal_error(&response, "delete");
        let restore = format!("{LIST}/{trashed}/restore");
        let response = call(&server, &ctx, Method::POST, &restore, Some(&user)).await;
        assert_internal_error(&response, "restore");

        assert_eq!(totals(&ctx).await, before);
        let after = [stored(&ctx, live).await, stored(&ctx, trashed).await];
        assert_eq!(after, rows);
        let after = [history(&ctx, live).await, history(&ctx, trashed).await];
        assert_eq!(after, histories);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        let staged = TempMedia::files(&volume.settings().tmp_dir);
        assert_eq!(staged, Vec::<PathBuf>::new());
        assert_no_uploads(&ctx);
    })
    .await;
}
