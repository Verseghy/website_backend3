//! `DELETE /api/admin/users/{id}` and `POST /api/admin/users/{id}/restore`,
//! with the bulk steps of the list, `POST /api/admin/users/delete` and
//! `.../restore`: the account trash (parity RBAC-02, NEW-05; ADR 0006 §2, §7;
//! ADR 0007 §5, §6; ADR 0011 §3, §6, §8; ADR 0056).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s, with the record route that still answers a
//! trashed account. The rest is the accounts' own: a delete ends the
//! account's sessions, and a restore brings back the state it had, never the
//! sessions; each guard of ADR 0007 §6 refuses with its own code and writes
//! nothing: a `403` of the single step, and the same code for the record in
//! the `200` of a bulk or global step (ADR 0056 §2); of two admins who delete
//! each other at the same moment, one stays; the list of the trash shows
//! when and by whom, under the list's other filters and its paging, and
//! neither it nor the global trash shows an anonymised account, which no
//! restore and no second permanent delete reaches (the permanent delete, the
//! anonymisation, has its own tests in `admin_users_anonymise.rs`); and the
//! account that holds every permission but `edit users` may take none of
//! these steps (ADR 0007 §5). Every account is invented.

use axum::http::{Method, StatusCode, header::COOKIE};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::Action,
        authz::{Permission, Role},
        users::UserRevision,
    },
    models::{activity_log, roles, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{EntityTrait, QuerySelect, TransactionTrait, sea_query::LockType};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, write},
    admin_media_upload::session_cookie,
    admin_users_write::{history, stored, totals},
};
use crate::support::{
    admin_probe::account_with,
    concurrent::{until_waiting, with_second_pool},
    stale_save::version_request,
    trash::{GLOBAL_TRASH, assert_delete_and_restore_routes, bulk_step, call, post_json},
    with_server,
};

/// The accounts' list, below which every route of the trash is.
const LIST: &str = "/api/admin/users";

/// Takes `step` of account `id` as `user`: `delete` or `restore`, the trash
/// steps, which state no version (ADR 0064 §4), or `deactivate`, a single
/// state step, based on the version that the account has when it is sent, as
/// the admin does with an account that nobody else saved meanwhile.
async fn step(
    server: &TestServer,
    ctx: &AppContext,
    step: &str,
    user: &User,
    id: i64,
) -> TestResponse {
    let record = format!("{LIST}/{id}");
    match step {
        "delete" => call(server, ctx, Method::DELETE, &record, Some(user)).await,
        "restore" => {
            let path = format!("{record}/restore");
            call(server, ctx, Method::POST, &path, Some(user)).await
        }
        step => {
            let body = version_request(&ctx.db, "users", id).await;
            post_json(server, ctx, &format!("{record}/{step}"), user, &body).await
        }
    }
}

/// Takes `step` of account `id` as `user`, which must answer `200`, and
/// returns the answer's account.
async fn done(server: &TestServer, ctx: &AppContext, name: &str, user: &User, id: i64) -> Value {
    let response = step(server, ctx, name, user, id).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{name} {id}");
    response.json::<Value>()
}

/// Creates an account through the API as `user`, so that it has its revision
/// 1, and returns the stored row.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, email: &str) -> User {
    let body = json!({"name": "Próba Anna", "email": email});
    let response = post_json(server, ctx, LIST, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    stored(ctx, response.json::<Value>()["id"].as_i64().expect("an id")).await
}

/// The status of `/auth/me` for a session that is as old as `user` was read.
async fn session_status(server: &TestServer, ctx: &AppContext, user: &User) -> StatusCode {
    server
        .get("/api/admin/auth/me")
        .add_header(COOKIE, session_cookie(ctx, user))
        .await
        .status_code()
}

/// The refusals of a bulk answer: each record's id with its error code, or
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

/// Asserts, for each case, the ids in order and the total of the page of the
/// trash that `user` lists with the case's query beside `trashed=true`.
///
/// - `cases`: each query with the ids that its page holds and the total.
async fn assert_trash_pages(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    cases: &[(&str, Vec<i64>, u64)],
) {
    for (query, expected, total) in cases {
        let path = format!("{LIST}?trashed=true&{query}");
        let page = listed(server, ctx, &path, user).await;
        assert_eq!(
            (ids(&page), &page["total"]),
            (expected.clone(), &json!(total)),
            "{query}"
        );
    }
}

#[tokio::test]
async fn the_account_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let user = create(&server, &ctx, &editor, "anna@example.test").await;
        // The record route still answers a trashed account (ADR 0006 §7).
        let trashed_record = StatusCode::OK;
        assert_delete_and_restore_routes::<UserRevision>(
            &server,
            &ctx,
            LIST,
            &editor,
            user.id,
            trashed_record,
        )
        .await;
        // Brought back as active as it was.
        assert!(stored(&ctx, user.id).await.active);
    })
    .await;
}

#[tokio::test]
async fn a_delete_ends_the_sessions_and_a_restore_brings_back_the_state_but_not_them() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let user = create(&server, &ctx, &editor, "anna@example.test").await;
        assert_eq!(session_status(&server, &ctx, &user).await, StatusCode::OK);

        let deleted = done(&server, &ctx, "delete", &editor, user.id).await;
        assert_eq!(deleted["active"], json!(false));
        assert!(deleted["deleted_at"].is_string(), "{deleted}");
        assert_eq!(deleted.get("deleted"), None, "only the trash list has it");
        assert_eq!(session_status(&server, &ctx, &user).await, 401);
        // One entry, `delete`, beside the create's: no revision, and no
        // `user_deactivated` (ADR 0011 §4, §5).
        let (revisions, entries) = history(&ctx, user.id).await;
        assert_eq!(revisions.len(), 1);
        let actions: Vec<_> = entries.iter().map(activity_log::Model::action).collect();
        assert_eq!(actions, [Ok(Action::Create), Ok(Action::Delete)]);

        let restored = done(&server, &ctx, "restore", &editor, user.id).await;
        assert_eq!(
            (&restored["active"], &restored["deleted_at"]),
            (&json!(true), &Value::Null)
        );
        // The token from before the delete stays refused; a new sign-in holds.
        assert_eq!(session_status(&server, &ctx, &user).await, 401);
        let now = stored(&ctx, user.id).await;
        assert_eq!(now.token_version, user.token_version + 1);
        assert_eq!(session_status(&server, &ctx, &now).await, StatusCode::OK);

        // A deactivated account comes back deactivated.
        done(&server, &ctx, "deactivate", &editor, user.id).await;
        done(&server, &ctx, "delete", &editor, user.id).await;
        let restored = done(&server, &ctx, "restore", &editor, user.id).await;
        assert_eq!(restored["active"], json!(false));
        assert!(!stored(&ctx, user.id).await.active);
    })
    .await;
}

#[tokio::test]
async fn each_guard_is_a_403_of_its_own_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let other = account_with(&ctx, "admin2@example.test", &[Role::Admin], &[], |_| {}).await;
        let gone = account_with(&ctx, "volt@example.test", &[Role::Admin], &[], |_| {}).await;
        done(&server, &ctx, "delete", &admin, gone.id).await;
        // Every permission is not the role.
        let everything = granted(&ctx, "minden@example.test", &Permission::ALL).await;
        let (own, admin_account) = ("user.own_state", "user.admin_account");
        let before = totals(&ctx).await;
        for (actor, target, name, code) in [
            (&admin, &admin, "delete", own),
            (&everything, &everything, "delete", own),
            (&everything, &other, "delete", admin_account),
            (&everything, &gone, "restore", admin_account),
        ] {
            let case = format!("{:?} {name} {:?}", actor.email, target.email);
            let response = step(&server, &ctx, name, actor, target.id).await;
            assert_envelope(
                &response,
                StatusCode::FORBIDDEN,
                code,
                &Value::Null,
                &json!({}),
                &case,
            );
            // The list's selected rows, and for a restore the global trash.
            let body = json!({"ids": [target.id]});
            let bulk = post_json(&server, &ctx, &format!("{LIST}/{name}"), actor, &body).await;
            assert_eq!(
                refusals(&bulk),
                [(target.id, Some(code.to_owned()))],
                "{case}"
            );
            if name == "restore" {
                let body = json!({"records": [{"resource": "users", "id": target.id}]});
                let global = bulk_step(&server, &ctx, "restore", actor, &body).await;
                assert_eq!(refusals(&global), [(target.id, Some(code.to_owned()))]);
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused step writes nothing");
        for account in [&admin, &other, &everything] {
            assert_eq!(stored(&ctx, account.id).await, *account);
        }

        // An admin may, also with an admin, while another one is left.
        done(&server, &ctx, "restore", &admin, gone.id).await;
        done(&server, &ctx, "delete", &admin, other.id).await;
        done(&server, &ctx, "delete", &admin, everything.id).await;
        // A deactivated admin goes too.
        done(&server, &ctx, "deactivate", &admin, gone.id).await;
        done(&server, &ctx, "delete", &admin, gone.id).await;
    })
    .await;
}

#[tokio::test]
async fn of_two_admins_who_delete_each_other_one_stays() {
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
                    step(server, ctx, "delete", one, two.id),
                    step(server, ctx, "delete", two, one.id),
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
                let live = left.iter().filter(|admin| admin.deleted_at.is_none());
                assert_eq!(live.filter(|admin| admin.active).count(), 1);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_trash_lists_who_deleted_each_account_and_never_an_anonymised_one() {
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let anna = account_with(&ctx, "anna@example.test", &[Role::Writer], &[], |_| {}).await;
        let bela = account_with(&ctx, "bela@example.test", &[], &[], |_| {}).await;
        let anonymised = account_with(&ctx, "torolt@example.test", &[], &[], |_| {}).await;
        for user in [&anna, &bela, &anonymised] {
            done(&server, &ctx, "delete", &editor, user.id).await;
        }
        write(
            &ctx,
            &format!(
                "UPDATE users SET email = NULL, anonymised_at = CURRENT_TIMESTAMP WHERE id = {}",
                anonymised.id
            ),
        )
        .await;

        // The trash filter, with the list's own filters beside it; the two
        // share their name, so by id.
        let in_trash = format!("{LIST}?trashed=true&sort=id&order=ASC");
        let trash = listed(&server, &ctx, &in_trash, &editor).await;
        assert_eq!(
            (trash["total"].clone(), ids(&trash)),
            (json!(2), vec![anna.id, bela.id])
        );
        let row = &trash["data"][0];
        assert_eq!(row["email"], json!("anna@example.test"));
        assert_eq!(row["roles"], json!(["writer"]));
        assert_eq!(row["active"], json!(false));
        assert_eq!(
            row["deleted"]["by"],
            json!({"kind": "user", "name": editor.name, "active": true})
        );
        assert_eq!(row["deleted"]["at"], row["deleted_at"]);
        // The list's own filters and its paging hold in the trash too
        // (recipe 13 step 6). No total counts the anonymised account, and an
        // id list (ra-core's `getMany`) that names it finds only the other.
        let named = format!("id={}&id={}", anonymised.id, anna.id);
        let cases = [
            ("role=writer", vec![anna.id], 1),
            ("q=bela", vec![bela.id], 1),
            ("sort=id&order=DESC&perPage=10", vec![bela.id, anna.id], 2),
            ("sort=id&order=DESC&perPage=10&page=2", vec![], 2),
            (named.as_str(), vec![anna.id], 1),
        ];
        assert_trash_pages(&server, &ctx, &editor, &cases).await;
        // The live list shows neither, nor any member of the trash.
        let live = listed(&server, &ctx, LIST, &editor).await;
        assert_eq!(ids(&live), [admin.id, editor.id]);
        assert_eq!(live["data"][0].get("deleted"), None);

        // The global trash shows the two, without a label (ADR 0011 §5).
        let global = listed(
            &server,
            &ctx,
            &format!("{GLOBAL_TRASH}?resource=users"),
            &admin,
        )
        .await;
        assert_eq!(global["total"], json!(2));
        for record in global["data"].as_array().expect("the rows") {
            assert_eq!(
                (&record["resource"], &record["label"]),
                (&json!("users"), &Value::Null)
            );
            assert_ne!(record["id"], json!(anonymised.id));
        }

        // No restore reaches the anonymised account, and no second permanent
        // delete: neither its own route nor the global trash finds it.
        let before = totals(&ctx).await;
        let refused = step(&server, &ctx, "restore", &admin, anonymised.id).await;
        assert_envelope(
            &refused,
            StatusCode::NOT_FOUND,
            "not_found",
            &Value::Null,
            &json!({}),
            "restore",
        );
        let body = json!({"ids": [anonymised.id]});
        let bulk = post_json(&server, &ctx, &format!("{LIST}/restore"), &admin, &body).await;
        assert_eq!(
            refusals(&bulk),
            [(anonymised.id, Some("not_found".to_owned()))]
        );
        let purge = format!("{LIST}/{}/purge", anonymised.id);
        let again = call(&server, &ctx, Method::POST, &purge, Some(&admin)).await;
        assert_eq!(again.status_code(), StatusCode::NOT_FOUND);
        let not_found = Some("not_found".to_owned());
        for (id, name, refusal) in [
            (anonymised.id, "restore", not_found.clone()),
            (anonymised.id, "purge", not_found.clone()),
            (anna.id, "restore", None),
            // Only an account in the trash is anonymised, never a live one.
            (anna.id, "purge", not_found.clone()),
        ] {
            let body = json!({"records": [{"resource": "users", "id": id}]});
            let answer = bulk_step(&server, &ctx, name, &admin, &body).await;
            assert_eq!(refusals(&answer), [(id, refusal)], "{name} {id}");
        }
        // Only Anna's global restore went through: one `restore` entry.
        let [accounts, revisions, entries] = before;
        assert_eq!(totals(&ctx).await, [accounts, revisions, entries + 1]);
        assert!(stored(&ctx, anna.id).await.deleted_at.is_none());
        let trash = listed(&server, &ctx, &in_trash, &editor).await;
        assert_eq!(ids(&trash), [bela.id]);
    })
    .await;
}

#[tokio::test]
async fn every_permission_but_edit_users_takes_no_step_of_the_trash() {
    // ADR 0007 §5: the user editor's writes are `edit users`'s alone; the
    // matrix (`super::authz_matrix`) checks every route, this one the trash's
    // in its own words, with a record for each step to act on.
    with_server(|server, ctx| async move {
        let editor = granted(&ctx, "szerk@example.test", &[Permission::EditUsers]).await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        let everything_else = granted(&ctx, "minden@example.test", &others).await;
        let live = account_with(&ctx, "elo@example.test", &[], &[], |_| {}).await;
        let trashed = account_with(&ctx, "lomtar@example.test", &[], &[], |_| {}).await;
        done(&server, &ctx, "delete", &editor, trashed.id).await;
        let before = totals(&ctx).await;
        let forbidden = |response: TestResponse, case: &str| {
            assert_envelope(
                &response,
                StatusCode::FORBIDDEN,
                "forbidden",
                &Value::Null,
                &json!({}),
                case,
            );
        };
        let user = &everything_else;
        forbidden(step(&server, &ctx, "delete", user, live.id).await, "delete");
        forbidden(
            step(&server, &ctx, "restore", user, trashed.id).await,
            "restore",
        );
        let path = format!("{LIST}/delete");
        forbidden(
            post_json(&server, &ctx, &path, user, &json!({"ids": [live.id]})).await,
            &path,
        );
        let path = format!("{LIST}/restore");
        forbidden(
            post_json(&server, &ctx, &path, user, &json!({"ids": [trashed.id]})).await,
            &path,
        );
        let path = format!("{LIST}?trashed=true");
        forbidden(
            call(&server, &ctx, Method::GET, &path, Some(user)).await,
            &path,
        );
        // The global trash lists it (`view logs`) and refuses its restore.
        let body = json!({"records": [{"resource": "users", "id": trashed.id}]});
        let global = bulk_step(&server, &ctx, "restore", user, &body).await;
        assert_eq!(
            refusals(&global),
            [(trashed.id, Some("forbidden".to_owned()))]
        );
        assert_eq!(totals(&ctx).await, before, "a refused step writes nothing");
    })
    .await;
}
