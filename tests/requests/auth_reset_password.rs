//! `POST /api/admin/auth/reset-password` (parity AUTH-05, AUTH-09; ADR 0006
//! §2, §5, ADR 0011 §4, §5, ADR 0023 §3, ADR 0066).
//!
//! A reset link sets a new password once, without a session: it stores the
//! Argon2id hash, clears the forced change and the temporary password, ends
//! every session and writes `password_changed` with the account as its actor.
//! It signs nobody in, but it ends a lock that failed sign-ins put on the
//! account's address, so the new password works at once; a locked client
//! address still waits. A link is open or not at the instant its request came
//! in, also when the request then waits for a hash.
//!
//! Every link that cannot be used gives the same answer, changes nothing and
//! counts on the sign-in throttle, by the link and by the client address: an
//! unknown, used, expired or voided one, one whose account may not sign in,
//! and one whose issuer could not issue it any more. Its steps in the
//! database are the sign-ins': with no place free in time it answers
//! `503 server_busy` and counts nothing, and a step that has started runs to
//! its end after a disconnect, while one that has not started never runs.
//! Neither the token nor the password is ever logged, and a failure in the
//! database is logged by its kind and constraint, without the refused row
//! (`backend3::controllers::error`). Every account and password is invented,
//! and the client addresses come from the documentation range of RFC 5737.

use std::{num::NonZeroUsize, pin::pin, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{
        Method, Request, StatusCode,
        header::{CONTENT_TYPE, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    controllers::admin::{auth::sign_in_rules, routes::routes},
    domain::{
        activity::Actor,
        authz::{Permission, Role},
        credentials::reset_token_sha256,
        hashing_limits::retry_after_secs,
        password_hash::{PasswordHashKind, classify},
        session::SessionScope,
        throttle::ThrottleKey,
    },
    models::{
        activity_log, login_throttle, login_throttle_accounts, login_throttle_addresses, revisions,
        sign_in_connections::SignInConnections,
        users::{self, Model as User},
    },
};
use chrono::{TimeDelta, Utc};
use futures_util::future::poll_immediate;
use loco_rs::{app::AppContext, controller::AppRoutes, logger::LogLevel};
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, PaginatorTrait,
    Statement, TransactionTrait,
};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::timeout};

use super::{
    account::{disconnect_once, lock_account, until},
    admin_authors_write::{granted, request_id, write},
    admin_reset_link::{issue, links, stored, token_of},
    auth_busy_database::answer_without_a_second_place,
    auth_change_password::{
        CLIENT, EMAIL, LOGIN, NEW, PASSWORD, WRONG, assert_refused, entries, instant, me,
        while_no_connection_is_free, while_nothing_can_be_hashed,
    },
    auth_password_hashing::{HANG, held_hash, observable, one_permit, until_idle_after, written},
    auth_throttle::{login_samples, refuse_throttle_writes},
    error_log::failure_line,
    request_log::Log,
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    concurrent::{commit_once_one_waits, until_one_waits, until_waiting, with_second_pool},
    session_refresh::set_cookies,
    test_server, time_limit, with_app_at, with_server, with_server_at,
};

const RESET: &str = "/api/admin/auth/reset-password";
/// Another client than [`CLIENT`].
const OTHER_CLIENT: &str = "203.0.113.10";
/// The lookup of the link, the last statement of the first step, for
/// [`until_idle_after`].
const LOOKUP: &str = "SELECT%FROM \"password_reset_tokens\"%";

/// Sends `body` from the client address `client`, as the reset page does:
/// without a session.
async fn reset_with(server: &TestServer, client: &str, body: &Value) -> TestResponse {
    server
        .post(RESET)
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", client)
        .json(body)
        .await
}

/// Uses the link with `token` from [`CLIENT`] to set the password [`NEW`].
pub(super) async fn reset(server: &TestServer, token: &str) -> TestResponse {
    let body = json!({ "token": token, "new_password": NEW });
    reset_with(server, CLIENT, &body).await
}

/// A use of the link with `token` that sets the password [`NEW`], for a
/// router whose client the test can disconnect ([`disconnect_once`]).
fn reset_request(token: &str) -> Request<Body> {
    let body = json!({ "token": token, "new_password": NEW });
    Request::post(RESET)
        .header(CONTENT_TYPE, "application/json")
        .header(ORIGIN, ADMIN_ORIGIN)
        .body(Body::from(body.to_string()))
        .expect("a request")
}

/// The admin routes with Loco's middleware stack, as the app serves them, on
/// `ctx` with `pool` as its database, so that a test can name the request's
/// session ([`until_idle_after`]) or disconnect its client
/// ([`disconnect_once`]).
fn reset_router(ctx: &AppContext, pool: DatabaseConnection) -> Router {
    let mut using = ctx.clone();
    using.db = pool;
    AppRoutes::empty()
        .add_route(routes())
        .to_router::<App>(using, Router::new())
        .expect("build the router")
}

/// Polls until the lookup of a link ([`LOOKUP`]) waits for a lock that
/// another transaction holds; panics after about 30 seconds.
///
/// - `db`: a pool for the poll; its own query waits for nothing.
async fn until_the_lookup_waits(db: &DatabaseConnection) {
    let sql = format!(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
         AND wait_event_type = 'Lock' AND query LIKE '{LOOKUP}'"
    );
    for _ in 0..3000 {
        let found: i64 = db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.as_str()))
            .await
            .expect("query")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
        if found == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the lookup of the link never waited for a lock");
}

/// The rows of both throttle tables: the counters of the keys, and the
/// client addresses with failures.
async fn throttle_rows(ctx: &AppContext) -> (u64, u64) {
    let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
    let addresses = login_throttle_addresses::Entity::find()
        .count(&ctx.db)
        .await;
    (counters.expect("count"), addresses.expect("count"))
}

/// Asserts the one answer of a link that cannot be used, which has no
/// `params` (`admin/src/i18n/hu.test.ts` holds the same).
fn assert_no_link(response: &TestResponse) {
    assert_refused(
        response,
        StatusCode::UNPROCESSABLE_ENTITY,
        "reset.invalid_or_expired",
        None,
    );
    assert_eq!(response.json::<Value>()["params"], json!({}));
}

/// Asserts the throttle's answer.
fn assert_locked(response: &TestResponse) {
    assert_refused(
        response,
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_attempts",
        None,
    );
}

/// The status of a browser sign-in of [`EMAIL`] with `password`.
async fn sign_in(server: &TestServer, password: &str) -> StatusCode {
    let body = json!({ "email": EMAIL, "password": password });
    server.post(LOGIN).json(&body).await.status_code()
}

/// Signs in with `email` and `password` from the client address `client`.
async fn sign_in_from(
    server: &TestServer,
    client: &str,
    email: &str,
    password: &str,
) -> TestResponse {
    let body = json!({ "email": email, "password": password });
    server
        .post(LOGIN)
        .add_header("x-forwarded-for", client)
        .json(&body)
        .await
}

/// An issuer with the writer's role and the grant `edit users`, so that it
/// holds every permission of the accounts that get its links (ADR 0062 §2).
async fn issuer(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "kiado@example.test",
        &[Role::Writer],
        &[Permission::EditUsers],
        |_| {},
    )
    .await
}

/// The token of a new link for `user`, issued by `issuer`.
async fn link_for(server: &TestServer, ctx: &AppContext, issuer: &User, user: &User) -> String {
    token_of(&issue(server, ctx, Some(issuer), user.id).await)
}

#[tokio::test]
async fn a_link_sets_the_password_once_and_signs_nobody_in() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        // A temporary password that expired, whose change is still due.
        let user = account_with(&ctx, EMAIL, &[Role::Writer], &[], |user| {
            let hash = users::hash_password(PASSWORD).expect("hash");
            user.password_hash = ActiveValue::Set(Some(hash));
            user.must_change_password = ActiveValue::Set(true);
            user.temp_password_expires_at =
                ActiveValue::Set(Some((instant() - TimeDelta::days(1)).into()));
        })
        .await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = stored(&ctx, user.id).await;
        // A session from after the issue, which has ended the earlier ones.
        let session = session_token(&ctx, &before, SessionScope::PasswordChange);
        assert_eq!(me(&server, &session).await, StatusCode::OK);

        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        assert!(response.as_bytes().is_empty());
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(set_cookies(&response), Vec::<String>::new());
        assert_eq!(me(&server, &session).await, StatusCode::UNAUTHORIZED);

        // An account event (ADR 0011 §4): `updated_at` and `updated_by` stay.
        let after = stored(&ctx, user.id).await;
        let hash = after.password_hash.clone().expect("a hash");
        assert_eq!(classify(&hash), PasswordHashKind::Argon2id);
        assert_ne!(Some(&hash), before.password_hash.as_ref());
        let expected = User {
            token_version: before.token_version + 1,
            password_hash: Some(hash),
            must_change_password: false,
            temp_password_expires_at: None,
            ..before
        };
        assert_eq!(after, expected);
        let revisions = revisions::Entity::find().count(&ctx.db).await;
        assert_eq!(revisions.expect("count the revisions"), 0);
        assert!(links(&ctx).await[0].used_at.is_some());

        let log = activity_log::Entity::find().all(&ctx.db).await;
        let log = log.expect("read the log");
        let [issue_entry, changed] = &log[..] else {
            panic!("two entries expected: {log:?}");
        };
        assert_eq!(issue_entry.action, "reset_link_issued");
        assert_eq!(changed.action, "password_changed");
        assert_eq!(changed.actor_id, Some(user.id));
        assert_eq!(changed.entity_type.as_deref(), Some("users"));
        assert_eq!(changed.entity_id, Some(user.id));
        assert_eq!((&changed.label, &changed.details), (&None, &None));
        assert_eq!(changed.request_id, Some(request_id(&response)));
        let ip = changed.ip.expect("the client's address").ip();
        assert_eq!(ip.to_string(), CLIENT);

        assert_no_link(&reset(&server, &token).await);
        assert_eq!(stored(&ctx, user.id).await, expected);
        assert_eq!(sign_in(&server, PASSWORD).await, StatusCode::UNAUTHORIZED);
        assert_eq!(sign_in(&server, NEW).await, StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_link_gives_a_new_account_its_first_password() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        assert_eq!(user.password_hash, None);
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(sign_in(&server, NEW).await, StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_link_works_until_the_app_clock_reaches_its_end() {
    with_server_at(Utc::now(), |server, ctx, clock| async move {
        let issuer = issuer(&ctx).await;
        let [anna, bela] = [
            granted(&ctx, "anna@example.test", &[]).await,
            granted(&ctx, "bela@example.test", &[]).await,
        ];
        let first = link_for(&server, &ctx, &issuer, &anna).await;
        let second = link_for(&server, &ctx, &issuer, &bela).await;
        let end = links(&ctx).await[0].expires_at.to_utc();
        clock.set(end - TimeDelta::microseconds(1));
        let response = reset(&server, &first).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        clock.set(end);
        assert_no_link(&reset(&server, &second).await);
        assert_eq!(stored(&ctx, bela.id).await.password_hash, None);
    })
    .await;
}

#[tokio::test]
async fn a_link_open_when_its_request_came_still_works_after_the_wait_for_a_hash() {
    // A request reads the app clock once (recipe 7 step 1 of the project
    // skill), so the link's end, reached while the request waits for a
    // hashing permit, does not refuse it.
    with_server_at(instant(), |server, ctx, clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let end = links(&ctx).await[0].expires_at.to_utc();
        clock.set(end - TimeDelta::microseconds(1));
        let hashing = one_permit(&ctx, HANG);
        // The request's own pool, whose one session the poll below finds by
        // its name.
        let uri = format!("{}?application_name=reset", ctx.config.database.uri);
        let (ctx, clock, hashing, token) = (&ctx, &clock, &hashing, &token);
        Box::pin(with_second_pool(&uri, 1, |single| async move {
            let resets = test_server(reset_router(ctx, single));
            let (work, has_started, release) = held_hash();
            let (released, response, ()) =
                tokio::join!(hashing.run(work), reset(&resets, token), async {
                    has_started.await.expect("the hash started");
                    // The lookup of the link is the request's last statement
                    // before it waits for the permit.
                    until_idle_after(&ctx.db, "reset", LOOKUP).await;
                    clock.set(end);
                    release.send(()).expect("the hash still runs");
                });
            assert_eq!(released.expect("no panic"), Ok(true));
            assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        }))
        .await;
        assert!(links(ctx).await[0].used_at.is_some());
        assert!(stored(ctx, user.id).await.password_hash.is_some());
    })
    .await;
}

/// The links that may not be used, by what happens between their issue and
/// their use: the case, whether the issuer and the account have the `admin`
/// role, and the SQL that runs in between. `{user}` and `{issuer}` are the
/// ids, `{admin}` the role's and `{logs}` the name of `view logs`. Every
/// issuer and every account has `edit users` as an extra grant, also without
/// the role.
const REFUSED_LINKS: [(&str, bool, bool, &str); 12] = [
    (
        "used",
        false,
        false,
        "UPDATE password_reset_tokens SET used_at = now()",
    ),
    (
        "expired",
        false,
        false,
        "UPDATE password_reset_tokens SET expires_at = now()",
    ),
    ("voided", false, false, "DELETE FROM password_reset_tokens"),
    (
        "deactivated",
        false,
        false,
        "UPDATE users SET active = false WHERE id = {user}",
    ),
    (
        "trashed",
        false,
        false,
        "UPDATE users SET deleted_at = now() WHERE id = {user}",
    ),
    (
        "became an admin",
        false,
        false,
        "INSERT INTO user_roles (user_id, role_id) VALUES ({user}, {admin})",
    ),
    // ADR 0062 §2: a permission that the issuer does not hold.
    (
        "gained a permission that the issuer lacks",
        false,
        false,
        "INSERT INTO user_permissions (user_id, permission) VALUES ({user}, '{logs}')",
    ),
    (
        "the issuer is no admin any more",
        true,
        true,
        "DELETE FROM user_roles WHERE user_id = {issuer}",
    ),
    // The account loses `edit users` too, so that the issuer's missing
    // `edit users` refuses it, and not ADR 0062 §2.
    (
        "the issuer edits no users any more",
        false,
        false,
        "DELETE FROM user_permissions WHERE user_id IN ({issuer}, {user})",
    ),
    (
        "the issuer is deactivated",
        true,
        false,
        "UPDATE users SET active = false WHERE id = {issuer}",
    ),
    (
        "the issuer is trashed",
        true,
        false,
        "UPDATE users SET deleted_at = now() WHERE id = {issuer}",
    ),
    // The issue refuses it (`user.own_credential`).
    (
        "the own account's",
        true,
        false,
        "UPDATE password_reset_tokens SET issued_by = user_id",
    ),
];

#[tokio::test]
async fn every_link_that_cannot_be_used_gives_the_same_answer_and_changes_nothing() {
    with_server(|server, ctx| async move {
        let unknown = reset(&server, &"A".repeat(43)).await;
        assert_no_link(&unknown);
        for token in ["", "nincs ilyen \u{0} link", "🔑"] {
            let response = reset(&server, token).await;
            assert_eq!(observable(&response), observable(&unknown), "{token:?}");
        }

        for (number, (case, admin_issuer, admin_user, sql)) in REFUSED_LINKS.into_iter().enumerate()
        {
            let roles = |admin| if admin { &[Role::Admin][..] } else { &[] };
            let account = async |name: &str, admin, extra: &[Permission]| {
                let email = format!("{name}{number}@example.test");
                account_with(&ctx, &email, roles(admin), extra, |_| {}).await
            };
            let edit_users = [Permission::EditUsers];
            let issuer = account("kiado", admin_issuer, &edit_users).await;
            // With `edit users` too, so that only the rule for the own account
            // refuses the last case.
            let user = account("fiok", admin_user, &edit_users).await;
            let token = link_for(&server, &ctx, &issuer, &user).await;
            let sql = sql
                .replace("{user}", &user.id.to_string())
                .replace("{issuer}", &issuer.id.to_string())
                .replace("{admin}", &Role::Admin.id().to_string())
                .replace("{logs}", Permission::ViewLogs.name());
            write(&ctx, &sql).await;
            let before = (stored(&ctx, user.id).await, links(&ctx).await);
            let response = reset(&server, &token).await;
            assert_eq!(observable(&response), observable(&unknown), "{case}");
            let after = (stored(&ctx, user.id).await, links(&ctx).await);
            assert_eq!(after, before, "{case}");
            write(&ctx, "DELETE FROM password_reset_tokens").await;
        }
        // Counted, but no failed sign-in of any account.
        assert_eq!(login_samples(&ctx), ["16", "0", "0", "0"]);
        let log = entries(&ctx).await;
        assert!(
            log.iter().all(|(action, ..)| action == "reset_link_issued"),
            "{log:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_newer_link_is_the_one_that_works() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let voided = link_for(&server, &ctx, &issuer, &user).await;
        let newest = link_for(&server, &ctx, &issuer, &user).await;
        assert_no_link(&reset(&server, &voided).await);
        let response = reset(&server, &newest).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn a_refused_link_still_works_once_its_reason_is_gone() {
    // An admin's link for an admin, and the system's, which no issuer's rights
    // limit.
    with_server(|server, ctx| async move {
        let admins = ["kiado@example.test", "admin@example.test"];
        let [issuer, user] = [
            account_with(&ctx, admins[0], &[Role::Admin], &[], |_| {}).await,
            account_with(&ctx, admins[1], &[Role::Admin], &[], |user| {
                user.active = ActiveValue::Set(false);
            })
            .await,
        ];
        for sql in [
            "UPDATE users SET active = true",
            "UPDATE password_reset_tokens SET issued_by = NULL; UPDATE users SET active = true",
        ] {
            write(
                &ctx,
                &format!("UPDATE users SET active = false WHERE id = {}", user.id),
            )
            .await;
            let token = link_for(&server, &ctx, &issuer, &user).await;
            assert_no_link(&reset(&server, &token).await);
            write(&ctx, sql).await;
            let response = reset(&server, &token).await;
            assert_eq!(response.status_code(), StatusCode::NO_CONTENT, "{sql}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_body_and_the_password_rule_come_before_the_link() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        for token in [token.as_str(), "ismeretlen"] {
            for (password, code, params) in [
                ("á".repeat(11), "password.too_short", json!({ "min": 12 })),
                ("á".repeat(129), "password.too_long", json!({ "max": 128 })),
            ] {
                let body = json!({ "token": token, "new_password": password });
                let refused = reset_with(&server, CLIENT, &body).await;
                let status = StatusCode::UNPROCESSABLE_ENTITY;
                assert_refused(&refused, status, code, Some("new_password"));
                assert_eq!(refused.json::<Value>()["params"], params);
            }
            for body in [
                json!({ "token": token }),
                json!({ "token": token, "new_password": null }),
                json!({ "token": token, "new_password": NEW, "email": EMAIL }),
                json!([token, NEW]),
            ] {
                let refused = reset_with(&server, CLIENT, &body).await;
                let status = StatusCode::UNPROCESSABLE_ENTITY;
                assert_refused(&refused, status, "invalid_body", None);
            }
        }
        assert_eq!(login_samples(&ctx), ["0", "0", "0", "0"]);
        // Twelve two-byte letters are enough.
        let body = json!({ "token": token, "new_password": "á".repeat(12) });
        let shortest = reset_with(&server, CLIENT, &body).await;
        assert_eq!(shortest.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn the_throttle_counts_by_the_link_and_by_the_client_address() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        for _ in 0..5 {
            assert_no_link(&reset(&server, "ismeretlen").await);
        }
        let locked = reset(&server, "ismeretlen").await;
        assert_locked(&locked);
        assert_eq!(locked.header("retry-after"), "60");
        assert_eq!(login_samples(&ctx), ["5", "1", "0", "1"]);

        // Fifteen more, each with a token of its own, fill the client's window.
        for number in 0..15 {
            assert_no_link(&reset(&server, &format!("ismeretlen {number}")).await);
        }
        assert_eq!(login_samples(&ctx), ["20", "1", "1", "1"]);
        // The open link is refused before anything is hashed (ADR 0023 §3).
        while_nothing_can_be_hashed(&ctx, async {
            assert_locked(&reset(&server, &token).await);
        })
        .await;
        // The sign-ins share that window.
        let body = json!({ "email": EMAIL, "password": PASSWORD });
        let sign_in = server.post(LOGIN).add_header("x-forwarded-for", CLIENT);
        assert_locked(&sign_in.json(&body).await);

        // Five failures on the open link lock it for every client, again
        // before anything is hashed.
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let key = ThrottleKey::reset_link(reset_token_sha256(&token));
        let fail = async |count| {
            let txn = ctx.db.begin().await.expect("begin");
            for _ in 0..count {
                login_throttle::record_failure(&txn, throttle, instant(), &key, None)
                    .await
                    .expect("write")
                    .expect("not locked");
            }
            txn.commit().await.expect("commit");
        };
        fail(5).await;
        let body = json!({ "token": token, "new_password": NEW });
        while_nothing_can_be_hashed(&ctx, async {
            assert_locked(&reset_with(&server, OTHER_CLIENT, &body).await);
        })
        .await;

        // Another client uses the link, which clears the link's counter.
        write(&ctx, "DELETE FROM login_throttle_accounts").await;
        fail(1).await;
        let response = reset_with(&server, OTHER_CLIENT, &body).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
        assert_eq!(counters.expect("count"), 0);
    })
    .await;
}

#[tokio::test]
async fn a_link_that_was_locked_meanwhile_answers_so_whether_it_works_or_not() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = stored(&ctx, user.id).await;
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let uri = ctx.config.database.uri.clone();
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            for token in [token.as_str(), "ismeretlen"] {
                let key = ThrottleKey::reset_link(reset_token_sha256(token));
                // Four failures, and a fifth that commits while the request
                // waits for the counter.
                let fail = async |count| {
                    let txn = pool.begin().await.expect("begin");
                    for _ in 0..count {
                        login_throttle::record_failure(&txn, throttle, instant(), &key, None)
                            .await
                            .expect("write")
                            .expect("not locked");
                    }
                    txn
                };
                fail(4).await.commit().await.expect("commit");
                let fifth = fail(1).await;
                let (response, ()) =
                    tokio::join!(reset(&server, token), commit_once_one_waits(&ctx.db, fifth));
                assert_locked(&response);
            }
            assert_eq!(login_samples(&ctx), ["0", "0", "0", "2"]);
            assert_eq!(stored(&ctx, user.id).await, before);
            assert_eq!(links(&ctx).await[0].used_at, None);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn one_of_two_uses_at_once_sets_the_password() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let version = stored(&ctx, user.id).await.token_version;
        // A place for each, so that both wait for the account's row: with the
        // test configuration's one place, the second would wait for the
        // first's.
        let places = NonZeroUsize::new(2).expect("positive");
        ctx.shared_store
            .insert(SignInConnections::new(places, Duration::from_secs(5)));
        // The two requests take both connections of the app's pool, so this
        // pool polls.
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, 2, |pool| async move {
            let edit = pool.begin().await.expect("begin");
            let sql = format!("SELECT FROM users WHERE id = {} FOR NO KEY UPDATE", user.id);
            edit.execute_unprepared(&sql).await.expect(&sql);
            let (one, other, ()) =
                tokio::join!(reset(&server, &token), reset(&server, &token), async {
                    until_waiting(&pool, 2).await;
                    edit.commit().await.expect("commit");
                });
            let (accepted, refused) = if one.status_code() == StatusCode::NO_CONTENT {
                (one, other)
            } else {
                (other, one)
            };
            assert_eq!(accepted.status_code(), StatusCode::NO_CONTENT);
            assert_no_link(&refused);
            assert_eq!(stored(&ctx, user.id).await.token_version, version + 1);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_change_that_commits_while_the_link_waits_for_the_account_counts() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let uri = ctx.config.database.uri.clone();
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            for (case, sql) in [
                // What a newer link and a role edit do.
                (
                    "voided",
                    "DELETE FROM password_reset_tokens WHERE user_id = {user}".to_owned(),
                ),
                (
                    "became an admin",
                    format!(
                        "INSERT INTO user_roles (user_id, role_id) VALUES ({{user}}, {})",
                        Role::Admin.id()
                    ),
                ),
            ] {
                let token = link_for(&server, &ctx, &issuer, &user).await;
                let change = pool.begin().await.expect("begin");
                let sql = format!("SELECT FROM users WHERE id = {{user}} FOR NO KEY UPDATE; {sql}")
                    .replace("{user}", &user.id.to_string());
                change.execute_unprepared(&sql).await.expect(&sql);
                let (response, ()) = tokio::join!(
                    reset(&server, &token),
                    commit_once_one_waits(&ctx.db, change)
                );
                assert_no_link(&response);
                let hash = stored(&ctx, user.id).await.password_hash;
                assert_eq!(hash, None, "{case}");
            }
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_busy_server_keeps_the_link_and_hashes_nothing_for_an_unknown_one() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = written(&ctx).await;
        while_nothing_can_be_hashed(&ctx, async {
            let busy = reset(&server, &token).await;
            assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
            assert_eq!(busy.header("retry-after"), "1");
            assert_eq!(written(&ctx).await, before);
            assert_no_link(&reset(&server, "ismeretlen").await);
        })
        .await;
        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn no_place_for_the_throttle_check_answers_server_busy_and_counts_nothing() {
    // As for a sign-in (ADR 0057 §2, ADR 0066 §2).
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = (written(&ctx).await, links(&ctx).await);
        while_no_connection_is_free(&ctx, async {
            let busy = reset(&server, &token).await;
            assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
            assert_eq!(busy.header("retry-after"), "1");
            // A link that is not open gets the same answer.
            let unknown = reset(&server, "ismeretlen").await;
            assert_eq!(observable(&unknown), observable(&busy));
        })
        .await;
        assert_eq!((written(&ctx).await, links(&ctx).await), before);
        assert_eq!(login_samples(&ctx), ["0", "0", "0", "0"]);

        // The place is free again.
        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn a_hashed_password_that_finds_no_place_uses_and_counts_nothing() {
    // Another step takes the only place while the password is hashed, so the
    // step that would use the link gets none in time.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = (written(&ctx).await, links(&ctx).await);
        let hashing = one_permit(&ctx, HANG);
        let connections = SignInConnections::new(NonZeroUsize::MIN, Duration::from_millis(300));
        ctx.shared_store.insert(connections.clone());
        let uri = format!("{}?application_name=reset", ctx.config.database.uri);
        let (ctx, hashing, connections, token) = (&ctx, &hashing, &connections, &token);
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let resets = test_server(reset_router(ctx, pool));
            let busy = answer_without_a_second_place(
                hashing,
                connections,
                until_idle_after(&ctx.db, "reset", LOOKUP),
                reset(&resets, token),
            )
            .await;
            assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
            assert_eq!(busy.header("retry-after"), "1");
        }))
        .await;
        assert_eq!((written(ctx).await, links(ctx).await), before);
        assert_eq!(stored(ctx, user.id).await.password_hash, None);

        // The place is free again, and the link still works.
        let response = reset(&server, token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn a_link_that_is_not_open_and_finds_no_place_for_its_count_counts_nothing() {
    // The count of a link that is not open is a step of its own (ADR 0066
    // §1), which answers like the others when it gets no place (§2).
    with_server(|server, ctx| async move {
        // Long enough for the other step below to wait for the lookup's end.
        let wait = time_limit(Duration::from_secs(2));
        let connections = SignInConnections::new(NonZeroUsize::MIN, wait);
        ctx.shared_store.insert(connections.clone());
        let uri = ctx.config.database.uri.clone();
        let (server, ctx, connections) = (&server, &ctx, &connections);
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // The lookup waits for this lock with the only place, so that the
            // other step queues for the place before the count asks for it.
            let holding = pool.begin().await.expect("begin");
            let lock = "LOCK TABLE password_reset_tokens IN ACCESS EXCLUSIVE MODE";
            holding.execute_unprepared(lock).await.expect(lock);
            let (release, released) = oneshot::channel::<()>();
            let (busy, held) = tokio::join!(
                async {
                    let answer = reset(server, "ismeretlen").await;
                    release.send(()).expect("the other still has the place");
                    answer
                },
                async {
                    until_the_lookup_waits(&ctx.db).await;
                    let other = async move { Ok(timeout(HANG, released).await.is_ok()) };
                    let mut other = pin!(connections.step(other));
                    // Queued behind the lookup, which holds the only place.
                    assert!(poll_immediate(other.as_mut()).await.is_none());
                    holding.commit().await.expect("commit");
                    other.await
                }
            );
            assert_eq!(held.expect("no error"), Ok(true));
            assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "server_busy", None);
            let retry_after = retry_after_secs(wait).to_string();
            assert_eq!(busy.header("retry-after"), retry_after.as_str());
        }))
        .await;
        assert_eq!(throttle_rows(ctx).await, (0, 0));
        assert_eq!(login_samples(ctx), ["0", "0", "0", "0"]);

        // The place is free again, and the failure is counted.
        assert_no_link(&reset(server, "ismeretlen").await);
        assert_eq!(throttle_rows(ctx).await, (1, 1));
    })
    .await;
}

#[tokio::test]
async fn a_link_is_used_when_the_client_disconnects_during_its_use() {
    // A started step runs to its end (ADR 0066 §1).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let server = test_server(router.clone());
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = stored(&ctx, user.id).await;
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // The use waits for the account's row, then its client goes.
            let holding = lock_account(&pool, &before).await;
            disconnect_once(
                router.clone(),
                reset_request(&token),
                until_one_waits(&ctx.db),
            )
            .await;
            assert_eq!(stored(&ctx, user.id).await, before);
            holding.commit().await.expect("commit");
            until("the link was used", async || {
                links(&ctx).await[0].used_at.is_some()
            })
            .await;

            // Everything that an answered use writes.
            let after = stored(&ctx, user.id).await;
            let hash = after.password_hash.as_deref().expect("a hash");
            assert_eq!(classify(hash), PasswordHashKind::Argon2id);
            assert_eq!(after.token_version, before.token_version + 1);
            assert_eq!(
                entries(&ctx).await,
                [
                    (
                        "reset_link_issued".to_owned(),
                        Some(user.id),
                        Actor::User(issuer.id)
                    ),
                    (
                        "password_changed".to_owned(),
                        Some(user.id),
                        Actor::User(user.id)
                    ),
                ]
            );
            assert_eq!(sign_in(&server, NEW).await, StatusCode::OK);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_refused_link_is_counted_when_the_client_disconnects_during_the_count() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let key = ThrottleKey::reset_link(reset_token_sha256("ismeretlen"));
        let uri = ctx.config.database.uri.clone();
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same link that are being recorded.
            let four = pool.begin().await.expect("begin");
            for _ in 0..4 {
                login_throttle::record_failure(&four, throttle, instant(), &key, None)
                    .await
                    .expect("write")
                    .expect("not locked");
            }
            let request = reset_request("ismeretlen");
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                let counter = login_throttle_accounts::Entity::find().one(&ctx.db).await;
                counter
                    .expect("read")
                    .is_some_and(|counter| counter.failures == 5)
            })
            .await;

            // It was the fifth, so it locked the link.
            let server = test_server(router);
            assert_locked(&reset(&server, "ismeretlen").await);
            assert_eq!(entries(&ctx).await, []);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_client_that_disconnects_during_the_hash_uses_and_counts_nothing() {
    // No step has started that could run on (ADR 0066 §1), as for a sign-in.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let hashing = one_permit(&ctx, HANG);
        let connections = SignInConnections::new(NonZeroUsize::MIN, HANG);
        ctx.shared_store.insert(connections.clone());
        let uri = format!("{}?application_name=reset", ctx.config.database.uri);
        let (ctx, hashing, connections, token) = (&ctx, &hashing, &connections, &token);
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let router = reset_router(ctx, pool);
            let (hash, checking, release) = held_hash();
            let (held, ()) = tokio::join!(hashing.run(hash), async {
                checking.await.expect("the hash started");
                let looked_up = async {
                    until_idle_after(&ctx.db, "reset", LOOKUP).await;
                    // The session is idle a moment before the lookup gives
                    // its place back. After that, the request waits for the
                    // hashing permit.
                    let place = connections.step(async { Ok(()) }).await;
                    assert_eq!(place.expect("no error"), Ok(()));
                };
                disconnect_once(router.clone(), reset_request(token), looked_up).await;
                release.send(()).expect("the hash still runs");
            });
            assert_eq!(held.expect("no panic"), Ok(true));
            // The permit and the only connection are handed out in order. If
            // the dropped request ran on, it would use the link before this
            // one, which would then be refused.
            let resets = test_server(router);
            let response = reset(&resets, token).await;
            assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        }))
        .await;
        assert_eq!(login_samples(ctx), ["0", "0", "0", "0"]);
    })
    .await;
}

#[tokio::test]
async fn a_used_link_ends_the_lock_on_its_account_s_address() {
    // ADR 0066 §3 (research: DECISIONS R50 (D221)).
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        // Five failures lock the address, typed in another spelling.
        let spelt = EMAIL.to_uppercase();
        for _ in 0..5 {
            let failed = sign_in_from(&server, OTHER_CLIENT, &spelt, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        }
        assert_locked(&sign_in_from(&server, OTHER_CLIENT, EMAIL, NEW).await);

        // A link that cannot be used, and a use that fails, end nothing.
        assert_no_link(&reset(&server, "ismeretlen").await);
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let refuse = "ALTER TABLE activity_log ADD CONSTRAINT refuse CHECK \
                      (action <> 'password_changed')";
        write(&ctx, refuse).await;
        let failed = reset(&server, &token).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        write(&ctx, "ALTER TABLE activity_log DROP CONSTRAINT refuse").await;
        assert_locked(&sign_in_from(&server, OTHER_CLIENT, EMAIL, NEW).await);

        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        // The new password works at once, from the client that failed, in
        // either spelling.
        let signed_in = sign_in_from(&server, OTHER_CLIENT, &spelt, NEW).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
        // `password_changed` records it; the unlock of the account's page is
        // another action.
        let log = entries(&ctx).await;
        let actions: Vec<_> = log.iter().map(|(action, ..)| action.as_str()).collect();
        assert!(actions.contains(&"password_changed"), "{log:?}");
        assert!(!actions.contains(&"account_unlocked"), "{log:?}");
    })
    .await;
}

#[tokio::test]
async fn a_used_link_leaves_the_lock_on_a_client_address() {
    // ADR 0066 §3: locks on network addresses stay.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        // Twenty failures from the client fill its window: nineteen for other
        // addresses, so that none of them is locked, and the account's.
        for number in 0..19 {
            let email = format!("nincs{number}@example.test");
            let failed = sign_in_from(&server, CLIENT, &email, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        }
        let failed = sign_in_from(&server, CLIENT, EMAIL, WRONG).await;
        assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        assert_locked(&sign_in_from(&server, CLIENT, EMAIL, NEW).await);

        // The link is used from another client.
        let body = json!({ "token": token, "new_password": NEW });
        let response = reset_with(&server, OTHER_CLIENT, &body).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
        // The counters of the nineteen other addresses stay; only the
        // account's went.
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
        assert_eq!(counters.expect("count"), 19);
        // The client still waits for its window; another one signs in.
        assert_locked(&sign_in_from(&server, CLIENT, EMAIL, NEW).await);
        let signed_in = sign_in_from(&server, OTHER_CLIENT, EMAIL, NEW).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn no_link_tells_anything_when_failures_cannot_be_counted() {
    for table in ["login_throttle_accounts", "login_throttle_addresses"] {
        with_server(|server, ctx| async move {
            let issuer = issuer(&ctx).await;
            let user = granted(&ctx, EMAIL, &[]).await;
            let token = link_for(&server, &ctx, &issuer, &user).await;
            refuse_throttle_writes(&ctx, table).await;
            let works = reset(&server, &token).await;
            assert_eq!(works.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            let unknown = reset(&server, "ismeretlen").await;
            assert_eq!(observable(&works), observable(&unknown), "{table}");
            assert_eq!(links(&ctx).await[0].used_at, None);
            assert_eq!(stored(&ctx, user.id).await.password_hash, None);
        })
        .await;
    }
}

#[tokio::test]
async fn a_refused_entry_keeps_the_link_and_the_old_password() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        let token = link_for(&server, &ctx, &issuer, &user).await;
        let before = (stored(&ctx, user.id).await, links(&ctx).await);
        let sql = "ALTER TABLE activity_log ADD CONSTRAINT refuse CHECK \
                   (action <> 'password_changed')";
        write(&ctx, sql).await;
        let (log, guard) = Log::capture();
        let failed = reset(&server, &token).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        // By its constraint, without the refused entry (ADR 0023 §9, "Logs").
        assert_eq!(
            failure_line(&log.take()),
            json!({
                "message": "controller_error",
                "error.kind": "check_violation",
                "error.sqlstate": "23514",
                "error.constraint": "refuse",
                "error.table": "activity_log",
            })
        );
        drop(guard);
        let after = (stored(&ctx, user.id).await, links(&ctx).await);
        assert_eq!(after, before);

        write(&ctx, "ALTER TABLE activity_log DROP CONSTRAINT refuse").await;
        let response = reset(&server, &token).await;
        assert_eq!(response.status_code(), StatusCode::NO_CONTENT);
    })
    .await;
}

#[tokio::test]
async fn neither_the_token_nor_the_password_is_logged() {
    with_server(|server, ctx| async move {
        let issuer = issuer(&ctx).await;
        let user = granted(&ctx, EMAIL, &[]).await;
        // Everything that the log can be told to show, and the issue too.
        let (log, _guard) = Log::capture_at(&LogLevel::Trace);
        let token = link_for(&server, &ctx, &issuer, &user).await;
        for status in [StatusCode::NO_CONTENT, StatusCode::UNPROCESSABLE_ENTITY] {
            assert_eq!(reset(&server, &token).await.status_code(), status);
        }
        // One that fails, whose error is logged by its kind and SQLSTATE,
        // without the server's message (ADR 0023 §9, "Logs").
        let token_2 = link_for(&server, &ctx, &issuer, &user).await;
        refuse_throttle_writes(&ctx, "login_throttle_accounts").await;
        let failed = reset(&server, &token_2).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);

        let lines = log.take();
        assert!(
            lines.iter().any(|(line, _)| line.contains(RESET)),
            "{RESET}"
        );
        let failures: Vec<&Value> = lines
            .iter()
            .map(|(_, line)| &line["fields"])
            .filter(|fields| fields["message"] == "controller_error")
            .collect();
        assert_eq!(
            failures,
            [&json!({
                "message": "controller_error",
                "error.kind": "server_error",
                "error.sqlstate": "P0001",
            })],
            "{lines:?}"
        );
        for (line, _) in &lines {
            for secret in [&token, &token_2, NEW] {
                assert!(!line.contains(secret), "{line}");
            }
        }
        assert_eq!(
            entries(&ctx).await[1],
            (
                "password_changed".to_owned(),
                Some(user.id),
                Actor::User(user.id)
            )
        );
    })
    .await;
}

#[tokio::test]
async fn the_route_takes_a_post_only() {
    with_server(|server, _ctx| async move {
        for method in [Method::GET, Method::PUT] {
            let response = server.method(method.clone(), RESET).await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method}"
            );
        }
    })
    .await;
}
