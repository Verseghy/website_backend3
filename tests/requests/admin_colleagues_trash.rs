//! `DELETE /api/admin/colleagues/{id}`,
//! `POST /api/admin/colleagues/{id}/restore` and
//! `POST /api/admin/colleagues/{id}/purge`: the colleague trash (parity
//! COL-01, COL-05, NEW-05, SHR-12, SHR-15; ADR 0007 §2, §4, ADR 0011 §2 to
//! §6, §8, ADR 0016 §3, ADR 0056).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed
//! colleague gone from the list and the record route, the entries, the
//! global trash, and the revisions gone after the purge. The rest is the
//! colleagues' own: what the answers hold, and entries that keep no name;
//! the list of the trash, `trashed=true` (ADR 0011 §8), with the live list's
//! name order without „Dr. ”, search and paging, for `edit colleagues` only;
//! the global trash's restore and purge of a colleague; the list's bulk
//! delete with its undo (ADR 0056); and the files of a colleague's images,
//! which stay through a delete and a restore and go with the purge, but for a
//! file that another row still names, and which a failed job leaves behind
//! without a row that names them (COL-05). Nothing refuses a colleague's
//! step but its state. Every account and colleague is invented, and every
//! test with images has a media volume of its own.

use std::{fs, path::PathBuf};

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::Action,
        authz::{Permission, Role},
        colleagues::ColleagueRevision,
    },
    models::{activity_log, colleagues, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    admin_authors_image::files,
    admin_authors_trash::use_owned_volume,
    admin_colleagues_image::{FOLDER, name_in, new_image},
    admin_colleagues_write::{LIST, create, granted, history, secretary, stored, teacher, write},
};
use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// An account with the `admin` role, which may purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// Takes `step` of colleague `id` as `user`: `delete`, `restore` or `purge`.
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

/// Takes `name` of colleague `id` and asserts that it was done.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
}

/// The actions and labels of the entries about colleague `id`, oldest first.
async fn actions(ctx: &AppContext, id: i64) -> Vec<(Action, Option<String>)> {
    let (_, entries) = history(ctx, id).await;
    entries
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

/// The path of the colleague image at `address` below the volume's root.
fn file_of(address: &str) -> PathBuf {
    PathBuf::from(FOLDER).join(name_in(address))
}

#[tokio::test]
async fn the_colleague_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let id = create(&server, &ctx, &editor, &teacher("Alma Próba")).await;
        assert_trash_routes::<ColleagueRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_colleague_and_no_entry_keeps_its_name() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let admin = admin(&ctx).await;
        let body = json!({
            "name": "Dr. Alma Próba",
            "jobs": "Igazgató",
            "awards": "Első díj\nMásodik díj",
            "category": "management",
        });
        let id = create(&server, &ctx, &editor, &body).await;
        // The record route's answer, the line breaks kept.
        let sent = json!({
            "id": id,
            "name": "Dr. Alma Próba",
            "jobs": "Igazgató",
            "subjects": null,
            "roles": null,
            "awards": "Első díj\nMásodik díj",
            "image": null,
            "category": "management",
        });
        for name in ["delete", "restore", "delete"] {
            let response = step(app, name, &editor, id).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{name}");
            assert_eq!(response.header("cache-control"), "no-store");
            assert_eq!(unversioned(response.json::<Value>()), sent, "{name}");
        }
        let (revisions, _) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 1, "only the create wrote a revision");
        let purged = step(app, "purge", &admin, id).await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(purged.text(), "");

        // The row is gone; the log still tells the colleague's whole life,
        // by its id alone (ADR 0011 §5).
        let row = colleagues::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        assert_eq!(
            actions(&ctx, id).await,
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, None))
        );
    })
    .await;
}

/// `GET` of the colleague list with `query`, as `user`: the status and the
/// body, without the versions of a `200`.
async fn list(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
) -> (StatusCode, Value) {
    let path = format!("{LIST}?{query}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(response.header("cache-control"), "no-store", "{path}");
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
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_colleagues_with_when_and_by_whom() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let by_editor = create(&server, &ctx, &editor, &teacher("Dávid Próba")).await;
        let by_system = create(&server, &ctx, &editor, &teacher("Dr. Csiga Próba")).await;
        let live = create(&server, &ctx, &editor, &teacher("Alma Próba")).await;
        done(app, "delete", &editor, by_editor).await;
        // A trashed row without `deleted_by` is the system's; fixed instants.
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET deleted_at = '2026-11-15 09:30:00+01' WHERE id <> {live}"
            ),
        )
        .await;

        // By name without „Dr. ”, as the live list, whose rows have no
        // `deleted`: Csiga before Dávid.
        let (status, body) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let at = "2026-11-15T08:30:00Z";
        let user = json!({"kind": "user", "name": editor.name, "active": true});
        let row = |id: i64, name: &str, by: Value| {
            json!({
                "id": id, "name": name, "jobs": null, "subjects": null,
                "roles": null, "awards": null, "image": null,
                "category": "teachers",
                "deleted": {"at": at, "by": by},
            })
        };
        assert_eq!(
            body,
            json!({
                "data": [
                    row(by_system, "Dr. Csiga Próba", json!({"kind": "system"})),
                    row(by_editor, "Dávid Próba", user),
                ],
                "total": 2,
            })
        );
        let (_, body) = list(&server, &ctx, &editor, "").await;
        assert_eq!(body["total"], json!(1));
        assert_eq!(body["data"][0]["id"], json!(live));
        assert_eq!(body["data"][0].get("deleted"), None, "{body}");

        // The rest of the list contract holds in the trash too.
        for (query, expected, total) in [
            ("trashed=true&q=CSIGA", vec![by_system], 1),
            ("trashed=true&q=dr", vec![by_system], 1),
            (
                "trashed=true&sort=name&order=DESC&perPage=10",
                vec![by_editor, by_system],
                2,
            ),
            (
                "trashed=true&sort=id&order=ASC",
                vec![by_editor, by_system],
                2,
            ),
            ("trashed=true&page=2", vec![], 2),
            // A live colleague is not in the trash, whatever names it.
            (
                &format!("trashed=true&id={live}&id={by_editor}"),
                vec![by_editor],
                1,
            ),
        ] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::OK, "{query}");
            let rows = body["data"].as_array().expect("rows");
            let listed: Vec<Option<i64>> = rows.iter().map(|row| row["id"].as_i64()).collect();
            let expected: Vec<Option<i64>> = expected.into_iter().map(Some).collect();
            assert_eq!(listed, expected, "{query}");
            assert_eq!(body["total"], json!(total), "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_trash_is_shown_to_edit_colleagues_only() {
    // ADR 0011 §8: the trash of a resource needs its own permission. No
    // picker reads the colleagues, so the list's route decides.
    with_server(|server, ctx| async move {
        let editor = granted(
            &ctx,
            "munkatarsak@example.test",
            &[Permission::EditColleagues],
        )
        .await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditColleagues)
            .collect();
        let other = granted(&ctx, "minden-mas@example.test", &others).await;
        let (status, _) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let (status, refused) = list(&server, &ctx, &other, "trashed=true").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(refused["error"], json!("forbidden"));
        // No value but `true`.
        for query in ["trashed=false", "trashed=", "trashed=true&trashed=true"] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
            assert_eq!(body["field"], json!("trashed"), "{query}: {body}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_restores_and_purges_a_colleague_as_its_own_routes_do() {
    // ADR 0011 §6: the global trash takes each record through its type's
    // own steps (`ColleagueTrash`), with their entries and refusals.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let admin = admin(&ctx).await;
        let restored = create(&server, &ctx, &editor, &teacher("Visszahozott Próba")).await;
        let purged = create(&server, &ctx, &editor, &teacher("Kidobott Próba")).await;
        let live = create(&server, &ctx, &editor, &teacher("Élő Próba")).await;
        for id in [restored, purged] {
            done(app, "delete", &editor, id).await;
        }
        let record = |id: i64| json!({"resource": "colleagues", "id": id});
        let refusal = |answer: &Value, index: usize| {
            answer["results"][index]["refusal"]["error"]
                .as_str()
                .map(str::to_owned)
        };

        let body = json!({"records": [record(restored), record(live)]});
        let answer = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        assert_eq!(answer.status_code(), StatusCode::OK);
        let answer = answer.json::<Value>();
        assert_eq!(refusal(&answer, 0), None, "{answer}");
        assert_eq!(
            refusal(&answer, 1).as_deref(),
            Some("not_found"),
            "{answer}"
        );
        colleagues::Model::find_live_by_id(&ctx.db, restored)
            .await
            .expect("live again");

        let body = json!({"records": [record(purged), record(live)]});
        let answer = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        assert_eq!(answer.status_code(), StatusCode::OK);
        let answer = answer.json::<Value>();
        assert_eq!(refusal(&answer, 0), None, "{answer}");
        assert_eq!(
            refusal(&answer, 1).as_deref(),
            Some("not_found"),
            "{answer}"
        );
        let row = colleagues::Entity::find_by_id(purged).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let done: Vec<_> = actions(&ctx, purged)
            .await
            .into_iter()
            .map(|(action, _)| action)
            .collect();
        assert_eq!(done, [Action::Create, Action::Delete, Action::Purge]);
        colleagues::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("left alone");
    })
    .await;
}

/// Takes a bulk step of the colleague list as `user`: its request id, and
/// each colleague's refusal code, `None` for a done one.
async fn bulk(
    server: &TestServer,
    ctx: &AppContext,
    step: &str,
    user: &User,
    ids: &[i64],
) -> (String, Vec<Option<String>>) {
    let path = format!("{LIST}/{step}");
    let response = post_json(server, ctx, &path, user, &json!({ "ids": ids })).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    assert_eq!(response.header("cache-control"), "no-store");
    let request_id = response.header("x-request-id");
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    let answered: Vec<_> = results.iter().map(|result| result["id"].as_i64()).collect();
    let asked: Vec<_> = ids.iter().copied().map(Some).collect();
    assert_eq!(
        answered, asked,
        "one result per colleague, in order: {answer}"
    );
    let refusals = results
        .iter()
        .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
        .collect();
    (request_id.to_str().expect("an id").to_owned(), refusals)
}

/// The colleague ids and actions of the entries that request `request_id`
/// wrote, in order.
async fn entries_of(ctx: &AppContext, request_id: &str) -> Vec<(Option<i64>, Action)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::RequestId.eq(request_id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.entity_id, entry.action().expect("an action")))
        .collect()
}

#[tokio::test]
async fn a_bulk_delete_moves_each_live_colleague_and_its_undo_brings_exactly_those_back() {
    // ADR 0056: each colleague on its own, an entry for each, no revision.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let first = create(&server, &ctx, &editor, &teacher("Első Próba")).await;
        let trashed = create(&server, &ctx, &editor, &teacher("Régi Próba")).await;
        let last = create(&server, &ctx, &editor, &teacher("Utolsó Próba")).await;
        let untouched = create(&server, &ctx, &editor, &teacher("Érintetlen Próba")).await;
        done(app, "delete", &editor, trashed).await;

        let not_found = || Some("not_found".to_owned());
        let asked = [first, trashed, 999_999, -1, last];
        let (request_id, refusals) = bulk(&server, &ctx, "delete", &editor, &asked).await;
        assert_eq!(
            refusals,
            [None, not_found(), not_found(), not_found(), None]
        );
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [(Some(first), Action::Delete), (Some(last), Action::Delete)]
        );
        for id in [first, last] {
            let colleague = colleagues::Model::find_trashed_by_id(&ctx.db, id).await;
            let colleague = colleague.expect("in the trash");
            assert_eq!(colleague.deleted_by, Some(editor.id));
            let (revisions, _) = history(&ctx, id).await;
            assert_eq!(revisions.len(), 1, "the create's only");
        }
        colleagues::Model::find_live_by_id(&ctx.db, untouched)
            .await
            .expect("still live");

        // The undo names exactly the two that the delete moved.
        let (request_id, refusals) = bulk(&server, &ctx, "restore", &editor, &[last, first]).await;
        assert_eq!(refusals, [None, None]);
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [
                (Some(last), Action::Restore),
                (Some(first), Action::Restore)
            ]
        );
        for id in [first, last] {
            colleagues::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("live again");
        }
        // Trashed before the bulk delete, so its undo left it there.
        colleagues::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn the_bulk_steps_ask_for_edit_colleagues_and_not_for_view_logs() {
    with_server(|server, ctx| async move {
        let creator = secretary(&ctx).await;
        let editor = granted(
            &ctx,
            "munkatarsak@example.test",
            &[Permission::EditColleagues],
        )
        .await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditColleagues)
            .collect();
        let other = granted(&ctx, "minden-mas@example.test", &others).await;
        let id = create(&server, &ctx, &creator, &teacher("Alma Próba")).await;
        for (step, action) in [("delete", Action::Delete), ("restore", Action::Restore)] {
            let path = format!("{LIST}/{step}");
            let refused = post_json(&server, &ctx, &path, &other, &json!({"ids": [id]})).await;
            assert_eq!(refused.status_code(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(refused.json::<Value>()["error"], json!("forbidden"));
            let (request_id, refusals) = bulk(&server, &ctx, step, &editor, &[id]).await;
            assert_eq!(refusals, [None], "{path}");
            assert_eq!(entries_of(&ctx, &request_id).await, [(Some(id), action)]);
        }
    })
    .await;
}

#[tokio::test]
async fn the_images_stay_until_the_purge_which_removes_the_ones_nothing_names() {
    // COL-05, SHR-15, ADR 0011 §3, §6: a delete and a restore leave the
    // files alone; the purge removes the current image, a replaced one and a
    // cleared one, but not a file that another colleague's row names.
    with_server(|server, ctx| async move {
        let volume = use_owned_volume(&ctx);
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, &teacher("Alma Próba")).await;
        let other = create(&server, &ctx, &editor, &teacher("Körte Próba")).await;
        let replaced = new_image(app, &editor, id).await;
        let shared = new_image(app, &editor, id).await;
        let current = new_image(app, &editor, id).await;
        // No route gives two colleagues one file; the job asks all the same.
        let name = name_in(&shared);
        write(
            &ctx,
            &format!("UPDATE colleagues SET image = '{name}' WHERE id = {other}"),
        )
        .await;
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
        // A restored colleague comes back with its image.
        done(app, "restore", &editor, id).await;
        assert_eq!(
            stored(&ctx, id).await.image.as_deref(),
            Some(name_in(&current))
        );
        done(app, "delete", &editor, id).await;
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
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let id = create(&server, &ctx, &editor, &teacher("Alma Próba")).await;
        let image = new_image(app, &editor, id).await;
        done(app, "delete", &editor, id).await;
        // The job refuses a folder that is a symbolic link.
        let root = &volume.settings().root;
        let moved = root.join("elsewhere");
        fs::rename(root.join(FOLDER), &moved).expect("move the folder");
        std::os::unix::fs::symlink(&moved, root.join(FOLDER)).expect("link it");

        done(app, "purge", &admin, id).await;
        assert!(moved.join(name_in(&image)).is_file(), "the orphan");
        let row = colleagues::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let (revisions, entries) = history(&ctx, id).await;
        assert!(revisions.is_empty(), "{revisions:?}");
        let last = entries.last().expect("the purge entry");
        assert_eq!(last.action(), Ok(Action::Purge));
        assert_eq!(last.label, None, "no name of a person in the log (§5)");
    })
    .await;
}
