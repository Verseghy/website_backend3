//! `POST /api/admin/users/{id}/deactivate` and `.../activate`, and
//! `POST /api/admin/users/bulk-deactivate` (parity NEW-10; ADR 0006 §2, §7;
//! ADR 0007 §6; ADR 0011 §4, §5; ADR 0056).
//!
//! A deactivation ends the account's sessions: its token gets `401` on the next
//! request, and an activation does not bring it back. Each real change writes
//! one revision, its `update` entry and a `user_deactivated` or
//! `user_activated` entry beside it, both about that revision and with the
//! request's id (research: DECISIONS R49 (D210)), and a repeated one nothing;
//! when the two come at once, based on one version, the account's row lock
//! orders them and the second is refused as `409 record_changed` (ADR 0064).
//! Each guard of ADR 0007 §6 is a `403` with its own code and writes nothing:
//! nobody deactivates themselves; only an admin deactivates or activates an
//! admin, which the guard reads under that lock, so a save that gives the
//! account the admin role meanwhile counts; and of two admins who deactivate
//! each other at the same moment, one stays. The bulk route answers one result
//! per account, with the refusal that the single route answers, and its
//! entries share the request id.
//!
//! That `edit users` is needed is `super::admin_routes`' check of every route.
//! Every account is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{
        activity_log, revisions, roles, user_roles,
        users::{self, Model as User},
    },
};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue, EntityTrait, QuerySelect, TransactionTrait, sea_query::LockType,
};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write},
    admin_media_upload::session_cookie,
    admin_users_write::{history, stored, totals},
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::account_with,
    concurrent::{until_waiting, with_second_pool},
    stale_save::version_request,
    with_server,
};

/// The bulk route.
const BULK: &str = "/api/admin/users/bulk-deactivate";

/// The client address that [`take`] and [`bulk`] send, which the account
/// entries record (ADR 0011 §5, ADR 0023 §2).
const CLIENT: &str = "203.0.113.9";

/// Takes `step`, `deactivate` or `activate`, with the account `id` as `actor`,
/// based on the version that the account has when it is sent, as the admin
/// does with a record that nobody else saved meanwhile, from [`CLIENT`].
async fn take(
    server: &TestServer,
    ctx: &AppContext,
    actor: &User,
    id: i64,
    step: &str,
) -> TestResponse {
    let body = version_request(&ctx.db, "users", id).await;
    server
        .post(&format!("/api/admin/users/{id}/{step}"))
        .add_header(COOKIE, session_cookie(ctx, actor))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT)
        .json(&body)
        .await
}

/// Deactivates the accounts `ids` with the bulk route as `actor`, from
/// [`CLIENT`].
async fn bulk(server: &TestServer, ctx: &AppContext, actor: &User, ids: &[i64]) -> TestResponse {
    server
        .post(BULK)
        .add_header(COOKIE, session_cookie(ctx, actor))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT)
        .json(&json!({ "ids": ids }))
        .await
}

/// The changed fields of the first save of an account that has no revision
/// yet, as `account_with` makes it: every field of the snapshot, since there
/// is nothing to compare with (`domain::revision::save_entry_details`). An
/// account that the user editor created or the import wrote has one.
const EVERY_FIELD: [&str; 5] = ["active", "email", "extra_permissions", "name", "roles"];

/// Asserts that `entries` are the two entries of one state change, `update`
/// then `action`, about `revision`, by `actor`, with the request id of
/// `response`: what changed on the save's entry, the client address on the
/// action's only (research: DECISIONS R49 (D210)).
///
/// - `entries`: the two entries, oldest first.
/// - `revision`: the revision that the change wrote.
/// - `action`: `user_deactivated` or `user_activated`.
/// - `changed`: the field names that the `update` entry holds.
/// - `actor`: the account that took the step.
/// - `response`: the answer to the request that took it.
fn assert_state_entries(
    entries: &[activity_log::Model],
    revision: &revisions::Model,
    action: Action,
    changed: &[&str],
    actor: &User,
    response: &TestResponse,
) {
    let [update, taken] = entries else {
        panic!("two entries a change: {entries:?}");
    };
    assert_eq!(update.action(), Ok(Action::Update));
    assert_eq!(taken.action(), Ok(action));
    for entry in [update, taken] {
        assert_eq!(entry.actor_id, Some(actor.id));
        assert_eq!(entry.revision_id, Some(revision.id), "{action:?}");
        assert_eq!(entry.request_id, Some(request_id(response)));
        assert_eq!(entry.label, None);
    }
    assert_eq!(revision.request_id, Some(request_id(response)));
    assert_eq!(update.details, Some(json!({ CHANGED_FIELDS_KEY: changed })));
    assert_eq!(update.client_address(), None);
    assert_eq!(taken.details, None);
    assert_eq!(taken.client_address(), CLIENT.parse().ok());
}

/// The status of `/auth/me` for a session that is as old as `user` was read.
async fn session_status(server: &TestServer, ctx: &AppContext, user: &User) -> StatusCode {
    server
        .get("/api/admin/auth/me")
        .add_header(COOKIE, session_cookie(ctx, user))
        .await
        .status_code()
}

/// The refusals of a bulk answer: each account's id with its error code, or
/// `None` where the step was done.
fn refusals(response: &TestResponse) -> Vec<(i64, Option<String>)> {
    assert_eq!(response.status_code(), StatusCode::OK);
    let body = response.json::<Value>();
    let results = body["results"].as_array().expect("the results");
    let refusal = |result: &Value| {
        assert_eq!(result["resource"], "users", "{result}");
        let code = result["refusal"]["error"].as_str().map(str::to_owned);
        (result["id"].as_i64().expect("an id"), code)
    };
    results.iter().map(refusal).collect()
}

#[tokio::test]
async fn a_deactivation_ends_the_sessions_and_an_activation_does_not_bring_them_back() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let user = account_with(&ctx, "anna@example.test", &[Role::Writer], &[], |_| {}).await;
        assert_eq!(session_status(&server, &ctx, &user).await, 200);

        // The account has no revision before the first change; after it, the
        // revisions know the state, and the next change names `active` alone.
        for (step, active, action, changed, token_version) in [
            (
                "deactivate",
                false,
                Action::UserDeactivated,
                &EVERY_FIELD[..],
                1,
            ),
            ("activate", true, Action::UserActivated, &["active"], 1),
        ] {
            let response = take(&server, &ctx, &editor, user.id, step).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{step}");
            let answer = response.json::<Value>();
            assert_eq!(answer["active"], json!(active));
            assert_eq!(answer["roles"], json!(["writer"]));
            // The token from before the deactivation, on both sides of the
            // activation.
            assert_eq!(session_status(&server, &ctx, &user).await, 401, "{step}");

            let now = stored(&ctx, user.id).await;
            assert_eq!((now.active, now.token_version), (active, token_version));
            assert_eq!(now.updated_by, Some(editor.id));
            let (revisions, entries) = history(&ctx, user.id).await;
            // Two entries for each revision: the save's and the action's.
            assert_eq!(entries.len(), 2 * revisions.len(), "{step}");
            let revision = &revisions[revisions.len() - 1];
            assert_eq!(revision.reason, Reason::Update.as_str());
            assert_eq!(revision.snapshot["active"], json!(active));
            assert_eq!(revision.created_at, now.updated_at);
            let last = &entries[entries.len() - 2..];
            assert_state_entries(last, revision, action, changed, &editor, &response);

            // Asked again, it answers the same and writes nothing.
            let before = totals(&ctx).await;
            let again = take(&server, &ctx, &editor, user.id, step).await;
            assert_eq!(again.status_code(), StatusCode::OK, "{step}");
            assert_eq!(again.json::<Value>(), answer);
            assert_eq!(totals(&ctx).await, before);
            assert_eq!(stored(&ctx, user.id).await, now);
        }
        // A new sign-in holds.
        let user = stored(&ctx, user.id).await;
        assert_eq!(session_status(&server, &ctx, &user).await, 200);

        // The next edit lists its own change only: the revisions know the
        // state.
        let body = json!({
            "name": "Új Név",
            "email": user.email,
            "roles": ["writer"],
            "extra_permissions": [],
        });
        take(&server, &ctx, &editor, user.id, "deactivate").await;
        let path = format!("/api/admin/users/{}", user.id);
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (_, entries) = history(&ctx, user.id).await;
        assert_eq!(
            entries[entries.len() - 1].details,
            Some(json!({ CHANGED_FIELDS_KEY: ["name"] }))
        );
    })
    .await;
}

#[tokio::test]
async fn each_guard_is_a_403_of_its_own_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let off = account_with(&ctx, "volt@example.test", &[Role::Admin], &[], |row| {
            row.active = ActiveValue::Set(false);
        })
        .await;
        // Every permission is not the role.
        let everything = granted(&ctx, "minden@example.test", &Permission::ALL).await;
        let (own, admin_account) = ("user.own_state", "user.admin_account");
        let before = totals(&ctx).await;
        for (actor, target, step, code) in [
            (&admin, &admin, "deactivate", own),
            (&admin, &admin, "activate", own),
            (&everything, &everything, "deactivate", own),
            (&everything, &admin, "deactivate", admin_account),
            (&everything, &off, "activate", admin_account),
        ] {
            assert_envelope(
                &take(&server, &ctx, actor, target.id, step).await,
                StatusCode::FORBIDDEN,
                code,
                &Value::Null,
                &json!({}),
                &format!("{:?} {step} {:?}", actor.email, target.email),
            );
            if step == "deactivate" {
                let body = json!({"ids": [target.id]});
                let response = send(&server, &ctx, &Method::POST, BULK, actor, &body).await;
                let refused = (target.id, Some(code.to_owned()));
                assert_eq!(refusals(&response), [refused]);
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused step writes nothing");
        for account in [&admin, &off, &everything] {
            assert_eq!(stored(&ctx, account.id).await, *account);
        }

        // An admin may, also with an admin, while another one is left.
        for (target, step) in [
            (&off, "activate"),
            (&off, "deactivate"),
            (&everything, "deactivate"),
        ] {
            let response = take(&server, &ctx, &admin, target.id, step).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{step}");
        }
    })
    .await;
}

#[tokio::test]
async fn of_two_admins_who_deactivate_each_other_one_stays() {
    // Both requests pass every other guard, and wait for the lock of the last
    // admin's, which a third transaction holds until they do.
    with_server(|server, ctx| async move {
        let one = account_with(&ctx, "egy@example.test", &[Role::Admin], &[], |_| {}).await;
        let two = account_with(&ctx, "ketto@example.test", &[Role::Admin], &[], |_| {}).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, one, two) = (&server, &ctx, &one, &two);
            async move {
                let lock = pool.begin().await.expect("begin");
                roles::Entity::find_by_id(Role::Admin.id())
                    .lock(LockType::NoKeyUpdate)
                    .one(&lock)
                    .await
                    .expect("lock the role");
                let release = async {
                    until_waiting(&pool, 2).await;
                    lock.commit().await.expect("release the role");
                };
                let (first, second, ()) = tokio::join!(
                    take(server, ctx, one, two.id, "deactivate"),
                    take(server, ctx, two, one.id, "deactivate"),
                    release
                );
                let (done, refused) = if first.status_code() == StatusCode::OK {
                    (first, second)
                } else {
                    (second, first)
                };
                assert_eq!(done.status_code(), StatusCode::OK);
                assert_envelope(
                    &refused,
                    StatusCode::FORBIDDEN,
                    "user.last_admin",
                    &Value::Null,
                    &json!({}),
                    "the second",
                );
                let left = [stored(ctx, one.id).await, stored(ctx, two.id).await];
                assert_eq!(left.iter().filter(|admin| admin.active).count(), 1);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn two_deactivations_of_one_account_at_once_record_one_change() {
    // Both requests are based on the same version and wait for the account's
    // lock, which a third transaction holds until they do. The one that gets
    // it second finds the account saved by the first one: it is refused as
    // `409 record_changed` (ADR 0064 §3), writes nothing and leaves the token
    // version.
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let user = granted(&ctx, "anna@example.test", &[]).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, editor, user) = (&server, &ctx, &editor, &user);
            async move {
                let lock = pool.begin().await.expect("begin");
                users::Entity::find_by_id(user.id)
                    .lock(LockType::NoKeyUpdate)
                    .one(&lock)
                    .await
                    .expect("lock the account");
                let release = async {
                    until_waiting(&pool, 2).await;
                    lock.commit().await.expect("release the account");
                };
                let (first, second, ()) = tokio::join!(
                    take(server, ctx, editor, user.id, "deactivate"),
                    take(server, ctx, editor, user.id, "deactivate"),
                    release
                );
                let (saved, refused) = if first.status_code() == StatusCode::OK {
                    (first, second)
                } else {
                    (second, first)
                };
                assert_eq!(saved.status_code(), StatusCode::OK);
                assert_eq!(saved.json::<Value>()["active"], json!(false));
                assert_envelope(
                    &refused,
                    StatusCode::CONFLICT,
                    "record_changed",
                    &Value::Null,
                    &json!({}),
                    "the second",
                );
            }
        })
        .await;
        let now = stored(&ctx, user.id).await;
        assert_eq!((now.active, now.token_version), (false, 1));
        let (revisions, entries) = history(&ctx, user.id).await;
        assert_eq!((revisions.len(), entries.len()), (1, 2));
        let actions: Vec<_> = entries.iter().map(activity_log::Model::action).collect();
        assert_eq!(actions, [Ok(Action::Update), Ok(Action::UserDeactivated)]);
    })
    .await;
}

#[tokio::test]
async fn a_deactivation_reads_the_roles_that_a_save_holding_the_account_commits() {
    // A save that gives the account the admin role holds the account's lock,
    // as the user editor's does. The deactivation of an editor without the
    // role waits for it, and its guard then reads the role it refuses.
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let user = granted(&ctx, "anna@example.test", &[]).await;
        let before = totals(&ctx).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, editor, user) = (&server, &ctx, &editor, &user);
            async move {
                let save = pool.begin().await.expect("begin");
                users::Entity::find_by_id(user.id)
                    .lock(LockType::NoKeyUpdate)
                    .one(&save)
                    .await
                    .expect("lock the account");
                user_roles::ActiveModel {
                    user_id: ActiveValue::Set(user.id),
                    role_id: ActiveValue::Set(Role::Admin.id()),
                }
                .insert(&save)
                .await
                .expect("give the admin role");
                let commit = async {
                    until_waiting(&pool, 1).await;
                    save.commit().await.expect("commit the save");
                };
                let (response, ()) =
                    tokio::join!(take(server, ctx, editor, user.id, "deactivate"), commit);
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    "user.admin_account",
                    &Value::Null,
                    &json!({}),
                    "a deactivation after the admin role",
                );
            }
        })
        .await;
        let now = stored(&ctx, user.id).await;
        assert_eq!((now.active, now.token_version), (true, user.token_version));
        assert_eq!(totals(&ctx).await, before, "a refused step writes nothing");
    })
    .await;
}

#[tokio::test]
async fn the_bulk_route_deactivates_what_it_may_and_its_entries_share_the_request_id() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let anna = granted(&ctx, "anna@example.test", &[]).await;
        let bela = granted(&ctx, "bela@example.test", &[]).await;
        let trashed = granted(&ctx, "lomtar@example.test", &[]).await;
        write(
            &ctx,
            &format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ),
        )
        .await;
        // In this order, with one named twice.
        let ids = [
            bela.id, editor.id, admin.id, anna.id, trashed.id, 999_999, bela.id,
        ];
        let response = bulk(&server, &ctx, &editor, &ids).await;
        let codes = [
            None,
            Some("user.own_state"),
            Some("user.admin_account"),
            None,
            Some("not_found"),
            Some("not_found"),
            None,
        ];
        let expected = ids
            .into_iter()
            .zip(codes.map(|code| code.map(str::to_owned)));
        assert_eq!(refusals(&response), expected.collect::<Vec<_>>());

        // Each account deactivated once, with its two entries, all of them
        // with the one request id.
        for user in [&anna, &bela] {
            assert!(!stored(&ctx, user.id).await.active);
            assert_eq!(session_status(&server, &ctx, user).await, 401);
            let (revisions, entries) = history(&ctx, user.id).await;
            assert_eq!(revisions.len(), 1);
            let (revision, deactivated) = (&revisions[0], Action::UserDeactivated);
            let changed = &EVERY_FIELD;
            assert_state_entries(&entries, revision, deactivated, changed, &editor, &response);
        }
        let written = activity_log::Entity::find().all(&ctx.db).await;
        assert_eq!(written.expect("the log").len(), 4);
        for user in [&editor, &admin] {
            assert_eq!(stored(&ctx, user.id).await, *user);
        }
    })
    .await;
}

#[tokio::test]
async fn an_account_that_is_not_live_is_not_found_and_a_bulk_body_is_one_to_a_hundred_ids() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let trashed = granted(&ctx, "lomtar@example.test", &[]).await.id;
        let anonymised = granted(&ctx, "torolt@example.test", &[]).await.id;
        for sql in [
            format!("UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
            format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP, anonymised_at = \
                 CURRENT_TIMESTAMP, email = NULL, active = false WHERE id = {anonymised}"
            ),
        ] {
            write(&ctx, &sql).await;
        }
        let before = totals(&ctx).await;
        let (trashed, anonymised) = (trashed.to_string(), anonymised.to_string());
        for id in [&trashed, &anonymised, "999999", "0", "abc", "%FF"] {
            for step in ["deactivate", "activate"] {
                let path = format!("/api/admin/users/{id}/{step}");
                assert_envelope(
                    &send(&server, &ctx, &Method::POST, &path, &editor, &json!({})).await,
                    StatusCode::NOT_FOUND,
                    "not_found",
                    &Value::Null,
                    &json!({}),
                    &path,
                );
            }
        }
        for body in [
            String::new(),
            "not JSON".to_owned(),
            json!({}).to_string(),
            json!({"ids": []}).to_string(),
            json!({"ids": ["1"]}).to_string(),
            json!({"ids": vec![999_999; 101]}).to_string(),
            json!({"ids": [999_999], "active": true}).to_string(),
        ] {
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::POST,
                    BULK,
                    Some(&editor),
                    body.clone(),
                )
                .await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
                &json!({}),
                &body,
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused step writes nothing");
    })
    .await;
}
