//! `compare_import_reports` end to end through the built `backend3-cli`, in
//! the production environment, whose configuration the nightly rehearsal on
//! staging runs too (data-migration.md §11.4, cutover.md §5.2 and G3).
//!
//! The rehearsal and gate G3 decide by what the binary gives them: the exit
//! code and the lines on stdout. Only an equal pair exits with 0, so that a run
//! that found the task lock held, and compared nothing, never looks like a
//! passed one (ADR 0123). The lines say which failure it was and name the rows
//! to look up. So these tests read the child's exit code and its whole stdout,
//! at `LOG_LEVEL=warn`, where it holds the result and nothing else, and at
//! production's default level, `info`, where the JSON log lines may join it
//! (ADR 0023 §9). They write the words `EQUAL`, `DIFFERENT` and `SKIPPED`
//! out, as a script has them, and not as the constants of the code.
//!
//! The reports are made up (`tests/tasks/compare_import_reports.rs`, whose
//! tests cover every kind of unusable directory). The child process connects
//! to the test's own database, for the task lock alone. The keys of the
//! production configuration are made at run time (ADR 0034 §3).

use std::time::Duration;

use backend3::{domain::import_mysql::compare::SKIPPED, tasks::compare_import_reports::TASK_NAME};
use loco_rs::app::AppContext;
use serde_json::Value;

use crate::{
    support::{
        CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, child_database_url,
        cli_content_mac_key, cli_jwt_secret, cli_totp_key, hold_task_lock, run_cli,
        wait_for_children_to_disconnect, with_app,
    },
    tasks::compare_import_reports::{Reports, report_with_another_label},
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Both levels that the tests run at: the one that leaves the result alone
/// on stdout, and production's default (`None`).
const LOG_LEVELS: [Option<&str>; 2] = [Some("warn"), None];

/// The levels at which the binary gave a result, each with the run.
type Runs = Vec<(Option<&'static str>, CliRun)>;

/// Runs the task in production on the directories `a` and `b` of `reports`,
/// once at each of [`LOG_LEVELS`].
///
/// - `ctx`: the test's context, whose database the child locks in.
/// - `reports`: the report directories.
async fn compare(ctx: &AppContext, reports: &Reports) -> Runs {
    let database_url = child_database_url(ctx);
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let arguments = ["a", "b"].map(|name| format!("{name}:{}", reports.path(name)));
    let mut runs = Vec::new();
    for log_level in LOG_LEVELS {
        let mut env = vec![
            ("LOCO_ENV", "production"),
            ("DATABASE_URL", database_url.as_str()),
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
        let run = run_cli(
            &env,
            &["task", TASK_NAME, &arguments[0], &arguments[1]],
            TIMEOUT,
        );
        wait_for_children_to_disconnect(ctx).await;
        runs.push((log_level, run));
    }
    runs
}

/// Asserts the exit code of `run`, and returns the lines of its stdout but
/// for the JSON log lines of the default level. At `LOG_LEVEL=warn` there may
/// be none of those.
///
/// - `run`: the run with its log level.
/// - `code`: the exit code that it must have.
fn result_lines<'r>((log_level, run): &'r (Option<&str>, CliRun), code: i32) -> Vec<&'r str> {
    assert_eq!(
        run.status.code(),
        Some(code),
        "{log_level:?}\n{}\n{}",
        run.stdout,
        run.stderr
    );
    let (log, lines): (Vec<&str>, Vec<&str>) = run
        .stdout
        .lines()
        .partition(|line| serde_json::from_str::<Value>(line).is_ok());
    assert!(log_level.is_none() || log.is_empty(), "{}", run.stdout);
    lines
}

/// Whether a line of `lines` starts with `word`, as a script looks for it.
fn has_line(lines: &[&str], word: &str) -> bool {
    lines.iter().any(|line| line.starts_with(word))
}

#[tokio::test]
async fn an_equal_pair_exits_with_0_and_ends_with_the_line_equal() {
    with_app(|_router, ctx| async move {
        for run in &compare(&ctx, &Reports::equal()).await {
            let lines = result_lines(run, 0);
            assert_eq!(
                lines.last().copied(),
                Some(
                    "EQUAL: 2 rows of 1 tables, the digest of the accounts and every other \
                     compared member are the same"
                ),
                "{lines:?}"
            );
            // What was left out stands before it.
            assert!(has_line(&lines, "- arguments.mode, "), "{lines:?}");
            for word in ["DIFFERENT", "SKIPPED"] {
                assert!(!has_line(&lines, word), "{lines:?}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_changed_row_exits_with_1_and_is_named_before_the_line_different() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        reports.write("b", &report_with_another_label().to_string());
        for run in &compare(&ctx, &reports).await {
            let lines = result_lines(run, 1);
            assert_eq!(
                lines.first().copied(),
                Some("labels: rows with other values: id 12 (columns: name)"),
                "{lines:?}"
            );
            assert_eq!(
                lines.last().copied(),
                Some("DIFFERENT: 1 rows of 1 tables and 0 other members differ"),
                "{lines:?}"
            );
            assert!(!has_line(&lines, "EQUAL"), "{lines:?}");
        }
    })
    .await;
}

/// The reason goes to stderr, where every refusal of the binary goes, so
/// stdout holds no result at all.
#[tokio::test]
async fn an_unusable_directory_exits_with_1_and_prints_no_result() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        reports.write("b", "");
        for run in &compare(&ctx, &reports).await {
            assert_eq!(result_lines(run, 1), [""; 0]);
            let stderr = &run.1.stderr;
            assert!(
                stderr.contains(&format!(
                    "Error: compare_import_reports: cannot compare `b`, {}: summary.json: ",
                    reports.path("b")
                )),
                "{stderr}"
            );
        }
    })
    .await;
}

/// ADR 0123: a run that finds the lock held says that it compared nothing and
/// exits with 1, unlike every other task (ADR 0016 §4). The pair is an equal
/// one, and the same command passes once the other run has ended.
#[tokio::test]
async fn a_run_that_finds_the_lock_held_says_skipped_alone_and_exits_with_1() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        for run in &compare(&ctx, &reports).await {
            let lines = result_lines(run, 1);
            assert_eq!(lines, [SKIPPED.trim_end()]);
            assert!(has_line(&lines, "SKIPPED"), "{lines:?}");
            assert!(!has_line(&lines, "EQUAL"), "{lines:?}");
            let stderr = &run.1.stderr;
            assert!(
                stderr.contains(
                    "Error: compare_import_reports: SKIPPED: nothing was compared, because \
                     another run of compare_import_reports holds the task lock; run the task \
                     again once that run has ended"
                ),
                "{stderr}"
            );
        }

        other_run.rollback().await.expect("release the other run");
        for run in &compare(&ctx, &reports).await {
            let lines = result_lines(run, 0);
            assert!(has_line(&lines, "EQUAL"), "{lines:?}");
            assert!(!has_line(&lines, "SKIPPED"), "{lines:?}");
        }
    })
    .await;
}
