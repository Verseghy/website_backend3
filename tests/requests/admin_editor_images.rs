//! `POST /api/admin/posts/{id}/editor-images` and
//! `POST /api/admin/pages/{id}/editor-images`, the images that the rich-text
//! editor uploads into a body (editor.md §5.4, §10.1; ADR 0015 §5 to §7;
//! parity POS-C01, FILE-02): who may call them, what they answer and store,
//! that the answered address survives a save byte for byte and that the media
//! library lists the file and finds the body, the names of a conflict, every
//! refusal with its code, and what the volume's own failures answer.
//!
//! The two routes share their handler, so each shared test runs over both
//! ([`Kind`]). `tests/models/media_library_upload.rs` has the folder on the
//! volume, `tests/requests/authz_matrix.rs` the permissions over every role,
//! `tests/requests/admin_origin.rs` the `Origin` check of every write. Every
//! account, record and file is invented and every test has a media volume of
//! its own.

use std::{
    convert::Infallible,
    fs,
    os::unix::fs::{PermissionsExt as _, symlink},
    path::PathBuf,
};

use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{
        Method, StatusCode,
        header::{CONTENT_TYPE, COOKIE, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::authz::{Permission, Role},
    models::{activity_log, users::Model as User},
};
use futures_util::{StreamExt as _, future::join_all, stream};
use loco_rs::app::AppContext;
use sea_orm::{EntityTrait as _, QueryOrder as _};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::{
    admin_authors_image::{assert_uploads, files},
    admin_media_upload::{
        assert_refused, metric, part, part_declared_as, post_parts, session_cookie, use_volume,
    },
    admin_pages_write as pages,
    admin_posts_image::{assert_nothing_staged, still_gif, supervisor},
    admin_posts_write::{self as posts, PUBLISH, granted, write},
    media_upload::BOUNDARY,
};
use crate::support::{
    ADMIN_ORIGIN, TempMedia,
    admin_probe::account_with,
    image_fixture,
    trash::{call, post_json},
    with_app, with_server,
};

/// The two kinds of record with a rich-text body.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Post,
    Page,
}

impl Kind {
    const ALL: [Self; 2] = [Self::Post, Self::Page];

    /// The records' list route.
    const fn route(self) -> &'static str {
        match self {
            Self::Post => posts::LIST,
            Self::Page => pages::LIST,
        }
    }

    /// The table, which is also the folder's name.
    const fn table(self) -> &'static str {
        match self {
            Self::Post => "posts",
            Self::Page => "pages",
        }
    }

    /// The permission that the record's own form asks for.
    const fn edits(self) -> Permission {
        match self {
            Self::Post => Permission::EditPosts,
            Self::Page => Permission::EditPages,
        }
    }

    /// The upload route of record `id`.
    fn upload_route(self, id: impl std::fmt::Display) -> String {
        format!("{}/{id}/editor-images", self.route())
    }

    /// The record's folder below `media.root`.
    fn folder(self, id: i64) -> String {
        format!("uploads/{}/{id}", self.table())
    }

    /// Creates a draft of the kind as `user` and returns its id.
    async fn create(self, (server, ctx): (&TestServer, &AppContext), user: &User) -> i64 {
        match self {
            Self::Post => posts::create(server, ctx, user, "Őszi kirándulás").await,
            Self::Page => {
                let page = pages::body("Felvételi", None);
                pages::id_of(&pages::create(server, ctx, user, &page).await)
            }
        }
    }

    /// Saves `content` as the body of record `id` as `user`.
    async fn save_body(
        self,
        (server, ctx): (&TestServer, &AppContext),
        user: &User,
        id: i64,
        content: &str,
    ) -> TestResponse {
        let path = format!("{}/{id}", self.route());
        match self {
            Self::Post => {
                let mut edit = posts::post("Őszi kirándulás");
                edit["content"] = json!(content);
                posts::send(server, ctx, &Method::PUT, &path, user, &edit).await
            }
            Self::Page => {
                let mut edit = pages::body("Felvételi", Some("felveteli"));
                edit["content"] = json!(content);
                super::admin_authors_write::send(server, ctx, &Method::PUT, &path, user, &edit)
                    .await
            }
        }
    }

    /// The numbers of the kind's rows, of the revisions and, last, of the
    /// activity entries, to show what an upload wrote.
    async fn totals(self, ctx: &AppContext) -> Vec<i64> {
        match self {
            Self::Post => posts::totals(ctx).await.to_vec(),
            Self::Page => pages::totals(ctx).await.to_vec(),
        }
    }
}

/// An account that may write posts and upload into the library, as the writer
/// role may, and pages with the extra permission. It may not publish.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "szerkeszto@example.test",
        &[Role::Writer],
        &[Permission::EditPages],
        |_| {},
    )
    .await
}

/// The canonical image paragraph of content-v1 (editor.md §3.7) with an
/// upload's answer in it, as the editor writes it.
fn image_paragraph(answer: &Value) -> String {
    let src = answer["src"].as_str().expect("an address");
    format!(
        r#"<p><img src="{src}" alt="A csúcson" width="{}" height="{}" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#,
        answer["width"], answer["height"]
    )
}

#[tokio::test]
async fn an_image_is_stored_clean_in_its_record_s_folder_and_changes_no_row() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let camera = image_fixture("jpeg/camera.jpg");
        for (nth, kind) in Kind::ALL.into_iter().enumerate() {
            let id = kind.create(app, &user).await;
            let mut expected = kind.totals(&ctx).await;
            // The name of a file that comes from a Mac.
            let parts = [part("file", "Ba\u{301}lint-hegy; 1.JPG", &camera)];
            let response = post_parts(app, Some(&user), &kind.upload_route(id), &parts).await;
            assert_eq!(response.status_code(), StatusCode::CREATED, "{kind:?}");
            assert_eq!(response.header("cache-control"), "no-store");
            assert_eq!(
                response.json::<Value>(),
                json!({
                    "src": format!(
                        "/storage/uploads/{}/{id}/B%C3%A1lint-hegy%3B%201.JPG",
                        kind.table()
                    ),
                    // The stored size: the file keeps its EXIF orientation.
                    "width": 67,
                    "height": 41
                })
            );

            let path = format!("{}/Bálint-hegy; 1.JPG", kind.folder(id));
            let on_disk = volume.settings().root.join(&path);
            let stored = fs::read(&on_disk).expect("stored");
            // ADR 0015 §7: no serial number, no second image after the end of
            // the first, and of the EXIF fields only the orientation, so no
            // position either.
            assert!(stored.len() < camera.len());
            assert!(stored.ends_with(&[0xff, 0xd9]));
            let exif = |bytes: &[u8]| {
                let start = bytes.windows(6).position(|bytes| bytes == b"Exif\0\0")?;
                // The number of fields stands behind the 8 bytes of the TIFF
                // header, in the header's byte order.
                let fields = bytes.get(start + 14..start + 16)?;
                Some(usize::from(fields[0]) + usize::from(fields[1]))
            };
            assert_eq!(exif(&camera), Some(6));
            assert_eq!(exif(&stored), Some(1));
            for secret in [
                &b"TEST-0001"[..],
                b"backend3 corpus",
                b"http://ns.adobe.com",
                b"MPF\0",
            ] {
                assert!(
                    !stored.windows(secret.len()).any(|bytes| bytes == secret),
                    "{}",
                    String::from_utf8_lossy(secret)
                );
            }
            for (path, mode) in [
                (on_disk.as_path(), 0o644),
                (on_disk.parent().expect("a folder"), 0o755),
            ] {
                let found = fs::metadata(path).expect("there").permissions().mode();
                assert_eq!(found & 0o7777, mode, "{}", path.display());
            }

            // One entry of the media library and nothing else: no revision,
            // no entry of the record, none of the new folder.
            *expected.last_mut().expect("the entries") += 1;
            assert_eq!(kind.totals(&ctx).await, expected);
            let entry = activity_log::Entity::find()
                .order_by_desc(activity_log::Column::Id)
                .one(&ctx.db)
                .await
                .expect("read the entries")
                .expect("an entry");
            assert_eq!(entry.action, "media_upload");
            assert_eq!(entry.actor_id, Some(user.id));
            assert_eq!(
                entry.request_id.as_deref(),
                response.header("x-request-id").to_str().ok()
            );
            assert_eq!((entry.entity_type, entry.entity_id), (None, None));
            assert_eq!(
                entry.details,
                Some(json!({"old_path": null, "new_path": path, "size": stored.len()}))
            );
            // The create of the post brought its index image.
            assert!(metric(&ctx, r#"media_upload_bytes_total{stage="stored"}"#) > 0.0);
            assert_uploads(&ctx, "stored", u32::try_from(nth).expect("small") + 2);
        }
        assert_nothing_staged(&volume);
    })
    .await;
}

#[tokio::test]
async fn what_is_appended_to_an_image_is_not_stored() {
    // editor.md §13.6 P8: a file that is an image and a page or an archive at
    // once. `tests/domain/` has it for every format and corpus file.
    const PAYLOAD: &[u8] = b"<!DOCTYPE html><script>alert(1)</script>PK\x03\x04";
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let id = Kind::Post.create(app, &user).await;
        let folder = volume.settings().root.join(Kind::Post.folder(id));
        for (name, numbered, fixture) in [
            ("kep.jpg", "kep (1).jpg", "jpeg/baseline.jpg"),
            ("kep.gif", "kep (1).gif", "gif/still.gif"),
        ] {
            let clean = image_fixture(fixture);
            for content in [clean.clone(), [&clean, PAYLOAD].concat()] {
                let parts = [part("file", name, &content)];
                let route = Kind::Post.upload_route(id);
                let response = post_parts(app, Some(&user), &route, &parts).await;
                assert_eq!(response.status_code(), StatusCode::CREATED, "{name}");
            }
            let stored = |name: &str| fs::read(folder.join(name)).expect("stored");
            assert!(!stored(numbered).windows(7).any(|bytes| bytes == b"<script"));
            // Nothing of the payload: the file is the one without it.
            assert_eq!(stored(numbered), stored(name), "{name}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_answered_address_survives_a_save_and_the_library_finds_the_body() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        for kind in Kind::ALL {
            let id = kind.create(app, &user).await;
            let mut body = String::from("<p>Képek:</p>");
            let mut paths = Vec::new();
            // Characters that a URL, an HTML attribute or a link's text would
            // read as something else.
            for name in [
                "kep.gif",
                "Kép (új) #2 100%?.gif",
                "O'Neill & \u{201e}társai\u{201d} <3>.gif",
                "%2.gif",
            ] {
                let parts = [part("file", name, &image_fixture("gif/still.gif"))];
                let response = post_parts(app, Some(&user), &kind.upload_route(id), &parts).await;
                assert_eq!(response.status_code(), StatusCode::CREATED, "{name}");
                body.push_str(&image_paragraph(&response.json::<Value>()));
                paths.push(format!("{}/{name}", kind.folder(id)));
            }

            let saved = kind.save_body(app, &user, id, &body).await;
            assert_eq!(saved.status_code(), StatusCode::OK, "{}", saved.text());
            // The sanitiser changed nothing (the drift canary, §7.7), and the
            // editor loads the bytes that it saved.
            assert_eq!(saved.json::<Value>().get("normalized"), None);
            let content = format!("{}/{id}/content", kind.route());
            let loaded = call(&server, &ctx, Method::GET, &content, Some(&user)).await;
            assert_eq!(loaded.json::<Value>(), json!({"content": body}));

            // „Médiatár” lists the files in the record's folder, at the
            // addresses that the body has.
            let folder = kind.folder(id);
            let listed = server
                .get("/api/admin/media")
                .add_query_param("path", &folder)
                .add_header(COOKIE, session_cookie(&ctx, &user))
                .await
                .json::<Value>();
            assert_eq!(listed["total"], json!(4), "{listed}");
            for entry in listed["data"].as_array().expect("entries") {
                let src = entry["src"].as_str().expect("an address");
                assert!(body.contains(&format!(r#"src="{src}""#)), "{src}");
            }

            // And finds the body before a rename, a move or a delete of a
            // file or of the folder.
            for path in paths.iter().chain([&folder]) {
                let found = server
                    .get("/api/admin/media/references")
                    .add_query_param("path", path)
                    .add_header(COOKIE, session_cookie(&ctx, &user))
                    .await
                    .json::<Value>();
                assert_eq!(found["total"], json!(1), "{path}: {found}");
                assert_eq!(found["data"][0]["resource"], json!(kind.table()), "{path}");
                assert_eq!(found["data"][0]["id"], json!(id), "{path}");
            }
        }
        assert_nothing_staged(&volume);
    })
    .await;
}

#[tokio::test]
async fn a_file_stays_when_its_picture_leaves_the_body_and_when_its_record_is_purged() {
    // ADR 0011 §6, "Editor uploads … stay, because other documents may link
    // to them": only the media library removes one.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for kind in Kind::ALL {
            let id = kind.create(app, &admin).await;
            let route = kind.upload_route(id);
            let response = post_parts(app, Some(&admin), &route, &[still_gif()]).await;
            assert_eq!(response.status_code(), StatusCode::CREATED);
            let file = PathBuf::from(format!("{}/kep.gif", kind.folder(id)));
            let body = image_paragraph(&response.json::<Value>());
            for content in [body.as_str(), "<p>Kép nélkül</p>"] {
                let saved = kind.save_body(app, &admin, id, content).await;
                assert_eq!(saved.status_code(), StatusCode::OK, "{}", saved.text());
                assert!(files(&volume).contains(&file), "{content}");
            }
            let record = format!("{}/{id}", kind.route());
            let deleted = call(&server, &ctx, Method::DELETE, &record, Some(&admin)).await;
            assert_eq!(deleted.status_code(), StatusCode::OK);
            let purge = format!("{record}/purge");
            let purged = post_json(&server, &ctx, &purge, &admin, &json!({})).await;
            assert!(purged.status_code().is_success(), "{}", purged.text());
            assert!(files(&volume).contains(&file));
        }
    })
    .await;
}

#[tokio::test]
async fn a_taken_name_gets_a_number_and_no_file_is_ever_overwritten() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let gif = image_fixture("gif/still.gif");
        for kind in Kind::ALL {
            let id = kind.create(app, &user).await;
            let folder = volume.settings().root.join(kind.folder(id));
            // What the import extracted from the legacy body (ADR 0017), and
            // a folder with a picture's name.
            fs::create_dir_all(folder.join("mappa.gif")).expect("create");
            fs::write(folder.join("inline-1.gif"), "import").expect("write");
            let upload = async |name: &str| {
                let parts = [part("file", name, &gif)];
                let response = post_parts(app, Some(&user), &kind.upload_route(id), &parts).await;
                assert_eq!(response.status_code(), StatusCode::CREATED, "{name}");
                let src = response.json::<Value>()["src"].take();
                let src = src.as_str().expect("an address").to_owned();
                src.rsplit('/').next().expect("a name").to_owned()
            };
            for (name, stored) in [
                ("inline-1.gif", "inline-1%20%281%29.gif"),
                ("mappa.gif", "mappa%20%281%29.gif"),
                ("k\u{e9}p.gif", "k%C3%A9p.gif"),
                // The other Unicode form is the same name.
                ("ke\u{301}p.gif", "k%C3%A9p%20%281%29.gif"),
            ] {
                assert_eq!(upload(name).await, stored, "{name}");
            }
            // Two editors who upload the same name at once each get a file.
            let mut racing = join_all((0..4).map(|_| upload("verseny.gif"))).await;
            racing.sort();
            assert_eq!(
                racing,
                [
                    "verseny%20%281%29.gif",
                    "verseny%20%282%29.gif",
                    "verseny%20%283%29.gif",
                    "verseny.gif"
                ]
            );
            assert_eq!(
                fs::read(folder.join("inline-1.gif")).expect("read"),
                b"import"
            );
            assert!(folder.join("mappa.gif").is_dir());
            assert_eq!(TempMedia::files(&folder).len(), 9);
        }
    })
    .await;
}

#[tokio::test]
async fn a_long_name_keeps_its_extension_and_its_number() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let id = Kind::Page.create(app, &user).await;
        // 255 bytes of UTF-8 in 129 characters.
        let name = format!("{}a.gif", "é".repeat(125));
        assert_eq!(name.len(), 255);
        for _ in 0..2 {
            let parts = [part("file", &name, &image_fixture("gif/still.gif"))];
            let route = Kind::Page.upload_route(id);
            let response = post_parts(app, Some(&user), &route, &parts).await;
            assert_eq!(response.status_code(), StatusCode::CREATED);
        }
        let folder = volume.settings().root.join(Kind::Page.folder(id));
        let numbered = format!("{} (1).gif", "é".repeat(123));
        assert!(numbered.len() <= 255);
        assert_eq!(
            TempMedia::files(&folder),
            [PathBuf::from(numbered), PathBuf::from(name)]
        );
    })
    .await;
}

#[tokio::test]
async fn each_refused_file_has_its_code_and_leaves_no_file_and_no_folder() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let gif = image_fixture("gif/still.gif");
        let jpeg = image_fixture("jpeg/baseline.jpg");
        let huge = image_fixture("over-budget/camera-50mp.png");
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>1</script></svg>".as_slice();
        let html = b"<!DOCTYPE html><script>alert(1)</script>".as_slice();
        let xml = b"<?xml version=\"1.0\"?><a/>".as_slice();
        let pdf = b"%PDF-1.7\nan invented document".as_slice();
        let long = format!("{}.gif", "a".repeat(252));
        let none = || json!({});
        let cases = [
            // Another type, by its name or by its content.
            ("rajz.svg", svg, "image_not_allowed", none()),
            ("rajz.png", svg, "image_not_allowed", none()),
            ("lap.html", html, "image_not_allowed", none()),
            ("lap.gif", html, "image_not_allowed", none()),
            ("lap.xml", xml, "image_not_allowed", none()),
            ("lap.webp", xml, "image_not_allowed", none()),
            ("terv.pdf", pdf, "image_not_allowed", none()),
            ("terv.jpg", pdf, "image_not_allowed", none()),
            ("kep", &gif, "image_not_allowed", none()),
            // The library takes it, a body cannot show it (editor.md §3.6).
            ("kep.jfif", &jpeg, "image_not_allowed", none()),
            // An image under another image's extension.
            (
                "kep.png",
                &gif,
                "image_type_mismatch",
                json!({"extension": "png", "format": "GIF"}),
            ),
            // The name.
            ("", &gif, "field_required", none()),
            (".gif", &gif, "media.invalid_name", none()),
            ("...", &gif, "media.invalid_name", none()),
            ("../kep.gif", &gif, "media.invalid_name", none()),
            ("a%2Fb.gif", &gif, "media.invalid_name", none()),
            ("a%0Ab.gif", &gif, "media.invalid_name", none()),
            (&long, &gif, "media.name_too_long", json!({"max": 255})),
            // Refused by the header, and by the optimiser.
            (
                "nagy.png",
                &huge,
                "image_too_many_pixels",
                json!({"width": 8688, "height": 5792, "max_megapixels": 50}),
            ),
            (
                "fel.gif",
                &gif[..20],
                "image_corrupt",
                json!({"format": "GIF"}),
            ),
        ];
        let page = Kind::Page.create(app, &user).await;
        let route = Kind::Page.upload_route(page);
        let before = Kind::Page.totals(&ctx).await;
        for (name, content, code, params) in cases {
            let parts = [part("file", name, content)];
            let response = post_parts(app, Some(&user), &route, &parts).await;
            let found = assert_refused(&response, 422, code, &json!("file"));
            assert_eq!(found, params, "{name:?}");
        }
        // What the client declares decides nothing.
        for name in ["rajz.svg", "rajz.png"] {
            let parts = [part_declared_as("image/png", "file", name, svg)];
            let response = post_parts(app, Some(&user), &route, &parts).await;
            assert_refused(&response, 422, "image_not_allowed", &json!("file"));
        }
        // A body that is not one part `file`: the version of the record, which
        // the other image uploads send first, is no part of this one.
        let version = part("fields", "", b"{}");
        for parts in [
            vec![],
            vec![still_gif(), still_gif()],
            vec![version, still_gif()],
            vec![part("kep", "kep.gif", &gif)],
        ] {
            let response = post_parts(app, Some(&user), &route, &parts).await;
            assert_refused(&response, 422, "invalid_body", &Value::Null);
        }
        assert_uploads(&ctx, "refused", 26);
        assert_eq!(files(&volume), Vec::<PathBuf>::new());
        assert_nothing_staged(&volume);
        assert!(!volume.settings().root.join("uploads/pages").exists());
        assert_eq!(Kind::Page.totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_upload_needs_manage_media_and_the_permission_of_the_record_s_form() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let creator = editor(&ctx).await;
        let library = granted(&ctx, "tar@example.test", &[Permission::ManageMedia]).await;
        for (nth, kind) in Kind::ALL.into_iter().enumerate() {
            let id = kind.create(app, &creator).await;
            let route = kind.upload_route(id);
            let form = [kind.edits()];
            let form = granted(&ctx, &format!("urlap{nth}@example.test"), &form).await;
            // The other kind's form does not count for this one.
            let other = [Permission::ManageMedia, Kind::ALL[1 - nth].edits()];
            let other = granted(&ctx, &format!("masik{nth}@example.test"), &other).await;
            let before = files(&volume);
            for (user, status, code) in [
                (None, 401, "unauthorized"),
                (Some(&library), 403, "forbidden"),
                (Some(&form), 403, "forbidden"),
                (Some(&other), 403, "forbidden"),
            ] {
                let response = post_parts(app, user, &route, &[still_gif()]).await;
                assert_refused(&response, status, code, &Value::Null);
            }
            assert_eq!(files(&volume), before);
            let both = [Permission::ManageMedia, kind.edits()];
            let both = granted(&ctx, &format!("ketto{nth}@example.test"), &both).await;
            let response = post_parts(app, Some(&both), &route, &[still_gif()]).await;
            assert_eq!(response.status_code(), StatusCode::CREATED, "{kind:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_published_post_needs_publish_posts_and_a_published_page_nothing_more() {
    // ADR 0018 §1.2; a page has no lock.
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let post = Kind::Post.create(app, &user).await;
        let page = Kind::Page.create(app, &user).await;
        write(&ctx, PUBLISH).await;
        write(&ctx, "UPDATE pages SET published = true").await;
        let route = Kind::Post.upload_route(post);
        let before = files(&volume);
        let response = post_parts(app, Some(&user), &route, &[still_gif()]).await;
        assert_refused(&response, 403, "post.published_locked", &Value::Null);
        assert_eq!(files(&volume), before);
        let response = post_parts(app, Some(&supervisor(&ctx).await), &route, &[still_gif()]).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let page = Kind::Page.upload_route(page);
        let response = post_parts(app, Some(&user), &page, &[still_gif()]).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
    })
    .await;
}

#[tokio::test]
async fn a_record_that_is_missing_trashed_or_unnamable_gets_no_image() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        for kind in Kind::ALL {
            let id = kind.create(app, &user).await;
            let trash = format!(
                "UPDATE {} SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}",
                kind.table()
            );
            write(&ctx, &trash).await;
            let before = (kind.totals(&ctx).await, files(&volume));
            for id in [
                &id.to_string(),
                "999999",
                "0",
                "abc",
                "9007199254740992",
                "%FF",
            ] {
                let route = kind.upload_route(id);
                // Before the file is looked at.
                for parts in [
                    vec![still_gif()],
                    vec![part("file", "a.svg", b"<svg/>")],
                    vec![],
                ] {
                    let response = post_parts(app, Some(&user), &route, &parts).await;
                    assert_refused(&response, 404, "not_found", &Value::Null);
                }
            }
            assert_eq!((kind.totals(&ctx).await, files(&volume)), before);
        }
        assert_nothing_staged(&volume);
    })
    .await;
}

#[tokio::test]
async fn a_record_is_asked_again_once_its_image_has_arrived() {
    // A large image can take minutes, and its record may be published or
    // deleted meanwhile.
    with_app(|router, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let user = editor(&ctx).await;
        write(
            &ctx,
            "INSERT INTO posts (id, title, color, content_text, preview_token, published, \
             featured, date, index_image) \
             SELECT id, 'Hír', '#1E88E5', '', id::text, false, false, \
             '2026-10-20 00:00 Europe/Budapest', 'index/0f1e.jpg' \
             FROM generate_series(900, 901) AS id; \
             INSERT INTO pages (id, title, slug) VALUES (900, 'Oldal', 'oldal')",
        )
        .await;
        for (nth, (kind, id, sql, status, code)) in [
            (
                Kind::Post,
                901,
                "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = 901",
                404,
                "not_found",
            ),
            (Kind::Post, 900, PUBLISH, 403, "post.published_locked"),
            (
                Kind::Page,
                900,
                "UPDATE pages SET deleted_at = CURRENT_TIMESTAMP",
                404,
                "not_found",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut head = still_gif();
            let tail = head.split_off(head.len() / 2);
            let end = format!("--{BOUNDARY}--\r\n").into_bytes();
            // The handler asks for the second half of the body only after it
            // has looked at the record and started to read the file.
            let db = ctx.clone();
            let rest = stream::once(async move {
                write(&db, sql).await;
                [tail, end].concat()
            });
            let chunks = stream::iter([head]).chain(rest).map(Ok::<_, Infallible>);
            let request = Request::post(kind.upload_route(id))
                .header(ORIGIN, ADMIN_ORIGIN)
                .header(COOKIE, session_cookie(&ctx, &user))
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(Body::from_stream(chunks))
                .expect("a request");
            let response = router.clone().oneshot(request).await.expect("infallible");
            assert_eq!(response.status().as_u16(), status, "{kind:?} {code}");
            let body = to_bytes(response.into_body(), 4096).await.expect("a body");
            let body: Value = serde_json::from_slice(&body).expect("the JSON envelope");
            assert_eq!(body["error"], json!(code), "{body}");
            assert_eq!(files(&volume), Vec::<PathBuf>::new());
            assert!(
                !volume
                    .settings()
                    .root
                    .join("uploads")
                    .join(kind.table())
                    .exists()
            );
            assert_nothing_staged(&volume);
            assert_uploads(&ctx, "refused", u32::try_from(nth).expect("small") + 1);
        }
    })
    .await;
}

#[tokio::test]
async fn what_is_wrong_with_the_volume_is_the_operator_s_and_stores_nothing() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let user = editor(&ctx).await;
        let id = Kind::Page.create(app, &user).await;
        let route = Kind::Page.upload_route(id);
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        let elsewhere = volume.base().join("elsewhere");
        fs::create_dir(&elsewhere).expect("create");
        let failed = async || {
            let response = post_parts(app, Some(&user), &route, &[still_gif()]).await;
            assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            assert!(!response.text().contains("uploads"), "{}", response.text());
        };
        // A link on the way is never followed, and a file is no folder: the
        // page is there, so the answer is no `404`.
        symlink(&elsewhere, uploads.join("pages")).expect("link");
        failed().await;
        fs::remove_file(uploads.join("pages")).expect("unlink");
        fs::write(uploads.join("pages"), "a file").expect("write");
        failed().await;
        fs::remove_file(uploads.join("pages")).expect("remove");
        fs::create_dir(uploads.join("pages")).expect("create");
        symlink(&elsewhere, uploads.join(format!("pages/{id}"))).expect("link");
        failed().await;
        assert_eq!(TempMedia::files(&elsewhere), Vec::<PathBuf>::new());
        fs::remove_dir_all(&volume.settings().root).expect("unmount");
        failed().await;
        assert!(!volume.settings().root.exists());
        assert_uploads(&ctx, "failed", 4);
        assert_nothing_staged(&volume);

        let full = use_volume(&ctx, u64::MAX);
        let response = post_parts(app, Some(&user), &route, &[still_gif()]).await;
        assert_refused(&response, 507, "insufficient_storage", &Value::Null);
        assert_eq!(files(&full), Vec::<PathBuf>::new());
        assert_nothing_staged(&full);
    })
    .await;
}
