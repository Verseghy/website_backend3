//! The per-account throttle of the two password sign-ins through HTTP
//! (ADR 0023 §3): the sixth attempt after five failures answers
//! `429 too_many_attempts` with `Retry-After`, also with the right password,
//! after one query and no password verification; later failures double the
//! lock up to 15 minutes; a sign-in and a day without a failure clear the
//! counter; an address without an account gets exactly the same answers, and
//! its failures do the same database work (research: DECISIONS R32 (D150));
//! and when nothing can be counted, no sign-in tells whether its password was
//! right, not by its time either.
//!
//! Every account and password is invented.

use std::{
    fmt,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::auth::{self, sign_in_rules},
    domain::throttle::ThrottleKey,
    models::{
        activity_log, login_throttle, login_throttle_accounts,
        users::{self, ActiveModel, Model},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ConnectOptions, ConnectionTrait, Database, DatabaseConnection,
    EntityTrait, PaginatorTrait, TransactionTrait,
};
use serde_json::{Value, json};
use tracing::{
    Event, Metadata, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};

use crate::support::{
    concurrent::{commit_once_one_waits, with_second_pool},
    test_server, with_app_at, with_server_at,
};

const LOGIN: &str = "/api/admin/auth/login";
const TOKEN: &str = "/api/admin/auth/token";
/// The password of every account below.
const PASSWORD: &str = "helyes jelszó 2026";
const WRONG: &str = "rossz jelszó";
/// An address with an account, and one without.
const KNOWN: &str = "szerkeszto@example.test";
const UNKNOWN: &str = "nincs@example.test";

fn instant() -> DateTime<Utc> {
    "2026-12-07T08:00:00Z".parse().expect("RFC 3339")
}

/// Inserts the live, active account [`KNOWN`].
async fn account(ctx: &AppContext) -> Model {
    ActiveModel {
        email: ActiveValue::Set(Some(KNOWN.to_owned())),
        name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
        password_hash: ActiveValue::Set(Some(users::hash_password(PASSWORD).expect("hash"))),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert the account")
}

async fn sign_in(server: &TestServer, path: &str, email: &str, password: &str) -> TestResponse {
    server
        .post(path)
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// Counts `count` failures of `email` at `at` without a request, so a test
/// of what follows them hashes no password.
async fn earlier_failures(ctx: &AppContext, email: &str, count: u32, at: DateTime<Utc>) {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let txn = ctx.db.begin().await.expect("begin");
    for _ in 0..count {
        login_throttle::record_failure(&txn, throttle, at, &ThrottleKey::email(email))
            .await
            .expect("write")
            .expect("not locked");
    }
    txn.commit().await.expect("commit");
}

/// Everything a client can see of a response, except the two headers that
/// differ on every response: the `x-request-id` and the `date`.
fn observable(response: &TestResponse) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut headers = response.headers().clone();
    headers.remove("x-request-id");
    headers.remove("date");
    (
        response.status_code(),
        headers,
        response.as_bytes().to_vec(),
    )
}

/// Asserts that `response` is the throttle's refusal with `retry_after`
/// seconds to wait, and opens no session.
fn assert_throttled(response: &TestResponse, retry_after: &str, case: &str) {
    assert_eq!(
        response.status_code(),
        StatusCode::TOO_MANY_REQUESTS,
        "{case}"
    );
    assert_eq!(response.header("retry-after"), retry_after, "{case}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!("too_many_attempts"), "{case}");
    assert_eq!(
        (&body["field"], &body["params"]),
        (&json!(null), &json!({})),
        "{case}"
    );
    assert!(response.maybe_header("set-cookie").is_none(), "{case}");
}

#[tokio::test]
async fn the_sixth_attempt_is_locked_alike_with_and_without_an_account() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let user = account(&ctx).await;
        // Five failures, spread over the two sign-ins and two spellings.
        for (path, upper) in [
            (LOGIN, false),
            (TOKEN, false),
            (LOGIN, true),
            (TOKEN, true),
            (LOGIN, false),
        ] {
            let spell = |email: &str| {
                if upper {
                    email.to_uppercase()
                } else {
                    email.to_owned()
                }
            };
            let known = sign_in(&server, path, &spell(KNOWN), WRONG).await;
            let unknown = sign_in(&server, path, &spell(UNKNOWN), WRONG).await;
            assert_eq!(known.status_code(), StatusCode::UNAUTHORIZED);
            assert!(known.maybe_header("retry-after").is_none());
            assert_eq!(observable(&known), observable(&unknown));
        }

        // The sixth is refused at both sign-ins, with the right password too,
        // and in every spelling.
        clock.advance(TimeDelta::milliseconds(20_500));
        for path in [LOGIN, TOKEN] {
            for spell in [str::to_lowercase, str::to_uppercase] {
                let known = sign_in(&server, path, &spell(KNOWN), PASSWORD).await;
                assert_throttled(&known, "40", path);
                let unknown = sign_in(&server, path, &spell(UNKNOWN), PASSWORD).await;
                assert_eq!(observable(&known), observable(&unknown), "{path}");
            }
        }
        // A refused attempt wrote nothing: five `login_failed` of the known
        // account, and no change of the account.
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the log");
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.action.as_str(), entry.entity_id))
                .collect::<Vec<_>>(),
            [("login_failed", Some(user.id)); 5]
        );
        let stored = Model::find_by_pid(&ctx.db, &user.pid.to_string()).await;
        assert_eq!(stored.expect("the account"), user);

        // When the minute is over the right password signs in, which clears
        // the counter, also in another spelling than the failures'; the
        // unknown address keeps its own.
        clock.set(instant() + TimeDelta::minutes(1));
        let signed_in = sign_in(&server, LOGIN, &KNOWN.to_uppercase(), PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
        let counters = login_throttle_accounts::Entity::find().count(&ctx.db).await;
        assert_eq!(counters.expect("count"), 1);
    })
    .await;
}

#[tokio::test]
async fn failures_after_a_lock_double_it_up_to_fifteen_minutes() {
    with_server_at(instant(), |server, ctx, clock| async move {
        account(&ctx).await;
        earlier_failures(&ctx, KNOWN, 5, instant()).await;
        let mut lock = 1;
        for next in [2, 4, 8, 15, 15] {
            clock.advance(TimeDelta::minutes(lock) - TimeDelta::seconds(1));
            let locked = sign_in(&server, LOGIN, KNOWN, WRONG).await;
            assert_throttled(&locked, "1", &format!("the last second of {lock} min"));
            clock.advance(TimeDelta::seconds(1));
            let failed = sign_in(&server, LOGIN, KNOWN, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED, "{lock} min");
            let locked = sign_in(&server, LOGIN, KNOWN, WRONG).await;
            assert_throttled(
                &locked,
                &(next * 60).to_string(),
                &format!("after {lock} min"),
            );
            lock = next;
        }
        // A day after the last failure the counter starts again.
        clock.advance(TimeDelta::days(1));
        for _ in 0..2 {
            let failed = sign_in(&server, LOGIN, KNOWN, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED);
        }
    })
    .await;
}

#[tokio::test]
async fn a_right_password_is_refused_when_its_address_was_locked_meanwhile() {
    // Another attempt, the fifth to fail, commits while the sign-in waits
    // for the counter that it is about to remove.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        earlier_failures(&ctx, KNOWN, 4, instant()).await;
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 1, |pool| async move {
            let fifth = pool.begin().await.expect("begin");
            let key = ThrottleKey::email(KNOWN);
            login_throttle::record_failure(&fifth, throttle, instant(), &key)
                .await
                .expect("write")
                .expect("the fifth failure");
            let (response, ()) = tokio::join!(
                sign_in(&server, LOGIN, KNOWN, PASSWORD),
                commit_once_one_waits(&ctx.db, fifth)
            );
            assert_throttled(&response, "60", "locked meanwhile");
            let stored = Model::find_by_pid(&ctx.db, &user.pid.to_string()).await;
            assert_eq!(stored.expect("the account"), user);
            let entries = activity_log::Entity::find().count(&ctx.db).await;
            assert_eq!(entries.expect("count"), 0);
        })
        .await;
    })
    .await;
}

/// Makes the database refuse every write of a throttle counter, while it
/// still answers reads.
async fn refuse_throttle_writes(ctx: &AppContext) {
    ctx.db
        .execute_unprepared(
            "CREATE FUNCTION refuse_write() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'test: the throttle refuses writes'; END $$; \
             CREATE TRIGGER refuse_write BEFORE INSERT OR UPDATE OR DELETE \
             ON login_throttle_accounts FOR EACH STATEMENT EXECUTE FUNCTION refuse_write();",
        )
        .await
        .expect("create the refusing trigger");
}

#[tokio::test]
async fn no_sign_in_tells_anything_when_failures_cannot_be_counted() {
    // A `401` for a wrong password here would allow unlimited guesses.
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        refuse_throttle_writes(&ctx).await;
        let right = sign_in(&server, LOGIN, KNOWN, PASSWORD).await;
        assert_eq!(right.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(right.maybe_header("set-cookie").is_none());
        for (email, case) in [(KNOWN, "wrong password"), (UNKNOWN, "unknown address")] {
            let response = sign_in(&server, LOGIN, email, WRONG).await;
            assert_eq!(observable(&response), observable(&right), "{case}");
        }
        let entries = activity_log::Entity::find().count(&ctx.db).await;
        assert_eq!(entries.expect("count"), 0);
    })
    .await;
}

#[tokio::test]
async fn a_right_password_that_fails_late_costs_what_a_wrong_one_costs() {
    // A right password whose sign-in cannot be recorded has verified its
    // Argon2id hash only, so it must verify the bcrypt dummy before its
    // `500`; a faster `500` would tell that the password was right. The
    // method is that of `no_failed_sign_in_costs_much_more_than_another`
    // (tests/models/users.rs): the fastest run of each, because load on the
    // machine only slows a run down, and at least eight rounds, because on a
    // busy machine the first few say little. Unlike that test, this one
    // measures the time that passes, not CPU time.
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        refuse_throttle_writes(&ctx).await;
        let mut right = Duration::MAX;
        let mut wrong = Duration::MAX;
        let mut bcrypt_check = Duration::MAX;
        for round in 1..=30 {
            for (password, fastest) in [(PASSWORD, &mut right), (WRONG, &mut wrong)] {
                let start = Instant::now();
                let response = sign_in(&server, LOGIN, KNOWN, password).await;
                *fastest = start.elapsed().min(*fastest);
                assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            }
            let start = Instant::now();
            users::verify_dummy_legacy_password(PASSWORD);
            bcrypt_check = start.elapsed().min(bcrypt_check);
            if round >= 8 && right.abs_diff(wrong) < bcrypt_check / 2 {
                return;
            }
        }
        panic!("right {right:?}, wrong {wrong:?}, one bcrypt check {bcrypt_check:?}");
    })
    .await;
}

/// The statements that sqlx logs, in order. sqlx logs every statement but
/// `BEGIN` and `SAVEPOINT`, each of which a logged one ends.
#[derive(Debug, Clone, Default)]
struct StatementLog(Arc<Mutex<Vec<String>>>);

impl StatementLog {
    /// The statements since the last call.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().expect("the log"))
    }
}

/// Reads a statement from its event: sqlx puts a short one into `summary`
/// and a longer one, whole, into `db.statement`.
#[derive(Default)]
struct StatementText {
    summary: String,
    statement: String,
}

impl Visit for StatementText {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "summary" => value.clone_into(&mut self.summary),
            "db.statement" => value.trim().clone_into(&mut self.statement),
            _ => {}
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn fmt::Debug) {}
}

impl Subscriber for StatementLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut text = StatementText::default();
        event.record(&mut text);
        let statement = if text.statement.is_empty() {
            text.summary
        } else {
            text.statement
        };
        self.0.lock().expect("the log").push(statement);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// The two sign-ins on a pool of their own that logs its statements, which a
/// [`StatementLog`] of the test's thread records: the test configuration
/// turns sqlx's log off. Close the pool before the test ends.
async fn logging_server(ctx: &AppContext) -> (TestServer, DatabaseConnection) {
    let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
    options.max_connections(1).min_connections(1);
    let pool = Database::connect(options).await.expect("a logging pool");
    let mut logged = ctx.clone();
    logged.db = pool.clone();
    let router = Router::new()
        .route(LOGIN, post(auth::login))
        .route(TOKEN, post(auth::token))
        .with_state(logged);
    (test_server(router), pool)
}

#[tokio::test]
async fn a_locked_attempt_runs_one_query_and_verifies_no_password() {
    // ADR 0023 §3, "Order of checks". `users::Model::authenticate` looks the
    // account up before it verifies anything, so an attempt that only read
    // the counter has verified nothing.
    with_app_at(instant(), |_router, ctx, _clock| async move {
        account(&ctx).await;
        for email in [KNOWN, UNKNOWN] {
            earlier_failures(&ctx, email, 5, instant()).await;
        }
        let (server, pool) = logging_server(&ctx).await;
        let log = StatementLog::default();
        let guard = tracing::subscriber::set_default(log.clone());
        for (path, email) in [
            (LOGIN, KNOWN),
            (LOGIN, UNKNOWN),
            (TOKEN, KNOWN),
            (TOKEN, UNKNOWN),
        ] {
            log.take();
            let response = sign_in(&server, path, email, PASSWORD).await;
            let statements = log.take();
            assert_throttled(&response, "60", path);
            let [only] = &statements[..] else {
                panic!("{path}, {email}: one statement expected: {statements:#?}");
            };
            assert!(
                only.starts_with("SELECT") && only.contains("login_throttle_accounts"),
                "{path}, {email}: {only}"
            );
        }
        drop(guard);
        pool.close().await.expect("close the logging pool");
    })
    .await;
}

#[tokio::test]
async fn a_failure_does_the_same_database_work_with_and_without_an_account() {
    // Research: DECISIONS R32 (D150): every failure commits one transaction
    // before its `401`, with the same number of statements for both
    // addresses.
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (server, pool) = logging_server(&ctx).await;
        let log = StatementLog::default();
        let guard = tracing::subscriber::set_default(log.clone());

        // The first failure of each address, then its second.
        for attempt in 1..=2 {
            log.take();
            let known = sign_in(&server, LOGIN, KNOWN, WRONG).await;
            let known_statements = log.take();
            let unknown = sign_in(&server, LOGIN, UNKNOWN, WRONG).await;
            let unknown_statements = log.take();
            assert_eq!(known.status_code(), StatusCode::UNAUTHORIZED);
            assert_eq!(observable(&known), observable(&unknown));

            let heads: Vec<&str> = known_statements
                .iter()
                .map(|statement| statement.split(' ').next().expect("a word"))
                .collect();
            assert_eq!(
                heads,
                [
                    "SELECT", "SELECT", "INSERT", "UPDATE", "INSERT", "RELEASE", "COMMIT"
                ],
                "attempt {attempt}: {known_statements:#?}"
            );
            // The same statements; only the savepoint ends differently.
            let rolled_back: Vec<String> = known_statements
                .iter()
                .map(|statement| statement.replace("RELEASE SAVEPOINT", "ROLLBACK TO SAVEPOINT"))
                .collect();
            assert_eq!(unknown_statements, rolled_back, "attempt {attempt}");
        }
        drop(guard);
        pool.close().await.expect("close the logging pool");

        // Only the known account has entries.
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the log");
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.action.as_str(), entry.entity_id))
                .collect::<Vec<_>>(),
            [("login_failed", Some(user.id)); 2]
        );
    })
    .await;
}
