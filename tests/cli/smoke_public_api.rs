//! `smoke_public_api` end to end through the built `backend3-cli`, in the
//! production environment, whose configuration the nightly rehearsal on
//! staging runs too (cutover.md §5.2 and §7 G8).
//!
//! The rehearsal and gate G8 decide by what the binary gives them: the exit
//! code and the line that starts with `PASSED` or `FAILED`. Only a run in
//! which every check passed exits with 0, so that a run that found the task
//! lock held, and asked nothing, never looks like a passed one (ADR 0143).
//! So these tests read the child's exit code and its stdout, and write the
//! words out, as a script has them, and not as the constants of the code.
//!
//! The server that the child asks is the test's own, in this process, with
//! the fixtures of public-api.md §17.1 (`tests/tasks/smoke_public_api/`,
//! whose tests cover every check). The child connects to the test's database
//! for the task lock alone, and one test makes that database read-only. The
//! keys of the production configuration are made at run time (ADR 0034 §3).

use std::{collections::BTreeSet, time::Duration};

use backend3::tasks::smoke_public_api::TASK_NAME;
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait as _;
use serde_json::Value;

use crate::{
    support::{
        CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, ScratchDir, child_database_url,
        cli_content_mac_key, cli_jwt_secret, cli_totp_key, hold_task_lock, run_cli,
        wait_for_children_to_disconnect, with_app,
    },
    tasks::smoke_public_api::site::{load_site, while_serving},
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_mins(4);

/// `settings.media.public_base_url` of the test configuration, which the
/// answers of the test's server hold.
const MEDIA_BASE: &str = "media_base_url:http://localhost/storage";

/// Runs the task in production at its default log level, against `address`.
///
/// - `ctx`: the test's context, whose database the child locks in.
/// - `address`: the server to ask.
/// - `report`: the report directory.
async fn smoke(ctx: &AppContext, address: &str, report: &str) -> CliRun {
    let (database_url, jwt, totp, mac) = (
        child_database_url(ctx),
        cli_jwt_secret(),
        cli_totp_key(),
        cli_content_mac_key(),
    );
    let arguments = [format!("base_url:{address}"), format!("report:{report}")];
    // The server runs in this task's runtime, so the child is waited for on
    // another thread.
    let run = tokio::task::spawn_blocking(move || {
        let env = [
            ("LOCO_ENV", "production"),
            ("DATABASE_URL", database_url.as_str()),
            ("HOST", "http://localhost"),
            ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
            ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
            ("JWT_SECRET", jwt.as_str()),
            ("TOTP_ENCRYPTION_KEY", totp.as_str()),
            ("CONTENT_MAC_KEY", mac.as_str()),
            // The child really connects to the test database; a loaded machine
            // can exceed the 5000 ms default of the pool's acquire timeout.
            ("DB_CONNECT_TIMEOUT", "30000"),
        ];
        let [server, report] = &arguments;
        run_cli(
            &env,
            &["task", TASK_NAME, server, MEDIA_BASE, report],
            TIMEOUT,
        )
    })
    .await
    .expect("the child ends");
    wait_for_children_to_disconnect(ctx).await;
    run
}

/// Asserts the exit code of `run`, and returns the lines of its stdout but
/// for the JSON log lines.
fn result_lines(run: &CliRun, code: i32) -> Vec<&str> {
    let (stdout, stderr) = (&run.stdout, &run.stderr);
    assert_eq!(run.status.code(), Some(code), "{stdout}\n{stderr}");
    let is_log = |line: &&str| serde_json::from_str::<Value>(line).is_ok();
    stdout.lines().filter(|line| !is_log(line)).collect()
}

/// The last line of `run`, after its exit code was checked.
fn last_line(run: &CliRun, code: i32) -> &str {
    let lines = result_lines(run, code);
    lines.last().copied().unwrap_or_default()
}

/// Asserts that the run of `summary` kept the pause of a tenth of a second
/// before each request but the first (cutover.md §5.2). On production nothing
/// else keeps the suite below the router's limit (ADR 0023 §7), and only the
/// built binary shows that the task itself runs with it.
fn assert_paced(summary: &Value) {
    let instant = |name: &str| -> DateTime<Utc> {
        let text = summary[name].as_str().expect(name);
        text.parse().expect("an instant")
    };
    let took = instant("finished_at") - instant("started_at");
    let requests = summary["requests"].as_i64().expect("a count");
    // The two instants can be cut to whole seconds.
    let least = TimeDelta::milliseconds(100 * (requests - 1)) - TimeDelta::seconds(1);
    assert!(requests > 100, "{summary}");
    assert!(took >= least, "{requests} requests in {took}");
}

/// Every text of the database that an output must not hold: the titles,
/// names, slugs and messages of the fixtures.
async fn stored_texts(ctx: &AppContext) -> BTreeSet<String> {
    let mut texts = BTreeSet::new();
    for column in [
        "SELECT title FROM posts",
        "SELECT name FROM authors",
        "SELECT name FROM labels",
        "SELECT name FROM colleagues",
        "SELECT title FROM pages",
        "SELECT slug FROM pages",
        "SELECT name FROM menu_items",
        "SELECT title FROM events",
        "SELECT name FROM dishes",
        "SELECT title FROM diaktoll_issues",
        "SELECT message FROM notices",
    ] {
        let rows = ctx.db.query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            column.to_owned(),
        ));
        for row in rows.await.expect(column) {
            texts.insert(row.try_get_by_index::<String>(0).expect(column));
        }
    }
    texts
}

#[tokio::test]
async fn a_whole_site_exits_with_0_and_says_nothing_of_its_content() {
    with_app(|router, ctx| async move {
        load_site(&ctx).await;
        let scratch = ScratchDir::new("smoke-cli");
        let directory = scratch.path().join("run");
        let report = directory.to_str().expect("UTF-8").to_owned();
        let texts = stored_texts(&ctx).await;
        while_serving(router, |address| async move {
            let run = smoke(&ctx, &address, &report).await;
            let last = last_line(&run, 0);
            assert!(last.starts_with("PASSED: "), "{last}");
            let read = |name| std::fs::read_to_string(directory.join(name)).expect(name);
            let (summary, markdown) = (read("summary.json"), read("summary.md"));
            let parsed: Value = serde_json::from_str(&summary).expect("JSON");
            assert_eq!(parsed["outcome"], "passed");
            assert_eq!(parsed["base_url"], address.as_str());
            assert_paced(&parsed);

            let site = backend3::domain::import_mysql::pages::SITE_LINKED_SLUGS;
            assert!(texts.len() > 60, "{texts:?}");
            for text in texts.iter().filter(|text| text.chars().count() > 3) {
                for output in [&run.stdout, &run.stderr, &summary, &markdown] {
                    let own_word = site.contains(&text.as_str());
                    assert!(own_word || !output.contains(text), "{text:?} in\n{output}");
                }
            }

            // The directory of one run is not used for another.
            let again = smoke(&ctx, &address, &report).await;
            assert_eq!(result_lines(&again, 1), [""; 0]);
            assert!(
                again.stderr.contains("which is not empty"),
                "{}",
                again.stderr
            );
        })
        .await;
    })
    .await;
}

/// The window of the cut-over holds the database read-only for a while, and
/// the task's own database may be read-only at any time: it only locks there.
#[tokio::test]
async fn a_read_only_database_is_enough_and_a_failed_run_exits_with_1() {
    with_app(|router, ctx| async move {
        ctx.db
            .execute_unprepared(
                "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET \
                 default_transaction_read_only = on', current_database()); END $$",
            )
            .await
            .expect("make the database read-only for new sessions");
        let scratch = ScratchDir::new("smoke-cli-empty");
        let directory = scratch.path().join("run");
        let report = directory.to_str().expect("UTF-8").to_owned();
        while_serving(router, |address| async move {
            // The site is empty, so nothing could be checked: no pass.
            let run = smoke(&ctx, &address, &report).await;
            let last = last_line(&run, 1);
            assert!(last.starts_with("FAILED: "), "{last}");
            assert!(!run.stdout.contains("PASSED"), "{}", run.stdout);
            assert!(run.stdout.contains("the site has no published post"));
            let error = "Error: smoke_public_api: ";
            assert!(run.stderr.contains(error), "{}", run.stderr);
            assert!(directory.join("summary.md").exists());
        })
        .await;
    })
    .await;
}

/// ADR 0143: a run that finds the lock held says that it checked nothing and
/// exits with 1, unlike every other task but one (ADR 0016 §4).
#[tokio::test]
async fn a_run_that_finds_the_lock_held_says_skipped_alone_and_exits_with_1() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("smoke-cli-lock");
        let directory = scratch.path().join("run");
        let report = directory.to_str().expect("UTF-8").to_owned();
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        let run = smoke(&ctx, "http://127.0.0.1:9", &report).await;
        assert_eq!(
            result_lines(&run, 1),
            [
                "SKIPPED: nothing was checked, because another run of smoke_public_api holds the \
              task lock; run the task again once that run has ended"
            ]
        );
        assert!(!directory.exists());
        other_run.rollback().await.expect("release the other run");
    })
    .await;
}
