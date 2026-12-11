//! `GET /api/admin/users/{id}/sign-in-lock` and
//! `POST /api/admin/users/{id}/unlock`, „Zárolás feloldása” (parity AUTH-03;
//! ADR 0006 §5, ADR 0007 §4-§6, ADR 0011 §4, §5, ADR 0023 §3).
//!
//! The read answers when the lock that failed sign-ins put on a live
//! account's e-mail address ends, or `null`, as the app clock and the sign-in
//! rules say. The unlock ends it: the account signs in at once, with the
//! right password, and an `account_unlocked` entry names the account manager
//! and their client address. Nothing else changes: the account's row, its
//! revisions and sessions, the other accounts' locks, and the failures of the
//! client that the sign-ins came from, which still refuse every sign-in from
//! there while its window is full. An account without a running lock is
//! answered the same: its failures, if any, are forgotten too, and the entry
//! is written, as for every unlock (ADR 0050 §4).
//!
//! The unlock states no version and moves none (ADR 0064 §1, §4): it is an
//! account event that writes no column of the account, like a draft's new
//! preview link (ADR 0068), so the account's page takes its next step with
//! the version that it read before the click.
//!
//! Who may: `edit users`, for any live account, deactivated ones included,
//! but never for one's own (`403 user.own_unlock`, an admin included,
//! ADR 0071 §1), for an account with the `admin` role only with that role
//! (`403 user.admin_unlock`, ADR 0007 §6), and only for an account none of
//! whose permissions, from its roles and its extra grants, the account
//! manager lacks (`403 user.more_rights_unlock`, ADR 0071 §2). A refusal
//! writes nothing, and the lock still runs.
//!
//! Every account and password is invented, and the client addresses come
//! from the documentation ranges of RFC 5737.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::auth::sign_in_rules,
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
        throttle::ThrottleKey,
    },
    models::{
        activity_log, login_throttle, login_throttle_accounts, login_throttle_addresses, revisions,
        users::{self, Model as User},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue, EntityTrait, PaginatorTrait, QueryOrder, TransactionTrait};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, send_raw, write},
    admin_reset_link::stored,
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    stale_save::NO_RECORD_VERSION,
    with_server_at,
};

/// The password of every account that signs in below.
const PASSWORD: &str = "helyes jelszó 2026";
/// A password that no account below has.
const WRONG: &str = "rossz jelszó";
/// The client of the failed sign-ins, as the router names it.
const CLIENT: &str = "203.0.113.9";
/// Another client, from which the account signs in.
const OTHER_CLIENT: &str = "203.0.113.10";
/// The account manager's client.
const MANAGER_CLIENT: &str = "198.51.100.7";

/// The app clock's instant throughout, so that no lock ends by itself.
fn instant() -> DateTime<Utc> {
    "2026-12-10T08:00:00Z".parse().expect("RFC 3339")
}

/// The answer that a lock ending at `until` reads as.
fn locked_until(until: DateTime<Utc>) -> Value {
    json!({ "locked_until": until })
}

/// The answer of an account that is not locked.
fn unlocked() -> Value {
    json!({ "locked_until": null })
}

/// Sends `method` to the lock route `path` of the account `id` as `user`, or
/// without a session, from [`MANAGER_CLIENT`], as the admin does: without a
/// body, and with the admin's `Origin`.
async fn send(
    server: &TestServer,
    ctx: &AppContext,
    method: Method,
    path: &str,
    user: Option<&User>,
    id: impl std::fmt::Display,
) -> TestResponse {
    let mut request = server
        .method(method, &format!("/api/admin/users/{id}/{path}"))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", MANAGER_CLIENT);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    request.await
}

/// `GET /api/admin/users/{id}/sign-in-lock` as `user`.
async fn read(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    id: impl std::fmt::Display,
) -> TestResponse {
    send(server, ctx, Method::GET, "sign-in-lock", user, id).await
}

/// `POST /api/admin/users/{id}/unlock` as `user`.
async fn unlock(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    id: impl std::fmt::Display,
) -> TestResponse {
    send(server, ctx, Method::POST, "unlock", user, id).await
}

/// Asserts a `200` lock answer `expected`, `no-store`.
fn assert_lock(response: &TestResponse, expected: &Value, case: &str) {
    assert_eq!(response.status_code(), StatusCode::OK, "{case}");
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    assert_eq!(&response.json::<Value>(), expected, "{case}");
}

/// A sign-in of `email` with `password` from `client`.
async fn sign_in(server: &TestServer, client: &str, email: &str, password: &str) -> TestResponse {
    server
        .post("/api/admin/auth/login")
        .add_header("x-forwarded-for", client)
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// A live, active account with `email`, [`PASSWORD`] and `roles`.
async fn with_password(ctx: &AppContext, email: &str, roles: &[Role]) -> User {
    with_password_and_grants(ctx, email, roles, &[]).await
}

/// A live, active account with `email`, [`PASSWORD`], `roles` and the extra
/// grants `extra`.
async fn with_password_and_grants(
    ctx: &AppContext,
    email: &str,
    roles: &[Role],
    extra: &[Permission],
) -> User {
    let hash = users::hash_password(PASSWORD).expect("hash");
    account_with(ctx, email, roles, extra, |user| {
        user.password_hash = ActiveValue::Set(Some(hash));
    })
    .await
}

/// An account manager who holds every permission of a writer: the `writer`
/// role and `edit users`, so a writer's lock is theirs to clear (ADR 0071 §2).
async fn writer_manager(ctx: &AppContext) -> User {
    let extra = [Permission::EditUsers];
    account_with(ctx, "kezelo@example.test", &[Role::Writer], &extra, |_| {}).await
}

/// Counts `count` failures of `email` at [`instant`] from `client`, without
/// a request, so that no password is hashed.
async fn fail(ctx: &AppContext, email: &str, client: &str, count: u32) {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let client = Some(client.parse().expect("an address"));
    let txn = ctx.db.begin().await.expect("begin");
    for _ in 0..count {
        let key = ThrottleKey::email(email);
        login_throttle::record_failure(&txn, throttle, instant(), &key, client)
            .await
            .expect("write")
            .expect("not locked");
    }
    txn.commit().await.expect("commit");
}

/// Every activity entry of `action`, oldest first.
async fn entries_of(ctx: &AppContext, action: Action) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the activity log")
        .into_iter()
        .filter(|entry| entry.action() == Ok(action))
        .collect()
}

/// The stored counters and the stored client failures.
async fn throttle_rows(
    ctx: &AppContext,
) -> (
    Vec<login_throttle_accounts::Model>,
    Vec<login_throttle_addresses::Model>,
) {
    let accounts = login_throttle_accounts::Entity::find().all(&ctx.db).await;
    let addresses = login_throttle_addresses::Entity::find().all(&ctx.db).await;
    (
        accounts.expect("read the counters"),
        addresses.expect("read the clients"),
    )
}

#[tokio::test]
async fn an_unlock_lets_the_account_sign_in_at_once() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        // A writer's lock: the manager holds every permission of the account.
        let manager = writer_manager(&ctx).await;
        let user = with_password(&ctx, "zarolt@example.test", &[Role::Writer]).await;
        assert_lock(
            &read(&server, &ctx, Some(&manager), user.id).await,
            &unlocked(),
            "fresh",
        );

        // Five failed sign-ins lock the address, and the right password is
        // refused too.
        for _ in 0..5 {
            let failed = sign_in(&server, CLIENT, "zarolt@example.test", WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        }
        let refused = sign_in(&server, CLIENT, "zarolt@example.test", PASSWORD).await;
        assert_eq!(refused.status_code(), StatusCode::TOO_MANY_REQUESTS);
        let until = instant() + TimeDelta::minutes(1);
        let response = read(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&response, &locked_until(until), "locked");

        let response = unlock(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&response, &unlocked(), "unlocked");
        let answered = read(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&answered, &unlocked(), "read again");

        // The entry names the manager, the account and the manager's client.
        let [entry] = &entries_of(&ctx, Action::AccountUnlocked).await[..] else {
            panic!("one account_unlocked entry");
        };
        assert_eq!(entry.actor(), Ok(Actor::User(manager.id)));
        assert_eq!(entry.entity_type.as_deref(), Some("users"));
        assert_eq!(entry.entity_id, Some(user.id));
        assert_eq!((entry.revision_id, entry.label.as_deref()), (None, None));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        let manager_client = MANAGER_CLIENT.parse().expect("an address");
        assert_eq!(entry.client_address(), Some(manager_client));

        // At once, from the same client: its five failures fill no window.
        let signed_in = sign_in(&server, CLIENT, "zarolt@example.test", PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn an_unlock_changes_nothing_else_and_leaves_the_client_s_window() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let manager = writer_manager(&ctx).await;
        let user = with_password(&ctx, "zarolt@example.test", &[Role::Writer]).await;
        let other = with_password(&ctx, "masik@example.test", &[]).await;
        // The account's five failures and fifteen of others from one client
        // fill its window of twenty (ADR 0023 §3).
        fail(&ctx, "zarolt@example.test", CLIENT, 5).await;
        fail(&ctx, "masik@example.test", CLIENT, 5).await;
        for number in 0..10 {
            fail(&ctx, &format!("{number}@example.test"), CLIENT, 1).await;
        }
        let before = stored(&ctx, user.id).await;
        let (counters, clients) = throttle_rows(&ctx).await;
        let revisions = revisions::Entity::find().count(&ctx.db).await;
        let revisions = revisions.expect("count the revisions");

        let response = unlock(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&response, &unlocked(), "unlocked");

        // The account's row and its revisions stay, and its sessions hold.
        assert_eq!(stored(&ctx, user.id).await, before);
        let after = revisions::Entity::find().count(&ctx.db).await;
        assert_eq!(after.expect("count the revisions"), revisions);
        // Only the account's own counter went; the client keeps its failures.
        let (counters_after, clients_after) = throttle_rows(&ctx).await;
        assert_eq!(counters_after.len(), counters.len() - 1);
        assert!(
            counters_after
                .iter()
                .all(|counter| counters.contains(counter))
        );
        assert_eq!(clients_after, clients);
        let until = instant() + TimeDelta::minutes(1);
        let other_lock = read(&server, &ctx, Some(&manager), other.id).await;
        assert_lock(&other_lock, &locked_until(until), "the other account");

        // So the account signs in from any other client, but not from the
        // one whose window is full, and the screen says so.
        let refused = sign_in(&server, CLIENT, "zarolt@example.test", PASSWORD).await;
        assert_eq!(refused.status_code(), StatusCode::TOO_MANY_REQUESTS);
        let signed_in = sign_in(&server, OTHER_CLIENT, "zarolt@example.test", PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn an_unlock_without_a_running_lock_forgets_the_failures_and_writes_its_entry() {
    // As when a lock runs out between the page's read and the click: the
    // answer is the same, the failures go, and the entry is written, so the
    // page's „Zárolás feloldva” and the history tell the truth.
    with_server_at(instant(), |server, ctx, clock| async move {
        let manager = writer_manager(&ctx).await;
        let user = with_password(&ctx, "zarolt@example.test", &[Role::Writer]).await;
        let response = unlock(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&response, &unlocked(), "no failures");
        assert_eq!(throttle_rows(&ctx).await, (vec![], vec![]));
        // Four failures lock nothing yet, and go all the same; the client
        // keeps them.
        fail(&ctx, "zarolt@example.test", CLIENT, 4).await;
        let (_, clients) = throttle_rows(&ctx).await;
        let response = unlock(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&response, &unlocked(), "four failures");
        assert_eq!(throttle_rows(&ctx).await, (vec![], clients));
        // A lock that has ended reads as none, and its failures go too.
        fail(&ctx, "zarolt@example.test", CLIENT, 5).await;
        clock.advance(TimeDelta::minutes(1));
        assert_lock(
            &read(&server, &ctx, Some(&manager), user.id).await,
            &unlocked(),
            "ended",
        );
        let response = unlock(&server, &ctx, Some(&manager), user.id).await;
        assert_lock(&response, &unlocked(), "ended");
        let (counters, _) = throttle_rows(&ctx).await;
        assert_eq!(counters, [], "the ended lock's failures are forgotten");
        // So one wrong password from another client locks nothing: it is the
        // first failure again, not the sixth.
        let failed = sign_in(&server, OTHER_CLIENT, "zarolt@example.test", WRONG).await;
        assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        let signed_in = sign_in(&server, OTHER_CLIENT, "zarolt@example.test", PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
        // Every unlock wrote its entry, with the manager as its actor.
        let entries = entries_of(&ctx, Action::AccountUnlocked).await;
        let made: Vec<_> = entries
            .iter()
            .map(|entry| (entry.actor().expect("an actor"), entry.entity_id))
            .collect();
        assert_eq!(made, [(Actor::User(manager.id), Some(user.id)); 3]);
    })
    .await;
}

/// The account `id`'s record as `user` reads it, `GET /api/admin/users/{id}`,
/// as the account's page holds it.
async fn account_page(server: &TestServer, ctx: &AppContext, user: &User, id: i64) -> Value {
    let path = format!("/api/admin/users/{id}");
    let response = send_raw(server, ctx, &Method::GET, &path, Some(user), String::new()).await;
    assert_eq!(response.status_code(), StatusCode::OK, "read {path}");
    response.json::<Value>()
}

#[tokio::test]
async fn an_unlock_moves_no_version_so_the_page_s_next_step_goes_through() {
    // The unlock is an account event that writes no column of the account
    // (ADR 0011 §4), so it states no version and moves none (ADR 0064 §1,
    // §4, as a draft's new preview link, ADR 0068). The account's page, which
    // read the account before the click, therefore takes its next step,
    // „Deaktiválás”, with the version that it read, and is not refused as a
    // stale one (`409 record_changed`).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let user = with_password(&ctx, "zarolt@example.test", &[]).await;
        fail(&ctx, "zarolt@example.test", CLIENT, 5).await;
        let page = account_page(&server, &ctx, &manager, user.id).await;
        assert!(page["version"].is_string(), "{page}");

        // A body is not read, so a version sent with it changes nothing
        // either: the unlock goes through whatever it states.
        let stale = json!({ "version": NO_RECORD_VERSION }).to_string();
        let path = format!("/api/admin/users/{}/unlock", user.id);
        let response = send_raw(&server, &ctx, &Method::POST, &path, Some(&manager), stale).await;
        assert_lock(&response, &unlocked(), "unlocked");
        assert_eq!(
            account_page(&server, &ctx, &manager, user.id).await,
            page,
            "the account answers as before, its version included"
        );

        let step = format!("/api/admin/users/{}/deactivate", user.id);
        let based_on = json!({ "version": page["version"] }).to_string();
        let response = send_raw(
            &server,
            &ctx,
            &Method::POST,
            &step,
            Some(&manager),
            based_on,
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK, "deactivated");
        let deactivated = response.json::<Value>();
        assert_eq!(deactivated["active"], json!(false));
        assert_ne!(deactivated["version"], page["version"]);
    })
    .await;
}

#[tokio::test]
async fn a_deactivated_account_s_and_another_admin_s_lock_may_be_cleared() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        // A deactivated account stays deactivated, and an admin clears
        // another admin's lock.
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let inactive = account_with(&ctx, "inaktiv@example.test", &[], &[], |user| {
            user.active = ActiveValue::Set(false);
        })
        .await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let other_admin =
            account_with(&ctx, "admin2@example.test", &[Role::Admin], &[], |_| {}).await;
        let locked = [
            (&manager, &inactive, "inaktiv@example.test"),
            (&admin, &other_admin, "admin2@example.test"),
            (&admin, &manager, "kezelo@example.test"),
        ];
        let until = instant() + TimeDelta::minutes(1);
        for (actor, user, email) in locked {
            fail(&ctx, email, CLIENT, 5).await;
            let response = read(&server, &ctx, Some(actor), user.id).await;
            assert_lock(&response, &locked_until(until), email);
            let before = stored(&ctx, user.id).await;
            let response = unlock(&server, &ctx, Some(actor), user.id).await;
            assert_lock(&response, &unlocked(), email);
            assert_eq!(stored(&ctx, user.id).await, before, "{email}");
        }
        let entries = entries_of(&ctx, Action::AccountUnlocked).await;
        let made: Vec<_> = entries
            .iter()
            .map(|entry| (entry.actor().expect("an actor"), entry.entity_id))
            .collect();
        let expected: Vec<_> = locked
            .iter()
            .map(|(actor, user, _)| (Actor::User(actor.id), Some(user.id)))
            .collect();
        assert_eq!(made, expected);
    })
    .await;
}

#[tokio::test]
async fn only_a_lock_of_an_account_with_no_more_rights_than_the_manager_is_cleared() {
    // ADR 0071 §2, with the comparison of the credentials (ADR 0062 §2): the
    // account manager holds every permission of the account, from its roles
    // and its extra grants together, wherever the manager's own come from.
    with_server_at(instant(), |server, ctx, _clock| async move {
        // A writer's permissions as extra grants, and `edit users`.
        let mut held = Role::Writer.permissions().to_vec();
        held.push(Permission::EditUsers);
        let manager = granted(&ctx, "kezelo@example.test", &held).await;
        // More rights: a role that also publishes, and an extra grant.
        let supervisor = with_password(&ctx, "fo@example.test", &[Role::Supervisor]).await;
        let logs =
            with_password_and_grants(&ctx, "naplo@example.test", &[], &[Permission::ViewLogs])
                .await;
        // As many, through a role, and fewer.
        let same = with_password_and_grants(
            &ctx,
            "tars@example.test",
            &[Role::Writer],
            &[Permission::EditUsers],
        )
        .await;
        let writer = with_password(&ctx, "iro@example.test", &[Role::Writer]).await;
        // Ten failures on each client, whose window takes twenty.
        for email in ["fo@example.test", "naplo@example.test"] {
            fail(&ctx, email, CLIENT, 5).await;
        }
        for email in ["tars@example.test", "iro@example.test"] {
            fail(&ctx, email, OTHER_CLIENT, 5).await;
        }
        let rows = throttle_rows(&ctx).await;
        let until = instant() + TimeDelta::minutes(1);

        let refused = [
            (&supervisor, "fo@example.test"),
            (&logs, "naplo@example.test"),
        ];
        for (user, email) in refused {
            let response = unlock(&server, &ctx, Some(&manager), user.id).await;
            let code = "user.more_rights_unlock";
            let status = StatusCode::FORBIDDEN;
            assert_envelope(&response, status, code, &Value::Null, &json!({}), email);
            // The manager still sees the lock, which still runs.
            let response = read(&server, &ctx, Some(&manager), user.id).await;
            assert_lock(&response, &locked_until(until), email);
        }
        // The refusals wrote nothing.
        assert_eq!(throttle_rows(&ctx).await, rows);
        let entries = activity_log::Entity::find().count(&ctx.db).await;
        assert_eq!(entries.expect("count the entries"), 0);
        for (_, email) in refused {
            let locked = sign_in(&server, OTHER_CLIENT, email, PASSWORD).await;
            assert_eq!(
                locked.status_code(),
                StatusCode::TOO_MANY_REQUESTS,
                "{email}"
            );
        }

        let cleared = [(&same, "tars@example.test"), (&writer, "iro@example.test")];
        for (user, email) in cleared {
            let response = unlock(&server, &ctx, Some(&manager), user.id).await;
            assert_lock(&response, &unlocked(), email);
            let signed_in = sign_in(&server, CLIENT, email, PASSWORD).await;
            assert_eq!(signed_in.status_code(), StatusCode::OK, "{email}");
        }
        let entries = entries_of(&ctx, Action::AccountUnlocked).await;
        let made: Vec<_> = entries
            .iter()
            .map(|entry| (entry.actor().expect("an actor"), entry.entity_id))
            .collect();
        let expected = cleared.map(|(user, _)| (Actor::User(manager.id), Some(user.id)));
        assert_eq!(made, expected);
    })
    .await;
}

#[tokio::test]
async fn every_refusal_writes_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        // Every permission at once is still not the `admin` role.
        let editor = granted(&ctx, "szerkeszto@example.test", &Permission::ALL).await;
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        let other = granted(&ctx, "mas@example.test", &everything_else).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let manager = granted(&ctx, "kezelo@example.test", &[Permission::EditUsers]).await;
        let trashed = granted(&ctx, "torolt@example.test", &[]).await;
        write(
            &ctx,
            &format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ),
        )
        .await;
        for email in [
            "admin@example.test",
            "mas@example.test",
            "torolt@example.test",
        ] {
            fail(&ctx, email, CLIENT, 5).await;
        }
        // From another client: a client's window takes twenty failures.
        for email in ["kezelo@example.test", "szerkeszto@example.test"] {
            fail(&ctx, email, OTHER_CLIENT, 5).await;
        }
        let rows = throttle_rows(&ctx).await;

        let cases = [
            (None, other.id.to_string(), 401, "unauthorized"),
            (Some(&other), other.id.to_string(), 403, "forbidden"),
            (Some(&other), admin.id.to_string(), 403, "forbidden"),
            (
                Some(&editor),
                admin.id.to_string(),
                403,
                "user.admin_unlock",
            ),
            // The role's guard answers before the permissions, of which an
            // admin has more too.
            (
                Some(&manager),
                admin.id.to_string(),
                403,
                "user.admin_unlock",
            ),
            // Then the account's permissions (ADR 0071 §2).
            (
                Some(&manager),
                other.id.to_string(),
                403,
                "user.more_rights_unlock",
            ),
            // Nobody clears their own lock, an admin included, and that
            // guard answers first.
            (
                Some(&manager),
                manager.id.to_string(),
                403,
                "user.own_unlock",
            ),
            (Some(&editor), editor.id.to_string(), 403, "user.own_unlock"),
            (Some(&admin), admin.id.to_string(), 403, "user.own_unlock"),
            (Some(&editor), trashed.id.to_string(), 404, "not_found"),
            (Some(&editor), i64::MAX.to_string(), 404, "not_found"),
            (Some(&editor), "0".to_owned(), 404, "not_found"),
            (Some(&editor), "anna".to_owned(), 404, "not_found"),
            (Some(&editor), "%FF".to_owned(), 404, "not_found"),
        ];
        for (user, id, status, code) in cases {
            let status = StatusCode::from_u16(status).expect("a status");
            let case = format!("{:?} for {id}", user.map(|user| &user.email));
            let response = unlock(&server, &ctx, user, &id).await;
            assert_envelope(&response, status, code, &Value::Null, &json!({}), &case);
            // The read refuses the same, but for the guards: an account
            // manager may see an admin's lock, and their own.
            if !code.starts_with("user.") {
                let response = read(&server, &ctx, user, &id).await;
                let case = format!("GET {case}");
                assert_envelope(&response, status, code, &Value::Null, &json!({}), &case);
            }
        }
        assert_eq!(throttle_rows(&ctx).await, rows);
        let entries = activity_log::Entity::find().count(&ctx.db).await;
        assert_eq!(entries.expect("count the entries"), 0);
        let until = instant() + TimeDelta::minutes(1);
        let response = read(&server, &ctx, Some(&manager), admin.id).await;
        assert_lock(&response, &locked_until(until), "the admin's lock");
        let response = read(&server, &ctx, Some(&manager), other.id).await;
        assert_lock(&response, &locked_until(until), "a lock of more rights");
        // One's own lock is shown, and still runs.
        let response = read(&server, &ctx, Some(&manager), manager.id).await;
        assert_lock(&response, &locked_until(until), "one's own lock");
        let response = read(&server, &ctx, Some(&admin), admin.id).await;
        assert_lock(&response, &locked_until(until), "an admin's own lock");
    })
    .await;
}
