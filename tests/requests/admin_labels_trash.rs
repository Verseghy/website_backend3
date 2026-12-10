//! `DELETE /api/admin/labels/{id}`, `POST /api/admin/labels/{id}/restore`
//! and `POST /api/admin/labels/{id}/purge`: the label trash (parity NEW-05,
//! LBL-01, SHR-12; ADR 0007 §2, §4, ADR 0011 §2 to §6, ADR 0021 §4).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed
//! label gone from the list and the record route, the entries, and the
//! revisions gone after the purge. The rest is the labels' own: what the
//! answers hold, the `409` of a restore, which names the live label that
//! has taken the name, the list of the trash, `trashed=true` (ADR 0011 §8),
//! which the label picker's accounts may not read, and the list's bulk delete
//! with its undo, `POST /api/admin/labels/delete` and `.../restore`
//! (ADR 0056). Every account and label is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        labels::{LabelInput, LabelRevision},
    },
    models::{activity_log, labels, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait,
};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/labels";

/// A writer, who holds `edit labels` through the role (ADR 0007 §2).
async fn writer(ctx: &AppContext) -> User {
    account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await
}

/// Creates a label as the system and returns its id.
async fn create(ctx: &AppContext, name: &str) -> i64 {
    let input = LabelInput::check(name, "#1E88E5").expect("a valid label");
    let txn = ctx.db.begin().await.expect("begin");
    let label = labels::Model::create(&txn, Actor::System, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    label.id
}

/// The actions and labels of the entries about label `id`, oldest first.
async fn history(ctx: &AppContext, id: i64) -> Vec<(Action, Option<String>)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("labels"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

#[tokio::test]
async fn the_label_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let id = create(&ctx, "Ünnepség").await;
        assert_trash_routes::<LabelRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_label_and_a_purge_keeps_its_name_in_the_log() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let id = create(&ctx, "Ünnepség").await;
        let record = format!("{LIST}/{id}");
        let sent = json!({"id": id, "name": "Ünnepség", "color": "#1E88E5"});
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
        let revisions = revisions::Model::for_record(&ctx.db, "labels", id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1, "only the create wrote a revision");
        let purged = call(
            &server,
            &ctx,
            Method::POST,
            &format!("{record}/purge"),
            Some(&admin),
        )
        .await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);

        // The row is gone; the log still tells the label's whole life.
        let row = labels::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let name = Some("Ünnepség".to_owned());
        assert_eq!(
            history(&ctx, id).await,
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, name.clone()))
        );
    })
    .await;
}

#[tokio::test]
async fn a_restore_into_a_taken_name_is_a_409_that_names_the_live_label() {
    // ADR 0009 "Constraints", ADR 0011 §3: the live-name index decides,
    // whatever the case, and the message names the label in the way.
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let trashed = create(&ctx, "Ünnepség").await;
        let record = format!("{LIST}/{trashed}");
        let deleted = call(&server, &ctx, Method::DELETE, &record, Some(&editor)).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        let holder = create(&ctx, "ÜNNEPSÉG").await;

        let restore = format!("{record}/restore");
        let refused = call(&server, &ctx, Method::POST, &restore, Some(&editor)).await;
        assert_eq!(refused.status_code(), StatusCode::CONFLICT);
        assert_eq!(refused.header("cache-control"), "no-store");
        let body = refused.json::<Value>();
        assert_eq!(body["error"], json!("label.restore_name_taken"), "{body}");
        assert_eq!(body["field"], Value::Null, "{body}");
        assert_eq!(body["params"], json!({"name": "ÜNNEPSÉG"}), "{body}");
        // Nothing was written: still in the trash, with no `restore` entry.
        labels::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
        let last = history(&ctx, trashed).await.pop().expect("an entry");
        assert_eq!(last.0, Action::Delete);

        // With the live namesake in the trash, the restore goes through.
        let path = format!("{LIST}/{holder}");
        let deleted = call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        let restored = call(&server, &ctx, Method::POST, &restore, Some(&editor)).await;
        assert_eq!(restored.status_code(), StatusCode::OK);
    })
    .await;
}

/// `GET` of the label list with `query`, as `user`: the status and the body.
async fn list(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
) -> (StatusCode, Value) {
    let path = format!("{LIST}?{query}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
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
async fn the_trash_filter_lists_the_trashed_labels_with_when_and_by_whom() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let mut ids = Vec::new();
        for name in ["Zene", "Ünnepség", "Alma"] {
            ids.push(create(&ctx, name).await);
        }
        let (by_editor, by_system, live) = (ids[0], ids[1], ids[2]);
        let deleted = call(
            &server,
            &ctx,
            Method::DELETE,
            &format!("{LIST}/{by_editor}"),
            Some(&editor),
        )
        .await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        // A trashed row without `deleted_by` is the system's; fixed instants.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE labels SET deleted_at = '2026-11-15 09:30:00+01' WHERE id <> {live}"
            ))
            .await
            .expect("set the instants");

        // By name as the live list, whose rows have no `deleted`.
        let (status, body) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let at = "2026-11-15T08:30:00Z";
        let user = json!({"kind": "user", "name": editor.name, "active": true});
        assert_eq!(
            body,
            json!({
                "data": [
                    {
                        "id": by_system, "name": "Ünnepség", "color": "#1E88E5",
                        "deleted": {"at": at, "by": {"kind": "system"}},
                    },
                    {
                        "id": by_editor, "name": "Zene", "color": "#1E88E5",
                        "deleted": {"at": at, "by": user},
                    },
                ],
                "total": 2,
            })
        );
        let (_, body) = list(&server, &ctx, &editor, "").await;
        assert_eq!(
            body,
            json!({"data": [{"id": live, "name": "Alma", "color": "#1E88E5"}], "total": 1})
        );

        // The rest of the list contract holds in the trash too.
        for (query, expected, total) in [
            ("trashed=true&q=unnep", vec![by_system], 1),
            (
                "trashed=true&sort=name&order=DESC&perPage=10",
                vec![by_editor, by_system],
                2,
            ),
            ("trashed=true&page=2", vec![], 2),
            // A live label is not in the trash, whatever names it.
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
async fn the_trash_is_shown_to_edit_labels_only_and_never_to_a_picker() {
    // ADR 0011 §8: the trash of a resource needs its own permission, and a
    // picker offers live rows only. `edit posts` reads labels as a picker.
    with_server(|server, ctx| async move {
        let editor = account_with(
            &ctx,
            "cimkek@example.test",
            &[],
            &[Permission::EditLabels],
            |_| {},
        )
        .await;
        let picker = account_with(
            &ctx,
            "bejegyzesek@example.test",
            &[],
            &[Permission::EditPosts, Permission::PublishPosts],
            |_| {},
        )
        .await;
        for (user, trash) in [(&editor, StatusCode::OK), (&picker, StatusCode::FORBIDDEN)] {
            assert_eq!(list(&server, &ctx, user, "").await.0, StatusCode::OK);
            let (status, body) = list(&server, &ctx, user, "trashed=true").await;
            assert_eq!(status, trash, "{body}");
        }
        let (_, refused) = list(&server, &ctx, &picker, "trashed=true").await;
        assert_eq!(refused["error"], json!("forbidden"));
        // No value but `true`, refused before the permission is asked.
        for user in [&editor, &picker] {
            for query in ["trashed=false", "trashed=", "trashed=true&trashed=true"] {
                let (status, body) = list(&server, &ctx, user, query).await;
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
                assert_eq!(body["field"], json!("trashed"), "{query}: {body}");
            }
        }
    })
    .await;
}

/// Takes a bulk step of the label list as `user`: its request id, and each
/// label's refusal code, `None` for a done one.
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
    assert_eq!(answered, asked, "one result per label, in order: {answer}");
    let refusals = results
        .iter()
        .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
        .collect();
    (request_id.to_str().expect("an id").to_owned(), refusals)
}

/// The labels and actions of the entries that request `request_id` wrote, in
/// order.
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
async fn a_bulk_delete_moves_each_live_label_and_its_undo_brings_exactly_those_back() {
    // ADR 0056: each label on its own, an entry for each, no revision.
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let first = create(&ctx, "Zene").await;
        let trashed = create(&ctx, "Régi").await;
        let last = create(&ctx, "Ünnepség").await;
        let untouched = create(&ctx, "Hírek").await;
        let path = format!("{LIST}/{trashed}");
        call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;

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
            let label = labels::Model::find_trashed_by_id(&ctx.db, id).await;
            assert_eq!(label.expect("in the trash").deleted_by, Some(editor.id));
            let revisions = revisions::Model::for_record(&ctx.db, "labels", id).await;
            assert_eq!(revisions.expect("revisions").len(), 1, "the create's only");
        }
        labels::Model::find_live_by_id(&ctx.db, untouched)
            .await
            .expect("still live");

        // A live label has taken one name meanwhile.
        create(&ctx, "ZENE").await;
        let undone = [last, first];
        let restore = format!("{LIST}/restore");
        let response = post_json(&server, &ctx, &restore, &editor, &json!({ "ids": undone })).await;
        let refusal = &response.json::<Value>()["results"][1]["refusal"];
        assert_eq!(refusal["error"], json!("label.restore_name_taken"));
        assert_eq!(refusal["params"], json!({"name": "ZENE"}));
        let request_id = response.header("x-request-id");
        assert_eq!(
            entries_of(&ctx, request_id.to_str().expect("an id")).await,
            [(Some(last), Action::Restore)]
        );
        labels::Model::find_live_by_id(&ctx.db, last)
            .await
            .expect("live again");
        // Trashed before the bulk delete, so its undo left it there.
        labels::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn the_bulk_steps_ask_for_edit_labels_and_not_for_view_logs() {
    with_server(|server, ctx| async move {
        let editor = account_with(
            &ctx,
            "cimkek@example.test",
            &[],
            &[Permission::EditLabels],
            |_| {},
        )
        .await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditLabels)
            .collect();
        let other = account_with(&ctx, "minden-mas@example.test", &[], &others, |_| {}).await;
        let id = create(&ctx, "Zene").await;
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
async fn a_bulk_step_of_the_list_takes_one_to_a_hundred_ids() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let id = create(&ctx, "Zene").await;
        for step in ["delete", "restore"] {
            let path = format!("{LIST}/{step}");
            for body in [
                json!({}),
                json!({"ids": []}),
                json!({"ids": vec![id; 101]}),
                json!({"ids": [id.to_string()]}),
                json!({"records": [{"resource": "labels", "id": id}]}),
                json!([id]),
            ] {
                let refused = post_json(&server, &ctx, &path, &editor, &body).await;
                assert_eq!(
                    refused.status_code(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "{path} {body}"
                );
                assert_eq!(refused.json::<Value>()["error"], json!("invalid_body"));
            }
            let (_, refusals) = bulk(&server, &ctx, step, &editor, &[999_999; 100]).await;
            assert_eq!(refusals, vec![Some("not_found".to_owned()); 100]);
        }
        assert_eq!(history(&ctx, id).await.len(), 1, "only the create");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_that_fails_half_way_keeps_the_labels_before_it_in_the_trash() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let first = create(&ctx, "Zene").await;
        let failing = create(&ctx, "Ünnepség").await;
        let last = create(&ctx, "Alma").await;
        ctx.db
            .execute_unprepared(&format!(
                "CREATE FUNCTION refuse_entry() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'test: this entry is refused'; END $$; \
                 CREATE TRIGGER refuse_entry BEFORE INSERT ON activity_log FOR EACH ROW \
                 WHEN (NEW.entity_type = 'labels' AND NEW.entity_id = {failing}) \
                 EXECUTE FUNCTION refuse_entry();"
            ))
            .await
            .expect("create the refusing trigger");
        let path = format!("{LIST}/delete");
        let body = json!({"ids": [first, failing, last]});
        let failed = post_json(&server, &ctx, &path, &editor, &body).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        let request_id = failed.header("x-request-id");
        assert_eq!(
            entries_of(&ctx, request_id.to_str().expect("an id")).await,
            [(Some(first), Action::Delete)]
        );
        labels::Model::find_trashed_by_id(&ctx.db, first)
            .await
            .expect("in the trash");
        for id in [failing, last] {
            labels::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("still live");
        }
    })
    .await;
}
