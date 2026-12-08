//! `GET /api/admin/trash`, `POST /api/admin/trash/restore` and
//! `POST /api/admin/trash/purge`: the global trash (parity NEW-05; ADR 0007
//! §2, §4, ADR 0011 §5, §6, §8), over the labels, the first type that joined
//! it.
//!
//! That every other type joins, and that its restore asks for its own
//! permission, is checked by `tests/support/trash.rs`. Every account and label
//! is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        labels::LabelInput,
    },
    models::{activity_log, labels, users::Model as User},
};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
    TransactionTrait,
};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::account_with,
    trash::{GLOBAL_TRASH, bulk_step, call},
    with_server,
};

/// An account with exactly `permissions`.
async fn account(ctx: &AppContext, email: &str, permissions: &[Permission]) -> User {
    account_with(ctx, email, &[], permissions, |_| {}).await
}

/// An admin.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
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

/// Creates a label, moves it to the trash as `actor` and returns its id.
async fn trashed(ctx: &AppContext, name: &str, actor: Actor) -> i64 {
    let id = create(ctx, name).await;
    let txn = ctx.db.begin().await.expect("begin");
    labels::Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .move_to_trash(&txn, actor, None)
        .await
        .expect("deleted");
    txn.commit().await.expect("commit");
    id
}

/// The body of a bulk step over labels.
fn of_labels(ids: &[i64]) -> Value {
    let records: Vec<_> = ids
        .iter()
        .map(|id| json!({"resource": "labels", "id": id}))
        .collect();
    json!({ "records": records })
}

/// Takes a bulk step as `user`, and returns its request id and each record's
/// refusal code, `None` for a done one.
async fn step(
    server: &TestServer,
    ctx: &AppContext,
    step: &str,
    user: &User,
    body: &Value,
) -> (String, Vec<Option<String>>) {
    let response = bulk_step(server, ctx, step, user, body).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{step}");
    assert_eq!(response.header("cache-control"), "no-store");
    let request_id = response.header("x-request-id");
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    for (result, record) in results
        .iter()
        .zip(body["records"].as_array().expect("records"))
    {
        assert_eq!(result["resource"], record["resource"], "{answer}");
        assert_eq!(result["id"], record["id"], "{answer}");
    }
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
async fn view_logs_lists_the_trash_of_every_type_latest_first() {
    with_server(|server, ctx| async move {
        let viewer = account(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        create(&ctx, "Hírek").await;
        let older = trashed(&ctx, "Zene", Actor::User(viewer.id)).await;
        let newer = trashed(&ctx, "Alma", Actor::System).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE labels SET deleted_at = '2026-11-15 09:30:00+01' WHERE id = {older};
                 UPDATE labels SET deleted_at = '2026-11-16 09:30:00+01' WHERE id = {newer}"
            ))
            .await
            .expect("set the instants");

        let list = async |query: &str| {
            let path = format!("{GLOBAL_TRASH}{query}");
            let response = call(&server, &ctx, Method::GET, &path, Some(&viewer)).await;
            (response.status_code(), response.json::<Value>())
        };
        let by = json!({"kind": "user", "name": viewer.name, "active": true});
        assert_eq!(
            list("").await,
            (
                StatusCode::OK,
                json!({
                    "data": [
                        {
                            "resource": "labels", "id": newer, "label": "Alma",
                            "deleted": {"at": "2026-11-16T08:30:00Z", "by": {"kind": "system"}},
                        },
                        {
                            "resource": "labels", "id": older, "label": "Zene",
                            "deleted": {"at": "2026-11-15T08:30:00Z", "by": by},
                        },
                    ],
                    "total": 2,
                })
            )
        );
        let (_, oldest_first) = list("?sort=deleted_at&order=ASC&perPage=10").await;
        assert_eq!(oldest_first["data"][0]["id"], json!(older));

        // As the activity log links to a trashed record.
        for (query, found) in [
            (format!("?resource=labels&id={older}"), vec![json!(older)]),
            (format!("?resource=users&id={older}"), vec![]),
            (
                "?resource=labels".to_owned(),
                vec![json!(newer), json!(older)],
            ),
        ] {
            let (status, body) = list(&query).await;
            assert_eq!(status, StatusCode::OK, "{query}");
            assert_eq!(body["total"], json!(found.len()), "{query}");
            let rows = body["data"].as_array().expect("data is a list");
            let ids: Vec<_> = rows.iter().map(|row| row["id"].clone()).collect();
            assert_eq!(ids, found, "{query}");
        }

        for (query, code) in [
            ("?sort=label", "invalid_sort"),
            ("?perPage=7", "invalid_per_page"),
            ("?id=x", "invalid_filter"),
            ("?resource=Labels", "invalid_filter"),
            ("?q=x", "unknown_filter"),
        ] {
            let (status, body) = list(query).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
            assert_eq!(body["error"], json!(code), "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_trash_is_closed_without_view_logs() {
    with_server(|server, ctx| async move {
        // Every permission but `view logs`, so also the labels' own.
        let permissions: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::ViewLogs)
            .collect();
        let editor = account(&ctx, "szerkeszto@example.test", &permissions).await;
        let id = trashed(&ctx, "Zene", Actor::System).await;
        let listed = call(&server, &ctx, Method::GET, GLOBAL_TRASH, Some(&editor)).await;
        assert_eq!(listed.status_code(), StatusCode::FORBIDDEN);
        let restored = bulk_step(&server, &ctx, "restore", &editor, &of_labels(&[id])).await;
        assert_eq!(restored.status_code(), StatusCode::FORBIDDEN);
        labels::Model::find_trashed_by_id(&ctx.db, id)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_restore_takes_each_record_on_its_own_and_says_why_one_was_refused() {
    with_server(|server, ctx| async move {
        let permissions = [Permission::ViewLogs, Permission::EditLabels];
        let editor = account(&ctx, "szerkeszto@example.test", &permissions).await;
        let first = trashed(&ctx, "Zene", Actor::System).await;
        let taken = trashed(&ctx, "Ünnepség", Actor::System).await;
        let holder = create(&ctx, "ÜNNEPSÉG").await;
        let last = trashed(&ctx, "Alma", Actor::System).await;
        let mut body = of_labels(&[first, taken, holder, 999_999, -1, last, last]);
        // A type that has not joined the global trash has no record.
        body["records"][3]["resource"] = json!("roles");

        let response = bulk_step(&server, &ctx, "restore", &editor, &body).await;
        assert_eq!(
            response.json::<Value>()["results"][1]["refusal"],
            json!({
                "error": "label.restore_name_taken",
                "description": "The label cannot be restored: a live label has its name \
                                (compared without case)",
                "field": null,
                "params": {"name": "ÜNNEPSÉG"},
            })
        );
        let restored = [
            (Some(first), Action::Restore),
            (Some(last), Action::Restore),
        ];
        let request_id = response.header("x-request-id");
        assert_eq!(
            entries_of(&ctx, request_id.to_str().expect("an id")).await,
            restored
        );
        for id in [first, last] {
            let label = labels::Model::find_live_by_id(&ctx.db, id).await;
            assert_eq!(label.expect("live again").updated_by, Some(editor.id));
        }

        let not_found = || Some("not_found".to_owned());
        let (_, refusals) = step(&server, &ctx, "restore", &editor, &body).await;
        assert_eq!(
            refusals,
            [
                not_found(),
                Some("label.restore_name_taken".to_owned()),
                not_found(),
                not_found(),
                not_found(),
                not_found(),
                not_found(),
            ],
            "the restored records are live now"
        );
    })
    .await;
}

#[tokio::test]
async fn a_restore_also_needs_the_permission_of_the_record_s_resource() {
    // ADR 0011 §6.
    with_server(|server, ctx| async move {
        let permissions = [Permission::ViewLogs, Permission::EditPosts];
        let viewer = account(&ctx, "naplo@example.test", &permissions).await;
        let id = trashed(&ctx, "Zene", Actor::System).await;
        // A record that does not exist is refused the same way.
        let body = of_labels(&[id, 999_999]);
        let (request_id, refusals) = step(&server, &ctx, "restore", &viewer, &body).await;
        assert_eq!(refusals, vec![Some("forbidden".to_owned()); 2]);
        assert_eq!(entries_of(&ctx, &request_id).await, []);
        labels::Model::find_trashed_by_id(&ctx.db, id)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_purge_needs_the_admin_role_and_takes_each_trashed_record() {
    with_server(|server, ctx| async move {
        let everything = account(&ctx, "minden@example.test", &Permission::ALL).await;
        let admin = admin(&ctx).await;
        let first = trashed(&ctx, "Zene", Actor::System).await;
        let live = create(&ctx, "Hírek").await;
        let last = trashed(&ctx, "Alma", Actor::System).await;
        let body = of_labels(&[first, live, last]);

        let refused = bulk_step(&server, &ctx, "purge", &everything, &body).await;
        assert_eq!(refused.status_code(), StatusCode::FORBIDDEN);
        assert_eq!(refused.json::<Value>()["error"], json!("forbidden"));
        for id in [first, last] {
            labels::Model::find_trashed_by_id(&ctx.db, id)
                .await
                .expect("still in the trash");
        }

        let (request_id, refusals) = step(&server, &ctx, "purge", &admin, &body).await;
        assert_eq!(refusals, [None, Some("not_found".to_owned()), None]);
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [(Some(first), Action::Purge), (Some(last), Action::Purge)]
        );
        for id in [first, last] {
            let row = labels::Entity::find_by_id(id).one(&ctx.db).await;
            assert_eq!(row.expect("a query"), None);
        }
        labels::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("still live");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_step_leaves_a_label_that_the_request_names_under_another_type() {
    // An id is unique only within its type.
    with_server(|server, ctx| async move {
        let admin = admin(&ctx).await;
        let id = trashed(&ctx, "Zene", Actor::System).await;
        let body = json!({"records": [
            {"resource": "roles", "id": id},
            {"resource": "Labels", "id": id},
            {"resource": "", "id": id},
        ]});
        for name in ["restore", "purge"] {
            let (request_id, refusals) = step(&server, &ctx, name, &admin, &body).await;
            assert_eq!(refusals, vec![Some("not_found".to_owned()); 3], "{name}");
            assert_eq!(entries_of(&ctx, &request_id).await, [], "{name}");
            labels::Model::find_trashed_by_id(&ctx.db, id)
                .await
                .expect("still in the trash");
        }
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_half_way_answers_500_and_keeps_the_records_before_it() {
    with_server(|server, ctx| async move {
        let admin = admin(&ctx).await;
        let failing = trashed(&ctx, "Ünnepség", Actor::System).await;
        let last = trashed(&ctx, "Alma", Actor::System).await;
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

        for (name, action) in [("restore", Action::Restore), ("purge", Action::Purge)] {
            let first = trashed(&ctx, name, Actor::System).await;
            let body = of_labels(&[first, failing, last]);
            let failed = bulk_step(&server, &ctx, name, &admin, &body).await;
            assert_eq!(
                failed.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{name}"
            );
            assert_eq!(
                failed.json::<Value>()["error"],
                json!("internal_server_error")
            );
            let request_id = failed.header("x-request-id");
            assert_eq!(
                entries_of(&ctx, request_id.to_str().expect("an id")).await,
                [(Some(first), action)],
                "{name}"
            );
            let left = labels::Model::find_trashed_by_id(&ctx.db, first).await;
            assert!(
                matches!(left, Err(ModelError::EntityNotFound)),
                "{name}: the first label is out of the trash"
            );
            for id in [failing, last] {
                labels::Model::find_trashed_by_id(&ctx.db, id)
                    .await
                    .expect("still in the trash");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_bulk_step_takes_one_to_a_hundred_records() {
    with_server(|server, ctx| async move {
        let admin = admin(&ctx).await;
        for name in ["restore", "purge"] {
            for body in [
                json!({}),
                of_labels(&[]),
                of_labels(&[999_999; 101]),
                json!([999_999]),
            ] {
                let refused = bulk_step(&server, &ctx, name, &admin, &body).await;
                assert_eq!(refused.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
                assert_eq!(refused.json::<Value>()["error"], json!("invalid_body"));
            }
            let (_, refusals) =
                step(&server, &ctx, name, &admin, &of_labels(&[999_999; 100])).await;
            assert_eq!(refusals, vec![Some("not_found".to_owned()); 100]);
        }
    })
    .await;
}
