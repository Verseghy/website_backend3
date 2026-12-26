//! Every media address that the admin API sends is root-relative (ADR 0015
//! §3, "Media URLs in the admin API").
//!
//! The admin loads images from its own host, which its CSP allows and which
//! works in every environment, so no answer may be built from
//! `media.public_base_url`; that is the public API's. The test calls every
//! `GET` route of the admin route table but the history's raw download, and the
//! uploads, on records that have images, and reads every text of every answer.
//! The one absolute address is the media library's `public_url`, which an
//! editor copies; it is built from `public_site_url`. Every account and record
//! is invented.

use std::collections::BTreeSet;

use axum::http::{
    Method,
    header::{COOKIE, ORIGIN},
};
use backend3::{
    controllers::admin::{
        media::MediaUploads,
        media_library::MediaLibrary,
        routes::{AdminRoute, table},
    },
    domain::{authz::Role, base_url::BaseUrl},
};
use sea_orm::ConnectionTrait as _;
use serde_json::{Value, json};

use super::{
    admin_media_upload::{part, post_parts, session_cookie, use_volume},
    admin_posts_write::{LIST as POSTS, fields, post},
};
use crate::support::{
    ADMIN_ORIGIN, CLI_PUBLIC_SITE_URL, admin_probe::account_with, image_fixture,
    owned_file_probes::insert_raw_revision, with_server,
};

/// A `media.public_base_url` that no other setting shares a host with.
const PUBLIC_BASE_URL: &str = "https://media.example.test/storage";

/// The media addresses in `value`: every text that names `/storage/` or the
/// host of [`PUBLIC_BASE_URL`], with the name of its member.
fn addresses(member: &str, value: &Value, found: &mut Vec<(String, String)>) {
    match value {
        Value::String(text) if text.contains("/storage/") || text.contains("media.example") => {
            found.push((member.to_owned(), text.clone()));
        }
        Value::Array(items) => {
            for item in items {
                addresses(member, item, found);
            }
        }
        Value::Object(members) => {
            for (name, value) in members {
                addresses(name, value, found);
            }
        }
        _ => {}
    }
}

/// Record 1 of every resource whose admin routes the test reads, so that each
/// record route answers `200`. A slice whose routes read another table adds
/// its record here.
const RECORDS: &str = "INSERT INTO labels (id, name, color) VALUES (1, 'Hírek', '#123456'); \
     INSERT INTO authors (id, name) VALUES (1, 'Alma szakkör'); \
     INSERT INTO posts (id, title, color, content_text, preview_token, published, \
     featured, index_image) VALUES \
     (1, 'Terv', '#FDD835', '', 'a', false, false, 'index/a.jpg'); \
     INSERT INTO pages (id, title, slug) VALUES (1, 'Rólunk', 'rolunk'); \
     INSERT INTO menu_items (id, name, kind, page_id, position) \
     VALUES (1, 'Rólunk', 'page_link', 1, 0); \
     INSERT INTO colleagues (id, name, image, category) \
     VALUES (1, 'Dr. Alma Próba', 'c.jpg', 1); \
     INSERT INTO events (id, title, color, starts_at, ends_at) \
     VALUES (1, 'Évnyitó', '#1E88E5', '2026-09-01 06:00:00+00', '2026-09-01 08:00:00+00'); \
     INSERT INTO dishes (id, name, course) VALUES (1, 'Gulyásleves', 0); \
     INSERT INTO notices (id, message, priority, visible_until) \
     VALUES (1, 'Holnap zárva', 'high', '2026-10-22 04:00:00+00'); \
     INSERT INTO canteen_days (id, date) VALUES (1, '2026-08-31 22:00:00+00'); \
     INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (1, 1, 0); \
     INSERT INTO site_settings (id, address, phones) \
     VALUES (1, 'Próba utca 1.', '[{\"number\": \"1\", \"label\": null}]'); \
     INSERT INTO diaktoll_issues (id, title, date, pdf, cover_image) VALUES \
     (1, 'Ősz', '2021-11-14 23:00:00+00', 'uploads/diaktoll/osz.pdf', 'uploads/kep.jpg'); \
     INSERT INTO banners (id, image, alt, link, position) \
     VALUES (1, 'uploads/partnerek/logó.png', 'Partner', '/pages/partner', 0); \
     SELECT setval(pg_get_serial_sequence('posts', 'id'), 1)";

/// The upload routes of existing records, and the path that the test posts
/// an image to: each route template with its record 1, or its folder. An
/// upload writes the record's revision 1 when the record has none. A slice
/// that adds an upload route adds it here.
const UPLOADS: [(&str, &str); 5] = [
    (
        "POST /api/admin/authors/{id}/image",
        "/api/admin/authors/1/image",
    ),
    (
        "POST /api/admin/posts/{id}/index_image",
        "/api/admin/posts/1/index_image",
    ),
    (
        "POST /api/admin/posts/{id}/images",
        "/api/admin/posts/1/images",
    ),
    (
        "POST /api/admin/colleagues/{id}/image",
        "/api/admin/colleagues/1/image",
    ),
    (
        "POST /api/admin/media/files",
        "/api/admin/media/files?path=uploads",
    ),
];

/// Revision 1 of each record of the test that no upload writes one for: the
/// entity type and the snapshot.
fn first_revisions() -> [(&'static str, Value); 12] {
    [
        ("labels", json!({"name": "Hírek", "color": "#123456"})),
        // The test's one account.
        (
            "users",
            json!({
                "name": "Próba Szerkesztő",
                "email": "admin@example.test",
                "active": true,
                "roles": ["admin"],
                "grants": [],
            }),
        ),
        (
            "posts",
            json!({
                "title": "Terv",
                "description": null,
                "date": null,
                "label_ids": [],
                "author_id": null,
                "color": "#FDD835",
                "index_image": "index/a.jpg",
                "images": ["b.jpg"],
                "featured": false,
                "published": false,
            }),
        ),
        (
            "pages",
            json!({
                "title": "Rólunk",
                "slug": "rolunk",
                "internal_note": null,
                "seo_description": null,
                "published": false,
            }),
        ),
        (
            "menu_items",
            json!({"name": "Rólunk", "kind": "page_link", "page_id": 1, "link": null}),
        ),
        // The stored instants of event 1, as the revision holds them.
        (
            "events",
            json!({
                "title": "Évnyitó",
                "description": null,
                "color": "#1E88E5",
                "starts_at": "2026-09-01T06:00:00Z",
                "ends_at": "2026-09-01T08:00:00Z",
            }),
        ),
        ("dishes", json!({"name": "Gulyásleves", "course": "soup"})),
        // The calendar day of canteen day 1's stored midnight.
        (
            "canteen_days",
            json!({"date": "2026-09-01", "dish_ids": [1]}),
        ),
        // The stored instant of notice 1, as the revision holds it.
        (
            "notices",
            json!({
                "message": "Holnap zárva",
                "link": null,
                "priority": "high",
                "visible_until": "2026-10-22T04:00:00Z",
            }),
        ),
        (
            "site_settings",
            json!({
                "address": "Próba utca 1.",
                "phones": [{"number": "1", "label": null}],
                "contact_email": null,
                "footer_email": null,
                "om_identifier": null,
            }),
        ),
        (
            "diaktoll_issues",
            json!({
                "title": "Ősz",
                "date": "2021-11-15",
                "pdf": "uploads/diaktoll/osz.pdf",
                "cover_image": "uploads/kep.jpg",
                "published": false,
            }),
        ),
        // A media-library path, no address (`domain::banners`).
        (
            "banners",
            json!({
                "image": "uploads/partnerek/logó.png",
                "alt": "Partner",
                "link": "/pages/partner",
                "height": null,
                "visible": true,
            }),
        ),
    ]
}

#[tokio::test]
async fn every_media_address_of_the_admin_api_is_root_relative() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let public_base_url = BaseUrl::parse(PUBLIC_BASE_URL).expect("a base URL");
        let mut uploads = ctx.shared_store.get::<MediaUploads>().expect("registered");
        uploads.media.public_base_url = public_base_url;
        ctx.shared_store.insert(MediaLibrary {
            media: uploads.media.clone(),
            public_site_url: BaseUrl::parse(CLI_PUBLIC_SITE_URL).expect("a base URL"),
        });
        ctx.shared_store.insert(uploads);
        ctx.db
            .execute_unprepared(RECORDS)
            .await
            .expect("the records");
        // Revision 1 of the author and of the colleague is its upload's. Post
        // 1 has one already. The account, whose id is 1 too, comes after its
        // revision.
        for (entity, snapshot) in first_revisions() {
            insert_raw_revision(&ctx.db, entity, 1, 1, snapshot).await;
        }
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;

        // The uploads come first, so the reads below find their files.
        let mut answers = Vec::new();
        let png = [part("file", "kep.png", &image_fixture("png/rgb.png"))];
        let create = [fields(&post("Hír").to_string()), png[0].clone()];
        let response = post_parts((&server, &ctx), Some(&admin), POSTS, &create).await;
        assert_eq!(response.status_code(), 201, "{}", response.text());
        answers.push((format!("POST {POSTS}"), response.json::<Value>()));
        for (route, path) in UPLOADS {
            let response = post_parts((&server, &ctx), Some(&admin), path, &png).await;
            assert!(response.status_code().is_success(), "{route}");
            answers.push((route.to_owned(), response.json::<Value>()));
        }
        // The raw download is a file of stored bytes and no answer with
        // addresses, and record 1 has no original to download
        // (`tests/requests/admin_history_raw.rs`).
        let reads = |route: &AdminRoute| {
            route.method() == Method::GET && !route.path().ends_with("/revisions/{no}/raw")
        };
        for route in table().iter().filter(|route| reads(route)) {
            // The usage of several labels takes its ids as a query, the dish
            // picker the slot's course, and the references of a media library
            // entry its path.
            let path = route.path().replace("{id}", "1").replace("{no}", "1");
            let path = path.replace("/labels/usage", "/labels/usage?id=1");
            let path = path.replace("/dishes/picker", "/dishes/picker?course=soup");
            let path = path.replace("/media/references", "/media/references?path=uploads/docs");
            // The canteen week view reads the week of canteen day 1, 2026-W36.
            let path = path
                .replace("{iso_year}", "2026")
                .replace("{iso_week}", "36");
            let response = server
                .get(&path)
                .add_header(ORIGIN, ADMIN_ORIGIN)
                .add_header(COOKIE, session_cookie(&ctx, &admin))
                .await;
            // A new route needs its record above: a refusal has no address.
            assert_eq!(response.status_code(), 200, "{path}: {}", response.text());
            answers.push((format!("GET {}", route.path()), response.json::<Value>()));
        }

        let mut with_address = BTreeSet::new();
        for (route, body) in &answers {
            let mut found = Vec::new();
            addresses("", body, &mut found);
            for (member, address) in found {
                let start = if member == "public_url" {
                    format!("{CLI_PUBLIC_SITE_URL}/storage/")
                } else {
                    "/storage/".to_owned()
                };
                assert!(address.starts_with(&start), "{route}, {member}: {address}");
                with_address.insert(route.as_str());
            }
        }
        // A slice whose records have images adds its routes here, with a
        // record above.
        assert_eq!(
            with_address.into_iter().collect::<Vec<_>>(),
            [
                "GET /api/admin/authors",
                "GET /api/admin/authors/{id}",
                "GET /api/admin/authors/{id}/revisions/{no}",
                "GET /api/admin/banners",
                "GET /api/admin/banners/{id}",
                "GET /api/admin/colleagues",
                "GET /api/admin/colleagues/{id}",
                "GET /api/admin/colleagues/{id}/revisions/{no}",
                "GET /api/admin/diaktoll-issues",
                "GET /api/admin/diaktoll-issues/{id}",
                "GET /api/admin/media",
                "GET /api/admin/posts",
                "GET /api/admin/posts/{id}",
                "GET /api/admin/posts/{id}/revisions/{no}",
                "POST /api/admin/authors/{id}/image",
                "POST /api/admin/colleagues/{id}/image",
                "POST /api/admin/media/files",
                "POST /api/admin/posts",
                "POST /api/admin/posts/{id}/images",
                "POST /api/admin/posts/{id}/index_image",
            ]
        );
    })
    .await;
}
