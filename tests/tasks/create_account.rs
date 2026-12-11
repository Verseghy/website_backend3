//! Tests of the `create_account` task (parity AUTH-09; ADR 0006 §4, §5,
//! ADR 0011 §2, §5, ADR 0016 §4, ADR 0061, ADR 0070 §1, §2).
//!
//! The task runs as the CLI runs it, through `loco_rs::boot::run_task` with
//! the app's own task registry, on a per-test database with a stopped app
//! clock, in the `test` environment, where the pre-import guard is off. What
//! a run writes: an active account with the one role, from its revision 1,
//! and a temporary password that the system issued (no issuer, so the CHECK
//! `users_temp_password_issuer_pending` holds), with the `create` and
//! `temporary_password_issued` entries, both by the system. Every refusal
//! names its argument and writes nothing, an address that an account already
//! has included, and a run that finds the lock held writes nothing.
//!
//! `run_task` prints the password where no test reads it, so the tests that
//! sign in call the task's work, `tasks::create_account::create_account`,
//! with a buffer in the place of stdout: the password that it shows opens
//! only the forced password change, until its expiry. They also hold the
//! pre-import guard to the database, as production's environment sets it;
//! `tests/cli/create_account.rs` runs the binary in production. Every
//! account and password is invented.

use std::{collections::BTreeSet, num::NonZeroU64};

use axum::http::{
    StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    domain::{
        activity::{Action, Actor},
        authz::{AccountGrants, Role},
        create_account::{AccountOptions, ImportGuard, TASK_NAME, created_notice},
        credentials::{TEMPORARY_PASSWORD_LENGTH, TemporaryPassword, expires_at},
        users::UserRevision,
    },
    models::{
        activity_log::{self, EntityRef, Entry},
        revisions,
        users::{self, Model},
    },
    tasks::create_account::{NewAccount, create_account},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, TransactionTrait,
};
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::account_with,
    hold_task_lock,
    session_refresh::{cookie_header, renewed_cookie},
    with_app_at, with_server_at,
};

/// The address of the new account.
const EMAIL: &str = "elso-admin@example.test";
/// Its name.
const NAME: &str = "Első Adminisztrátor";
/// The password that the forced change sets.
const NEW: &str = "saját új jelszó 2026";
/// `admin_auth.temp_password_ttl_secs` of config/test.yaml: 72 hours.
const LIFETIME_SECS: NonZeroU64 = NonZeroU64::new(259_200).expect("positive");
/// The same lifetime, for instants.
const LIFETIME: TimeDelta = TimeDelta::hours(72);

/// The app clock's start.
fn instant() -> DateTime<Utc> {
    "2026-12-11T07:00:00Z".parse().expect("RFC 3339")
}

/// Runs the task through the app's registry with `key:value` arguments.
async fn run(ctx: &AppContext, arguments: &[(&str, &str)]) -> Result<()> {
    let arguments = arguments
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let vars = Vars::from_cli_args(arguments);
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// The arguments of a valid run for [`EMAIL`] with `role`.
fn arguments(role: &str) -> [(&'static str, &str); 3] {
    [("email", EMAIL), ("name", NAME), ("role", role)]
}

/// The number of accounts, revisions and activity entries.
async fn totals(db: &DatabaseConnection) -> [u64; 3] {
    [
        users::Entity::find().count(db).await.expect("accounts"),
        revisions::Entity::find()
            .count(db)
            .await
            .expect("revisions"),
        activity_log::Entity::find().count(db).await.expect("log"),
    ]
}

/// The stored account with `email`, which must exist.
async fn account(db: &DatabaseConnection, email: &str) -> Model {
    users::Entity::find()
        .filter(users::Column::Email.eq(email))
        .one(db)
        .await
        .expect("read the account")
        .unwrap_or_else(|| panic!("no account has {email}"))
}

/// Asserts that `outcome` is the refusal whose message starts with `start`.
fn assert_refused(outcome: Result<()>, start: &str) {
    let message = outcome.expect_err(start).to_string();
    assert!(message.starts_with(start), "{message}");
}

/// Asserts everything a run wrote for the account `user`, created with
/// `role` at [`instant`]: the account, its revision 1 and its two entries,
/// all by the system.
async fn assert_created(db: &DatabaseConnection, user: &Model, role: Role) {
    let grants = AccountGrants {
        roles: BTreeSet::from([role]),
        extra: BTreeSet::new(),
    };
    assert_eq!(
        (user.name.as_str(), user.email.as_deref(), user.active),
        (NAME, Some(EMAIL), true)
    );
    assert_eq!(user.grants(db).await.expect("the grants"), grants);
    // The temporary password of ADR 0006 §5, which the system issued: no
    // issuer (ADR 0070 §1), the next token_version, the expiry from the app
    // clock.
    let hash = user.password_hash.as_deref().expect("a password");
    assert!(hash.starts_with("$argon2id$"), "{hash}");
    assert!(user.must_change_password);
    let expiry = user.temp_password_expires_at.map(|at| at.to_utc());
    assert_eq!(expiry, Some(instant() + LIFETIME));
    assert_eq!(user.temp_password_issued_by, None);
    assert_eq!(user.token_version, 1);
    assert_eq!((user.created_by, user.updated_by), (None, None));
    assert_eq!((user.last_login_at, user.totp_enabled_at), (None, None));
    assert_eq!((user.deleted_at, user.anonymised_at), (None, None));

    let saves = revisions::Entity::find()
        .filter(revisions::Column::EntityType.eq("users"))
        .filter(revisions::Column::EntityId.eq(user.id))
        .all(db)
        .await
        .expect("the revisions");
    let [first] = &saves[..] else {
        panic!("one revision expected: {saves:?}");
    };
    assert_eq!((first.revision_no, first.reason.as_str()), (1, "create"));
    assert_eq!(first.created_by, None);
    assert_eq!(
        first.read_snapshot::<UserRevision>(),
        Ok(user.revision_snapshot(&grants))
    );

    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityId.eq(user.id))
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("the entries");
    let shown: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.action().expect("known"),
                entry.actor().expect("known"),
                entry.entity_type.as_deref(),
                entry.revision_id,
                entry.client_address(),
                entry.request_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                Action::Create,
                Actor::System,
                Some("users"),
                Some(first.id),
                None,
                None
            ),
            (
                Action::TemporaryPasswordIssued,
                Actor::System,
                Some("users"),
                None,
                None,
                None
            ),
        ]
    );
}

#[tokio::test]
async fn a_run_creates_an_account_with_its_role_and_a_temporary_password_of_the_system() {
    for role in Role::ALL {
        with_app_at(instant(), |_router, ctx, _clock| async move {
            run(&ctx, &arguments(role.name()))
                .await
                .unwrap_or_else(|error| panic!("{role}: {error}"));
            assert_eq!(totals(&ctx.db).await, [1, 1, 2], "{role}");
            assert_created(&ctx.db, &account(&ctx.db, EMAIL).await, role).await;
        })
        .await;
    }
}

#[tokio::test]
async fn the_name_and_the_address_are_stored_as_the_user_editor_stores_them() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let spaced = format!("  {EMAIL} ");
        let name = format!(" {NAME}\t");
        let given = [
            ("email", spaced.as_str()),
            ("name", &name),
            ("role", "admin"),
        ];
        run(&ctx, &given).await.expect("created");
        assert_created(&ctx.db, &account(&ctx.db, EMAIL).await, Role::Admin).await;
    })
    .await;
}

#[tokio::test]
async fn an_address_that_an_account_has_is_refused_and_nothing_is_written() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let db = &ctx.db;
        // An account in the trash keeps its address (ADR 0009).
        let trashed = "torolt@example.test";
        account_with(&ctx, trashed, &[], &[], |row| {
            row.deleted_at = ActiveValue::Set(Some(instant().fixed_offset()));
        })
        .await;
        run(&ctx, &arguments("writer"))
            .await
            .expect("the first run");
        let before = totals(db).await;
        let first = account(db, EMAIL).await;

        let start = "an account already has the e-mail address of the argument `email`";
        let upper = EMAIL.to_uppercase();
        for email in [EMAIL, upper.as_str(), "TOROLT@example.test"] {
            let given = [("email", email), ("name", "Más Név"), ("role", "admin")];
            assert_refused(run(&ctx, &given).await, start);
            assert_eq!(totals(db).await, before, "{email}");
        }
        // The task never changes an existing account.
        assert_eq!(account(db, EMAIL).await, first);
    })
    .await;
}

#[tokio::test]
async fn every_refused_argument_is_named_and_nothing_is_written() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let cases: [(&[(&str, &str)], &str); 10] = [
            (
                &[("email", EMAIL), ("name", NAME), ("role", "editor")],
                "the argument `role` of create_account names no role: \"editor\"",
            ),
            (
                &[("email", EMAIL), ("name", NAME), ("role", "Admin")],
                "the argument `role` of create_account names no role: \"Admin\"",
            ),
            (
                &[("email", "nem-cim"), ("name", NAME), ("role", "admin")],
                "the argument `email` of create_account is not an e-mail address",
            ),
            (
                &[("email", EMAIL), ("name", "  "), ("role", "admin")],
                "the argument `name` of create_account is required",
            ),
            (
                &[("email", EMAIL), ("name", NAME)],
                "create_account needs the argument `role`: give its role",
            ),
            (
                &[("name", NAME), ("role", "admin")],
                "create_account needs the argument `email`: give",
            ),
            (
                &[
                    ("email", EMAIL),
                    ("name", NAME),
                    ("role", "admin"),
                    ("mode", "apply"),
                ],
                "create_account does not take the argument `mode`",
            ),
            (
                &[
                    ("email", EMAIL),
                    ("name", NAME),
                    ("role", "admin"),
                    ("before_import", "true"),
                ],
                "the argument `before_import` of create_account takes only the value `yes`",
            ),
            // Loco keeps only the last of two equal keys; the task refuses
            // both rather than make an admin of a writer.
            (
                &[
                    ("email", EMAIL),
                    ("name", NAME),
                    ("role", "writer"),
                    ("role", "admin"),
                ],
                "create_account got the argument `role` more than once",
            ),
            (
                &[
                    ("email", "masik@example.test"),
                    ("name", NAME),
                    ("role", "admin"),
                    ("email", EMAIL),
                ],
                "create_account got the argument `email` more than once",
            ),
        ];
        for (given, start) in cases {
            assert_refused(run(&ctx, given).await, start);
            assert_eq!(totals(&ctx.db).await, [0, 0, 0], "{start}");
        }
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6).
#[tokio::test]
async fn a_run_creates_nothing_while_another_run_holds_the_lock() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&ctx, &arguments("admin"))
            .await
            .expect("exit 0 while the lock is held");
        assert_eq!(totals(&ctx.db).await, [0, 0, 0]);

        other_run.rollback().await.expect("release the other run");
        run(&ctx, &arguments("admin"))
            .await
            .expect("a free lock runs the task");
        assert_created(&ctx.db, &account(&ctx.db, EMAIL).await, Role::Admin).await;
    })
    .await;
}

/// The task's work for [`EMAIL`] with `role` under `guard`, with the
/// password of fixed bytes: the stored account and what it printed, or the
/// error and what it printed.
async fn create(
    db: &DatabaseConnection,
    role: Role,
    guard: &ImportGuard,
) -> (Result<Model>, String) {
    let given = [("email", EMAIL), ("name", NAME), ("role", role.name())]
        .map(|(key, value)| (key.to_owned(), value.to_owned()));
    let typed = given.clone().map(|(key, value)| format!("{key}:{value}"));
    let options = AccountOptions::from_arguments(&given.into(), &typed).expect("valid");
    let password = TemporaryPassword::from_random(std::array::from_fn(|at| {
        u8::try_from(at * 7).expect("small")
    }));
    let account = NewAccount {
        options: &options,
        guard,
        password: &password,
        password_hash: users::hash_password(password.as_str()).expect("hash"),
        expires_at: expires_at(instant(), LIFETIME_SECS),
    };
    let mut out = Vec::new();
    let created = create_account(db, account, &mut out).await;
    (created, String::from_utf8(out).expect("UTF-8"))
}

/// The password on the notice's own line.
fn printed_password(notice: &str) -> String {
    let password = notice
        .lines()
        .find_map(|line| line.strip_prefix("    "))
        .unwrap_or_else(|| panic!("no password line: {notice}"));
    assert_eq!(password.len(), TEMPORARY_PASSWORD_LENGTH, "{password}");
    password.to_owned()
}

/// A browser sign-in with `password` for `email`.
async fn sign_in(server: &TestServer, email: &str, password: &str) -> TestResponse {
    server
        .post("/api/admin/auth/login")
        .add_header("x-forwarded-for", "203.0.113.30")
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// The forced password change from `current` to `new` in the session
/// `token`, as the admin sends it.
async fn change(server: &TestServer, token: &str, current: &str, new: &str) -> TestResponse {
    server
        .post("/api/admin/auth/change-password")
        .add_header(COOKIE, cookie_header(token))
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header("x-forwarded-for", "203.0.113.30")
        .json(&json!({ "current_password": current, "new_password": new }))
        .await
}

/// Asserts that `response` is the `401 invalid_credentials` of every failed
/// sign-in.
fn assert_wrong_password(response: &TestResponse) {
    assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        response.json::<Value>()["error"],
        json!("invalid_credentials")
    );
}

#[tokio::test]
async fn the_printed_password_opens_only_the_forced_password_change() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let (created, notice) = create(&ctx.db, Role::Admin, &ImportGuard::Off).await;
        let user = created.expect("created");
        assert_created(&ctx.db, &user, Role::Admin).await;
        let password = printed_password(&notice);
        let expiry = instant() + LIFETIME;
        assert_eq!(
            notice,
            created_notice(user.id, Role::Admin, &password, expiry)
        );
        assert!(user.verify_password(&password));

        // No issuer, so the issue's rule has nothing to refuse (ADR 0070
        // §2): the sign-in opens the forced change, and nothing else.
        let browser = sign_in(&server, EMAIL, &password).await;
        assert_eq!(browser.status_code(), StatusCode::OK, "{}", browser.text());
        assert_eq!(browser.text(), r#"{"step":"change_password"}"#);
        let session = renewed_cookie(&browser).expect("a session cookie").token;
        let me = server
            .get("/api/admin/auth/me")
            .add_header(COOKIE, cookie_header(&session))
            .await
            .json::<Value>();
        assert_eq!(me["scope"], json!("password_change"));
        assert_eq!(me["access"], json!({}));
        let users = server
            .get("/api/admin/users")
            .add_header(COOKIE, cookie_header(&session))
            .await;
        assert_eq!(users.status_code(), StatusCode::UNAUTHORIZED);
        // A script gets no token with it.
        let script = server
            .post("/api/admin/auth/token")
            .add_header("x-forwarded-for", "203.0.113.30")
            .json(&json!({ "email": EMAIL, "password": password }))
            .await;
        assert_eq!(script.status_code(), StatusCode::FORBIDDEN);
        assert_eq!(
            script.json::<Value>()["error"],
            json!("password_change_required")
        );

        // The change sets the person's own password and ends the temporary
        // one; then the admin role's full session opens.
        let changed = change(&server, &session, &password, NEW).await;
        assert_eq!(
            changed.status_code(),
            StatusCode::NO_CONTENT,
            "{}",
            changed.text()
        );
        let stored = account(&ctx.db, EMAIL).await;
        assert!(!stored.must_change_password);
        assert_eq!(stored.temp_password_expires_at, None);
        assert_eq!(stored.temp_password_issued_by, None);
        let full = sign_in(&server, EMAIL, NEW).await;
        assert_eq!(full.text(), r#"{"step":"done"}"#);
        assert_wrong_password(&sign_in(&server, EMAIL, &password).await);
    })
    .await;
}

#[tokio::test]
async fn the_printed_password_opens_nothing_from_its_expiry_on() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let (created, notice) = create(&ctx.db, Role::Writer, &ImportGuard::Off).await;
        created.expect("created");
        let password = printed_password(&notice);
        clock.advance(LIFETIME);
        assert_wrong_password(&sign_in(&server, EMAIL, &password).await);
    })
    .await;
}

#[tokio::test]
async fn the_guard_refuses_before_the_import_and_prints_nothing() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let db = &ctx.db;
        let guard = ImportGuard::new("production", false);
        let (refused, printed) = create(db, Role::Admin, &guard).await;
        let message = refused.expect_err("refused").to_string();
        assert!(
            message.starts_with(
                "Refusing to create an account in the `production` environment: the cut-over \
                 import has not run here"
            ),
            "{message}"
        );
        assert!(message.contains("before_import:yes"), "{message}");
        assert_eq!(printed, "");
        assert_eq!(totals(db).await, [0, 0, 0]);

        // An entry of another action, or one that rolled back, is no import.
        let import = || Entry {
            entity: Some(EntityRef::table("users")),
            ..Entry::new(Action::Import)
        };
        let dry_run = db.begin().await.expect("begin");
        activity_log::record(&dry_run, Actor::Import, import())
            .await
            .expect("record");
        dry_run.rollback().await.expect("roll back");
        activity_log::record(db, Actor::System, Entry::new(Action::Create))
            .await
            .expect("record");
        let (refused, printed) = create(db, Role::Admin, &guard).await;
        assert!(refused.is_err());
        assert_eq!((printed.as_str(), totals(db).await), ("", [0, 0, 1]));

        // Once the import has committed, the guard lets the run through.
        activity_log::record(db, Actor::Import, import())
            .await
            .expect("record");
        let (created, printed) = create(db, Role::Admin, &guard).await;
        assert_created(db, &created.expect("created"), Role::Admin).await;
        assert_ne!(printed, "");
    })
    .await;
}

#[tokio::test]
async fn before_import_lifts_the_guard_on_a_fresh_database() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let guard = ImportGuard::new("production", true);
        let (created, printed) = create(&ctx.db, Role::Admin, &guard).await;
        assert_created(&ctx.db, &created.expect("created"), Role::Admin).await;
        printed_password(&printed);
        assert_eq!(totals(&ctx.db).await, [1, 1, 2]);
    })
    .await;
}
