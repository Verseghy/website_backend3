//! `DELETE /api/admin/labels/{id}`, `POST /api/admin/labels/{id}/restore`
//! and `POST /api/admin/labels/{id}/purge`: the label trash (parity NEW-05,
//! LBL-01, SHR-12; ADR 0007 §2, §4, ADR 0011 §2 to §6, ADR 0021 §4).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed
//! label gone from the list and the record route, the entries, and the
//! revisions gone after the purge. The rest is the labels' own: what the
//! answers hold, and the `409` of a restore, which names the live label that
//! has taken the name. Every account and label is invented.

use axum::http::{Method, StatusCode};
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        labels::{LabelInput, LabelRevision},
    },
    models::{activity_log, labels, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::account_with,
    trash::{assert_trash_routes, call},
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
            assert_eq!(response.json::<Value>(), sent, "{method} {path}");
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
