//! `DELETE /api/admin/authors/{id}`, `POST /api/admin/authors/{id}/restore`
//! and `POST /api/admin/authors/{id}/purge`: the author trash (parity AUT-01,
//! AUT-04, NEW-05, SHR-15; ADR 0007 §2, §4, ADR 0011 §3 to §6, §8, ADR 0015
//! §3, ADR 0016 §3, ADR 0021 §4).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s. The rest is the authors' own: the `409` of a
//! delete and of a purge, which name the posts in the way, also in the bulk
//! steps; the list of the trash, which the author picker's accounts may not
//! read; and the files of an author's images, which stay through a delete and
//! a restore and go with the purge, but for a file that another row still
//! names, and which a failed job leaves behind without a row that names them.
//! Every account, author and post is invented, and every test with images has
//! a media volume of its own.

use std::{fs, path::PathBuf};

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::Action,
        authors::AuthorRevision,
        authz::{Permission, Role},
        owned_files::FILE_OWNERS,
    },
    models::{authors, users::Model as User},
    workers::delete_owned_files::OwnedFiles,
};
use loco_rs::app::AppContext;
use sea_orm::EntityTrait;
use serde_json::{Value, json};

use super::{
    admin_authors_image::{FOLDER, files, name_in, new_image},
    admin_authors_write::{
        LIST, assert_envelope, create, granted, history, stored, totals, write, writer,
    },
    admin_media_upload::use_volume,
};
use crate::support::{
    TempMedia,
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// An account with the `admin` role, which may purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// Takes `step` of author `id` as `user`: `delete`, `restore` or `purge`.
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

/// Takes `name` of author `id` and asserts that it was done.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
}

/// Writes a live draft called `title` with the author `id`.
async fn draft(ctx: &AppContext, title: &str, id: i64) {
    let sql = format!(
        "INSERT INTO posts (title, color, author_id, preview_token) \
         VALUES ('{title}', '#1E88E5', {id}, md5('{title}'))"
    );
    write(ctx, &sql).await;
}

/// A volume of the test's own for the uploads and the `DeleteOwnedFiles` job.
pub(super) fn use_owned_volume(ctx: &AppContext) -> TempMedia {
    let volume = use_volume(ctx, 0);
    let media = volume.settings().clone();
    let handles = OwnedFiles::with_owners(media, FILE_OWNERS).expect("the registry");
    ctx.shared_store.insert(handles);
    volume
}

/// The path of the author image at `address` below the volume's root.
fn file_of(address: &str) -> PathBuf {
    PathBuf::from(FOLDER).join(name_in(address))
}

#[tokio::test]
async fn the_author_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let id = create(&server, &ctx, &editor, "Alma kör", None).await;
        assert_trash_routes::<AuthorRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn posts_refuse_the_delete_and_the_purge_with_a_409_that_names_them() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (writer(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, "Alma kör", None).await;
        for title in ["Őszi hír", "Téli hír"] {
            draft(&ctx, title, id).await;
        }
        let before = totals(&ctx).await;
        let refused = step(app, "delete", &editor, id).await;
        assert_envelope(
            &refused,
            StatusCode::CONFLICT,
            "author.has_live_posts",
            &Value::Null,
            &json!({"count": 2, "posts": "„Téli hír”, „Őszi hír”"}),
            "delete",
        );
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(stored(&ctx, id).await.deleted_at, None);

        // Posts in the trash let the author follow them, and no further.
        write(&ctx, "UPDATE posts SET deleted_at = now()").await;
        done(app, "delete", &editor, id).await;
        let before = totals(&ctx).await;
        write(&ctx, "DELETE FROM posts WHERE title = 'Téli hír'").await;
        let params = json!({"count": 1, "posts": "„Őszi hír”"});
        let refused = step(app, "purge", &admin, id).await;
        assert_envelope(
            &refused,
            StatusCode::CONFLICT,
            "author.has_posts",
            &Value::Null,
            &params,
            "purge",
        );
        // The global trash refuses it for the same reason.
        let body = json!({"records": [{"resource": "authors", "id": id}]});
        let bulk = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        let refusal = &bulk.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["error"], json!("author.has_posts"), "{refusal}");
        assert_eq!(refusal["params"], params, "{refusal}");
        assert_eq!(totals(&ctx).await, before);

        write(&ctx, "DELETE FROM posts").await;
        done(app, "purge", &admin, id).await;
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_leaves_the_authors_with_posts_and_takes_the_others() {
    // ADR 0056: each record is taken or refused on its own.
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let mut ids = Vec::new();
        for name in ["Alma kör", "Körte kör", "Szilva kör"] {
            ids.push(create(&server, &ctx, &editor, name, None).await);
        }
        draft(&ctx, "Őszi hír", ids[1]).await;
        let refusals = async |step: &str| {
            let path = format!("{LIST}/{step}");
            let response = post_json(&server, &ctx, &path, &editor, &json!({"ids": ids})).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            let answer = response.json::<Value>();
            let results = answer["results"].as_array().expect("results");
            results
                .iter()
                .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let refused = |code: &str| [None, Some(code.to_owned()), None];
        assert_eq!(refusals("delete").await, refused("author.has_live_posts"));
        // The undo: the live author is on the other side of the trash.
        assert_eq!(refusals("restore").await, refused("not_found"));
    })
    .await;
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_authors_to_edit_authors_only() {
    // ADR 0011 §8: `edit posts` reads authors as a picker, which offers live
    // rows only.
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerzok@example.test", &[Permission::EditAuthors]).await;
        let picker = granted(&ctx, "bejegyzesek@example.test", &[Permission::EditPosts]).await;
        let live = create(&server, &ctx, &editor, "Alma kör", None).await;
        let trashed = create(&server, &ctx, &editor, "Őz kör", Some("Diákok")).await;
        done((&server, &ctx), "delete", &editor, trashed).await;
        let at = "UPDATE authors SET deleted_at = '2026-11-15 09:30:00+01' \
                  WHERE deleted_at IS NOT NULL";
        write(&ctx, at).await;
        let list = async |user: &User, query: &str| {
            let path = format!("{LIST}?{query}");
            let response = call(&server, &ctx, Method::GET, &path, Some(user)).await;
            let body = response.json::<Value>();
            let status = response.status_code();
            (
                status,
                if status == StatusCode::OK {
                    unversioned(body)
                } else {
                    body
                },
            )
        };
        let row = json!({
            "id": trashed,
            "name": "Őz kör",
            "description": "Diákok",
            "image": null,
            "deleted": {
                "at": "2026-11-15T08:30:00Z",
                "by": {"kind": "user", "name": editor.name, "active": true},
            },
        });
        for (query, rows, total) in [
            ("trashed=true", json!([row]), 1),
            ("trashed=true&q=diakok", json!([row]), 1),
            ("trashed=true&q=alma", json!([]), 0),
            ("trashed=true&page=2", json!([]), 1),
        ] {
            let expected = json!({"data": rows, "total": total});
            assert_eq!(list(&editor, query).await, (StatusCode::OK, expected));
        }
        for user in [&editor, &picker] {
            let (status, body) = list(user, "").await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["total"], json!(1));
            assert_eq!(body["data"][0]["id"], json!(live));
            assert_eq!(body["data"][0].get("deleted"), None);
        }
        let (status, body) = list(&picker, "trashed=true").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], json!("forbidden"));
    })
    .await;
}

#[tokio::test]
async fn the_images_stay_until_the_purge_which_removes_the_ones_nothing_names() {
    // SHR-15, ADR 0011 §6.
    with_server(|server, ctx| async move {
        let volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        let (editor, admin) = (writer(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, "Alma kör", None).await;
        let other = create(&server, &ctx, &editor, "Körte kör", None).await;
        let replaced = new_image(app, &editor, id).await;
        let shared = new_image(app, &editor, id).await;
        let current = new_image(app, &editor, id).await;
        // No route gives two authors one file; the job asks all the same.
        let name = name_in(&shared);
        let sql = format!("UPDATE authors SET image = '{name}' WHERE id = {other}");
        write(&ctx, &sql).await;
        let mut all = [&replaced, &shared, &current].map(|address| file_of(address));
        all.sort();
        let on_volume = || {
            let mut found = files(&volume);
            found.sort();
            found
        };

        for name in ["delete", "restore", "delete"] {
            done(app, name, &editor, id).await;
            assert_eq!(on_volume(), all, "a {name} removes no file");
        }
        done(app, "purge", &admin, id).await;
        assert_eq!(on_volume(), [file_of(&shared)]);
        assert_eq!(stored(&ctx, other).await.image.as_deref(), Some(name));
    })
    .await;
}

#[tokio::test]
async fn a_failed_job_leaves_an_orphan_and_no_row_that_names_it() {
    // ADR 0011 §6: the purge has committed, so the answer is still `204`.
    with_server(|server, ctx| async move {
        let volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        let (editor, admin) = (writer(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, "Alma kör", None).await;
        let image = new_image(app, &editor, id).await;
        done(app, "delete", &editor, id).await;
        // The job refuses a folder that is a symbolic link.
        let root = &volume.settings().root;
        let moved = root.join("elsewhere");
        fs::rename(root.join(FOLDER), &moved).expect("move the folder");
        std::os::unix::fs::symlink(&moved, root.join(FOLDER)).expect("link it");

        done(app, "purge", &admin, id).await;
        assert!(moved.join(name_in(&image)).is_file(), "the orphan");
        let row = authors::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let (revisions, entries) = history(&ctx, id).await;
        assert!(revisions.is_empty(), "{revisions:?}");
        let last = entries.last().expect("the purge entry");
        assert_eq!(last.action(), Ok(Action::Purge));
        assert_eq!(last.label, None, "no name of a person in the log (§5)");
    })
    .await;
}
