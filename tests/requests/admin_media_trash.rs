//! The media trash over HTTP (parity FILE-01, NEW-05; ADR 0015 §5, ADR 0011
//! §6, §8, ADR 0111, ADR 0110): `POST /api/admin/media/delete`,
//! `GET /api/admin/media/trash`, `POST /api/admin/media/{id}/restore`,
//! `POST /api/admin/media/restore`, `POST /api/admin/media/{id}/purge`, and
//! the items in the global trash.
//!
//! Who may call them (`manage media` for all but the purge, which needs the
//! `admin` role), what they answer, every refusal with its code, the
//! `media_delete`, `media_restore` and `media_purge` entries with the paths,
//! the size and the request's id, and the global trash's „Fájl” rows with the
//! former path as their label. The file-system side has its own tests
//! (`tests/models/media_library_trash.rs`). Every account is invented and
//! every test has a media volume of its own.

use std::fs;

use axum::http::{Method, StatusCode};
use axum_test::TestResponse;
use backend3::{
    domain::authz::{Permission, Role},
    models::{activity_log, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{EntityTrait as _, QueryOrder as _};
use serde_json::{Value, json};

use super::{
    admin_media_upload::use_volume,
    admin_posts_write::{assert_envelope, request_id},
};
use crate::support::{
    admin_probe::account_with,
    trash::{GLOBAL_TRASH, bulk_step, call, post_json},
    with_server,
};

/// The delete.
const DELETE: &str = "/api/admin/media/delete";

/// The „Lomtár” view.
const TRASH: &str = "/api/admin/media/trash";

/// The bulk restore, the delete's „Visszavonás”.
const RESTORE: &str = "/api/admin/media/restore";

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

/// An admin.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// The entries about the media library: actor, request id, action, entity
/// type, entity id and details, oldest first. None has a label or a client
/// address (ADR 0011 §5).
async fn entries(
    ctx: &AppContext,
) -> Vec<(
    Option<i64>,
    Option<String>,
    String,
    Option<String>,
    Option<i64>,
    Value,
)> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .filter(|entry| entry.action.starts_with("media_"))
        .map(|entry| {
            assert_eq!((entry.label, entry.ip), (None, None));
            (
                entry.actor_id,
                entry.request_id,
                entry.action,
                entry.entity_type,
                entry.entity_id,
                entry.details.expect("details"),
            )
        })
        .collect()
}

/// The body of a global trash step that names the items `ids`.
fn records(ids: &[i64]) -> Value {
    let records: Vec<Value> = ids
        .iter()
        .map(|id| json!({"resource": "media", "id": id}))
        .collect();
    json!({ "records": records })
}

/// Deletes `paths` as `user` and answers the results.
async fn delete(
    server: &axum_test::TestServer,
    ctx: &AppContext,
    user: &User,
    paths: &[&str],
) -> TestResponse {
    post_json(server, ctx, DELETE, user, &json!({ "paths": paths })).await
}

/// The trash id of each deleted path of a delete's answer.
fn trash_ids(response: &TestResponse) -> Vec<i64> {
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{}",
        response.text()
    );
    response.json::<Value>()["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(|result| result["id"].as_i64().expect("deleted"))
        .collect()
}

#[tokio::test]
async fn manage_media_deletes_and_restores_and_only_the_admin_role_purges() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/a.pdf"), "a").expect("write");
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::ManageMedia)
            .collect();
        let refused = account_with(&ctx, "mas@example.test", &[], &everything_else, |_| {}).await;
        let manager = media_manager(&ctx).await;
        let body = json!({"paths": ["uploads/a.pdf"]});
        let ids = json!({"ids": [1]});
        let calls = [
            (Method::POST, DELETE.to_owned(), Some(&body)),
            (Method::GET, TRASH.to_owned(), None),
            (Method::POST, "/api/admin/media/1/restore".to_owned(), None),
            (Method::POST, RESTORE.to_owned(), Some(&ids)),
            (Method::POST, "/api/admin/media/1/purge".to_owned(), None),
        ];
        for (method, path, body) in &calls {
            let response = call(&server, &ctx, method.clone(), path, None).await;
            assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED, "{path}");
            let response = match body {
                Some(body) => post_json(&server, &ctx, path, &refused, body).await,
                None => call(&server, &ctx, method.clone(), path, Some(&refused)).await,
            };
            assert_eq!(response.status_code(), StatusCode::FORBIDDEN, "{path}");
        }
        // `manage media` without the `admin` role: no purge.
        let response = call(
            &server,
            &ctx,
            Method::POST,
            "/api/admin/media/1/purge",
            Some(&manager),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::FORBIDDEN);
        assert!(root.join("uploads/a.pdf").exists());
        assert_eq!(entries(&ctx).await, []);

        // A content role has the permission (ADR 0007 §1).
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let deleted = delete(&server, &ctx, &writer, &["uploads/a.pdf"]).await;
        assert_eq!(deleted.header("cache-control"), "no-store");
        let [id] = trash_ids(&deleted)[..] else {
            panic!("one result");
        };
        assert!(!root.join("uploads/a.pdf").exists());
        let restored = call(
            &server,
            &ctx,
            Method::POST,
            &format!("/api/admin/media/{id}/restore"),
            Some(&writer),
        )
        .await;
        assert_eq!(
            restored.status_code(),
            StatusCode::OK,
            "{}",
            restored.text()
        );
        let [id] = trash_ids(&delete(&server, &ctx, &writer, &["uploads/a.pdf"]).await)[..] else {
            panic!("one result");
        };
        let purged = call(
            &server,
            &ctx,
            Method::POST,
            &format!("/api/admin/media/{id}/purge"),
            Some(&admin(&ctx).await),
        )
        .await;
        assert_eq!(
            purged.status_code(),
            StatusCode::NO_CONTENT,
            "{}",
            purged.text()
        );
        assert_eq!(
            fs::read_dir(&volume.settings().trash_dir)
                .expect("read")
                .count(),
            0
        );
    })
    .await;
}

#[tokio::test]
async fn a_delete_answers_one_result_per_path_and_records_each() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/docs/terv.pdf"), "terv").expect("write");
        fs::write(root.join("uploads/kép.jpg"), "kép").expect("write");
        fs::create_dir_all(root.join("uploads/diaktoll")).expect("create");
        let user = media_manager(&ctx).await;
        let deleted = delete(
            &server,
            &ctx,
            &user,
            &[
                "uploads/kép.jpg",
                "uploads/docs",
                "uploads",
                "uploads/diaktoll",
                "uploads/nincs.pdf",
                "../titok",
            ],
        )
        .await;
        assert_eq!(deleted.status_code(), StatusCode::OK, "{}", deleted.text());
        let request = request_id(&deleted);
        let results = deleted.json::<Value>()["results"].clone();
        let image = results[0]["id"].as_i64().expect("deleted");
        let folder = results[1]["id"].as_i64().expect("deleted");
        assert_ne!(image, folder);
        assert_eq!(results[0]["path"], "uploads/kép.jpg");
        assert_eq!(results[0]["refusal"], Value::Null);
        for (index, path, code) in [
            (2, "uploads", "media.top_folder"),
            (3, "uploads/diaktoll", "media.fixed_folder"),
            (4, "uploads/nincs.pdf", "not_found"),
            (5, "../titok", "media.invalid_path"),
        ] {
            assert_eq!(results[index]["path"], path);
            assert_eq!(results[index]["id"], Value::Null, "{path}");
            assert_eq!(results[index]["refusal"]["error"], code, "{path}");
        }
        assert_eq!(results[5]["refusal"]["field"], "paths");
        assert!(!root.join("uploads/kép.jpg").exists());
        assert!(!root.join("uploads/docs").exists());
        assert!(root.join("uploads/diaktoll").is_dir());
        assert_eq!(
            entries(&ctx).await,
            [
                (
                    Some(user.id),
                    Some(request.clone()),
                    "media_delete".to_owned(),
                    Some("media".to_owned()),
                    Some(image),
                    json!({"old_path": "uploads/kép.jpg", "new_path": null, "size": 4}),
                ),
                (
                    Some(user.id),
                    Some(request),
                    "media_delete".to_owned(),
                    Some("media".to_owned()),
                    Some(folder),
                    json!({"old_path": "uploads/docs", "new_path": null, "size": null}),
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_trash_view_lists_the_items_and_a_bulk_restore_undoes_a_delete() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/docs/terv.pdf"), "terv").expect("write");
        fs::write(root.join("uploads/kép.jpg"), "kép").expect("write");
        let user = media_manager(&ctx).await;
        let [image, folder] = trash_ids(
            &delete(&server, &ctx, &user, &["uploads/kép.jpg", "uploads/docs"]).await,
        )[..] else {
            panic!("two results");
        };

        // The „Lomtár” view lists both, the latest first.
        let listed = call(&server, &ctx, Method::GET, TRASH, Some(&user)).await;
        assert_eq!(listed.status_code(), StatusCode::OK, "{}", listed.text());
        let body = listed.json::<Value>();
        assert_eq!(body["total"], 2);
        assert_eq!(body["data"][0]["id"], folder);
        assert_eq!(body["data"][0]["path"], "uploads/docs");
        assert_eq!(body["data"][0]["name"], "docs");
        assert_eq!(body["data"][0]["kind"], "folder");
        assert_eq!(body["data"][0]["size"], Value::Null);
        assert_eq!(body["data"][0]["deleted"]["by"]["name"], user.name.as_str());
        assert_eq!(body["data"][1]["id"], image);
        assert_eq!(body["data"][1]["kind"], "image");
        assert_eq!(body["data"][1]["size"], 4);
        // It takes no parameter.
        let refused = call(
            &server,
            &ctx,
            Method::GET,
            &format!("{TRASH}?page=1"),
            Some(&user),
        )
        .await;
        assert_eq!(refused.status_code(), StatusCode::UNPROCESSABLE_ENTITY);

        // „Visszavonás”: the bulk restore, the last one first.
        let undone = post_json(
            &server,
            &ctx,
            RESTORE,
            &user,
            &json!({"ids": [folder, image]}),
        )
        .await;
        assert_eq!(undone.status_code(), StatusCode::OK, "{}", undone.text());
        assert_eq!(
            undone.json::<Value>(),
            json!({"results": [
                {"resource": "media", "id": folder, "refusal": null},
                {"resource": "media", "id": image, "refusal": null},
            ]})
        );
        assert_eq!(
            fs::read_to_string(root.join("uploads/docs/terv.pdf")).expect("read"),
            "terv"
        );
        assert_eq!(
            fs::read_to_string(root.join("uploads/kép.jpg")).expect("read"),
            "kép"
        );
        let logged = entries(&ctx).await;
        assert_eq!(logged.len(), 4);
        assert_eq!(logged[2].2, "media_restore");
        assert_eq!(
            logged[2].5,
            json!({"old_path": null, "new_path": "uploads/docs", "size": null})
        );
        let listed = call(&server, &ctx, Method::GET, TRASH, Some(&user)).await;
        assert_eq!(listed.json::<Value>()["total"], 0);
    })
    .await;
}

#[tokio::test]
async fn a_delete_body_names_one_to_a_hundred_paths() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let user = media_manager(&ctx).await;
        let many: Vec<String> = (0..=100).map(|n| format!("uploads/{n}.pdf")).collect();
        for body in [
            json!({"paths": []}),
            json!({ "paths": many }),
            json!({"path": "uploads/a.pdf"}),
            json!(["uploads/a.pdf"]),
        ] {
            let response = post_json(&server, &ctx, DELETE, &user, &body).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
                &json!({}),
                &body.to_string(),
            );
        }
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_restore_is_refused_while_its_place_is_taken_or_its_folder_is_gone() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/docs/terv.pdf"), "terv").expect("write");
        let user = media_manager(&ctx).await;
        let [file] = trash_ids(&delete(&server, &ctx, &user, &["uploads/docs/terv.pdf"]).await)[..]
        else {
            panic!("one result");
        };
        let restore = |id: i64| format!("/api/admin/media/{id}/restore");

        fs::write(root.join("uploads/docs/terv.pdf"), "új").expect("write");
        let refused = call(&server, &ctx, Method::POST, &restore(file), Some(&user)).await;
        assert_envelope(
            &refused,
            StatusCode::CONFLICT,
            "media.restore_taken",
            &Value::Null,
            &json!({"path": "uploads/docs/terv.pdf"}),
            "taken",
        );
        fs::remove_file(root.join("uploads/docs/terv.pdf")).expect("remove");
        let [folder] = trash_ids(&delete(&server, &ctx, &user, &["uploads/docs"]).await)[..] else {
            panic!("one result");
        };
        let refused = call(&server, &ctx, Method::POST, &restore(file), Some(&user)).await;
        assert_envelope(
            &refused,
            StatusCode::CONFLICT,
            "media.restore_folder_missing",
            &Value::Null,
            &json!({"folder": "uploads/docs"}),
            "folder",
        );
        // In the bulk restore, the same refusal for that one only.
        let bulk = post_json(
            &server,
            &ctx,
            RESTORE,
            &user,
            &json!({"ids": [file, folder]}),
        )
        .await;
        let results = bulk.json::<Value>()["results"].clone();
        assert_eq!(
            results[0]["refusal"]["error"],
            "media.restore_folder_missing"
        );
        assert_eq!(results[1]["refusal"], Value::Null);
        let restored = call(&server, &ctx, Method::POST, &restore(file), Some(&user)).await;
        assert_eq!(
            restored.status_code(),
            StatusCode::OK,
            "{}",
            restored.text()
        );
        let body = restored.json::<Value>();
        assert_eq!(body["id"], "uploads/docs/terv.pdf");
        assert_eq!(body["kind"], "pdf");
        assert_eq!(body["src"], "/storage/uploads/docs/terv.pdf");
        // Restored: neither step finds it again, nor an id of no item.
        for path in [
            restore(file),
            format!("/api/admin/media/{file}/purge"),
            restore(0),
            restore(i64::MAX),
            "/api/admin/media/abc/restore".to_owned(),
        ] {
            let caller = if path.ends_with("purge") {
                admin(&ctx).await
            } else {
                user.clone()
            };
            let response = call(&server, &ctx, Method::POST, &path, Some(&caller)).await;
            assert_envelope(
                &response,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &path,
            );
        }
        // Two deletes and two restores.
        assert_eq!(entries(&ctx).await.len(), 4);
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_lists_restores_and_purges_the_items_as_files() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/a.pdf"), "a").expect("write");
        fs::write(root.join("uploads/b.pdf"), "b").expect("write");
        let user = media_manager(&ctx).await;
        let ids =
            trash_ids(&delete(&server, &ctx, &user, &["uploads/a.pdf", "uploads/b.pdf"]).await);
        let viewer = account_with(
            &ctx,
            "naplo@example.test",
            &[],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        let listed = call(&server, &ctx, Method::GET, GLOBAL_TRASH, Some(&viewer)).await;
        assert_eq!(listed.status_code(), StatusCode::OK, "{}", listed.text());
        let body = listed.json::<Value>();
        assert_eq!(body["total"], 2);
        assert_eq!(body["data"][0]["resource"], "media");
        assert_eq!(body["data"][0]["id"], ids[1]);
        assert_eq!(body["data"][0]["label"], "uploads/b.pdf");
        assert_eq!(body["data"][0]["deleted"]["by"]["name"], user.name.as_str());
        assert_eq!(body["data"][1]["label"], "uploads/a.pdf");
        // The type filter of the global trash names the resource.
        let filtered = call(
            &server,
            &ctx,
            Method::GET,
            &format!("{GLOBAL_TRASH}?resource=media"),
            Some(&viewer),
        )
        .await;
        assert_eq!(filtered.json::<Value>()["total"], 2, "{}", filtered.text());

        // The restore asks for `manage media` too.
        let refused = bulk_step(&server, &ctx, "restore", &viewer, &records(&ids[..1])).await;
        let results = refused.json::<Value>()["results"].clone();
        assert_eq!(results[0]["refusal"]["error"], "forbidden");
        let both = [Permission::ViewLogs, Permission::ManageMedia];
        let both = account_with(&ctx, "mindketto@example.test", &[], &both, |_| {}).await;
        let restored = bulk_step(&server, &ctx, "restore", &both, &records(&ids[..1])).await;
        let results = restored.json::<Value>()["results"].clone();
        assert_eq!(results[0]["refusal"], Value::Null, "{results}");
        assert!(root.join("uploads/a.pdf").exists());
        let admin = admin(&ctx).await;
        let purged = bulk_step(&server, &ctx, "purge", &admin, &records(&[ids[1], ids[0]])).await;
        let results = purged.json::<Value>()["results"].clone();
        assert_eq!(results[0]["refusal"], Value::Null, "{results}");
        // Restored already: not in the trash.
        assert_eq!(results[1]["refusal"]["error"], "not_found");
        let listed = call(&server, &ctx, Method::GET, GLOBAL_TRASH, Some(&viewer)).await;
        assert_eq!(listed.json::<Value>()["total"], 0);
        let logged = entries(&ctx).await;
        assert_eq!(
            logged
                .iter()
                .map(|entry| entry.2.as_str())
                .collect::<Vec<_>>(),
            [
                "media_delete",
                "media_delete",
                "media_restore",
                "media_purge"
            ]
        );
        assert_eq!(
            logged[3].5,
            json!({"old_path": "uploads/b.pdf", "new_path": null, "size": 1})
        );
    })
    .await;
}

#[tokio::test]
async fn the_activity_log_tells_where_a_trashed_file_is() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let root = volume.settings().root.clone();
        fs::write(root.join("uploads/a.pdf"), "a").expect("write");
        fs::write(root.join("uploads/b.pdf"), "b").expect("write");
        let user = media_manager(&ctx).await;
        let ids =
            trash_ids(&delete(&server, &ctx, &user, &["uploads/a.pdf", "uploads/b.pdf"]).await);
        let purged = call(
            &server,
            &ctx,
            Method::POST,
            &format!("/api/admin/media/{}/purge", ids[1]),
            Some(&admin(&ctx).await),
        )
        .await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);
        let viewer = account_with(
            &ctx,
            "naplo@example.test",
            &[],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        let log = call(
            &server,
            &ctx,
            Method::GET,
            "/api/admin/activity?entity_type=media",
            Some(&viewer),
        )
        .await;
        assert_eq!(log.status_code(), StatusCode::OK, "{}", log.text());
        let body = log.json::<Value>();
        let state_of = |id: i64| {
            body["data"]
                .as_array()
                .expect("entries")
                .iter()
                .filter(|entry| entry["entity_id"] == id)
                .map(|entry| entry["record_state"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(state_of(ids[0]), [json!("trashed")]);
        assert_eq!(state_of(ids[1]), [json!("purged"), json!("purged")]);
    })
    .await;
}
