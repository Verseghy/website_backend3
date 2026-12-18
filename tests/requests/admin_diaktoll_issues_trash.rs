//! `DELETE /api/admin/diaktoll-issues/{id}`,
//! `POST /api/admin/diaktoll-issues/{id}/restore` and
//! `POST /api/admin/diaktoll-issues/{id}/purge`, and the list's bulk delete
//! and restore, `POST /api/admin/diaktoll-issues/delete` and `.../restore`:
//! the issue trash (parity NEW-04, NEW-05, SHR-12; ADR 0007 §2, §4, ADR 0011
//! §2 to §6, §8, ADR 0056).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed issue
//! gone from the list and the record route, the entries, the revisions gone
//! after the purge, and the issue in the global trash, whose restore asks for
//! `edit diaktoll`. The rest is the issues' own: what the answers hold, a
//! purge that leaves the issue's files in the media library (ADR 0011 §6),
//! the global trash's label, the title, and the bulk steps, which ask for
//! `edit diaktoll` and nothing else. Every account, title and file is
//! invented.

use std::fs;

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::media_library::MediaLibrary,
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        diaktoll::{DiaktollInput, DiaktollRevision},
    },
    models::{activity_log, diaktoll_issues, revisions, users::Model as User},
};
use chrono::NaiveDate;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde_json::{Value, json};

use super::{admin_diaktoll_issues_write::place_file, admin_media_upload::use_volume};
use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{GLOBAL_TRASH, assert_trash_routes, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/diaktoll-issues";

/// The PDF of every issue here.
const PDF: &str = "uploads/diaktoll/2021osz.pdf";

/// An account with `edit diaktoll` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "diaktoll@example.test",
        &[],
        &[Permission::EditDiaktoll],
        |_| {},
    )
    .await
}

/// Creates an issue of `title` as the system and returns its id; the model
/// reads no file, so none needs to exist.
async fn create(ctx: &AppContext, title: &str) -> i64 {
    let date = NaiveDate::from_ymd_opt(2021, 11, 15).expect("a day");
    let input = DiaktollInput::check(title, Some(date), PDF, Some("uploads/kep.jpg"), true)
        .expect("a valid issue");
    let txn = ctx.db.begin().await.expect("begin");
    let issue = diaktoll_issues::Model::create(&txn, Actor::System, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    issue.id
}

/// The actions and labels of the entries about issue `id`, oldest first.
async fn history(ctx: &AppContext, id: i64) -> Vec<(Action, Option<String>)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("diaktoll_issues"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

/// `POST LIST/step` of `ids` as `user`: the request id and each refusal's
/// code, in the order of `ids`.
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
    let request_id = response.header("x-request-id");
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    let answered: Vec<_> = results.iter().map(|result| result["id"].as_i64()).collect();
    let asked: Vec<_> = ids.iter().copied().map(Some).collect();
    assert_eq!(answered, asked, "one result per issue, in order: {answer}");
    let refusals = results
        .iter()
        .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
        .collect();
    (request_id.to_str().expect("an id").to_owned(), refusals)
}

#[tokio::test]
async fn the_issue_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let id = create(&ctx, "2021 ősz").await;
        assert_trash_routes::<DiaktollRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_issue_and_a_purge_leaves_its_files() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        place_file(&ctx, PDF, b"%PDF-1.7");
        place_file(&ctx, "uploads/kep.jpg", b"\xFF\xD8\xFF\xE0");
        let editor = editor(&ctx).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let id = create(&ctx, "2021 ősz").await;
        let record = format!("{LIST}/{id}");
        let sent = json!({
            "id": id,
            "title": "2021 ősz",
            "date": "2021-11-15",
            "pdf": PDF,
            "pdf_src": "/storage/uploads/diaktoll/2021osz.pdf",
            "cover_image": "uploads/kep.jpg",
            "cover_image_src": "/storage/uploads/kep.jpg",
            "published": true,
        });
        for (method, path) in [
            (Method::DELETE, record.clone()),
            (Method::POST, format!("{record}/restore")),
            (Method::DELETE, record.clone()),
        ] {
            let response = call(&server, &ctx, method.clone(), &path, Some(&editor)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{method} {path}");
            assert_eq!(
                unversioned(response.json::<Value>()),
                sent,
                "{method} {path}"
            );
        }
        let revisions = revisions::Model::for_record(&ctx.db, "diaktoll_issues", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1, "only the create wrote a revision");
        let path = format!("{record}/purge");
        let refused = call(&server, &ctx, Method::POST, &path, Some(&editor)).await;
        assert_eq!(refused.status_code(), StatusCode::FORBIDDEN, "admins only");
        let purged = call(&server, &ctx, Method::POST, &path, Some(&admin)).await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);

        // The row is gone; the log still tells the issue's whole life, and
        // the library keeps its files, which no record owns (ADR 0011 §6).
        let row = diaktoll_issues::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let title = Some("2021 ősz".to_owned());
        assert_eq!(
            history(&ctx, id).await,
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, title.clone()))
        );
        let root = ctx
            .shared_store
            .get::<MediaLibrary>()
            .expect("the handle")
            .media
            .root;
        for file in [PDF, "uploads/kep.jpg"] {
            assert!(root.join(file).is_file(), "{file} is still there");
        }
        assert_eq!(
            fs::read(root.join(PDF)).expect("the PDF"),
            b"%PDF-1.7",
            "untouched"
        );
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_lists_an_issue_by_its_title() {
    // ADR 0011 §8: every type joins it, labelled as its entries are.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let viewer = account_with(
            &ctx,
            "naplo@example.test",
            &[],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        let id = create(&ctx, "Különszám").await;
        let path = format!("{LIST}/{id}");
        call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;
        let path = format!("{GLOBAL_TRASH}?resource=diaktoll_issues&id={id}");
        let response = call(&server, &ctx, Method::GET, &path, Some(&viewer)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let body = response.json::<Value>();
        assert_eq!(body["total"], json!(1));
        assert_eq!(
            (
                &body["data"][0]["resource"],
                &body["data"][0]["id"],
                &body["data"][0]["label"],
                &body["data"][0]["deleted"]["by"],
            ),
            (
                &json!("diaktoll_issues"),
                &json!(id),
                &json!("Különszám"),
                &json!({"kind": "user", "name": editor.name, "active": true}),
            )
        );
    })
    .await;
}

#[tokio::test]
async fn the_bulk_steps_ask_for_edit_diaktoll_and_take_each_issue_on_its_own() {
    // ADR 0056: each issue on its own, an entry for each, no revision.
    with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditDiaktoll)
            .collect();
        let other = account_with(&ctx, "minden-mas@example.test", &[], &others, |_| {}).await;
        let first = create(&ctx, "Ősz").await;
        let trashed = create(&ctx, "Régi").await;
        let last = create(&ctx, "Tavasz").await;
        let path = format!("{LIST}/{trashed}");
        call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;

        for step in ["delete", "restore"] {
            let path = format!("{LIST}/{step}");
            let body = json!({"ids": [first]});
            let refused = post_json(&server, &ctx, &path, &other, &body).await;
            assert_eq!(refused.status_code(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(refused.json::<Value>()["error"], json!("forbidden"));
        }
        let not_found = || Some("not_found".to_owned());
        let asked = [first, trashed, 999_999, last];
        let (_, refusals) = bulk(&server, &ctx, "delete", &editor, &asked).await;
        assert_eq!(refusals, [None, not_found(), not_found(), None]);
        for id in [first, last] {
            let issue = diaktoll_issues::Model::find_trashed_by_id(&ctx.db, id).await;
            assert_eq!(issue.expect("in the trash").deleted_by, Some(editor.id));
            assert_eq!(
                history(&ctx, id).await.len(),
                2,
                "the create and the delete"
            );
        }
        let (_, refusals) = bulk(&server, &ctx, "restore", &editor, &[last, first]).await;
        assert_eq!(refusals, [None, None]);
        for id in [first, last] {
            diaktoll_issues::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("live again");
        }
        diaktoll_issues::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
    })
    .await;
}
