//! The Diáktoll issues and the partner banners that keep a file of the media
//! library where it is, and the menu items that link to one, over HTTP (ADR
//! 0015 §5, ADR 0111 §1, §4; research: DECISIONS R68 (D314), R70 (D332);
//! parity FILE-01, NEW-05): the `409` of the rename, the move, the delete,
//! the permanent delete and the global trash's, with the records in its
//! params, and the list that tells the dialogs of it before. The bodies of
//! posts and pages are in `admin_media_relocate.rs`, and the matching has its
//! own tests (`tests/models/media_library_references.rs`). Every record is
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
