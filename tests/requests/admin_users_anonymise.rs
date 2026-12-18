//! `POST /api/admin/users/{id}/purge`, „Végleges törlés” of an account, and
//! the same step through the global trash: the anonymisation (parity
//! RBAC-02, NEW-05; ADR 0007 §2, §5, §6; ADR 0011 §5, §6, §8).
//!
//! Only the `admin` role takes it, never `edit users` or any set of
//! permissions, and every refusal comes before anything is read or written:
//! `401` without a session, `403 forbidden` without the role, and
//! `404 not_found` for an account that is live, missing, anonymised already
//! or named by an id that names none. The step answers `204 No Content` with
//! a `purge` entry under the request's id; afterwards the account is in no
//! list and no trash, no restore and no second permanent delete reaches it,
//! its old address and password sign nobody in, the address is free for a
//! new account, and the activity log names it „Törölt felhasználó #<id>”,
//! without the client address of its own sign-ins. Under the account's row
//! lock, the guard of one's own account (ADR 0007 §6) refuses
//! `403 user.own_state` and writes nothing; only a race reaches it, since the
//! session check refuses an account in the trash, and the last test takes
//! that race. The model's tests (`tests/models/users_anonymise.rs`) check the
//! row and the side tables; these check the routes. Every account is
//! invented, and the addresses come from the documentation ranges of
//! RFC 5737.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::Actor,
        authz::{Permission, Role},
    },
    models::users::{self, Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, EntityTrait, IntoActiveModel, QuerySelect, TransactionTrait, sea_query::LockType,
};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, send, write},
    admin_users_write::{history, stored, totals},
};
use crate::support::{
    admin_probe::account_with,
    concurrent::{until_waiting, with_second_pool},
    trash::{GLOBAL_TRASH, bulk_step, call, post_json},
    with_server,
};

/// The accounts' list, below which every route of the trash is.
const LIST: &str = "/api/admin/users";

/// The password of the account that is anonymised; invented.
const PASSWORD: &str = "helyes jelszó 2026";

/// The live account `email` with the `writer` role and [`PASSWORD`].
async fn writer_with_password(ctx: &AppContext, email: &str) -> User {
    account_with(ctx, email, &[Role::Writer], &[], |user| {
        let hash = users::hash_password(PASSWORD).expect("hash an invented password");
        user.password_hash = ActiveValue::Set(Some(hash));
    })
    .await
}

/// `POST /api/admin/users/{id}/purge` as `user`, or without a session.
async fn purge(
    server: &TestServer,
    ctx: &AppContext,
    id: &str,
    user: Option<&User>,
) -> TestResponse {
    let path = format!("{LIST}/{id}/purge");
    call(server, ctx, Method::POST, &path, user).await
}

/// Moves account `id` to the trash as `user`, which must answer `200`.
async fn trash(server: &TestServer, ctx: &AppContext, id: i64, user: &User) {
    let path = format!("{LIST}/{id}");
    let response = call(server, ctx, Method::DELETE, &path, Some(user)).await;
    assert_eq!(response.status_code(), StatusCode::OK, "delete {id}");
}

/// The status of a browser sign-in with `email` and `password` from `client`.
async fn sign_in(server: &TestServer, email: &str, password: &str, client: &str) -> StatusCode {
    server
        .post("/api/admin/auth/login")
        .add_header("x-forwarded-for", client)
        .json(&json!({"email": email, "password": password}))
        .await
        .status_code()
}

/// The answer of `GET path` as `user`, which must be `200`.
async fn listed(server: &TestServer, ctx: &AppContext, path: &str, user: &User) -> Value {
    let response = call(server, ctx, Method::GET, path, Some(user)).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    response.json::<Value>()
}

/// The ids of a list answer's rows, in its order.
fn ids(list: &Value) -> Vec<i64> {
    let rows = list["data"].as_array().expect("the rows");
    rows.iter()
        .map(|row| row["id"].as_i64().expect("an id"))
        .collect()
}

/// The refusals of a bulk answer: each record's resource and id with its
/// error code, or `None` where the step was done.
fn refusals(response: &TestResponse) -> Vec<(String, i64, Option<String>)> {
    assert_eq!(response.status_code(), StatusCode::OK);
    let body = response.json::<Value>();
    let results = body["results"].as_array().expect("the results");
    let refusal = |result: &Value| {
        let resource = result["resource"].as_str().expect("a resource").to_owned();
        let code = result["refusal"]["error"].as_str().map(str::to_owned);
        (resource, result["id"].as_i64().expect("an id"), code)
    };
    results.iter().map(refusal).collect()
}

/// Asserts the `404 not_found` envelope of a purge, `case` for the message.
fn assert_not_found(response: &TestResponse, case: &str) {
    assert_envelope(
        response,
        StatusCode::NOT_FOUND,
        "not_found",
        &Value::Null,
        &json!({}),
        case,
    );
}

/// Creates the account `email` through the API as `editor`, so that it has
/// its revision 1, and gives it [`PASSWORD`], as a reset link would.
async fn created_with_password(
    server: &TestServer,
    ctx: &AppContext,
    editor: &User,
    email: &str,
) -> User {
    let body = json!({"name": "Próba Anna", "email": email});
    let created = post_json(server, ctx, LIST, editor, &body).await;
    assert_eq!(created.status_code(), StatusCode::CREATED, "{body}");
    let id = created.json::<Value>()["id"].as_i64().expect("an id");
    let hash = users::hash_password(PASSWORD).expect("hash an invented password");
    write(
        ctx,
        &format!("UPDATE users SET password_hash = '{hash}' WHERE id = {id}"),
    )
    .await;
    stored(ctx, id).await
}

/// Asserts that the anonymised account `id` is nowhere to be found: not its
/// record, not the list, not the list's trash or the global trash, and that
/// neither a restore by `editor` nor a second permanent delete by `admin`
/// reaches it or writes anything.
async fn assert_gone(server: &TestServer, ctx: &AppContext, id: i64, admin: &User, editor: &User) {
    let record = call(
        server,
        ctx,
        Method::GET,
        &format!("{LIST}/{id}"),
        Some(admin),
    )
    .await;
    assert_not_found(&record, "the record");
    let live = listed(server, ctx, LIST, admin).await;
    assert!(!ids(&live).contains(&id));
    let in_trash = listed(server, ctx, &format!("{LIST}?trashed=true"), admin).await;
    assert_eq!(in_trash["total"], json!(0));
    let global = listed(
        server,
        ctx,
        &format!("{GLOBAL_TRASH}?resource=users"),
        admin,
    )
    .await;
    assert_eq!(global["total"], json!(0));
    let before = totals(ctx).await;
    let restore_path = format!("{LIST}/{id}/restore");
    let restore = call(server, ctx, Method::POST, &restore_path, Some(editor)).await;
    assert_not_found(&restore, "restore");
    let again = purge(server, ctx, &id.to_string(), Some(admin)).await;
    assert_not_found(&again, "again");
    assert_eq!(totals(ctx).await, before);
}

/// The activity log's entries about the account `id`, oldest first, as
/// `viewer` lists them: each one's action, actor, client address and the
/// state of its record.
async fn logged(server: &TestServer, ctx: &AppContext, id: i64, viewer: &User) -> Vec<Value> {
    let query = format!("/api/admin/activity?entity_type=users&entity_id={id}&sort=id");
    let entries = listed(server, ctx, &query, viewer).await;
    let rows = entries["data"].as_array().expect("the rows");
    rows.iter()
        .map(|row| {
            let members = ["action", "actor", "client_address", "record_state"];
            Value::Array(members.map(|name| row[name].clone()).to_vec())
        })
        .collect()
}

#[tokio::test]
async fn the_admin_role_anonymises_an_account_in_the_trash_for_good() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        // A name of its own, so that the log tells its entry from the editor's.
        let last_editor = account_with(
            &ctx,
            "szerk2@example.test",
            &[],
            &[Permission::EditUsers],
            |user| user.name = ActiveValue::Set("Próba Második".to_owned()),
        )
        .await;
        let address = "anna@example.test";
        let anna = created_with_password(&server, &ctx, &editor, address).await;
        // Another user editor saves her last, so that her `created_by` and
        // `updated_by` name two accounts, neither of them the admin's.
        let body = json!({
            "name": "Próba Anna Mária", "email": address, "roles": [], "extra_permissions": [],
        });
        let path = format!("{LIST}/{}", anna.id);
        let saved = send(&server, &ctx, &Method::PUT, &path, &last_editor, &body).await;
        assert_eq!(saved.status_code(), StatusCode::OK, "{body}");
        // A sign-in and a failed one, each with its client address.
        assert_eq!(
            sign_in(&server, address, PASSWORD, "192.0.2.10").await,
            StatusCode::OK
        );
        let wrong = sign_in(&server, address, "rossz jelszó", "192.0.2.11").await;
        assert_eq!(wrong, StatusCode::UNAUTHORIZED);
        trash(&server, &ctx, anna.id, &editor).await;
        let [accounts, revisions, entries] = totals(&ctx).await;
        let trashed = stored(&ctx, anna.id).await;
        assert_eq!(
            (trashed.created_by, trashed.updated_by),
            (Some(editor.id), Some(last_editor.id))
        );
        assert!(trashed.last_login_at.is_some(), "the sign-in set it");

        let response = purge(&server, &ctx, &anna.id.to_string(), Some(&admin)).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(response.header("cache-control"), "no-store");
        assert!(response.as_bytes().is_empty(), "no body");
        // The row stays; its two revisions go, and the purge is one entry.
        assert_eq!(totals(&ctx).await, [accounts, revisions - 2, entries + 1]);
        let row = stored(&ctx, anna.id).await;
        assert_eq!(row.name, format!("Törölt felhasználó #{}", anna.id));
        assert_eq!((row.email, row.password_hash), (None, None));
        assert!(row.anonymised_at.is_some() && row.deleted_at.is_some());
        // Who created and last saved it, and its last sign-in, stay as the
        // trash left them (ADR 0081 §3).
        assert_eq!(
            (row.created_by, row.updated_by, row.last_login_at),
            (
                trashed.created_by,
                trashed.updated_by,
                trashed.last_login_at
            )
        );
        let (own_revisions, log) = history(&ctx, anna.id).await;
        assert_eq!(own_revisions.len(), 0, "its revisions are gone");
        let purge_entry = log.last().expect("the purge entry");
        assert_eq!(purge_entry.action, "purge");
        assert_eq!(purge_entry.actor_id, Some(admin.id));
        assert_eq!(
            purge_entry.request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
        assert!(log.iter().all(|entry| entry.ip.is_none()), "{log:?}");

        assert_gone(&server, &ctx, anna.id, &admin, &editor).await;

        // Its old address and password sign nobody in, and the address is
        // free for a new account.
        let after = sign_in(&server, address, PASSWORD, "192.0.2.12").await;
        assert_eq!(after, StatusCode::UNAUTHORIZED);
        let body = json!({"name": "Próba Anna", "email": address});
        let created = post_json(&server, &ctx, LIST, &editor, &body).await;
        assert_eq!(created.status_code(), StatusCode::CREATED, "{body}");
        assert_ne!(created.json::<Value>()["id"], json!(anna.id));

        // The log names the account by its id, keeps who did what, and shows
        // no address of its sign-ins; the record is purged.
        let rows = logged(&server, &ctx, anna.id, &admin).await;
        let anonymised = json!({
            "kind": "user", "name": format!("Törölt felhasználó #{}", anna.id), "active": false,
        });
        let by_admin = json!({"kind": "user", "name": admin.name, "active": true});
        let by_editor = json!({"kind": "user", "name": editor.name, "active": true});
        let by_last_editor = json!({"kind": "user", "name": last_editor.name, "active": true});
        assert_eq!(
            rows,
            [
                json!(["create", by_editor, null, "purged"]),
                json!(["update", by_last_editor, null, "purged"]),
                json!(["login", anonymised, null, "purged"]),
                json!(["login_failed", {"kind": "system"}, null, "purged"]),
                json!(["delete", by_editor, null, "purged"]),
                json!(["purge", by_admin, null, "purged"]),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn only_the_admin_role_takes_the_permanent_delete_of_an_account() {
    // ADR 0007 §2, §5: no permission stands in for the role, `edit users`
    // included, and the refusal comes before the account is read.
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let everything = granted(&ctx, "minden@example.test", &Permission::ALL).await;
        let anna = writer_with_password(&ctx, "anna@example.test").await;
        trash(&server, &ctx, anna.id, &editor).await;
        let (before, row) = (totals(&ctx).await, stored(&ctx, anna.id).await);
        let id = anna.id.to_string();

        let anonymous = purge(&server, &ctx, &id, None).await;
        assert_eq!(anonymous.status_code(), StatusCode::UNAUTHORIZED);
        for user in [&editor, &everything] {
            let refused = purge(&server, &ctx, &id, Some(user)).await;
            assert_envelope(
                &refused,
                StatusCode::FORBIDDEN,
                "forbidden",
                &Value::Null,
                &json!({}),
                &user.email.clone().unwrap_or_default(),
            );
            let body = json!({"records": [{"resource": "users", "id": anna.id}]});
            let global = bulk_step(&server, &ctx, "purge", user, &body).await;
            assert_eq!(
                global.status_code(),
                StatusCode::FORBIDDEN,
                "the global purge"
            );
        }
        assert_eq!(
            (totals(&ctx).await, stored(&ctx, anna.id).await),
            (before, row)
        );
    })
    .await;
}

#[tokio::test]
async fn an_account_that_is_not_in_the_trash_is_not_found_and_nothing_is_written() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let live = writer_with_password(&ctx, "elo@example.test").await;
        let before = (totals(&ctx).await, stored(&ctx, live.id).await);
        let missing = (live.id + 1000).to_string();
        // A live account, a missing one, and paths that name none.
        for id in [
            live.id.to_string(),
            missing,
            "abc".to_owned(),
            "0".to_owned(),
            "-1".to_owned(),
        ] {
            let refused = purge(&server, &ctx, &id, Some(&admin)).await;
            assert_not_found(&refused, &id);
        }
        assert_eq!((totals(&ctx).await, stored(&ctx, live.id).await), before);
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_anonymises_accounts_beside_the_other_types() {
    // ADR 0011 §8: the global trash takes each record through its own
    // resource's logic, so an account is anonymised there too, another
    // admin included, and a live one is `not_found` beside them.
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let other_admin =
            account_with(&ctx, "admin2@example.test", &[Role::Admin], &[], |_| {}).await;
        let anna = writer_with_password(&ctx, "anna@example.test").await;
        let live = writer_with_password(&ctx, "elo@example.test").await;
        for user in [&other_admin, &anna] {
            trash(&server, &ctx, user.id, &admin).await;
        }
        let [accounts, revisions, entries] = totals(&ctx).await;

        let records: Vec<_> = [other_admin.id, anna.id, live.id]
            .iter()
            .map(|id| json!({"resource": "users", "id": id}))
            .collect();
        let body = json!({"records": records});
        let answer = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        let users = || "users".to_owned();
        assert_eq!(
            refusals(&answer),
            [
                (users(), other_admin.id, None),
                (users(), anna.id, None),
                (users(), live.id, Some("not_found".to_owned())),
            ]
        );
        // Two rows anonymised, none deleted, two `purge` entries; these
        // accounts were made without a revision.
        assert_eq!(totals(&ctx).await, [accounts, revisions, entries + 2]);
        for user in [&other_admin, &anna] {
            let row = stored(&ctx, user.id).await;
            assert_eq!(row.name, format!("Törölt felhasználó #{}", user.id));
            assert!(row.anonymised_at.is_some() && row.email.is_none());
            let (_, log) = history(&ctx, user.id).await;
            assert_eq!(log.last().map(|entry| entry.action.as_str()), Some("purge"));
        }
        assert_eq!(stored(&ctx, live.id).await, live);
    })
    .await;
}

#[tokio::test]
async fn the_own_account_that_another_admin_trashes_meanwhile_is_refused_and_kept() {
    // ADR 0007 §6, "No self-changes". The session check refuses an account
    // in the trash, so only a race reaches the guard: another admin moves the
    // actor's own account to the trash while the actor's global purge, let
    // in before, is still at the record before it. A third transaction holds
    // that record's lock and the uncommitted delete, and commits both once
    // the purge waits for the lock.
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let other_admin =
            account_with(&ctx, "admin2@example.test", &[Role::Admin], &[], |_| {}).await;
        let anna = writer_with_password(&ctx, "anna@example.test").await;
        trash(&server, &ctx, anna.id, &admin).await;
        let [accounts, revisions, entries] = totals(&ctx).await;
        let records: Vec<_> = [anna.id, admin.id]
            .iter()
            .map(|id| json!({"resource": "users", "id": id}))
            .collect();
        let body = json!({"records": records});

        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, admin, anna, body) = (&server, &ctx, &admin, &anna, &body);
            let other_admin = &other_admin;
            async move {
                let lock = pool.begin().await.expect("begin");
                users::Entity::find_by_id(anna.id)
                    .lock(LockType::NoKeyUpdate)
                    .one(&lock)
                    .await
                    .expect("lock the first record");
                users::Model::lock_live_by_id(&lock, admin.id)
                    .await
                    .expect("lock the actor's own account")
                    .into_active_model()
                    .move_to_trash(&lock, Actor::User(other_admin.id), None)
                    .await
                    .expect("move the actor's own account to the trash");
                let release = async {
                    until_waiting(&pool, 1).await;
                    lock.commit().await.expect("commit the delete");
                };
                let (answer, ()) =
                    tokio::join!(bulk_step(server, ctx, "purge", admin, body), release);
                let users = || "users".to_owned();
                assert_eq!(
                    refusals(&answer),
                    [
                        (users(), anna.id, None),
                        (users(), admin.id, Some("user.own_state".to_owned())),
                    ]
                );
            }
        })
        .await;

        // The first record is anonymised; the actor's own account stays in
        // the trash as the other admin left it, with nothing of the refused
        // purge: the two entries are that delete and the first purge.
        assert_eq!(totals(&ctx).await, [accounts, revisions, entries + 2]);
        assert!(stored(&ctx, anna.id).await.anonymised_at.is_some());
        let own = stored(&ctx, admin.id).await;
        assert_eq!(own.deleted_by, Some(other_admin.id));
        assert_eq!((own.anonymised_at, own.email), (None, admin.email.clone()));
        let (_, log) = history(&ctx, admin.id).await;
        assert_eq!(
            log.last().map(|entry| entry.action.as_str()),
            Some("delete")
        );
    })
    .await;
}
