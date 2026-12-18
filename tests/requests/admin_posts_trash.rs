//! `DELETE /api/admin/posts/{id}`, `POST /api/admin/posts/{id}/restore` and
//! `POST /api/admin/posts/{id}/purge`: the post trash (parity POS-H01,
//! POS-H10, NEW-05, SHR-15, MEDIA-01; ADR 0007 §2, §4, §5, ADR 0011 §3 to §6,
//! §8, ADR 0015 §3, ADR 0018 §1.2, ADR 0021 §4).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s, which a writer passes with a draft. The rest is
//! the posts' own: the rows of the writer lock that the trash brings (ADR 0018
//! §1.2: a writer trashes and restores drafts only, and a published post needs
//! `publish posts`), on the record's routes, in the list's bulk steps and in
//! the global trash; the `409` of a restore while the post's author is in the
//! trash, which names the author and comes after the lock; the post's labels,
//! which stay through a delete and a restore and lose only the links with the
//! purge; and the files of its index image and its gallery, which stay until
//! the purge, while the editor's uploads under `uploads/posts/<id>/` and
//! another post's files stay after it too. `tests/models/posts_trash.rs`
//! covers the model, and `tests/requests/admin_posts.rs` the list of the
//! trash. Every account, author, label and post is invented, and every test
//! has a media volume of its own.

use std::{fs, path::PathBuf};

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::Action,
        authz::{Permission, Role},
        owned_files::FILE_OWNERS,
        posts::PostRevision,
    },
    models::{post_labels, users::Model as User},
    workers::delete_owned_files::OwnedFiles,
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_authors_image::files,
    admin_media_upload::{post_parts, use_volume},
    admin_posts_image::still_gif,
    admin_posts_write::{
        LINKS, LIST, assert_envelope, create, flagged, granted, history, linked, send, stored,
        totals, write, writer,
    },
};
use crate::support::{
    TempMedia,
    admin_probe::account_with,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// The message parameters of a restore refused for the author 900 of
/// [`LINKS`], which is in the trash.
fn author_params() -> Value {
    json!({"author": "Őz szakkör"})
}

/// An account with the `admin` role, which may purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// An account with `edit posts` and `publish posts`, without the `admin`
/// role.
async fn publisher(ctx: &AppContext) -> User {
    let both = [Permission::EditPosts, Permission::PublishPosts];
    granted(ctx, "kozzetevo@example.test", &both).await
}

/// A volume of the test's own for the uploads and the `DeleteOwnedFiles` job,
/// so that a purge removes files from it and from nowhere else.
fn use_owned_volume(ctx: &AppContext) -> TempMedia {
    let volume = use_volume(ctx, 0);
    let media = volume.settings().clone();
    let handles = OwnedFiles::with_owners(media, FILE_OWNERS).expect("the registry");
    ctx.shared_store.insert(handles);
    volume
}

/// Takes `step` of post `id` as `user`: `delete`, `restore` or `purge`.
async fn step(
    (server, ctx): (&TestServer, &AppContext),
    step: &str,
    user: &User,
    id: i64,
) -> TestResponse {
    let record = format!("{LIST}/{id}");
    let (method, path) = match step {
        "delete" => (Method::DELETE, record),
        step => (Method::POST, format!("{record}/{step}")),
    };
    call(server, ctx, method, &path, Some(user)).await
}

/// Takes `name` of post `id` and asserts that it was done; returns the answer.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) -> TestResponse {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
    response
}

/// Asserts that `name` of post `id` as `user` is refused with `status` and
/// `code`, with `params`, and writes nothing.
async fn refused(
    app: (&TestServer, &AppContext),
    (name, user, id): (&str, &User, i64),
    (status, code, params): (StatusCode, &str, &Value),
) {
    let before = totals(app.1).await;
    let response = step(app, name, user, id).await;
    let case = format!("{name} {id} as {:?}", user.email);
    assert_envelope(&response, status, code, &Value::Null, params, &case);
    assert_eq!(totals(app.1).await, before, "{case} wrote nothing");
}

/// Takes a bulk step of the post list as `user`, and returns each post's
/// refusal code, `None` for a done one.
async fn bulk(
    (server, ctx): (&TestServer, &AppContext),
    step: &str,
    user: &User,
    ids: &[i64],
) -> Vec<Option<String>> {
    let path = format!("{LIST}/{step}");
    let response = post_json(server, ctx, &path, user, &json!({"ids": ids})).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    codes(&response)
}

/// Takes a step of the global trash with post `id` as `user`, and returns its
/// refusal, `null` for a done one.
async fn global(
    (server, ctx): (&TestServer, &AppContext),
    step: &str,
    user: &User,
    id: i64,
) -> Value {
    let body = json!({"records": [{"resource": "posts", "id": id}]});
    let response = bulk_step(server, ctx, step, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{step}");
    response.json::<Value>()["results"][0]["refusal"].clone()
}

/// The refusal code of each result of a bulk step's answer.
fn codes(response: &TestResponse) -> Vec<Option<String>> {
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    results
        .iter()
        .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
        .collect()
}

/// Publishes post `id` with the author 900 of [`LINKS`], as a save by an
/// account with `publish posts` would.
async fn publish(ctx: &AppContext, id: i64) {
    let sql = format!("UPDATE posts SET published = true, author_id = 900 WHERE id = {id}");
    write(ctx, &sql).await;
}

/// The number of links to labels that post `id` has.
async fn links_of(ctx: &AppContext, id: i64) -> usize {
    let links = post_labels::Model::label_ids(&ctx.db, id).await;
    links.expect("the links").len()
}

#[tokio::test]
async fn the_post_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let _volume = use_owned_volume(&ctx);
        // A writer, with a draft (ADR 0018 §1.2).
        let editor = writer(&ctx).await;
        let id = create(&server, &ctx, &editor, "Őszi hír").await;
        assert_trash_routes::<PostRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn a_writer_trashes_and_restores_drafts_and_a_published_post_needs_publish_posts() {
    // POS-H01; ADR 0018 §1.2, "Removing published posts": the writer lock
    // covers the trash and the restore from it.
    with_server(|server, ctx| async move {
        let _volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        write(&ctx, LINKS).await;
        let (editor, chief) = (writer(&ctx).await, publisher(&ctx).await);
        let draft = create(&server, &ctx, &editor, "Piszkozat").await;
        let published = create(&server, &ctx, &editor, "Közzétett").await;
        publish(&ctx, published).await;
        let locked = (StatusCode::FORBIDDEN, "post.published_locked", &json!({}));

        // A draft: every account that edits posts.
        let deleted = done(app, "delete", &editor, draft).await.json::<Value>();
        assert_eq!(
            (
                &deleted["title"],
                &deleted["published"],
                deleted.get("deleted")
            ),
            (&json!("Piszkozat"), &json!(false), None)
        );
        done(app, "restore", &editor, draft).await;

        // A published post: `publish posts` too, both ways.
        refused(app, ("delete", &editor, published), locked).await;
        assert_eq!(stored(&ctx, published).await.deleted_at, None);
        done(app, "delete", &chief, published).await;
        refused(app, ("restore", &editor, published), locked).await;
        let restored = done(app, "restore", &chief, published).await;
        let restored = restored.json::<Value>();
        assert_eq!(
            (&restored["published"], &restored["author_name"]),
            (&json!(true), &json!("Őz szakkör")),
            "a restore brings the post back published"
        );

        // The list's bulk steps refuse the published post alone (ADR 0056).
        let ids = [draft, published];
        let refused_one = vec![None, Some("post.published_locked".to_owned())];
        assert_eq!(bulk(app, "delete", &editor, &ids).await, refused_one);
        assert_eq!(stored(&ctx, published).await.deleted_at, None);
        assert_eq!(
            bulk(app, "delete", &chief, &ids).await,
            [Some("not_found".to_owned()), None]
        );
        assert_eq!(bulk(app, "restore", &editor, &ids).await, refused_one);
        done(app, "delete", &editor, draft).await;

        // The global trash asks each record's lock too, and passes its code on.
        let logs = [Permission::EditPosts, Permission::ViewLogs];
        let reader = granted(&ctx, "naplo@example.test", &logs).await;
        let both = [Permission::PublishPosts, Permission::ViewLogs];
        let supervisor =
            account_with(&ctx, "fo@example.test", &[Role::Writer], &both, |_| {}).await;
        let refusal = global(app, "restore", &reader, published).await;
        assert_eq!(
            refusal["error"],
            json!("post.published_locked"),
            "{refusal}"
        );
        assert_eq!(global(app, "restore", &reader, draft).await, Value::Null);
        assert_eq!(
            global(app, "restore", &supervisor, published).await,
            Value::Null
        );
        let (_, entries) = history(&ctx, published).await;
        let steps: Vec<_> = entries
            .iter()
            .filter_map(|entry| entry.action().ok())
            .filter(|action| matches!(action, Action::Delete | Action::Restore))
            .collect();
        assert_eq!(
            steps,
            [
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Restore
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_restore_while_the_author_is_in_the_trash_is_a_409_that_names_the_author() {
    // ADR 0011 §3: a post whose author is trashed.
    with_server(|server, ctx| async move {
        let _volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        write(&ctx, LINKS).await;
        let (editor, publisher) = (writer(&ctx).await, publisher(&ctx).await);
        let body = flagged("Szerzős hír", false, false);
        let created = send(&server, &ctx, &Method::POST, LIST, &editor, &body).await;
        assert_eq!(created.status_code(), StatusCode::CREATED);
        let id = created.json::<Value>()["id"].as_i64().expect("an id");
        done(app, "delete", &editor, id).await;
        // Its only post is in the trash, so the author may go too.
        write(&ctx, "UPDATE authors SET deleted_at = now() WHERE id = 900").await;

        let in_trash = (
            StatusCode::CONFLICT,
            "post.restore_author_trashed",
            &author_params(),
        );
        refused(app, ("restore", &editor, id), in_trash).await;
        // The bulk restore and the global trash refuse it for the same reason.
        let refused_code = vec![Some("post.restore_author_trashed".to_owned())];
        assert_eq!(bulk(app, "restore", &editor, &[id]).await, refused_code);
        let admin = admin(&ctx).await;
        let refusal = global(app, "restore", &admin, id).await;
        assert_eq!(refusal["error"], json!("post.restore_author_trashed"));
        assert_eq!(refusal["params"], author_params());

        // The writer lock comes first: a writer is not told about the author
        // of a post that is not theirs to restore.
        publish(&ctx, id).await;
        let locked = (StatusCode::FORBIDDEN, "post.published_locked", &json!({}));
        refused(app, ("restore", &editor, id), locked).await;
        refused(app, ("restore", &publisher, id), in_trash).await;

        write(&ctx, "UPDATE authors SET deleted_at = NULL WHERE id = 900").await;
        let restored = done(app, "restore", &publisher, id).await.json::<Value>();
        assert_eq!(restored["author_id"], json!(900));
    })
    .await;
}

#[tokio::test]
async fn the_trash_keeps_the_labels_and_the_purge_removes_only_the_links() {
    // POS-H10; ADR 0011 §6: the row, its `post_labels` rows and its
    // revisions. A label in the trash stays on the post too (D208).
    with_server(|server, ctx| async move {
        let _volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        write(&ctx, LINKS).await;
        let (editor, admin) = (writer(&ctx).await, admin(&ctx).await);
        let body = linked("Címkés hír", &json!([900, 901]), &json!(900));
        let created = send(&server, &ctx, &Method::POST, LIST, &editor, &body).await;
        assert_eq!(created.status_code(), StatusCode::CREATED);
        let id = created.json::<Value>()["id"].as_i64().expect("an id");
        let other = create(&server, &ctx, &editor, "Másik hír").await;
        write(
            &ctx,
            &format!("INSERT INTO post_labels (post_id, label_id) VALUES ({other}, 900)"),
        )
        .await;
        write(&ctx, "UPDATE labels SET deleted_at = now() WHERE id = 901").await;

        let deleted = done(app, "delete", &editor, id).await.json::<Value>();
        assert_eq!(deleted["label_ids"], json!([900, 901]));
        assert_eq!(links_of(&ctx, id).await, 2);
        let listed = call(
            &server,
            &ctx,
            Method::GET,
            &format!("{LIST}?trashed=true&id={id}"),
            Some(&editor),
        )
        .await
        .json::<Value>();
        assert_eq!(listed["data"][0]["label_ids"], json!([900, 901]));
        let restored = done(app, "restore", &editor, id).await.json::<Value>();
        assert_eq!(restored["label_ids"], json!([900, 901]));

        done(app, "delete", &editor, id).await;
        let [posts, links, ..] = totals(&ctx).await;
        done(app, "purge", &admin, id).await;
        let [posts_after, links_after, ..] = totals(&ctx).await;
        assert_eq!((posts_after, links_after), (posts - 1, links - 2));
        // The labels themselves stay, the one in the trash too, and so does the
        // other post's link.
        let label = call(
            &server,
            &ctx,
            Method::GET,
            "/api/admin/labels/900",
            Some(&admin),
        )
        .await;
        assert_eq!(label.status_code(), StatusCode::OK);
        let path = "/api/admin/labels?trashed=true&id=901";
        let trashed = call(&server, &ctx, Method::GET, path, Some(&admin)).await;
        assert_eq!(trashed.json::<Value>()["total"], json!(1), "{path}");
        assert_eq!(links_of(&ctx, other).await, 1);
        let (revisions, entries) = history(&ctx, id).await;
        assert!(revisions.is_empty(), "{revisions:?}");
        let last = entries.last().expect("the purge entry");
        assert_eq!(last.action(), Ok(Action::Purge));
        assert_eq!(last.label.as_deref(), Some("Címkés hír"));
    })
    .await;
}

#[tokio::test]
async fn the_images_stay_until_the_purge_which_leaves_the_uploads_and_other_posts_files() {
    // POS-H10, SHR-15, MEDIA-01; ADR 0011 §6: the index image and the gallery,
    // also those that only a revision names; the editor's uploads under
    // `uploads/posts/<id>/` stay.
    with_server(|server, ctx| async move {
        let volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        let (editor, admin) = (writer(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, "Képes hír").await;
        let other = create(&server, &ctx, &editor, "Másik hír").await;
        for path in ["index_image", "images", "images"] {
            let path = format!("{LIST}/{id}/{path}");
            let saved = post_parts(app, Some(&editor), &path, &[still_gif()]).await;
            assert_eq!(saved.status_code(), StatusCode::OK, "{path}");
        }
        let upload = PathBuf::from(format!("uploads/posts/{id}/melleklet.pdf"));
        let root = volume.settings().root.clone();
        fs::create_dir_all(root.join(upload.parent().expect("a folder"))).expect("the folder");
        fs::write(root.join(&upload), b"%PDF-1.7").expect("an editor's upload");
        let on_volume = || {
            let mut found = files(&volume);
            found.sort();
            found
        };
        let all = on_volume();
        // Two index images, two gallery images, the other post's index image
        // and the upload.
        assert_eq!(all.len(), 6, "{all:?}");

        for name in ["delete", "restore", "delete"] {
            done(app, name, &editor, id).await;
            assert_eq!(on_volume(), all, "a {name} removes no file");
        }
        done(app, "purge", &admin, id).await;
        let kept = stored(&ctx, other).await.index_image.expect("an image");
        assert_eq!(
            on_volume(),
            [PathBuf::from("posts_images").join(kept), upload.clone(),]
        );
    })
    .await;
}
