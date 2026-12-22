//! `GET /api/admin/labels/{id}/revisions`, `.../revisions/{no}` and
//! `.../activity`: a record's history, „Előzmények” (parity NEW-06, NEW-07;
//! ADR 0007 §4, ADR 0011 §4, §5, §8), over the labels, the first resource
//! that has one.
//!
//! The checks that every resource shares are `tests/support/history.rs`'s.
//! The rest: what the three answers hold after real saves, who is named as
//! the actor, and the paging. Every account and label is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::Actor,
        authz::{Permission, Role},
        labels::{LabelInput, LabelRevision},
    },
    models::{labels, revisions, users::Model as User},
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue, ConnectionTrait, TransactionTrait};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::account_with, history::assert_history_routes, trash::call, with_server,
};

/// The labels' path.
const LABELS: &str = "/api/admin/labels";

/// A writer, who holds `edit labels` through the role (ADR 0007 §2).
async fn writer(ctx: &AppContext) -> User {
    account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await
}

/// Creates a label as `actor` and returns its id.
async fn create(ctx: &AppContext, actor: Actor, name: &str) -> i64 {
    let input = LabelInput::check(name, "#1E88E5").expect("a valid label");
    let txn = ctx.db.begin().await.expect("begin");
    let label = labels::Model::create(&txn, actor, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    label.id
}

/// Saves label `id` as `actor`.
async fn save(ctx: &AppContext, actor: Actor, id: i64, name: &str, color: &str) {
    let input = LabelInput::check(name, color).expect("a valid label");
    let txn = ctx.db.begin().await.expect("begin");
    labels::ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
    .edit(&txn, actor, &input, None, Some("keres-1".to_owned()))
    .await
    .expect("saved");
    txn.commit().await.expect("commit");
}

/// The `200` body of `GET path` for `user`.
async fn get(server: &TestServer, ctx: &AppContext, path: &str, user: &User) -> Value {
    let answer = call(server, ctx, Method::GET, path, Some(user)).await;
    assert_eq!(answer.status_code(), StatusCode::OK, "{path}");
    answer.json()
}

/// Takes the instant `member` out of every row of a list answer and checks
/// that it is UTC and that the rows come newest first.
fn take_instants(body: &mut Value, member: &str) {
    let instants: Vec<DateTime<Utc>> = body["data"]
        .as_array_mut()
        .expect("data is a list")
        .iter_mut()
        .map(|row| {
            let instant = row
                .as_object_mut()
                .expect("a row")
                .remove(member)
                .expect("its instant");
            let text = instant.as_str().expect("a string").to_owned();
            assert!(text.ends_with('Z'), "{text}");
            text.parse().expect("RFC 3339")
        })
        .collect();
    assert!(
        instants.is_sorted_by(|newer, older| newer >= older),
        "{instants:?}"
    );
}

#[tokio::test]
async fn the_label_history_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let picker = account_with(
            &ctx,
            "bejegyzesek@example.test",
            &[],
            &[Permission::EditPosts],
            |_| {},
        )
        .await;
        // The global log is not one record's history (ADR 0007 §4).
        let logs = account_with(
            &ctx,
            "naplo@example.test",
            &[],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        let live = create(&ctx, Actor::System, "Ünnepség").await;
        let trashed = create(&ctx, Actor::System, "Régi").await;
        let path = format!("{LABELS}/{trashed}");
        let deleted = call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        assert_history_routes(
            &server,
            &ctx,
            LABELS,
            &editor,
            &[&picker, &logs],
            live,
            trashed,
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_history_holds_every_save_and_every_step_of_the_trash() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let actor = Actor::User(editor.id);
        let id = create(&ctx, Actor::System, "Ünnepség").await;
        // Another label's history never shows up in this one's.
        create(&ctx, actor, "Másik").await;
        save(&ctx, actor, id, "Ünnepségek", "#1E88E5").await;
        let label = format!("{LABELS}/{id}");
        call(&server, &ctx, Method::DELETE, &label, Some(&editor)).await;
        let restore = format!("{label}/restore");
        call(&server, &ctx, Method::POST, &restore, Some(&editor)).await;
        // Nor does that of another table's record with the same id: the two
        // tables hold every entity's rows, and a user's revision its e-mail.
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
                 schema_version, snapshot) VALUES ('users', {id}, 3, 'update', 1, \
                 '{{\"name\": \"Idegen\", \"color\": \"#000000\"}}'); \
                 INSERT INTO activity_log (entity_type, entity_id, action, actor_kind) \
                 VALUES ('users', {id}, 'update', 'system')"
            ))
            .await
            .expect("insert another record's history");

        let person = json!({"kind": "user", "name": "Próba Szerkesztő", "active": true});
        let system = json!({"kind": "system"});
        let mut body = get(&server, &ctx, &format!("{label}/revisions"), &editor).await;
        take_instants(&mut body, "created_at");
        assert_eq!(
            body,
            json!({
                "data": [
                    {"revision_no": 2, "reason": "update", "actor": person},
                    {"revision_no": 1, "reason": "create", "actor": system},
                ],
                "total": 2,
            })
        );

        let mut body = get(&server, &ctx, &format!("{label}/activity"), &editor).await;
        take_instants(&mut body, "occurred_at");
        for row in body["data"].as_array_mut().expect("data is a list") {
            assert!(row["id"].is_i64(), "{row}");
            row.as_object_mut().expect("a row").remove("id");
        }
        let entry = |action: &str, actor: &Value, changed: &[&str], number: Option<i32>| {
            json!({
                "action": action,
                "actor": actor,
                "changed_fields": changed,
                "revision_no": number,
                "parent_change": null,
            })
        };
        assert_eq!(
            body,
            json!({
                "data": [
                    entry("restore", &person, &[], None),
                    entry("delete", &person, &[], None),
                    entry("update", &person, &["name"], Some(2)),
                    entry("create", &system, &[], Some(1)),
                ],
                "total": 4,
            })
        );

        let path = format!("{label}/revisions/3");
        let foreign = call(&server, &ctx, Method::GET, &path, Some(&editor)).await;
        assert_eq!(foreign.status_code(), StatusCode::NOT_FOUND);
        for (number, name) in [(1, "Ünnepség"), (2, "Ünnepségek")] {
            let path = format!("{label}/revisions/{number}");
            assert_eq!(
                get(&server, &ctx, &path, &editor).await,
                json!({
                    "revision_no": number,
                    "fields": [
                        {"name": "name", "value": name, "purged_ids": []},
                        {"name": "color", "value": "#1E88E5", "purged_ids": []},
                    ],
                })
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_history_never_sends_the_client_address_of_an_entry() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let id = create(&ctx, Actor::System, "Ünnepség").await;
        // Only a sign-in or account entry may hold an address; no code writes
        // one about a label.
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO activity_log (entity_type, entity_id, action, actor_kind, ip) \
                 VALUES ('labels', {id}, 'login_failed', 'system', '192.0.2.7')"
            ))
            .await
            .expect("insert the entry");
        let path = format!("{LABELS}/{id}/activity");
        let body = get(&server, &ctx, &path, &editor).await;
        assert_eq!(body["data"][0]["action"], "login_failed");
        // The activity log of all records does (research: DECISIONS R46
        // (D200)).
        let text = body.to_string();
        assert!(!text.contains("client_address"), "{text}");
        assert!(!text.contains("192.0.2.7"), "{text}");
    })
    .await;
}

#[tokio::test]
async fn a_history_names_the_importer_and_marks_the_accounts_no_longer_in_use() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let deactivated = account_with(&ctx, "volt@example.test", &[], &[], |user| {
            user.name = ActiveValue::Set("Volt Író".to_owned());
        })
        .await;
        let trashed = account_with(&ctx, "torolt@example.test", &[], &[], |user| {
            user.name = ActiveValue::Set("Törölt Író".to_owned());
        })
        .await;
        // An imported label: its row, then its first revision (ADR 0017).
        ctx.db
            .execute_unprepared(
                "INSERT INTO labels (id, name, color) VALUES (70, 'Régi', '#AAAAAA')",
            )
            .await
            .expect("insert the label");
        let txn = ctx.db.begin().await.expect("begin");
        let snapshot = LabelRevision {
            name: "Régi".to_owned(),
            color: "#AAAAAA".to_owned(),
        };
        revisions::append_imported(&txn, &[revisions::ImportedRecord::new(70, &snapshot)])
            .await
            .expect("imported");
        txn.commit().await.expect("commit");
        save(&ctx, Actor::User(deactivated.id), 70, "Régi", "#BBBBBB").await;
        save(&ctx, Actor::User(trashed.id), 70, "Régi", "#CCCCCC").await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET active = false WHERE id = {}; \
                 UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                deactivated.id, trashed.id
            ))
            .await
            .expect("take the accounts out of use");

        let inactive = |name: &str| json!({"kind": "user", "name": name, "active": false});
        let actors = async |list: &str| -> Vec<Value> {
            let path = format!("{LABELS}/70/{list}");
            let body = get(&server, &ctx, &path, &editor).await;
            // Nothing else about a person, and no request id.
            let text = body.to_string();
            assert!(!text.contains("example.test"), "{text}");
            assert!(!text.contains("keres-1"), "{text}");
            body["data"]
                .as_array()
                .expect("data is a list")
                .iter()
                .map(|row| row["actor"].clone())
                .collect()
        };
        assert_eq!(
            actors("revisions").await,
            [
                inactive("Törölt Író"),
                inactive("Volt Író"),
                json!({"kind": "import"}),
            ]
        );
        // The importer writes one entry per table, not one per label.
        assert_eq!(
            actors("activity").await,
            [inactive("Törölt Író"), inactive("Volt Író")]
        );
    })
    .await;
}

#[tokio::test]
async fn a_long_history_comes_a_page_at_a_time() {
    with_server(|server, ctx| async move {
        let editor = writer(&ctx).await;
        let id = create(&ctx, Actor::System, "Ünnepség").await;
        for number in 2..=12 {
            save(
                &ctx,
                Actor::System,
                id,
                &format!("Ünnepség {number}"),
                "#1E88E5",
            )
            .await;
        }
        for (query, expected) in [
            ("", (1..=12).rev().collect::<Vec<i64>>()),
            ("?perPage=10", (3..=12).rev().collect()),
            ("?page=2&perPage=10", vec![2, 1]),
            ("?page=3&perPage=10", vec![]),
            ("?perPage=10&sort=id&order=ASC", (1..=10).collect()),
        ] {
            for list in ["revisions", "activity"] {
                let path = format!("{LABELS}/{id}/{list}{query}");
                let body = get(&server, &ctx, &path, &editor).await;
                let numbers: Vec<i64> = body["data"]
                    .as_array()
                    .expect("data is a list")
                    .iter()
                    .map(|row| row["revision_no"].as_i64().expect("a number"))
                    .collect();
                assert_eq!(numbers, expected, "{path}");
                assert_eq!(body["total"], 12, "{path}");
            }
        }
    })
    .await;
}
