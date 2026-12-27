//! The Diáktoll issues and the partner banners that keep a file of the media
//! library where it is, and the menu items, notices, partner banners and
//! events that only link to one, over HTTP (ADR 0015 §5, ADR 0111 §1, §4;
//! research: DECISIONS R68 (D314), R70 (D332), R81 (D366); parity FILE-01,
//! NEW-05): the `409` of the rename, the move, the delete, the permanent
//! delete and the global trash's, with the records in its params, and the
//! list that tells the dialogs of it before, for one entry and for the ones
//! that a delete takes together (ADR 0110 §3). The bodies of
//! posts and pages are in `admin_media_relocate.rs`, and the matching has its
//! own tests (`tests/models/media_library_references.rs`,
//! `media_library_references_each.rs`). Every record is
//! invented and every test has a media volume of its own.

use std::fs;

use axum::http::{Method, StatusCode};
use backend3::{
    domain::authz::{Permission, Role},
    models::activity_log,
};
use loco_rs::app::AppContext;
use sea_orm::EntityTrait as _;
use serde_json::{Value, json};

use super::{
    admin_media_upload::use_volume,
    admin_posts_write::{assert_envelope, write},
};
use crate::support::{
    admin_probe::account_with,
    trash::{bulk_step, call, post_json},
    with_server,
};

/// The rename.
const RENAME: &str = "/api/admin/media/rename";

/// The move.
const MOVE: &str = "/api/admin/media/move";

/// The delete.
const DELETE: &str = "/api/admin/media/delete";

/// The list, of one entry with `GET` and of several with `POST`.
const REFERENCES: &str = "/api/admin/media/references";

/// An issue of 2026-12-14 with the id 40, whose PDF is
/// `uploads/diaktoll/tel.pdf`.
const ISSUE: &str = "INSERT INTO diaktoll_issues (id, title, date, pdf) VALUES (40, 'Téli szám', \
                     '2026-12-14 00:00:00 Europe/Budapest', 'uploads/diaktoll/tel.pdf')";

/// Two banners that show `uploads/docs/logó.png`: 50, the second in the
/// list, and 51, in the trash.
const BANNERS: &str = "INSERT INTO banners (id, image, alt, link, position, deleted_at) VALUES \
                       (50, 'uploads/docs/logó.png', 'Példa Kft.', '/', 1, NULL), \
                       (51, 'uploads/docs/logó.png', 'Minta Bt.', '/', 0, CURRENT_TIMESTAMP)";

/// How many entries the activity log has about the media library.
async fn media_entries(ctx: &AppContext) -> usize {
    activity_log::Entity::find()
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .iter()
        .filter(|entry| entry.action.starts_with("media_"))
        .count()
}

#[tokio::test]
async fn a_named_file_and_its_folder_are_neither_renamed_moved_nor_deleted() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        fs::create_dir_all(uploads.join("diaktoll")).expect("create");
        fs::create_dir_all(uploads.join("cél")).expect("create");
        fs::write(uploads.join("diaktoll/tel.pdf"), "tél").expect("write");
        fs::write(uploads.join("docs/logó.png"), "logó").expect("write");
        write(&ctx, ISSUE).await;
        write(&ctx, BANNERS).await;
        // The role that writes the site has `manage media`, but not
        // `edit banners`: the refusal names the records to it all the same
        // (research: DECISIONS R68 (D316)).
        let manager = [Permission::ManageMedia];
        let user = account_with(&ctx, "mediatar@example.test", &[], &manager, |_| {}).await;
        let issue = json!({"count": 1, "ids": "40", "records": "2026. 12. 14. „Téli szám”"});
        let banners = json!({
            "count": 2, "ids": "50, 51", "records": "2. „Példa Kft.”; „Minta Bt.”"
        });
        for (path, name, code, params) in [
            (
                "uploads/diaktoll/tel.pdf",
                "tavasz.pdf",
                "media.named_by_issues",
                &issue,
            ),
            (
                "uploads/docs/logó.png",
                "logo.png",
                "media.named_by_banners",
                &banners,
            ),
            ("uploads/docs", "iratok", "media.named_by_banners", &banners),
        ] {
            for (route, body) in [
                (RENAME, json!({"path": path, "name": name})),
                (MOVE, json!({"path": path, "folder": "uploads/cél"})),
            ] {
                let response = post_json(&server, &ctx, route, &user, &body).await;
                assert_envelope(
                    &response,
                    StatusCode::CONFLICT,
                    code,
                    &Value::Null,
                    params,
                    &format!("{route} {path}"),
                );
            }
            // The delete takes each path on its own.
            let body = json!({"paths": [path]});
            let response = post_json(&server, &ctx, DELETE, &user, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            let result = response.json::<Value>()["results"][0].clone();
            assert_eq!(result["id"], Value::Null, "{result}");
            assert_eq!(result["refusal"]["error"], code, "{result}");
            assert_eq!(&result["refusal"]["params"], params, "{result}");
        }
        assert!(uploads.join("diaktoll/tel.pdf").is_file());
        assert!(uploads.join("docs/logó.png").is_file());
        assert_eq!(media_entries(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn an_item_that_a_banner_needs_is_kept_by_both_permanent_deletes() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        fs::write(uploads.join("docs/logó.png"), "logó").expect("write");
        fs::write(uploads.join("a.pdf"), "a").expect("write");
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let body = json!({"paths": ["uploads/docs/logó.png", "uploads/a.pdf"]});
        let deleted = post_json(&server, &ctx, DELETE, &admin, &body).await;
        let results = deleted.json::<Value>()["results"].clone();
        let id = |index: usize| results[index]["id"].as_i64().expect("deleted");
        // The banners' save looks no image up, so it may name a deleted one.
        write(&ctx, BANNERS).await;
        let params = json!({
            "count": 2, "ids": "50, 51", "records": "2. „Példa Kft.”; „Minta Bt.”"
        });
        let purge = format!("/api/admin/media/{}/purge", id(0));
        let refused = call(&server, &ctx, Method::POST, &purge, Some(&admin)).await;
        assert_envelope(
            &refused,
            StatusCode::CONFLICT,
            "media.named_by_banners",
            &Value::Null,
            &params,
            "purge",
        );
        // The global trash keeps that one and takes the other.
        let records = json!({"records": [
            {"resource": "media", "id": id(0)},
            {"resource": "media", "id": id(1)},
        ]});
        let purged = bulk_step(&server, &ctx, "purge", &admin, &records).await;
        let results = purged.json::<Value>()["results"].clone();
        assert_eq!(results[0]["refusal"]["error"], "media.named_by_banners");
        assert_eq!(results[0]["refusal"]["params"], params);
        assert_eq!(results[1]["refusal"], Value::Null, "{results}");
        // Without the banners it goes.
        write(&ctx, "DELETE FROM banners").await;
        let purged = call(&server, &ctx, Method::POST, &purge, Some(&admin)).await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn the_references_say_which_records_refuse_and_list_menu_links() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        fs::create_dir_all(uploads.join("diaktoll")).expect("create");
        fs::write(uploads.join("diaktoll/tel.pdf"), "tél").expect("write");
        fs::write(uploads.join("docs/logó.png"), "logó").expect("write");
        write(&ctx, ISSUE).await;
        write(&ctx, BANNERS).await;
        write(
            &ctx,
            "INSERT INTO menu_items (id, name, kind, link, position, deleted_at) VALUES \
             (60, 'Újság', 'internal_link', '/storage/uploads/diaktoll/tel.pdf', 0, NULL), \
             (61, 'Logó', 'external_link', \
              'https://verseghy-gimnazium.net/storage/uploads/docs/log%C3%B3.png', 0, \
              CURRENT_TIMESTAMP)",
        )
        .await;
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let banner = |id: i64, title: &str, place: Value, trashed: bool| {
            json!({
                "resource": "banners", "id": id, "title": title, "date": null,
                "place": place, "trashed": trashed, "blocks": true
            })
        };
        let item = |id: i64, title: &str, trashed: bool| {
            json!({
                "resource": "menu_items", "id": id, "title": title, "date": null,
                "place": null, "trashed": trashed, "blocks": false
            })
        };
        let issue = json!({
            "resource": "diaktoll_issues", "id": 40, "title": "Téli szám",
            "date": "2026-12-14", "place": null, "trashed": false, "blocks": true
        });
        for (path, data) in [
            (
                "uploads%2Fdiaktoll%2Ftel.pdf",
                vec![issue, item(60, "Újság", false)],
            ),
            (
                "uploads%2Fdocs",
                vec![
                    banner(50, "Példa Kft.", json!(2), false),
                    banner(51, "Minta Bt.", Value::Null, true),
                    item(61, "Logó", true),
                ],
            ),
        ] {
            let path = format!("/api/admin/media/references?path={path}");
            let response = call(&server, &ctx, Method::GET, &path, Some(&writer)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert_eq!(
                response.json::<Value>(),
                json!({"total": data.len(), "data": data}),
                "{path}"
            );
        }
    })
    .await;
}

/// One record of each kind that only links to `uploads/docs/logó.png` or, the
/// second banner, holds it too: a notice, an event in the trash, a banner
/// whose link leads to the file, and one whose image and link both name it.
const LINKS: &str = "\
    INSERT INTO notices (id, message, link, priority) VALUES \
    (70, 'Megújult a logónk', '/storage/uploads/docs/log%C3%B3.png', 'high'); \
    INSERT INTO events (id, title, description, color, starts_at, ends_at, deleted_at) VALUES \
    (80, 'Logóavató', 'A logó: https://verseghy-gimnazium.net/storage/uploads/docs/logó.png.', \
    '#1e88e5', '2026-12-14 08:00:00 Europe/Budapest', '2026-12-14 09:00:00 Europe/Budapest', \
    CURRENT_TIMESTAMP); \
    INSERT INTO banners (id, image, alt, link, position) VALUES \
    (52, 'uploads/más.png', 'Próba Zrt.', '/storage/uploads/docs/logó.png', 0), \
    (53, 'uploads/docs/logó.png', 'Példa Kft.', '/storage/uploads/docs/log%c3%b3.png?v=2', 1)";

/// The answer's row of a record that has neither a day nor a place.
fn row(resource: &str, id: i64, title: &str, trashed: bool) -> Value {
    json!({
        "resource": resource, "id": id, "title": title, "date": null, "place": null,
        "trashed": trashed, "blocks": false
    })
}

#[tokio::test]
async fn the_references_list_notices_banner_links_and_events_as_a_warning() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        fs::write(uploads.join("docs/logó.png"), "logó").expect("write");
        write(&ctx, LINKS).await;
        // An account that may open none of these records sees their names all
        // the same (research: DECISIONS R68 (D316)).
        let manager = [Permission::ManageMedia];
        let user = account_with(&ctx, "mediatar@example.test", &[], &manager, |_| {}).await;
        let banner = |id: i64, title: &str, place: i64, blocks: bool| {
            json!({
                "resource": "banners", "id": id, "title": title, "date": null,
                "place": place, "trashed": false, "blocks": blocks
            })
        };
        let data = json!([
            banner(53, "Példa Kft.", 2, true),
            row("notices", 70, "Megújult a logónk", false),
            banner(52, "Próba Zrt.", 1, false),
            banner(53, "Példa Kft.", 2, false),
            row("events", 80, "Logóavató", true),
        ]);
        for path in ["uploads%2Fdocs%2Flog%C3%B3.png", "uploads%2Fdocs"] {
            let path = format!("/api/admin/media/references?path={path}");
            let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert_eq!(
                response.json::<Value>(),
                json!({"total": 5, "data": data}),
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn several_entries_are_each_answered_as_one_is() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        fs::create_dir_all(uploads.join("diaktoll")).expect("create");
        for file in ["diaktoll/tel.pdf", "docs/logó.png", "a.pdf"] {
            fs::write(uploads.join(file), file).expect("write");
        }
        for sql in [ISSUE, LINKS] {
            write(&ctx, sql).await;
        }
        // As for one entry, an account that may open none of these records
        // sees their names.
        let manager = [Permission::ManageMedia];
        let user = account_with(&ctx, "mediatar@example.test", &[], &manager, |_| {}).await;
        let paths = [
            "uploads/docs/logó.png",
            // Deleted by somebody else since it was ticked, no path of the
            // library, and one that no delete takes.
            "uploads/nincs.pdf",
            "uploads/diaktoll/tel.pdf",
            "posts_images/a.jpg",
            "uploads",
            "uploads/a.pdf",
            "uploads/docs",
        ];
        let body = json!({ "paths": paths });
        let response = post_json(&server, &ctx, REFERENCES, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let body = response.json::<Value>();
        let results = body["results"].as_array().expect("results");
        assert_eq!(results.len(), paths.len(), "{body}");
        let mut listed = Vec::new();
        for (path, result) in paths.into_iter().zip(results) {
            assert_eq!(result["path"], path, "{result}");
            let query: String = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("path", path)
                .finish();
            let one = format!("{REFERENCES}?{query}");
            let one = call(&server, &ctx, Method::GET, &one, Some(&user)).await;
            let status = one.status_code();
            let one = one.json::<Value>();
            if status == StatusCode::OK {
                assert_eq!(result["references"], one["data"], "{path}");
                assert_eq!(result["refusal"], Value::Null, "{path}");
                listed.push(result["references"].as_array().expect("a list").len());
            } else {
                assert_eq!(result["references"], Value::Null, "{path}");
                assert_eq!(result["refusal"]["error"], one["error"], "{path}");
            }
        }
        assert_eq!(listed, [5, 1, 0, 5]);
        let refusals: Vec<(&Value, &Value)> = [1, 3, 4]
            .map(|index: usize| &results[index]["refusal"])
            .into_iter()
            .map(|refusal| (&refusal["error"], &refusal["field"]))
            .collect();
        assert_eq!(
            refusals,
            [
                (&json!("not_found"), &Value::Null),
                (&json!("media.invalid_path"), &json!("paths")),
                (&json!("media.top_folder"), &Value::Null),
            ]
        );
        // The question changes nothing.
        assert_eq!(media_entries(&ctx).await, 0);
        assert!(uploads.join("a.pdf").is_file());
    })
    .await;
}

#[tokio::test]
async fn a_question_is_about_one_to_a_hundred_paths_and_fails_with_the_volume() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let manager = [Permission::ManageMedia];
        let user = account_with(&ctx, "mediatar@example.test", &[], &manager, |_| {}).await;
        let paths = |count: usize| -> Vec<String> {
            (0..count).map(|n| format!("uploads/{n}.pdf")).collect()
        };
        for body in [
            json!({ "paths": paths(0) }),
            json!({ "paths": paths(101) }),
            json!({"path": "uploads/docs"}),
            json!({"paths": ["uploads/docs"], "folder": "uploads"}),
            json!(["uploads/docs"]),
        ] {
            let refused = post_json(&server, &ctx, REFERENCES, &user, &body).await;
            assert_envelope(
                &refused,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
                &json!({}),
                &body.to_string(),
            );
        }
        // As many as a delete takes, none of which is there.
        let body = json!({ "paths": paths(100) });
        let answered = post_json(&server, &ctx, REFERENCES, &user, &body).await;
        assert_eq!(answered.status_code(), StatusCode::OK);
        let results = answered.json::<Value>()["results"].clone();
        let results = results.as_array().expect("results");
        assert_eq!(results.len(), 100);
        assert!(
            results
                .iter()
                .all(|result| result["refusal"]["error"] == "not_found")
        );
        // A volume that cannot be read answers for no path.
        fs::remove_dir_all(&volume.settings().root).expect("remove");
        let body = json!({"paths": ["uploads/docs", "uploads"]});
        let failed = post_json(&server, &ctx, REFERENCES, &user, &body).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
    })
    .await;
}

#[tokio::test]
async fn no_step_is_refused_for_a_notice_a_banner_link_or_an_event() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let uploads = volume.settings().root.join("uploads");
        fs::create_dir_all(uploads.join("cél")).expect("create");
        fs::write(uploads.join("docs/logó.png"), "logó").expect("write");
        fs::write(uploads.join("a.pdf"), "a").expect("write");
        // The file as it is named before the steps and after each of them.
        write(&ctx, LINKS).await;
        write(
            &ctx,
            "UPDATE banners SET image = 'uploads/más.png'; \
             INSERT INTO notices (message, link, priority) VALUES \
             ('Átnevezve', '/storage/uploads/docs/logo.png', 'low'), \
             ('Áthelyezve', '/storage/uploads/c%C3%A9l/logo.png', 'low'), \
             ('Másik', 'https://verseghy-gimnazium.net/storage/uploads/a.pdf', 'low')",
        )
        .await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for (route, body) in [
            (
                RENAME,
                json!({"path": "uploads/docs/logó.png", "name": "logo.png"}),
            ),
            (
                MOVE,
                json!({"path": "uploads/docs/logo.png", "folder": "uploads/cél"}),
            ),
        ] {
            let response = post_json(&server, &ctx, route, &admin, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{route}");
        }
        // Several at once: a file and a folder, each named by a notice.
        let body = json!({"paths": ["uploads/a.pdf", "uploads/cél"]});
        let deleted = post_json(&server, &ctx, DELETE, &admin, &body).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        let results = deleted.json::<Value>()["results"].clone();
        for index in [0, 1] {
            assert_eq!(results[index]["refusal"], Value::Null, "{results}");
        }
        assert!(!uploads.join("a.pdf").exists() && !uploads.join("cél").exists());
        // For good, one by its own route and one from the global trash.
        let id = |index: usize| results[index]["id"].as_i64().expect("deleted");
        let purge = format!("/api/admin/media/{}/purge", id(0));
        let purged = call(&server, &ctx, Method::POST, &purge, Some(&admin)).await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);
        let records = json!({"records": [{"resource": "media", "id": id(1)}]});
        let purged = bulk_step(&server, &ctx, "purge", &admin, &records).await;
        let results = purged.json::<Value>()["results"].clone();
        assert_eq!(results[0]["refusal"], Value::Null, "{results}");
        assert_eq!(media_entries(&ctx).await, 6);
    })
    .await;
}
