//! The two throttles of the two password sign-ins through HTTP (ADR 0023 §3).
//!
//! Per account: the sixth attempt after five failures answers
//! `429 too_many_attempts` with `Retry-After`, also with the right password,
//! after one query and no password verification; later failures double the
//! lock up to 15 minutes; a sign-in and a day without a failure clear the
//! counter; an address without an account gets exactly the same answers, and
//! its failures do the same database work (research: DECISIONS R32 (D150));
//! and when nothing can be counted, no sign-in tells whether its password was
//! right, not by its time either.
//!
//! Per client address: the 21st attempt after twenty failures within 15
//! minutes is refused the same way, whatever account it names, also when the
//! twentieth fails while its password is being verified, while other clients
//! still sign in. A client address that a request names itself, before the one
//! that the router appends, neither hides the client nor counts against that
//! address (ADR 0023 §2). The addresses of one IPv6 /64 network count as one
//! client (ADR 0050 §3), and the activity log keeps each of them in full.
//!
//! The metrics count every failure, lock and refusal, with and without an
//! account (ADR 0023 §9).
//!
//! Every account and password is invented, and the client addresses come
//! from the documentation ranges of RFC 5737 and RFC 3849.

use std::{
    fmt,
    net::IpAddr,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::{
        admin::auth::{self, sign_in_rules},
        metrics::Metrics,
    },
    domain::throttle::ThrottleKey,
    models::{
        activity_log, login_throttle, login_throttle_accounts,
        users::{self, ActiveModel, Model},
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::AppContext, controller::middleware::remote_ip::ClientIpSource};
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
    hashing_cost::{count_hashes_of, password_check},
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
/// Two clients, as the router names them in `X-Forwarded-For`.
const CLIENT: &str = "203.0.113.9";
const OTHER_CLIENT: &str = "203.0.113.10";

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

/// [`sign_in`] from the client address `client`.
async fn sign_in_from(
    server: &TestServer,
    client: &str,
    path: &str,
    email: &str,
    password: &str,
) -> TestResponse {
    server
        .post(path)
        .add_header("x-forwarded-for", client)
        .json(&json!({ "email": email, "password": password }))
        .await
}

/// [`earlier_failures_from`] the client address [`CLIENT`].
async fn earlier_failures_of_the_client(ctx: &AppContext, count: u32, at: DateTime<Utc>) {
    earlier_failures_from(ctx, CLIENT, count, at).await;
}

/// Counts one failure from the client address `client` at `at` for each of
/// `count` e-mail addresses without an account, without a request.
async fn earlier_failures_from(ctx: &AppContext, client: &str, count: u32, at: DateTime<Utc>) {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let client: Option<IpAddr> = Some(client.parse().expect("an address"));
    let txn = ctx.db.begin().await.expect("begin");
    for number in 0..count {
        let key = ThrottleKey::email(&format!("{number}@example.test"));
        login_throttle::record_failure(&txn, throttle, at, &key, client)
            .await
            .expect("write")
            .expect("not locked");
    }
    txn.commit().await.expect("commit");
}

/// Counts `count` failures of `email` at `at` without a request, so a test
/// of what follows them hashes no password. No client address counts them.
async fn earlier_failures(ctx: &AppContext, email: &str, count: u32, at: DateTime<Utc>) {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let txn = ctx.db.begin().await.expect("begin");
    for _ in 0..count {
        login_throttle::record_failure(&txn, throttle, at, &ThrottleKey::email(email), None)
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
        // account and the lock that the fifth one started, and no change of
        // the account.
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the log");
        let mut expected = vec![("login_failed", Some(user.id)); 5];
        expected.push(("account_locked", Some(user.id)));
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.action.as_str(), entry.entity_id))
                .collect::<Vec<_>>(),
            expected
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

/// The sign-in metrics: failures, account locks, client address locks and
/// refused attempts.
pub(super) fn login_samples(ctx: &AppContext) -> [String; 4] {
    let metrics = ctx.shared_store.get::<Metrics>().expect("the metrics");
    let exposition = metrics.render().expect("render the registry");
    [
        "backend3_login_failures_total ",
        r#"backend3_login_locks_total{target="account"} "#,
        r#"backend3_login_locks_total{target="address"} "#,
        "backend3_login_throttled_total ",
    ]
    .map(|series| {
        let value = exposition
            .lines()
            .find_map(|line| line.strip_prefix(series));
        value.expect(series).to_owned()
    })
}

#[tokio::test]
async fn the_metrics_count_failures_locks_and_refusals_with_and_without_an_account() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        assert_eq!(login_samples(&ctx), ["0", "0", "0", "0"]);
        // The fifth failure of each address, then a refused attempt, also
        // with the right password.
        for (path, email, failed, refused) in [
            (LOGIN, KNOWN, ["1", "1", "0", "0"], ["1", "1", "0", "1"]),
            (TOKEN, UNKNOWN, ["2", "2", "0", "1"], ["2", "2", "0", "2"]),
        ] {
            earlier_failures(&ctx, email, 4, instant()).await;
            let response = sign_in(&server, path, email, WRONG).await;
            assert_eq!(response.status_code(), StatusCode::UNAUTHORIZED);
            assert_eq!(login_samples(&ctx), failed, "{email}");
            let response = sign_in(&server, path, email, PASSWORD).await;
            assert_throttled(&response, "60", email);
            assert_eq!(login_samples(&ctx), refused, "{email}");
        }
        // The twentieth failure of a client, for an address of its own.
        earlier_failures_of_the_client(&ctx, 19, instant()).await;
        for (status, samples) in [
            (StatusCode::UNAUTHORIZED, ["3", "2", "1", "2"]),
            (StatusCode::TOO_MANY_REQUESTS, ["3", "2", "1", "3"]),
        ] {
            let response = sign_in_from(&server, CLIENT, LOGIN, "masik@example.test", WRONG).await;
            assert_eq!(response.status_code(), status);
            assert_eq!(login_samples(&ctx), samples, "{status}");
        }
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
            login_throttle::record_failure(&fifth, throttle, instant(), &key, None)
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

#[tokio::test]
async fn the_twenty_first_attempt_of_a_client_is_refused_whatever_it_names() {
    with_server_at(instant(), |server, ctx, clock| async move {
        let user = account(&ctx).await;
        // Twenty failures, ten minutes apart from the first to the last; the
        // last two come through the two sign-ins.
        earlier_failures_of_the_client(&ctx, 18, instant()).await;
        clock.advance(TimeDelta::minutes(10));
        for path in [LOGIN, TOKEN] {
            let failed = sign_in_from(&server, CLIENT, path, KNOWN, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED, "{path}");
        }

        // The 21st is refused at both, with the right password too, until
        // the first failures are 15 minutes old. A value that the client
        // itself puts into the header changes nothing.
        let forged = format!("{OTHER_CLIENT}, {CLIENT}");
        for path in [LOGIN, TOKEN] {
            for client in [CLIENT, &forged] {
                let known = sign_in_from(&server, client, path, KNOWN, PASSWORD).await;
                assert_throttled(&known, "300", path);
                let unknown = sign_in_from(&server, client, path, UNKNOWN, PASSWORD).await;
                assert_eq!(observable(&known), observable(&unknown), "{path}");
            }
        }
        // No account is locked by it: another client signs in.
        let other = sign_in_from(&server, OTHER_CLIENT, LOGIN, KNOWN, PASSWORD).await;
        assert_eq!(other.status_code(), StatusCode::OK);
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the log");
        let mut actions: Vec<_> = entries
            .iter()
            .map(|entry| (entry.action.as_str(), entry.entity_id))
            .collect();
        actions.sort_unstable();
        assert_eq!(
            actions,
            [
                ("login", Some(user.id)),
                ("login_failed", Some(user.id)),
                ("login_failed", Some(user.id))
            ]
        );

        // Once there is room the right password signs in.
        clock.advance(TimeDelta::minutes(5));
        let signed_in = sign_in_from(&server, CLIENT, LOGIN, KNOWN, PASSWORD).await;
        assert_eq!(signed_in.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn a_value_of_the_clients_own_neither_hides_nor_blames_an_address() {
    // ADR 0023 §2: the rightmost value counts, the one that the router
    // appends, in one header line or in the last of several.
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        let attempt = async |forwarded_for: &[&str], password: &str| {
            let mut request = server
                .post(LOGIN)
                .json(&json!({ "email": KNOWN, "password": password }));
            for line in forwarded_for {
                request = request.add_header("x-forwarded-for", *line);
            }
            request.await
        };
        let one_line = format!("{OTHER_CLIENT}, {CLIENT}");
        let forms = [vec![one_line.as_str()], vec![OTHER_CLIENT, CLIENT]];

        // The 19th and the 20th failure of the client count although it names
        // another address before its own, so the 21st attempt is refused.
        earlier_failures_of_the_client(&ctx, 18, instant()).await;
        for form in &forms {
            let failed = attempt(form, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED, "{form:?}");
        }
        for form in &forms {
            let refused = attempt(form, PASSWORD).await;
            assert_throttled(&refused, "900", &format!("{form:?}"));
        }
        // The address that it named has no failure, and signs in while it
        // names the client's.
        let other = attempt(&[CLIENT, OTHER_CLIENT], PASSWORD).await;
        assert_eq!(other.status_code(), StatusCode::OK);

        // The activity log has the same addresses, never a named one.
        let mut entries: Vec<_> = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the log")
            .iter()
            .map(|entry| {
                let address = entry.client_address().expect("an address");
                (entry.action.clone(), address.to_string())
            })
            .collect();
        entries.sort_unstable();
        assert_eq!(
            entries,
            [
                ("login", OTHER_CLIENT),
                ("login_failed", CLIENT),
                ("login_failed", CLIENT)
            ]
            .map(|(action, address)| (action.to_owned(), address.to_owned()))
        );
    })
    .await;
}

#[tokio::test]
async fn the_addresses_of_one_ipv6_network_reach_the_limit_together() {
    // ADR 0050 §3: an IPv6 client is counted by its /64 network.
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        // Twenty failures from four addresses of one /64; the last two come
        // through the two sign-ins.
        for client in ["2001:db8:0:7::1", "2001:db8:0:7:ffff:ffff:ffff:ffff"] {
            earlier_failures_from(&ctx, client, 9, instant()).await;
        }
        let failing = ["2001:db8:0:7::2", "2001:db8:0:7:a:b:c:d"];
        for (path, client) in [LOGIN, TOKEN].into_iter().zip(failing) {
            let failed = sign_in_from(&server, client, path, KNOWN, WRONG).await;
            assert_eq!(failed.status_code(), StatusCode::UNAUTHORIZED, "{client}");
        }

        // The 21st is refused, also from an address that never failed.
        for client in [failing[0], "2001:db8:0:7::3"] {
            let refused = sign_in_from(&server, client, LOGIN, KNOWN, PASSWORD).await;
            assert_throttled(&refused, "900", client);
        }
        // The networks next to it still sign in.
        let others = ["2001:db8:0:6:ffff:ffff:ffff:ffff", "2001:db8:0:8::1"];
        for client in others {
            let signed_in = sign_in_from(&server, client, LOGIN, KNOWN, PASSWORD).await;
            assert_eq!(signed_in.status_code(), StatusCode::OK, "{client}");
        }

        // Each entry of the log holds the full address.
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("read the log");
        let mut logged: Vec<_> = entries
            .iter()
            .map(|entry| (entry.action.as_str(), entry.client_address()))
            .collect();
        logged.sort_unstable();
        let mut expected = [
            ("login_failed", failing[0]),
            ("login_failed", failing[1]),
            ("login", others[0]),
            ("login", others[1]),
        ]
        .map(|(action, client)| (action, client.parse::<IpAddr>().ok()));
        expected.sort_unstable();
        assert_eq!(logged, expected);
    })
    .await;
}

#[tokio::test]
async fn a_right_password_is_refused_when_its_client_filled_its_window_meanwhile() {
    // The client's 20th failure, for another address, commits while the
    // sign-in waits for the window that it checks once more. The account
    // itself is never locked.
    with_server_at(instant(), |server, ctx, _clock| async move {
        let user = account(&ctx).await;
        earlier_failures_of_the_client(&ctx, 19, instant()).await;
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 1, |pool| async move {
            let twentieth = pool.begin().await.expect("begin");
            let key = ThrottleKey::email(UNKNOWN);
            login_throttle::record_failure(
                &twentieth,
                throttle,
                instant(),
                &key,
                CLIENT.parse().ok(),
            )
            .await
            .expect("write")
            .expect("the twentieth failure");
            let (response, ()) = tokio::join!(
                sign_in_from(&server, CLIENT, LOGIN, KNOWN, PASSWORD),
                commit_once_one_waits(&ctx.db, twentieth)
            );
            assert_throttled(&response, "900", "the window filled meanwhile");
            let stored = Model::find_by_pid(&ctx.db, &user.pid.to_string()).await;
            assert_eq!(stored.expect("the account"), user);
            let entries = activity_log::Entity::find().count(&ctx.db).await;
            assert_eq!(entries.expect("count"), 0);
        })
        .await;
    })
    .await;
}

/// Makes the database refuse every write to `table`, one of the throttle's
/// two, while it still answers reads.
pub(super) async fn refuse_throttle_writes(ctx: &AppContext, table: &str) {
    ctx.db
        .execute_unprepared(&format!(
            "CREATE FUNCTION refuse_write() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'test: the throttle refuses writes'; END $$; \
             CREATE TRIGGER refuse_write BEFORE INSERT OR UPDATE OR DELETE \
             ON {table} FOR EACH STATEMENT EXECUTE FUNCTION refuse_write();",
        ))
        .await
        .expect("create the refusing trigger");
}

#[tokio::test]
async fn no_sign_in_tells_anything_when_failures_cannot_be_counted() {
    // A `401` for a wrong password here, or a session for a right one, would
    // allow unlimited guesses. One table that takes no writes is enough: a
    // failure counts on both or on neither.
    for table in ["login_throttle_accounts", "login_throttle_addresses"] {
        with_server_at(instant(), |server, ctx, _clock| async move {
            account(&ctx).await;
            refuse_throttle_writes(&ctx, table).await;
            let right = sign_in_from(&server, CLIENT, LOGIN, KNOWN, PASSWORD).await;
            assert_eq!(
                right.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{table}"
            );
            assert!(right.maybe_header("set-cookie").is_none(), "{table}");
            for (email, case) in [(KNOWN, "wrong password"), (UNKNOWN, "unknown address")] {
                let response = sign_in_from(&server, CLIENT, LOGIN, email, WRONG).await;
                assert_eq!(observable(&response), observable(&right), "{table}, {case}");
            }
            let entries = activity_log::Entity::find().count(&ctx.db).await;
            assert_eq!(entries.expect("count"), 0, "{table}");
        })
        .await;
    }
}

#[tokio::test]
async fn a_right_password_that_fails_late_costs_what_a_wrong_one_costs() {
    // A right password whose sign-in cannot be recorded must have verified
    // the bcrypt dummy too before its `500`; a faster `500` would tell that
    // the password was right.
    with_server_at(instant(), |server, ctx, _clock| async move {
        account(&ctx).await;
        refuse_throttle_writes(&ctx, "login_throttle_accounts").await;
        let count = count_hashes_of(&ctx);
        for password in [PASSWORD, WRONG] {
            let response = sign_in(&server, LOGIN, KNOWN, password).await;
            assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(count.take(), password_check(), "{password}");
        }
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
/// turns sqlx's log off. The client address is resolved as in production
/// (ADR 0023 §2). Close the pool before the test ends.
async fn logging_server(ctx: &AppContext) -> (TestServer, DatabaseConnection) {
    let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
    options.max_connections(1).min_connections(1);
    let pool = Database::connect(options).await.expect("a logging pool");
    let mut logged = ctx.clone();
    logged.db = pool.clone();
    let router = Router::new()
        .route(LOGIN, post(auth::login))
        .route(TOKEN, post(auth::token))
        .layer(ClientIpSource::RightmostXForwardedFor.into_extension())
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
        let locked = "zarolt@example.test";
        earlier_failures(&ctx, locked, 5, instant()).await;
        // A window that is full for another ten minutes.
        earlier_failures_of_the_client(&ctx, 20, instant() - TimeDelta::minutes(5)).await;
        let (server, pool) = logging_server(&ctx).await;
        let log = StatementLog::default();
        let guard = tracing::subscriber::set_default(log.clone());
        for path in [LOGIN, TOKEN] {
            for (client, email, retry_after) in [
                (OTHER_CLIENT, locked, "60"),
                (CLIENT, KNOWN, "600"),
                (CLIENT, UNKNOWN, "600"),
                (CLIENT, locked, "600"),
            ] {
                let case = format!("{path}, {client}, {email}");
                log.take();
                let response = sign_in_from(&server, client, path, email, PASSWORD).await;
                let statements = log.take();
                assert_throttled(&response, retry_after, &case);
                let [only] = &statements[..] else {
                    panic!("{case}: one statement expected: {statements:#?}");
                };
                assert!(
                    only.starts_with("SELECT") && only.contains("login_throttle_accounts"),
                    "{case}: {only}"
                );
            }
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
    // addresses, also when it locks the address.
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let user = account(&ctx).await;
        let (server, pool) = logging_server(&ctx).await;
        let log = StatementLog::default();
        let guard = tracing::subscriber::set_default(log.clone());

        // What a failure runs: the two lookups, the two throttle rows and one
        // entry, or two when it locks.
        let counts = ["SELECT", "SELECT", "INSERT", "INSERT", "UPDATE", "UPDATE"];
        let entry = ["INSERT", "RELEASE"];
        // The first failure of each address, its second, and its fifth.
        for (attempt, entries) in [(1, 1), (2, 1), (5, 2)] {
            if attempt == 5 {
                for email in [KNOWN, UNKNOWN] {
                    earlier_failures(&ctx, email, 2, instant()).await;
                }
            }
            log.take();
            let known = sign_in_from(&server, CLIENT, LOGIN, KNOWN, WRONG).await;
            let known_statements = log.take();
            let unknown = sign_in_from(&server, CLIENT, LOGIN, UNKNOWN, WRONG).await;
            let unknown_statements = log.take();
            assert_eq!(known.status_code(), StatusCode::UNAUTHORIZED);
            assert_eq!(observable(&known), observable(&unknown));

            let heads: Vec<&str> = known_statements
                .iter()
                .map(|statement| statement.split(' ').next().expect("a word"))
                .collect();
            assert_eq!(
                heads,
                [&counts[..], &entry.repeat(entries), &["COMMIT"]].concat(),
                "attempt {attempt}: {known_statements:#?}"
            );
            // The same statements; only the savepoints end differently.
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
            [
                "login_failed",
                "login_failed",
                "login_failed",
                "account_locked"
            ]
            .map(|action| (action, Some(user.id)))
        );
    })
    .await;
}
