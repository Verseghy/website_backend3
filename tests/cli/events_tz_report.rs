//! `events_tz_report` end to end through the built `backend3-cli`, in the
//! production environment, where the operator runs it (ADR 0041 §3 step 5).
//!
//! backend3 writes its log lines to stdout (ADR 0023 §9), where the report
//! goes too, and the operator saves stdout to a file and diffs two of them.
//! So these tests read the child's stdout whole: run as the task's module
//! documentation says, with `LOG_LEVEL=warn`, it holds the report and
//! nothing else, also at production's default level, `info`, for a run
//! that reads; and a run that finds the task lock held prints the line that
//! it was skipped, never an empty report, which a diff would read as every
//! event gone.
//!
//! The child reads the system clock, so the expected report is rendered
//! with the cut of the instant just before the run and of the one just
//! after it, for a run across a Budapest midnight; the events are decades
//! away from both. The child process connects to the test's own migrated
//! database. The keys of the production configuration are made at run time
//! (ADR 0034 §3). Every title is invented.

use std::time::Duration;

use backend3::{
    domain::events_tz_report::{ReportCut, ReportedEvent, SKIPPED, render},
    tasks::events_tz_report::TASK_NAME,
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait;
use serde_json::Value;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, child_database_url,
    cli_content_mac_key, cli_jwt_secret, cli_totp_key, hold_task_lock, run_cli,
    wait_for_children_to_disconnect, with_app,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(120);

fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect("RFC 3339")
}

/// The events that the report lists: one live, one in the trash; both
/// decades after any run of this test.
fn listed_events() -> [ReportedEvent; 2] {
    [
        ReportedEvent {
            id: 2,
            starts_at: instant("2090-07-01T08:00:00Z"),
            ends_at: instant("2090-07-01T10:00:52Z"),
            trashed: false,
        },
        ReportedEvent {
            id: 3,
            starts_at: instant("2090-12-01T08:00:00Z"),
            ends_at: instant("2090-12-01T09:00:00Z"),
            trashed: true,
        },
    ]
}

/// Writes [`listed_events`] and one event that ended long before any run.
async fn write_events(ctx: &AppContext) {
    let sql = "INSERT INTO events (id, title, color, starts_at, ends_at, deleted_at) VALUES \
               (1, 'Régi', '#111111', '2001-05-02 08:00:00+00', '2001-05-02 09:00:00+00', NULL), \
               (2, 'Nyári', '#111111', '2090-07-01 08:00:00+00', '2090-07-01 10:00:52+00', \
               NULL), \
               (3, 'Lomtárban', '#111111', '2090-12-01 08:00:00+00', '2090-12-01 09:00:00+00', \
               '2026-12-01 10:00:00+00')";
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Runs the task in production against `database_url`, with `LOG_LEVEL` set
/// to `log_level`, or left to production's default (`info`) when `None`.
fn run(database_url: &str, log_level: Option<&str>) -> CliRun {
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let mut env = vec![
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", database_url),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        ("CONTENT_MAC_KEY", content_mac_key.as_str()),
        // The child really connects to the test database; a loaded machine
        // can exceed the 5000 ms default of the pool's acquire timeout.
        ("DB_CONNECT_TIMEOUT", "30000"),
    ];
    if let Some(level) = log_level {
        env.push(("LOG_LEVEL", level));
    }
    run_cli(&env, &["task", TASK_NAME], TIMEOUT)
}

/// Asserts that `run` exited 0 and printed exactly one of `expected` on
/// stdout.
fn assert_printed(run: &CliRun, expected: &[String]) {
    assert!(run.status.success(), "{}\n{}", run.stdout, run.stderr);
    assert!(
        expected.contains(&run.stdout),
        "stdout is not the report alone:\n{}\nexpected:\n{}",
        run.stdout,
        expected[0]
    );
}

#[tokio::test]
async fn stdout_holds_the_report_alone_at_warn_and_at_the_default_level() {
    with_app(|_router, ctx| async move {
        write_events(&ctx).await;
        let database_url = child_database_url(&ctx);
        for log_level in [Some("warn"), None] {
            let before = Utc::now();
            let output = run(&database_url, log_level);
            let after = Utc::now();
            wait_for_children_to_disconnect(&ctx).await;
            let reports: Vec<String> = [before, after]
                .into_iter()
                .map(|now| render(&ReportCut::at(now).expect("a cut"), &listed_events()))
                .collect();
            assert_printed(&output, &reports);
        }
    })
    .await;
}

#[tokio::test]
async fn a_run_that_finds_the_lock_held_says_so_on_stdout() {
    with_app(|_router, ctx| async move {
        write_events(&ctx).await;
        let database_url = child_database_url(&ctx);
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;

        // The documented command: the skipped line alone.
        let skipped = run(&database_url, Some("warn"));
        wait_for_children_to_disconnect(&ctx).await;
        assert_printed(&skipped, &[SKIPPED.to_owned()]);

        // At `info` the task lock's own line joins it, which is why the
        // command sets `warn`; every other line is a JSON log line.
        let logged = run(&database_url, None);
        wait_for_children_to_disconnect(&ctx).await;
        assert!(logged.status.success(), "{}", logged.stderr);
        let (log_lines, other_lines): (Vec<&str>, Vec<&str>) = logged
            .stdout
            .lines()
            .partition(|line| serde_json::from_str::<Value>(line).is_ok());
        assert_eq!(other_lines, [SKIPPED.trim_end()], "{}", logged.stdout);
        assert!(
            log_lines
                .iter()
                .any(|line| line.contains("another run of this task holds its lock")),
            "{}",
            logged.stdout
        );

        other_run.rollback().await.expect("release the other run");
    })
    .await;
}
