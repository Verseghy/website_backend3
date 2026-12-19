//! `GET /api/admin/activity` and `GET /api/admin/activity/actors`: the
//! activity log of all records, „Tevékenységnapló” (parity NEW-07, LOG-01;
//! ADR 0007 §4, ADR 0011 §5, §8).
//!
//! One record's entries are `admin_history.rs`'s. Every account and label is
//! invented, and the client addresses come from the documentation ranges of
//! RFC 5737 and RFC 3849.

use std::net::IpAddr;

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, ActionGroup, Actor},
        authz::{Permission, Role},
        labels::LabelInput,
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{
        activity_log::{self, Entry, with_permanent_delete_flag},
        labels,
        users::{self, Model as User},
    },
};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue, ConnectionTrait, TransactionTrait};
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    trash::call,
    with_server,
};

/// The log's path.
const LOG: &str = "/api/admin/activity";

/// An account called `name` with exactly `permissions`.
async fn account(ctx: &AppContext, email: &str, name: &str, permissions: &[Permission]) -> User {
    let name = name.to_owned();
    account_with(ctx, email, &[], permissions, |user| {
        user.name = ActiveValue::Set(name);
    })
    .await
}

/// Runs `sql`.
async fn execute(ctx: &AppContext, sql: &str) {
    ctx.db.execute_unprepared(sql).await.expect("a statement");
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

/// The status and the body of `GET path` for `user`.
async fn get(
    server: &TestServer,
    ctx: &AppContext,
    path: &str,
    user: &User,
) -> (StatusCode, Value) {
    let answer = call(server, ctx, Method::GET, path, Some(user)).await;
    (answer.status_code(), answer.json())
}

/// The members `names` of every entry that the log lists for `query`.
async fn listed(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
    names: &[&str],
) -> Vec<Value> {
    let (status, body) = get(server, ctx, &format!("{LOG}{query}"), user).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let rows = body["data"].as_array().expect("data is a list");
    assert_eq!(body["total"], json!(rows.len()), "{query}");
    rows.iter()
        .map(|row| names.iter().map(|name| row[*name].clone()).collect())
        .collect()
}

#[tokio::test]
async fn the_log_shows_every_type_newest_first_and_people_without_a_label() {
    with_server(|server, ctx| async move {
        let viewer = account(
            &ctx,
            "naplo@example.test",
            "Napló Néző",
            &[Permission::ViewLogs],
        )
        .await;
        execute(
            &ctx,
            &format!(
                "INSERT INTO activity_log
                   (id, occurred_at, actor_kind, actor_id, action, entity_type, entity_id, label,
                    details, request_id, ip)
                 VALUES
                   (901, '2026-11-15 08:00+00', 'import', NULL, 'import', 'post_labels', NULL, NULL,
                    '{{\"rows\": 3}}', NULL, NULL),
                   (902, '2026-11-15 09:00+00', 'user', {id}, 'login', 'users', {id}, NULL,
                    NULL, 'keres-1', '192.0.2.7'),
                   (903, '2026-11-15 10:00+00', 'user', {id}, 'media_move', NULL, NULL, NULL,
                    '{{\"old_path\": \"a/x.pdf\", \"new_path\": \"b/x.pdf\", \"size\": 5}}', NULL,
                    NULL),
                   (904, '2026-11-15 11:00+00', 'system', NULL, 'update', 'labels', 7, 'Ünnepség',
                    '{{\"changed_fields\": [\"name\"]}}', NULL, NULL)",
                id = viewer.id
            ),
        )
        .await;
        let (status, body) = get(&server, &ctx, LOG, &viewer).await;
        assert_eq!(status, StatusCode::OK);
        let person = json!({"kind": "user", "name": "Napló Néző", "active": true});
        assert_eq!(
            body,
            json!({
                "data": [
                    {
                        "id": 904, "occurred_at": "2026-11-15T11:00:00Z", "action": "update",
                        "actor": {"kind": "system"}, "changed_fields": ["name"],
                        "revision_no": null, "parent_change": null, "entity_type": "labels",
                        "entity_id": 7, "label": "Ünnepség", "record_state": "live",
                        "old_path": null, "new_path": null, "client_address": null,
                    },
                    {
                        "id": 903, "occurred_at": "2026-11-15T10:00:00Z", "action": "media_move",
                        "actor": person, "changed_fields": [], "revision_no": null,
                        "parent_change": null,
                        "entity_type": null, "entity_id": null, "label": null,
                        "record_state": null, "old_path": "a/x.pdf", "new_path": "b/x.pdf",
                        "client_address": null,
                    },
                    // With its client address, but without the request id.
                    {
                        "id": 902, "occurred_at": "2026-11-15T09:00:00Z", "action": "login",
                        "actor": person, "changed_fields": [], "revision_no": null,
                        "parent_change": null,
                        "entity_type": "users", "entity_id": viewer.id, "label": null,
                        "record_state": "live", "old_path": null, "new_path": null,
                        "client_address": "192.0.2.7",
                    },
                    {
                        "id": 901, "occurred_at": "2026-11-15T08:00:00Z", "action": "import",
                        "actor": {"kind": "import"}, "changed_fields": [], "revision_no": null,
                        "parent_change": null,
                        "entity_type": "post_labels", "entity_id": null, "label": null,
                        "record_state": null, "old_path": null, "new_path": null,
                        "client_address": null,
                    },
                ],
                "total": 4,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn every_account_action_shows_its_client_address_and_no_other_action_has_one() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let address = "2001:db8::7";
        let ip: IpAddr = address.parse().expect("an address");
        let mut expected = Vec::new();
        for action in Action::ALL {
            let is_account = action.group() == ActionGroup::Account;
            let entry = Entry {
                ip: is_account.then_some(ip),
                ..Entry::new(*action)
            };
            activity_log::record(&ctx.db, Actor::System, entry)
                .await
                .expect("recorded");
            expected.push(json!([action.as_str(), is_account.then_some(address)]));
        }
        assert_eq!(
            listed(
                &server,
                &ctx,
                &admin,
                "?sort=id&perPage=100",
                &["action", "client_address"]
            )
            .await,
            expected
        );
    })
    .await;
}

#[tokio::test]
async fn the_log_shows_where_sign_ins_came_from_until_the_address_is_cleared() {
    with_server(|server, ctx| async move {
        let (email, password, wrong) = ("naplo@example.test", "helyes jelszó 2026", "rossz jelszó");
        let viewer = account_with(&ctx, email, &[], &[Permission::ViewLogs], |user| {
            let hash = users::hash_password(password).expect("hash");
            user.password_hash = ActiveValue::Set(Some(hash));
        })
        .await;
        for (password, client, status) in [
            (wrong, "192.0.2.7", StatusCode::UNAUTHORIZED),
            (password, "2001:db8::7", StatusCode::OK),
        ] {
            let answer = server
                .post("/api/admin/auth/login")
                .add_header("x-forwarded-for", client)
                .json(&json!({"email": email, "password": password}))
                .await;
            assert_eq!(answer.status_code(), status, "{client}");
        }
        // A wrong current password in an open session is logged as a failed
        // sign-in, by the system (research: DECISIONS R43 (D192)).
        let token = session_token(&ctx, &viewer, SessionScope::Admin);
        let refused = server
            .post("/api/admin/auth/change-password")
            .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
            .add_header(ORIGIN, ADMIN_ORIGIN)
            .add_header("x-forwarded-for", "198.51.100.7")
            .json(&json!({"current_password": wrong, "new_password": "új jelszó 2027"}))
            .await;
        assert_eq!(refused.status_code(), StatusCode::UNAUTHORIZED);

        let person = json!({"kind": "user", "name": "Próba Szerkesztő", "active": true});
        let system = json!({"kind": "system"});
        let members = ["action", "actor", "client_address"];
        assert_eq!(
            listed(&server, &ctx, &viewer, "?sort=id", &members).await,
            [
                json!(["login_failed", system, "192.0.2.7"]),
                json!(["login", person, "2001:db8::7"]),
                json!(["login_failed", system, "198.51.100.7"]),
            ]
        );

        // What the anonymisation of an account does to its entries (ADR 0011
        // §6).
        let txn = ctx.db.begin().await.expect("begin");
        with_permanent_delete_flag(&txn).await.expect("the flag");
        txn.execute_unprepared("UPDATE activity_log SET ip = NULL")
            .await
            .expect("cleared");
        txn.commit().await.expect("commit");
        assert_eq!(
            listed(&server, &ctx, &viewer, "?sort=id", &["client_address"]).await,
            vec![json!([null]); 3]
        );
    })
    .await;
}

#[tokio::test]
async fn an_entry_says_where_its_record_is_now() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let [live, back, trashed, purged] = [
            create(&ctx, Actor::System, "Élő").await,
            create(&ctx, Actor::System, "Visszahozott").await,
            create(&ctx, Actor::System, "Törölt").await,
            create(&ctx, Actor::System, "Végleg törölt").await,
        ];
        for (method, path) in [
            (Method::DELETE, format!("{back}")),
            (Method::POST, format!("{back}/restore")),
            (Method::DELETE, format!("{trashed}")),
            (Method::DELETE, format!("{purged}")),
            (Method::POST, format!("{purged}/purge")),
        ] {
            let path = format!("/api/admin/labels/{path}");
            let answer = call(&server, &ctx, method, &path, Some(&admin)).await;
            assert!(answer.status_code().is_success(), "{path}");
        }
        // Another type's record with the same id. The instant of a step is
        // the start of its transaction, so it does not order them.
        execute(
            &ctx,
            &format!(
                "INSERT INTO activity_log (occurred_at, actor_kind, action, entity_type, entity_id)
                 VALUES ('2030-01-01', 'system', 'restore', 'users', {live}),
                        ('2020-01-01', 'system', 'delete', 'users', {live})"
            ),
        )
        .await;
        let members = ["entity_type", "entity_id", "record_state"];
        for (query, id, state, entries) in [
            ("labels", live, "live", 1),
            ("labels", back, "live", 3),
            ("labels", trashed, "trashed", 2),
            ("labels", purged, "purged", 3),
            ("users", live, "trashed", 2),
        ] {
            let query_string = format!("?entity_type={query}&entity_id={id}");
            assert_eq!(
                listed(&server, &ctx, &admin, &query_string, &members).await,
                vec![json!([query, id, state]); entries],
                "{query_string}"
            );
        }
        // The purge took the revisions, so no entry points to one.
        let query = format!("?entity_type=labels&entity_id={purged}&sort=id");
        assert_eq!(
            listed(&server, &ctx, &admin, &query, &["action", "revision_no"]).await,
            [
                json!(["create", null]),
                json!(["delete", null]),
                json!(["purge", null])
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_log_is_filtered_by_actor_type_action_and_day() {
    with_server(|server, ctx| async move {
        let viewer = account(
            &ctx,
            "naplo@example.test",
            "Napló Néző",
            &[Permission::ViewLogs],
        )
        .await;
        execute(
            &ctx,
            &format!(
                "INSERT INTO activity_log
                   (id, occurred_at, actor_kind, actor_id, action, entity_type, entity_id)
                 VALUES
                   (901, '2026-07-14 23:59:59+02', 'user', {id}, 'create', 'labels', 1),
                   (902, '2026-07-15 00:00:00+02', 'user', {id}, 'update', 'labels', 1),
                   (903, '2026-07-15 23:59:59+02', 'system', NULL, 'update', 'pages', 1),
                   (904, '2026-07-16 00:00:00+02', 'import', NULL, 'import', 'pages', NULL)",
                id = viewer.id
            ),
        )
        .await;
        for (query, expected) in [
            (String::new(), &[904, 903, 902, 901][..]),
            (format!("?actor={}", viewer.id), &[902, 901]),
            ("?actor=system".to_owned(), &[903]),
            ("?actor=import".to_owned(), &[904]),
            ("?actor=999999".to_owned(), &[]),
            ("?entity_type=pages".to_owned(), &[904, 903]),
            ("?entity_type=nothing".to_owned(), &[]),
            ("?entity_type=labels&entity_id=1".to_owned(), &[902, 901]),
            ("?action=update".to_owned(), &[903, 902]),
            // Days of Budapest, the last one included.
            ("?occurred_from=2026-07-15".to_owned(), &[904, 903, 902]),
            ("?occurred_until=2026-07-15".to_owned(), &[903, 902, 901]),
            (
                "?occurred_from=2026-07-15&occurred_until=2026-07-15".to_owned(),
                &[903, 902],
            ),
            (
                "?action=update&entity_type=labels&occurred_from=2026-07-15".to_owned(),
                &[902],
            ),
            (
                "?sort=occurred_at&order=ASC".to_owned(),
                &[901, 902, 903, 904],
            ),
        ] {
            let expected: Vec<_> = expected.iter().map(|id| json!([id])).collect();
            assert_eq!(
                listed(&server, &ctx, &viewer, &query, &["id"]).await,
                expected,
                "{query}"
            );
        }
        for (query, code, field) in [
            ("actor=user", "invalid_filter", "actor"),
            ("entity_type=Labels", "invalid_filter", "entity_type"),
            ("entity_id=x", "invalid_filter", "entity_id"),
            ("action=updated", "invalid_filter", "action"),
            ("occurred_from=tegnap", "invalid_filter", "occurred_from"),
            (
                "occurred_until=2026-02-30",
                "invalid_filter",
                "occurred_until",
            ),
            ("q=x", "unknown_filter", "q"),
            ("sort=action", "invalid_sort", "sort"),
            ("perPage=7", "invalid_per_page", "perPage"),
        ] {
            let (status, body) = get(&server, &ctx, &format!("{LOG}?{query}"), &viewer).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
            assert_eq!(
                (&body["error"], &body["field"]),
                (&json!(code), &json!(field)),
                "{query}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_actors_are_the_accounts_that_the_log_names() {
    with_server(|server, ctx| async move {
        let viewer = account(&ctx, "naplo@example.test", "Zsófi", &[Permission::ViewLogs]).await;
        let deactivated = account(&ctx, "volt@example.test", "Ödön", &[]).await;
        let trashed = account(&ctx, "torolt@example.test", "Zoltán", &[]).await;
        // An account that has done nothing is no choice.
        account(&ctx, "uj@example.test", "Új", &[]).await;
        for (name, actor) in [
            ("Alma", viewer.id),
            ("Körte", trashed.id),
            ("Szilva", deactivated.id),
            ("Dió", viewer.id),
        ] {
            create(&ctx, Actor::User(actor), name).await;
        }
        create(&ctx, Actor::System, "Rendszer").await;
        execute(
            &ctx,
            &format!(
                "UPDATE users SET active = false WHERE id = {}; \
                 UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                deactivated.id, trashed.id
            ),
        )
        .await;
        let path = format!("{LOG}/actors");
        assert_eq!(
            get(&server, &ctx, &path, &viewer).await,
            (
                StatusCode::OK,
                json!({
                    "data": [
                        {"id": deactivated.id, "name": "Ödön", "active": false},
                        {"id": trashed.id, "name": "Zoltán", "active": false},
                        {"id": viewer.id, "name": "Zsófi", "active": true},
                    ],
                    "total": 3,
                })
            )
        );
        let (status, body) = get(&server, &ctx, &format!("{path}?page=1"), &viewer).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"], json!("unknown_filter"));
    })
    .await;
}

#[tokio::test]
async fn the_log_is_closed_without_view_logs() {
    with_server(|server, ctx| async move {
        let permissions: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::ViewLogs)
            .collect();
        let editor = account(&ctx, "szerkeszto@example.test", "Szerkesztő", &permissions).await;
        for path in [LOG.to_owned(), format!("{LOG}/actors")] {
            let (status, body) = get(&server, &ctx, &path, &editor).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
            assert_eq!(body["error"], json!("forbidden"), "{path}");
            let anonymous = call(&server, &ctx, Method::GET, &path, None).await;
            assert_eq!(anonymous.status_code(), StatusCode::UNAUTHORIZED, "{path}");
        }
    })
    .await;
}
