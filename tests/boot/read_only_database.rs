//! backend3 on a read-only database, as the reverse move of the cut-over
//! leaves it (ADR 0003 §8 and "What must be true"; `docs/design/cutover.md`
//! §9.2): the application is started as in production, without a migration and
//! with the Postgres queue, on a database that refuses writes.
//!
//! - It starts and stays ready, although Loco's set-up of the job queue
//!   writes at every start, and its worker waits without filling the log
//!   (`src/workers/read_only_queue.rs`).
//! - Every public route of Loco's route table answers its samples.
//! - A flush of the read counts that PostgreSQL refuses is logged once and
//!   tried again, and fails neither a request nor the end of the server.
//! - Nobody can sign in, and a session that was opened before goes on: it
//!   reads the records that somebody has to redo in the old admin.
//! - Once the database takes writes, the worker and the read counts go on in
//!   the same process.
//!
//! Every test proves with a write of its own, on a connection of the server's
//! pool, that the database really refuses it ([`assert_refuses_writes`]): the
//! setting reaches only the sessions that begin after it, so a test could
//! otherwise pass on a writable one.

use std::{pin::pin, slice::from_ref, time::Duration};

use axum::http::{
    StatusCode,
    header::{ETAG, IF_NONE_MATCH, ORIGIN},
};
use backend3::{
    app::App,
    domain::{authz::Role, session::SessionScope},
    models::{
        job_queue::{JobsByStatus, jobs_by_status, refuses_writes},
        users,
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    bgworker::pg::initialize_database,
    boot::{BootResult, StartMode},
    config::{Config, QueueConfig, WorkerMode},
    environment::Environment,
};
use sea_orm::{
    AccessMode, ActiveValue, ConnectionTrait, DatabaseConnection, TransactionTrait as _,
};
use serde_json::{Value, json};

use crate::{
    requests::request_log::Log,
    support::{
        ADMIN_ORIGIN,
        admin_probe::{account_with, session_token},
        child_database_url,
        concurrent::database_default,
        enqueue_job, fixtures, install_test_clock, load_committed_config, public_routes,
        public_samples::{ROUTE_SAMPLES, fixtures_of, suite_now},
        read_counts::{generous, stored_reads},
        session_refresh::{cookie_header, renewed_cookie},
        test_server, time_limit, wait_for_children_to_disconnect, with_app,
    },
    workers::read_count_flush::{SOON, lines, serve, until},
};

/// A limit that a healthy query never reaches.
const GENEROUS: Duration = Duration::from_secs(30);

/// How long the worker runs on the read-only database. Loco's own loop would
/// have asked for a job, and written an error, once in each second of it.
const WORKER_RUN: Duration = Duration::from_secs(3);

/// The password of the account that tries to sign in.
const PASSWORD: &str = "helyes jelszó 2026";

/// The test's configuration with production's way to run jobs: the Postgres
/// queue of config/development.yaml, which `config_files.rs` keeps like
/// production's but for the pause between two polls, which is one second
/// here, and no migration at boot.
///
/// - `ctx`: the test's context; the server uses its database.
fn production_like(ctx: &AppContext) -> Config {
    let mut config = ctx.config.clone();
    config.database.uri = child_database_url(ctx);
    config.database.auto_migrate = false;
    config.workers.mode = WorkerMode::BackgroundQueue;
    config.queue = load_committed_config(&Environment::Development).queue;
    let Some(QueueConfig::Postgres(queue)) = &mut config.queue else {
        panic!("a Postgres queue, got {:?}", config.queue);
    };
    queue.uri.clone_from(&config.database.uri);
    queue.poll_interval_sec = 1;
    config
}

/// Boots the application as `backend3-cli start` does.
///
/// - `ctx`: the test's context; the server uses its database.
/// - `mode`: the server alone or with its worker.
async fn start(ctx: &AppContext, mode: StartMode) -> BootResult {
    App::boot(mode, &Environment::Test, production_like(ctx))
        .await
        .expect("the application starts")
}

/// Boots the application on the test's database once that refuses writes, as
/// the reverse move does, and shows that it does. A due job waits in the
/// queue then.
///
/// - `ctx`: the test's context. Whoever writes with it writes before: its
///   pool may open a session at any time, which then refuses writes too.
/// - `mode`: the server alone or with its worker.
async fn start_read_only(ctx: &AppContext, mode: StartMode) -> BootResult {
    // The last start before the reverse move sets the queue's table up.
    // Without a worker: a registered worker holds the context, and so the
    // pool of Loco's queue, which nothing here can close. That pool would
    // keep reconnecting, and a connection that is half open when
    // `with_app` blocks the thread to drop the database makes PostgreSQL
    // hold every DROP DATABASE of the server for a minute.
    let writable = start(ctx, StartMode::ServerOnly).await;
    assert!(
        !refuses_writes(&writable.app_context.db)
            .await
            .expect("query")
    );
    stop(writable).await;
    enqueue_job(ctx, -60).await;
    database_default(&ctx.db, "default_transaction_read_only", "on").await;
    let server = start(ctx, mode).await;
    assert_refuses_writes(&server.app_context.db).await;
    server
}

/// Asserts that PostgreSQL refuses a write on `db`, one that would change
/// nothing.
async fn assert_refuses_writes(db: &DatabaseConnection) {
    assert!(refuses_writes(db).await.expect("query"));
    let refused = db
        .execute_unprepared("UPDATE posts SET title = title WHERE false")
        .await
        .expect_err("a read-only database");
    assert!(
        refused.to_string().contains("read-only transaction"),
        "{refused}"
    );
}

/// Lets the test's database take writes again, as an operator does: the
/// setting is taken back, and the sessions that began under it are ended,
/// because each keeps it until its end.
async fn take_writes_again(ctx: &AppContext) {
    // A session that began read-only would be refused the statement itself.
    let txn = ctx
        .db
        .begin_with_config(None, Some(AccessMode::ReadWrite))
        .await
        .expect("begin");
    txn.execute_unprepared(
        "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I RESET \
         default_transaction_read_only', current_database()); END $$",
    )
    .await
    .expect("take the setting back");
    txn.commit().await.expect("commit");
    ctx.db
        .execute_unprepared(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE datname = current_database() AND pid <> pg_backend_pid()",
        )
        .await
        .expect("end the older sessions");
}

/// Closes the main pool of `server` and drops the rest.
async fn stop(server: BootResult) {
    server
        .app_context
        .db
        .close_by_ref()
        .await
        .expect("close the pool");
}

/// The level and the message of each line about the job queue that `log`
/// holds: backend3's own, and Loco's warnings and errors.
fn queue_lines(log: &Log) -> Vec<Value> {
    log.take()
        .into_iter()
        .map(|(_, line)| line)
        .filter(|line| {
            let target = line["target"].as_str().unwrap_or_default();
            target.ends_with("::read_only_queue")
                || (target.starts_with("loco_rs::bgworker") && line["level"] != "INFO")
        })
        .map(|line| json!([line["level"], line["fields"]["message"]]))
        .collect()
}

#[tokio::test]
async fn backend3_starts_and_stays_ready_on_a_read_only_database() {
    with_app(|_router, ctx| async move {
        let (log, _guard) = Log::capture();
        let server = start_read_only(&ctx, StartMode::ServerAndWorker).await;
        let db = &server.app_context.db;
        // Why the start needs a queue of its own. When this passes after a
        // Loco update, `workers::read_only_queue` can go.
        let refused = initialize_database(db.get_postgres_connection_pool())
            .await
            .expect_err("Loco's own set-up writes");
        assert!(
            refused.to_string().contains("read-only transaction"),
            "{refused}"
        );

        let router = server.router.clone().expect("a router");
        let readiness = test_server(router).get("/_readiness").await;
        assert_eq!(readiness.status_code(), StatusCode::OK);

        // The worker waits, takes no job, and says so once.
        let queue = server.app_context.queue_provider.clone().expect("a queue");
        let mut worker = pin!(queue.run(Vec::new()));
        let ended = tokio::time::timeout(WORKER_RUN, &mut worker).await;
        assert!(ended.is_err(), "the worker ended: {ended:?}");
        assert_eq!(
            queue_lines(&log),
            [json!([
                "WARN",
                "the database is read-only: the job queue's table stays as it is, and no job \
                 runs until the database takes writes again"
            ])]
        );
        let jobs = jobs_by_status(db, GENEROUS).await.expect("the queue");
        assert!(
            matches!(&jobs[..], [JobsByStatus { status, jobs: 1, .. }] if status == "queued"),
            "{jobs:?}"
        );

        // And it ends with the server.
        queue.shutdown().expect("stop the worker");
        let ended = tokio::time::timeout(time_limit(GENEROUS), worker).await;
        ended.expect("in time").expect("no error");
        assert_eq!(queue_lines(&log), [Value::Null; 0]);

        stop(server).await;
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn the_worker_goes_on_without_a_restart_once_the_database_takes_writes() {
    with_app(|_router, ctx| async move {
        let (log, _guard) = Log::capture();
        let server = start_read_only(&ctx, StartMode::ServerOnly).await;
        let db = &server.app_context.db;
        // How long a session can live, and keep the setting that it began
        // with, when nobody ends it: `workers::read_only_queue` and
        // cutover.md §9.2 give this number.
        let pool = db.get_postgres_connection_pool();
        assert_eq!(
            pool.options().get_max_lifetime(),
            Some(Duration::from_mins(30))
        );
        let queue = server.app_context.queue_provider.clone().expect("a queue");
        let mut worker = pin!(queue.run(Vec::new()));
        // The worker has asked, and waits.
        let ended = tokio::time::timeout(SOON, &mut worker).await;
        assert!(ended.is_err(), "the worker ended: {ended:?}");
        assert_eq!(queue_lines(&log).len(), 1, "the line of the start");

        take_writes_again(&ctx).await;
        // The test registers no handler for the job, which Loco's own loop
        // says once it has taken it, a moment after the queue shows that.
        let mut said: Vec<Value> = Vec::new();
        let taken = until("the worker has said what became of the job", || {
            said.extend(queue_lines(&log));
            let is_said = said.iter().any(|line| line[0] == "ERROR");
            async move { is_said }
        });
        tokio::select! {
            ended = &mut worker => panic!("the worker ended: {ended:?}"),
            () = taken => {}
        }
        // A worker whose session was ended while it asked says so and asks
        // again.
        said.retain(|line| line[0] != "WARN");
        assert_eq!(
            said,
            [
                json!([
                    "INFO",
                    "the database takes writes: the job queue's worker starts"
                ]),
                json!(["ERROR", "No handler registered for job"]),
            ]
        );
        let jobs = jobs_by_status(&ctx.db, GENEROUS).await.expect("the queue");
        assert!(jobs.iter().all(|jobs| jobs.status != "queued"), "{jobs:?}");
        queue.shutdown().expect("stop the worker");
        let ended = tokio::time::timeout(time_limit(GENEROUS), worker).await;
        ended.expect("in time").expect("no error");

        stop(server).await;
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn every_public_route_answers_on_a_read_only_database() {
    with_app(|_router, ctx| async move {
        fixtures::load(&ctx.db, &fixtures_of(ROUTE_SAMPLES)).await;
        let server = start_read_only(&ctx, StartMode::ServerOnly).await;
        install_test_clock(&server.app_context, suite_now());
        let site = test_server(server.router.clone().expect("a router"));

        let mut wrong = Vec::new();
        // The routes of Loco's own table: one without samples stops the test.
        for route in public_routes(&server.app_context) {
            let samples = ROUTE_SAMPLES
                .iter()
                .find(|samples| samples.route == route)
                .unwrap_or_else(|| panic!("{route} has no samples"));
            let mut targets = vec![samples.target().expect("the base request")];
            for index in 0..samples.query.len() {
                targets.push(samples.reference(index).expect("a reference request").0);
            }
            for target in targets {
                let uri = target.uri();
                let answer = site.get(&uri).await;
                if answer.status_code() != StatusCode::OK {
                    wrong.push(format!("{uri}: {}", answer.status_code()));
                    continue;
                }
                let Some(etag) = answer.maybe_header(ETAG) else {
                    continue;
                };
                let again = site.get(&uri).add_header(IF_NONE_MATCH, etag).await;
                if again.status_code() != StatusCode::NOT_MODIFIED {
                    wrong.push(format!("{uri} again: {}", again.status_code()));
                }
            }
        }
        assert_eq!(wrong, Vec::<String>::new());

        assert_refuses_writes(&server.app_context.db).await;
        stop(server).await;
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn a_refused_flush_is_logged_once_and_its_counts_arrive_once_writes_are_taken() {
    with_app(|_router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let server = start_read_only(&ctx, StartMode::ServerOnly).await;
        let app = &server.app_context;
        let (log, _guard) = Log::capture();
        let refused = json!(["WARN", "server_error", "25006", 1]);

        // A server that is told to stop meanwhile ends well; its last flush
        // says what it could not write, though the cause is the known one.
        let router = || server.router.clone().expect("a router");
        let failed = serve(router(), app, &app.db, (SOON, generous()), |running| {
            let (log, refused) = (&log, &refused);
            async move {
                running.read().await;
                let mut said = Vec::new();
                until("the refusal is logged", || {
                    said.extend(lines(log));
                    let logged = !said.is_empty();
                    async move { logged }
                })
                .await;
                assert_eq!(said, from_ref(refused));
                // Many short waits, so that a test process that stands still
                // for a while loses one of them and not all.
                for _ in 0..20 {
                    tokio::time::sleep(SOON).await;
                }
                assert_eq!(lines(log), [Value::Null; 0], "said once");
                running.stop();
            }
        })
        .await;
        assert!(failed >= 3, "tried again: {failed}");
        assert_eq!(lines(&log), from_ref(&refused), "the last flush");
        assert_eq!(stored_reads(&ctx.db).await, 0);

        let mut said = Vec::new();
        let failed = serve(router(), app, &app.db, (SOON, generous()), |running| {
            let (log, ctx, said) = (&log, &ctx, &mut said);
            async move {
                // The requests go on while the flushes fail.
                running.read().await;
                // Without this wait, the database could take writes again
                // before the first flush, and none would fail.
                until("the refusal is logged", || {
                    said.extend(lines(log));
                    let logged = !said.is_empty();
                    async move { logged }
                })
                .await;
                assert_eq!(running.status("/_readiness").await, 200);
                assert_refuses_writes(&app.db).await;
                take_writes_again(ctx).await;
                // The read of the first server too: this process has kept it.
                until("both reads are stored", || async {
                    stored_reads(&ctx.db).await == 2
                })
                .await;
                assert_eq!(running.status("/_readiness").await, 200);
                running.stop();
            }
        })
        .await;
        assert!(failed >= 1, "{failed}");
        said.extend(lines(&log));
        assert_eq!(said[0][2], "25006", "{said:?}");
        // A flush whose session was ended says that too, as another cause.
        assert!(
            said.iter().filter(|line| line[2] == "25006").count() <= 1,
            "{said:?}"
        );
        assert_eq!(said.last(), Some(&json!(["INFO", null, null, 2])));

        stop(server).await;
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

/// ADR 0006 §4 and ADR 0023 §3: a sign-in whose failure cannot be counted
/// answers the same `500` to everybody, or passwords could be guessed while
/// nothing is counted. So nobody signs in on a read-only database, and
/// cutover.md §9.2 says to do it before.
#[tokio::test]
async fn nobody_signs_in_on_a_read_only_database_and_an_open_session_goes_on() {
    with_app(|_router, ctx| async move {
        let user = account_with(&ctx, "ismert@example.test", &[Role::Admin], &[], |new| {
            let hash = users::hash_password(PASSWORD).expect("hash");
            new.password_hash = ActiveValue::Set(Some(hash));
        })
        .await;
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let session = session_token(&ctx, &user, SessionScope::Admin);
        let server = start_read_only(&ctx, StartMode::ServerOnly).await;
        let admin = test_server(server.router.clone().expect("a router"));

        let (log, _guard) = Log::capture();
        for (case, email, password) in [
            ("the right password", "ismert@example.test", PASSWORD),
            ("a wrong password", "ismert@example.test", "rossz jelszó"),
            ("an unknown address", "nincs.ilyen@example.test", PASSWORD),
        ] {
            let answer = admin
                .post("/api/admin/auth/login")
                .json(&json!({"email": email, "password": password}))
                .await;
            assert_eq!(
                answer.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{case}"
            );
            assert_eq!(
                answer.json::<Value>()["error"],
                "internal_server_error",
                "{case}"
            );
            assert!(renewed_cookie(&answer).is_none(), "{case}");
            // Two lines for each try: the cause, and the answer of a 5xx.
            let errors: Vec<Value> = log
                .take()
                .into_iter()
                .map(|(_, line)| line)
                .filter(|line| line["level"] == "ERROR")
                .map(|line| json!([line["fields"]["message"], line["fields"]["error.sqlstate"]]))
                .collect();
            assert_eq!(
                errors,
                [
                    json!(["controller_error", "25006"]),
                    json!(["response failed", null]),
                ],
                "{case}"
            );
        }

        // The session that was opened before, half an hour ago, reads on and
        // is renewed.
        let later = "2026-10-25T08:30:00Z".parse().expect("an instant");
        install_test_clock(&server.app_context, later);
        for path in [
            format!("/api/admin/posts/{}", fixtures::posts::GALLERY),
            "/api/admin/activity".to_owned(),
            "/api/admin/trash".to_owned(),
        ] {
            let answer = admin
                .get(&path)
                .add_header("cookie", cookie_header(&session))
                .await;
            assert_eq!(answer.status_code(), StatusCode::OK, "{path}");
        }
        let renewed = admin
            .post("/api/admin/auth/refresh")
            .add_header("cookie", cookie_header(&session))
            .add_header(ORIGIN, ADMIN_ORIGIN)
            .await;
        assert_eq!(renewed.status_code(), StatusCode::NO_CONTENT);
        assert!(renewed_cookie(&renewed).is_some());

        assert_refuses_writes(&server.app_context.db).await;
        stop(server).await;
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}
