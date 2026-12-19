//! `PUT /api/admin/account`, „Fiókom” (parity AUTH-07; ADR 0006 §7, ADR 0011
//! §4, §5; ADR 0023 §3).
//!
//! A save of the name needs no password; a new e-mail address needs the
//! current one, which goes through the sign-in throttle as in the own
//! password change. Every save writes a `users` revision with the allow-listed
//! keys only and an `update` entry, and ends no session. A wrong password, a
//! taken address, a busy server and an ended session change nothing. After a
//! disconnect, a started step of a new address runs to its end (ADR 0060): the
//! address is stored, or the failure counted. Every account and password is
//! invented (`super::auth_change_password`).

use std::{
    num::NonZeroUsize,
    pin::pin,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    http::{
        Request, StatusCode,
        header::{CONTENT_TYPE, COOKIE, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    controllers::admin::{JSON_BODY_LIMIT, routes::routes},
    domain::{
        activity::Actor,
        authz::{Permission, Role},
    },
    models::{
        activity_log, login_throttle_accounts, revisions,
        sign_in_connections::SignInConnections,
        user_permissions, user_roles,
        users::{ActiveModel, Model},
    },
};
use chrono::{DateTime, Utc};
use futures_util::future::{Either, select};
use loco_rs::{app::AppContext, controller::AppRoutes};
use sea_orm::{
    ActiveModelTrait, ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction,
    EntityTrait, IntoActiveModel, PaginatorTrait, QuerySelect, TransactionTrait,
    sea_query::LockType,
};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{
    auth_change_password::{
        CLIENT, EMAIL, LOGIN, PASSWORD, WRONG, account, assert_refused, earlier_failures, entries,
        instant, me, stored, token, while_no_connection_is_free, while_nothing_can_be_hashed,
    },
    auth_password_hashing::{HANG, fail, held_hash, one_permit, until_idle_after},
};
use crate::support::{
    ADMIN_ORIGIN,
    concurrent::{commit_once_one_waits, until_one_waits, with_second_pool},
    session_refresh::{cookie_header, set_cookies},
    stale_save::version_of,
    test_server, time_limit, with_app_at, with_server_at,
};

const ACCOUNT: &str = "/api/admin/account";
/// The name of `super::auth_change_password::account`.
const NAME: &str = "Próba Szerkesztő";
const NEW_NAME: &str = "Próba Főszerkesztő";
const NEW_EMAIL: &str = "Foszerkeszto@example.test";

/// Sends `body` with `token` in the session cookie, as the admin UI does: a
/// body without a `version` gets the one that `auth/me` shows the session
/// ([`with_own_version`]).
async fn save(server: &TestServer, token: &str, body: &Value) -> TestResponse {
    let body = with_own_version(server, token, body).await;
    server
        .put(ACCOUNT)
        .add_header(COOKIE, cookie_header(token))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", CLIENT)
        .json(&body)
        .await
}

/// `body` with the version of the account that `auth/me` shows the session
/// `token`, as the page reads it before a save (ADR 0064), when `body` is a
/// JSON object without one and the session is open; anything else as it is,
/// so that a refused shape or session stays refused for its own reason.
pub(super) async fn with_own_version(server: &TestServer, token: &str, body: &Value) -> Value {
    let mut body = body.clone();
    if let Some(members) = body.as_object_mut()
        && !members.contains_key("version")
    {
        let me = server
            .get("/api/admin/auth/me")
            .add_header(COOKIE, cookie_header(token))
            .await;
        if me.status_code() == StatusCode::OK {
            members.insert("version".to_owned(), me.json::<Value>()["version"].clone());
        }
    }
    body
}

/// The body of a save that changes the name and the e-mail address.
fn new_address(password: &str) -> Value {
    json!({ "name": NEW_NAME, "email": NEW_EMAIL, "current_password": password })
}

/// Inserts another account, with `email` in lower case, on `db`.
///
/// - `deleted_at`: since when it is in the trash, or `None`.
async fn another_account(
    db: &impl ConnectionTrait,
    email: &str,
    deleted_at: Option<DateTime<Utc>>,
) {
    ActiveModel {
        email: ActiveValue::Set(Some(email.to_lowercase())),
        name: ActiveValue::Set("Próba Másik".to_owned()),
        deleted_at: ActiveValue::Set(deleted_at.map(|at| at.fixed_offset())),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert the other account");
}

/// Gives `user` a role and an extra grant.
async fn grant(ctx: &AppContext, user: &Model) {
    user_roles::ActiveModel {
        user_id: ActiveValue::Set(user.id),
        role_id: ActiveValue::Set(Role::Writer.id()),
    }
    .insert(&ctx.db)
    .await
    .expect("give the role");
    user_permissions::ActiveModel {
        user_id: ActiveValue::Set(user.id),
        permission: ActiveValue::Set(Permission::ViewLogs.name().to_owned()),
    }
    .insert(&ctx.db)
    .await
    .expect("give the grant");
}

/// Asserts that `user` is stored as it was, without a revision.
async fn assert_unchanged(ctx: &AppContext, user: &Model) {
    assert_eq!(stored(ctx, user).await, *user);
    let revisions = revisions::Entity::find().count(&ctx.db).await;
    assert_eq!(revisions.expect("count"), 0);
}

/// How many e-mail addresses have a throttle counter.
pub(super) async fn counters(ctx: &AppContext) -> u64 {
    let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
    counters.expect("count")
}

/// A save of `body` by `user`, for a router whose client the test can
/// disconnect ([`disconnect_once`]), based on the version that the account has
/// now.
async fn request(ctx: &AppContext, user: &Model, body: &Value) -> Request<Body> {
    let body = versioned_account_body(ctx, user, body).await;
    Request::put(ACCOUNT)
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, cookie_header(&token(ctx, user)))
        .header(ORIGIN, ADMIN_ORIGIN)
        .body(Body::from(body.to_string()))
        .expect("a request")
}

/// `body` with the version that `user`'s row has now, when it is a JSON object
/// without one.
async fn versioned_account_body(ctx: &AppContext, user: &Model, body: &Value) -> Value {
    let mut body = body.clone();
    if let Some(members) = body.as_object_mut()
        && !members.contains_key("version")
    {
        let version = version_of(&ctx.db, "users", user.id).await;
        members.insert("version".to_owned(), version.expect("the account exists"));
    }
    body
}

/// Sends `request` to `router` and drops it, as a disconnect does, once
/// `reached` has ended.
pub(super) async fn disconnect_once(
    router: Router,
    request: Request<Body>,
    reached: impl Future<Output = ()>,
) {
    match select(pin!(router.oneshot(request)), pin!(reached)).await {
        Either::Left(_) => panic!("answered before the client disconnected"),
        Either::Right(((), _dropped)) => {}
    }
}

/// Locks the row of `user` on a transaction of `pool`, so that a save of the
/// account waits until that transaction ends.
pub(super) async fn lock_account(pool: &DatabaseConnection, user: &Model) -> DatabaseTransaction {
    let txn = pool.begin().await.expect("begin");
    let row = backend3::models::users::Entity::find_by_id(user.id);
    let row = row.lock(LockType::NoKeyUpdate).one(&txn).await;
    assert_eq!(row.expect("lock the account").as_ref(), Some(user));
    txn
}

/// Polls until `done`; panics after about ten seconds.
///
/// - `what`: what `done` waits for, for the panic.
pub(super) async fn until(what: &str, done: impl AsyncFn() -> bool) {
    let limit = time_limit(Duration::from_secs(10));
    let start = Instant::now();
    while !done().await {
        assert!(start.elapsed() < limit, "timed out before {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_new_name_needs_no_password_and_writes_a_revision_and_an_entry() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        grant(&ctx, &user).await;
        earlier_failures(&ctx, 1).await;
        let session = token(&ctx, &user);
        let body = json!({ "name": format!(" {NEW_NAME} "), "email": EMAIL });
        // Nothing is hashed, and a name is no attempt at the password.
        // Boxed: the future is larger than clippy's `large_futures` allows.
        let saving = Box::pin(async {
            let response = save(&server, &session, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            assert_eq!(response.header("cache-control"), "no-store");
            let me = server
                .get("/api/admin/auth/me")
                .add_header(COOKIE, cookie_header(&session))
                .await;
            let saved = response.json::<Value>();
            assert_eq!(saved, me.json::<Value>());
            assert_eq!(
                (&saved["name"], &saved["email"], &saved["roles"]),
                (&json!(NEW_NAME), &json!(EMAIL), &json!(["writer"]))
            );

            let after = stored(&ctx, &user).await;
            assert!(after.updated_at > user.updated_at);
            assert_eq!(
                after,
                Model {
                    name: NEW_NAME.to_owned(),
                    updated_at: after.updated_at,
                    updated_by: Some(user.id),
                    ..user.clone()
                }
            );
            let revisions = revisions::Model::for_record(&ctx.db, "users", user.id).await;
            let revisions = revisions.expect("revisions");
            let [revision] = &revisions[..] else {
                panic!("one revision expected: {}", revisions.len());
            };
            assert_eq!(
                (revision.reason.as_str(), revision.schema_version),
                ("update", 2)
            );
            assert_eq!(revision.created_by, Some(user.id));
            assert_eq!(
                revision.snapshot,
                json!({
                    "name": NEW_NAME,
                    "email": EMAIL,
                    "active": true,
                    "roles": ["writer"],
                    "extra_permissions": ["view logs"],
                })
            );
            let log = activity_log::Entity::find().all(&ctx.db).await;
            let log = log.expect("read the log");
            let [entry] = &log[..] else {
                panic!("one entry expected: {log:?}");
            };
            assert_eq!(
                (entry.action.as_str(), entry.entity_type.as_deref()),
                ("update", Some("users"))
            );
            assert_eq!(
                (entry.entity_id, entry.actor_id, entry.revision_id),
                (Some(user.id), Some(user.id), Some(revision.id))
            );
            // Nothing personal in the log (ADR 0011 §5).
            assert_eq!((&entry.label, &entry.ip), (&None, &None));
            let request_id = response.header("x-request-id");
            assert_eq!(entry.request_id.as_deref(), request_id.to_str().ok());
            assert_eq!(entry.request_id, revision.request_id);
        });
        while_nothing_can_be_hashed(&ctx, saving).await;
        assert_eq!(counters(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
async fn a_new_address_with_the_password_signs_in_and_keeps_the_session() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        earlier_failures(&ctx, 4).await;
        let session = token(&ctx, &user);
        let name_only = json!({ "name": NAME, "email": EMAIL });
        let first = save(&server, &session, &name_only).await;
        assert_eq!(first.status_code(), StatusCode::OK);

        let response = save(&server, &session, &new_address(PASSWORD)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["email"], json!(NEW_EMAIL));
        assert_eq!(set_cookies(&response), Vec::<String>::new());
        // The right password cleared the counter of the old address.
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(me(&server, &session).await, StatusCode::OK);
        let after = stored(&ctx, &user).await;
        assert_eq!(after.email.as_deref(), Some(NEW_EMAIL));
        assert_eq!(after.password_hash, user.password_hash);
        assert_eq!(after.token_version, user.token_version);

        // The entry names what changed since the last revision, no value.
        let log = activity_log::Entity::find().all(&ctx.db).await;
        let mut log = log.expect("read the log");
        log.sort_by_key(|entry| entry.id);
        assert_eq!(log.len(), 2);
        assert_eq!(
            log[0].details.as_ref().expect("details")["changed_fields"]
                .as_array()
                .map(Vec::len),
            Some(5)
        );
        assert_eq!(
            log[1].details,
            Some(json!({ "changed_fields": ["email", "name"] }))
        );

        for (email, status) in [
            (NEW_EMAIL, StatusCode::OK),
            (EMAIL, StatusCode::UNAUTHORIZED),
        ] {
            let body = json!({ "email": email, "password": PASSWORD });
            let signed_in = server.post(LOGIN).json(&body).await;
            assert_eq!(signed_in.status_code(), status, "{email}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_activity_log_lists_a_save_with_its_revision_and_no_label() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        grant(&ctx, &user).await;
        let session = token(&ctx, &user);
        for name in [NAME, NEW_NAME] {
            let body = json!({ "name": name, "email": EMAIL });
            let saved = save(&server, &session, &body).await;
            assert_eq!(saved.status_code(), StatusCode::OK);
        }
        let log = server
            .get(&format!(
                "/api/admin/activity?entity_type=users&entity_id={}",
                user.id
            ))
            .add_header(COOKIE, cookie_header(&session))
            .await;
        assert_eq!(log.status_code(), StatusCode::OK);
        let log = log.json::<Value>();
        assert_eq!(log["total"], json!(2));
        // The newest first. Its actor has the name of today.
        let mut entry = log["data"][0].clone();
        let members = entry.as_object_mut().expect("an entry");
        members.remove("id");
        members.remove("occurred_at");
        assert_eq!(
            entry,
            json!({
                "action": "update",
                "actor": {"kind": "user", "name": NEW_NAME, "active": true},
                "changed_fields": ["name"],
                "revision_no": 2,
                "parent_change": null,
                "entity_type": "users",
                "entity_id": user.id,
                "label": null,
                "record_state": "live",
                "old_path": null,
                "new_path": null,
                // A save is an `update`, a content action, which stores none
                // (ADR 0011 §5).
                "client_address": null,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn a_save_that_changes_nothing_still_writes_a_revision_listing_no_field() {
    // ADR 0011 §4: every update writes one revision.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        for _ in 0..2 {
            let same = json!({ "name": NAME, "email": EMAIL });
            let saved = save(&server, &session, &same).await;
            assert_eq!(saved.status_code(), StatusCode::OK);
        }
        let revisions = revisions::Model::for_record(&ctx.db, "users", user.id).await;
        let revisions = revisions.expect("revisions");
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[0].snapshot, revisions[1].snapshot);
        let log = activity_log::Entity::find().all(&ctx.db).await;
        let log = log.expect("read the log");
        let second = log
            .iter()
            .find(|entry| entry.revision_id == Some(revisions[1].id))
            .expect("the second save's entry");
        assert_eq!(second.details, Some(json!({ "changed_fields": [] })));
    })
    .await;
}

#[tokio::test]
async fn a_wrong_current_password_counts_as_a_failed_sign_in() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        earlier_failures(&ctx, 4).await;
        let wrong = save(&server, &session, &new_address(WRONG)).await;
        // Never `unauthorized`, which would open the in-place sign-in.
        let error = "invalid_credentials";
        let field = Some("current_password");
        assert_refused(&wrong, StatusCode::UNAUTHORIZED, error, field);

        // Locked now, and refused before anything is hashed.
        while_nothing_can_be_hashed(&ctx, async {
            let locked = save(&server, &session, &new_address(PASSWORD)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_eq!(locked.header("retry-after"), "60");
        })
        .await;
        assert_unchanged(&ctx, &user).await;
        // A failed sign-in's entries (research: DECISIONS R43 (D192)).
        let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
        assert_eq!(
            entries(&ctx).await,
            [
                of_the_system("login_failed"),
                of_the_system("account_locked")
            ]
        );
        // The name is no attempt at the password, so the lock leaves it.
        let name = json!({ "name": NEW_NAME, "email": EMAIL, "current_password": WRONG });
        let saved = save(&server, &session, &name).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_taken_address_is_a_409_only_after_the_right_password() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        // In the trash, where an account keeps its address (ADR 0011 §3).
        another_account(&ctx.db, NEW_EMAIL, Some(instant())).await;

        let wrong = save(&server, &session, &new_address(WRONG)).await;
        assert_eq!(wrong.status_code(), StatusCode::UNAUTHORIZED);
        let taken = save(&server, &session, &new_address(PASSWORD)).await;
        let status = StatusCode::CONFLICT;
        assert_refused(&taken, status, "user.email_taken", Some("email"));
        assert_eq!(
            taken.json::<Value>()["params"],
            json!({ "email": NEW_EMAIL })
        );
        assert_unchanged(&ctx, &user).await;

        // Its own address in another case is free for the account.
        let own = json!({
            "name": NAME, "email": EMAIL.to_uppercase(), "current_password": PASSWORD,
        });
        let saved = save(&server, &session, &own).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        assert_eq!(stored(&ctx, &user).await.email, Some(EMAIL.to_uppercase()));
    })
    .await;
}

#[tokio::test]
async fn an_address_in_an_uncommitted_row_is_taken_once_that_row_is_committed() {
    // The unique index decides, so the save waits for the other transaction.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let (server, ctx) = (&server, &ctx);
        // Boxed: the future is larger than clippy's `large_futures` allows.
        Box::pin(with_second_pool(
            &ctx.config.database.uri.clone(),
            1,
            |pool| async move {
                let committed = pool.begin().await.expect("begin");
                another_account(&committed, NEW_EMAIL, None).await;
                let body = new_address(PASSWORD);
                let (taken, ()) = tokio::join!(
                    save(server, &session, &body),
                    commit_once_one_waits(&ctx.db, committed)
                );
                let status = StatusCode::CONFLICT;
                assert_refused(&taken, status, "user.email_taken", Some("email"));
                assert_unchanged(ctx, &user).await;

                let free = "masik@example.test";
                let rolled_back = pool.begin().await.expect("begin");
                another_account(&rolled_back, free, None).await;
                let body = json!({ "name": NAME, "email": free, "current_password": PASSWORD });
                let (saved, ()) = tokio::join!(save(server, &session, &body), async {
                    until_one_waits(&ctx.db).await;
                    rolled_back.rollback().await.expect("rollback");
                });
                assert_eq!(saved.status_code(), StatusCode::OK);
                assert_eq!(stored(ctx, &user).await.email.as_deref(), Some(free));
            },
        ))
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_fields_and_the_body_are_checked_before_anything_is_counted() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        for (name, email, error, field) in [
            (" ", "nem cím", "field_required", "name"),
            (&*"ő".repeat(192), EMAIL, "field_too_long", "name"),
            (NAME, "", "field_required", "email"),
            (NAME, "nem cím", "field_invalid_email", "email"),
            (NAME, "a\0@example.test", "field_invalid_character", "email"),
            // A new address without the password.
            (NAME, NEW_EMAIL, "field_required", "current_password"),
        ] {
            for password in [Value::Null, json!("")] {
                let body = json!({ "name": name, "email": email, "current_password": password });
                let refused = save(&server, &session, &body).await;
                let status = StatusCode::UNPROCESSABLE_ENTITY;
                assert_refused(&refused, status, error, Some(field));
            }
        }
        // Nothing else of the account can be written here (SHR-10).
        for member in ["id", "active", "roles", "grants", "password", "revert_of"] {
            let mut body = json!({ "name": NEW_NAME, "email": EMAIL });
            body[member] = json!(1);
            let refused = save(&server, &session, &body).await;
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            assert_refused(&refused, status, "invalid_body", None);
        }
        // Above the admin API's JSON limit (ADR 0023 §5).
        let oversized = json!({ "name": "a".repeat(JSON_BODY_LIMIT), "email": EMAIL });
        let refused = save(&server, &session, &oversized).await;
        let status = StatusCode::PAYLOAD_TOO_LARGE;
        assert_refused(&refused, status, "body_too_large", None);
        assert_eq!(counters(&ctx).await, 0);
        assert_eq!(entries(&ctx).await, []);
        assert_unchanged(&ctx, &user).await;

        let nobody = save(&server, "nem.jwt.token", &new_address(PASSWORD)).await;
        assert_refused(&nobody, StatusCode::UNAUTHORIZED, "unauthorized", None);
    })
    .await;
}

#[tokio::test]
async fn a_busy_server_changes_and_counts_nothing() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        let both_are_busy = async || {
            for password in [PASSWORD, WRONG] {
                let busy = save(&server, &session, &new_address(password)).await;
                let status = StatusCode::SERVICE_UNAVAILABLE;
                assert_refused(&busy, status, "server_busy", None);
                assert_eq!(busy.header("retry-after"), "1");
            }
        };
        while_nothing_can_be_hashed(&ctx, both_are_busy()).await;
        while_no_connection_is_free(&ctx, both_are_busy()).await;
        assert_eq!(entries(&ctx).await, []);
        assert_eq!(counters(&ctx).await, 0);
        assert_unchanged(&ctx, &user).await;
    })
    .await;
}

#[tokio::test]
async fn a_session_that_ended_meanwhile_changes_nothing() {
    // The account's sessions end while the save is on its way: it waits for
    // that commit, and then finds its session ended.
    with_server_at(instant(), |server, ctx, _clock| async move {
        for body in [
            new_address(PASSWORD),
            json!({ "name": NEW_NAME, "email": EMAIL }),
        ] {
            let user = match Model::find_live_by_email(&ctx.db, EMAIL).await {
                Ok(user) => user,
                Err(_) => account(&ctx).await,
            };
            let session = token(&ctx, &user);
            let (server, ctx) = (&server, &ctx);
            // Boxed: the future is larger than clippy's `large_futures` allows.
            Box::pin(with_second_pool(
                &ctx.config.database.uri.clone(),
                1,
                |pool| async move {
                    let ending = pool.begin().await.expect("begin");
                    let account = user.clone().into_active_model();
                    let ended = account.revoke_sessions(&ending).await.expect("revoked");
                    let (response, ()) = tokio::join!(
                        save(server, &session, &body),
                        commit_once_one_waits(&ctx.db, ending)
                    );
                    assert_refused(&response, StatusCode::UNAUTHORIZED, "unauthorized", None);
                    assert_unchanged(ctx, &ended).await;
                    assert_eq!(entries(ctx).await, []);
                },
            ))
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_client_that_disconnects_stops_a_save_that_keeps_the_address() {
    // It checks no password, so ADR 0060 does not cover it (ADR 0016 §3).
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let uri = ctx.config.database.uri.clone();
        let name_only = json!({ "name": NEW_NAME, "email": EMAIL });
        let request = request(&ctx, &user, &name_only).await;
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &user).await;
            disconnect_once(router, request, until_one_waits(&ctx.db)).await;
            holding.commit().await.expect("commit");
            // The stopped save's session gives the lock back once it has
            // rolled back; until then this waits.
            let after = lock_account(&pool, &user).await;
            after.rollback().await.expect("rollback");
            assert_unchanged(&ctx, &user).await;
            assert_eq!(entries(&ctx).await, []);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_new_address_is_stored_when_the_client_disconnects_during_the_save() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        earlier_failures(&ctx, 4).await;
        let uri = ctx.config.database.uri.clone();
        let request = request(&ctx, &user, &new_address(PASSWORD)).await;
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            let holding = lock_account(&pool, &user).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_unchanged(&ctx, &user).await;
            holding.commit().await.expect("commit");
            until("the new address was stored", async || {
                stored(&ctx, &user).await.email.as_deref() == Some(NEW_EMAIL)
            })
            .await;

            // Everything that an answered save writes, and nothing else: the
            // counter is cleared, and the session holds.
            assert_eq!(counters(&ctx).await, 0);
            let revisions = revisions::Model::for_record(&ctx.db, "users", user.id).await;
            assert_eq!(revisions.expect("revisions").len(), 1);
            assert_eq!(
                entries(&ctx).await,
                [("update".to_owned(), Some(user.id), Actor::User(user.id))]
            );
            let server = test_server(router);
            assert_eq!(me(&server, &token(&ctx, &user)).await, StatusCode::OK);
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_wrong_password_is_counted_when_the_client_disconnects_during_the_count() {
    with_app_at(instant(), |router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let uri = ctx.config.database.uri.clone();
        let request = request(&ctx, &user, &new_address(WRONG)).await;
        // Boxed, as above.
        Box::pin(with_second_pool(&uri, 1, |pool| async move {
            // Four failures of the same address that are being recorded.
            let four = fail(&ctx, &pool, 4).await;
            disconnect_once(router.clone(), request, until_one_waits(&ctx.db)).await;
            assert_eq!(entries(&ctx).await, []);
            four.commit().await.expect("commit");
            until("the failure was counted", async || {
                !entries(&ctx).await.is_empty()
            })
            .await;

            // It was the fifth, so it locked the address.
            let of_the_system = |action: &str| (action.to_owned(), Some(user.id), Actor::System);
            assert_eq!(
                entries(&ctx).await,
                [
                    of_the_system("login_failed"),
                    of_the_system("account_locked")
                ]
            );
            let server = test_server(router);
            let locked = save(&server, &token(&ctx, &user), &new_address(PASSWORD)).await;
            let status = StatusCode::TOO_MANY_REQUESTS;
            assert_refused(&locked, status, "too_many_attempts", None);
            assert_unchanged(&ctx, &user).await;
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_client_that_disconnects_during_the_password_check_changes_and_counts_nothing() {
    // The step that records the outcome has not started (ADR 0060 §1), as in
    // a sign-in.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let hashing = one_permit(&ctx, HANG);
        let connections = SignInConnections::new(NonZeroUsize::MIN, HANG);
        ctx.shared_store.insert(connections.clone());
        let mut attended = Vec::new();
        for (case, password) in [("right", PASSWORD), ("wrong", WRONG)] {
            let uri = format!("{}?application_name={case}", ctx.config.database.uri);
            let request = request(&ctx, &user, &new_address(password)).await;
            let (ctx, user) = (&ctx, &user);
            let (hashing, connections) = (&hashing, &connections);
            // Boxed, as above.
            Box::pin(with_second_pool(&uri, 1, |pool| async move {
                let mut saving = ctx.clone();
                saving.db = pool;
                let router = AppRoutes::empty()
                    .add_route(routes())
                    .to_router::<App>(saving, Router::new())
                    .expect("build the router");
                let (hash, checking, release) = held_hash();
                let (held, ()) = tokio::join!(hashing.run(hash), async {
                    checking.await.expect("the hash started");
                    let checked = async {
                        until_idle_after(&ctx.db, case, "SELECT account.failures%").await;
                        // The session is idle a moment before the throttle
                        // check gives its place back. After that, the request
                        // waits for the password's turn.
                        let place = connections.step(async { Ok(()) }).await;
                        assert_eq!(place.expect("no error"), Ok(()));
                    };
                    disconnect_once(router.clone(), request, checked).await;
                    release.send(()).expect("the hash still runs");
                });
                assert_eq!(held.expect("no panic"), Ok(true));
                // The permit and the only connection are handed out in order.
                // If the dropped request ran on, its outcome would be recorded
                // before the one of this attempt, on a pool that is still open.
                let saves = test_server(router);
                let next = save(&saves, &token(ctx, user), &new_address(WRONG)).await;
                assert_eq!(next.status_code(), StatusCode::UNAUTHORIZED, "{case}");
            }))
            .await;
            // Only the attempts whose client stayed are counted.
            attended.push(("login_failed".to_owned(), Some(user.id), Actor::System));
            assert_eq!(entries(ctx).await, attended, "{case}");
            assert_unchanged(ctx, user).await;
        }
        // The permit and the place are free again.
        let saved = save(&server, &token(&ctx, &user), &new_address(PASSWORD)).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_refused_entry_keeps_the_account_as_it_was() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        let session = token(&ctx, &user);
        ctx.db
            .execute_unprepared(
                "CREATE FUNCTION refuse_insert() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'test: activity_log is read-only'; END $$; \
                 CREATE TRIGGER refuse_insert BEFORE INSERT ON activity_log \
                 FOR EACH ROW EXECUTE FUNCTION refuse_insert();",
            )
            .await
            .expect("create the refusing trigger");
        let name_only = json!({ "name": NEW_NAME, "email": EMAIL });
        for body in [name_only, new_address(PASSWORD)] {
            let failed = save(&server, &session, &body).await;
            assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            assert_unchanged(&ctx, &user).await;
        }
    })
    .await;
}
