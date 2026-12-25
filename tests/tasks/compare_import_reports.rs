//! Tests of the `compare_import_reports` task (data-migration.md §10 V12),
//! run as Loco runs it, over report directories made here: its exit code is
//! 0 for an equal pair alone. Every other pair or directory fails with a
//! message that names what is wrong and holds no value of a report, and a run
//! that finds the task lock held fails too (ADR 0123).
//!
//! What the task prints and the exit code of the built binary are tested in
//! `tests/cli/compare_import_reports.rs`, on the reports made here. Two real
//! imports are compared in `import_determinism.rs`, and the rules are tested
//! in `domain::import_mysql::compare`. These tests need no MySQL source, so
//! they run in a build without the importer too.

use std::{fs, path::Path};

use backend3::{
    app::App,
    domain::import_mysql::{checks::Check, digests::DIGEST_FORMAT, report::REPORT_FORMAT},
    tasks::compare_import_reports::{TASK_NAME, compare_directories},
};
use loco_rs::{app::AppContext, boot::run_task, task::Vars};
use serde_json::{Value, json};

use crate::support::{ScratchDir, hold_task_lock, with_app};

/// A text that stands for the content of a post, which no output may show.
const SECRET: &str = "titkos vázlat";

/// A digest of `digit` alone.
fn digest(digit: char) -> String {
    digit.to_string().repeat(64)
}

/// The report of a completed run with two labels, one account and one
/// finding about a body, as `import_mysql` writes it but for the tables that
/// say nothing here.
///
/// - `started_at`: when the run started, which tells two runs apart.
/// - `report`: the run's report argument.
fn report(started_at: &str, report: &str) -> Value {
    let column = |name: &str, digest: Value| {
        json!({
            "column": name, "source": "source", "rows": 2, "generated": 0, "run_value": null,
            "expected": digest, "found": digest, "outcome": "passed", "differing": [],
            "differing_rows": 0,
        })
    };
    let checks: Vec<Value> = Check::ALL
        .into_iter()
        .map(|check| {
            let reason = check.not_run_here();
            let outcome = if reason.is_some() {
                "not_run"
            } else {
                "passed"
            };
            json!({ "check": check.id(), "outcome": outcome, "detail": reason })
        })
        .collect();
    json!({
        "report_format": REPORT_FORMAT, "digest_format": DIGEST_FORMAT, "task": "import_mysql",
        "outcome": "completed", "error": null, "started_at": started_at,
        "finished_at": started_at, "duration_ms": 1200,
        "arguments": { "mode": "apply", "report": report, "snapshot_at": "2026-10-23T17:01:02Z" },
        "resolutions_sha256": digest('f'),
        "checks": checks,
        "tables": [
            {
                "table": "users", "rows": 1, "checks": { "V1": "passed", "V4": "passed" },
                "sealed": true, "key": ["id"], "digests": [column("id", Value::Null)],
                "row_digests": null,
            },
            {
                "table": "labels", "rows": 2, "checks": { "V1": "passed", "V4": "passed" },
                "sealed": false, "key": ["id"],
                "digests": [column("id", json!(digest('1'))), column("name", json!(digest('2')))],
                "row_digests": { "5": digest('a'), "12": digest('b') },
            },
        ],
        "accounts": { "users": 1, "digest": digest('c') },
        "bodies": [{ "table": "posts", "rows": [{ "id": 5, "excerpt": SECRET }] }],
    })
}

/// The second run's report, for a test that changes it.
pub(crate) fn second_report() -> Value {
    report("2026-10-31T19:00:00Z", "/reports/b")
}

/// The second run's report with another name in the label 12: its row's digest
/// and the column's differ.
pub(crate) fn report_with_another_label() -> Value {
    let mut changed = second_report();
    changed["tables"][1]["row_digests"]["12"] = json!(digest('d'));
    for member in ["expected", "found"] {
        changed["tables"][1]["digests"][1][member] = json!(digest('e'));
    }
    changed
}

/// The report directories `a` and `b`, and a place for others.
pub(crate) struct Reports {
    root: ScratchDir,
}

impl Reports {
    /// The reports `a` and `b` of two equal runs.
    pub(crate) fn equal() -> Self {
        let reports = Self {
            root: ScratchDir::new("compare-reports"),
        };
        reports.write(
            "a",
            &report("2026-10-31T18:00:00Z", "/reports/a").to_string(),
        );
        reports.write("b", &second_report().to_string());
        reports
    }

    /// The directory `name`.
    pub(crate) fn path(&self, name: &str) -> String {
        self.root.path().join(name).display().to_string()
    }

    /// Writes `summary` as the report in the directory `name`.
    pub(crate) fn write(&self, name: &str, summary: &str) {
        let directory = self.root.path().join(name);
        fs::create_dir_all(&directory).expect("a report directory");
        fs::write(directory.join("summary.json"), summary).expect("summary.json");
    }

    /// Runs the task on the directories `a` and `b`.
    async fn compare(&self, ctx: &AppContext) -> Result<(), String> {
        run(ctx, &[("a", &self.path("a")), ("b", &self.path("b"))]).await
    }
}

/// Runs the task as Loco's CLI does, whose exit code is 0 for `Ok` and 1 for
/// an error.
async fn run(ctx: &AppContext, arguments: &[(&str, &str)]) -> Result<(), String> {
    let arguments = arguments
        .iter()
        .map(|&(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    run_task::<App>(
        ctx,
        Some(&TASK_NAME.to_owned()),
        &Vars::from_cli_args(arguments),
    )
    .await
    .map_err(|error| error.to_string())
}

/// The exit code tells equal from different: an equal pair passes, and one
/// changed row fails, named by its table and id with the column.
#[tokio::test]
async fn an_equal_pair_passes_and_a_changed_row_fails_by_its_id() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        reports.compare(&ctx).await.expect("an equal pair");

        reports.write("b", &report_with_another_label().to_string());
        assert_eq!(
            reports.compare(&ctx).await.expect_err("label 12"),
            "compare_import_reports: DIFFERENT: 1 rows of 1 tables and 0 other members differ; \
             the lines above name them"
        );
        let comparison =
            compare_directories(Path::new(&reports.path("a")), Path::new(&reports.path("b")))
                .await
                .expect("comparable");
        let text = comparison.to_string();
        assert!(
            text.starts_with("labels: rows with other values: id 12 (columns: name)\n"),
            "{text}"
        );
    })
    .await;
}

/// A difference outside the rows fails too, by where it is and never by what
/// is there.
#[tokio::test]
async fn a_difference_in_content_is_named_by_its_place_alone() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let mut changed = second_report();
        changed["bodies"][0]["rows"][0]["excerpt"] = json!("egy másik vázlat");
        reports.write("b", &changed.to_string());
        let error = reports.compare(&ctx).await.expect_err("another excerpt");
        let text =
            compare_directories(Path::new(&reports.path("a")), Path::new(&reports.path("b")))
                .await
                .expect("comparable")
                .to_string();
        assert!(
            text.starts_with("differs: bodies[posts].rows[id 5].excerpt\n"),
            "{text}"
        );
        for text in [&error, &text] {
            assert!(!text.contains("vázlat"), "{text}");
        }
    })
    .await;
}

/// Every directory whose `summary.json` is not that of a completed run fails
/// with a message of its own, which names the argument.
#[tokio::test]
async fn a_directory_without_a_whole_report_fails_with_its_reason() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let whole = second_report().to_string();
        let edited = |edit: fn(&mut Value)| {
            let mut summary = second_report();
            edit(&mut summary);
            summary.to_string()
        };
        let cases = [
            (
                "cut off",
                whole[..whole.len() / 2].to_owned(),
                "summary.json: it breaks off in the middle",
            ),
            ("empty", String::new(), "it breaks off in the middle"),
            (
                "no JSON",
                format!("{SECRET}: 1"),
                "summary.json: it is not JSON (line 1, column",
            ),
            (
                "another file",
                json!({ "rows": [SECRET] }).to_string(),
                "it has no `report_format` and `task`",
            ),
            (
                "another task",
                edited(|summary| summary["task"] = json!("content_normalize")),
                "it is the report of another task than import_mysql",
            ),
            (
                "another layout",
                edited(|summary| summary["report_format"] = json!(REPORT_FORMAT + 1)),
                "its layout is report_format 2, and this build compares only report_format 1",
            ),
            (
                "an older importer",
                edited(|summary| {
                    summary
                        .as_object_mut()
                        .expect("an object")
                        .remove("digest_format");
                }),
                "an importer older than the digests of the rows wrote it",
            ),
            (
                "a failed run",
                edited(|summary| summary["outcome"] = json!("failed")),
                "its run did not complete",
            ),
            (
                "an importer without the list of the checks",
                edited(|summary| {
                    summary.as_object_mut().expect("an object").remove("checks");
                }),
                "it has no `checks`: an importer older than the list",
            ),
            (
                "a check that did not run",
                edited(|summary| summary["checks"][7]["outcome"] = json!("not_run")),
                "the check V8 did not pass in its run",
            ),
        ];
        for (case, summary, problem) in cases {
            reports.write("b", &summary);
            let error = reports.compare(&ctx).await.expect_err(case);
            assert!(
                error.starts_with(&format!(
                    "compare_import_reports: cannot compare `b`, {}: ",
                    reports.path("b")
                )) && error.contains(problem),
                "{case}: {error}"
            );
            assert!(!error.contains("titkos"), "{case}: {error}");
        }
    })
    .await;
}

/// So does every path that is no directory with a report: that of a run which
/// has not ended has no `summary.json` yet.
#[tokio::test]
async fn a_path_without_a_report_fails_with_its_reason() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let unfinished = reports.path("unfinished");
        fs::create_dir(&unfinished).expect("a directory");
        fs::write(Path::new(&unfinished).join("report.md"), "# Import\n").expect("report.md");
        let file = reports.path("a/summary.json");
        for (path, problem) in [
            (
                unfinished.as_str(),
                "it holds no summary.json, which the import writes last",
            ),
            (
                &reports.path("missing"),
                "the directory cannot be opened (No such file or directory",
            ),
            (&file, "it is a file; give the report directory of the run"),
        ] {
            let error = run(&ctx, &[("a", path), ("b", &reports.path("b"))])
                .await
                .expect_err(path);
            assert!(
                error.starts_with("compare_import_reports: cannot compare `a`, ")
                    && error.contains(problem),
                "{error}"
            );
        }
    })
    .await;
}

/// One run compared with itself is no comparison: the same directory twice,
/// and a copy of it.
#[tokio::test]
async fn the_report_of_one_run_is_not_compared_with_itself() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let a = reports.path("a");
        let copy = fs::read_to_string(Path::new(&a).join("summary.json")).expect("a report");
        reports.write("copy", &copy);
        for b in [&a, &reports.path("copy")] {
            let error = run(&ctx, &[("a", &a), ("b", b)])
                .await
                .expect_err("one run");
            assert!(
                error.contains("both directories hold the report of the same run"),
                "{error}"
            );
        }
    })
    .await;
}

/// A mistyped command is refused before the lock is taken: here another run
/// holds it.
#[tokio::test]
async fn a_wrong_argument_is_refused_before_the_lock() {
    with_app(|_router, ctx| async move {
        let _holder = hold_task_lock(&ctx.db, TASK_NAME).await;
        for (arguments, problem) in [
            (&[][..], "the argument `a` is missing"),
            (&[("a", "/reports/a")], "the argument `b` is missing"),
            (
                &[("a", "/reports/a"), ("b", "")],
                "the argument `b` is missing",
            ),
            (
                &[("a", "/reports/a"), ("b", "/reports/b"), ("c", "x")],
                "it takes no argument \"c\"",
            ),
        ] {
            let error = run(&ctx, arguments).await.expect_err(problem);
            assert!(error.contains(problem), "{error}");
        }
    })
    .await;
}

/// ADR 0123: a run that finds the lock held compares nothing and fails, unlike
/// every other task (ADR 0016 §4). The pair is an equal one, which a comparison
/// passes, as the same call does once the lock is free.
#[tokio::test]
async fn a_run_that_finds_the_lock_held_compares_nothing_and_fails() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        assert_eq!(
            reports.compare(&ctx).await.expect_err("skipped"),
            "compare_import_reports: SKIPPED: nothing was compared, because another run of \
             compare_import_reports holds the task lock; run the task again once that run has \
             ended"
        );

        other_run.rollback().await.expect("release the other run");
        reports.compare(&ctx).await.expect("compared now");
    })
    .await;
}

/// The lock is the task's own: a comparison runs beside an import, which
/// holds the lock of `import_mysql` for its whole run, and never waits for it
/// or makes it wait.
#[tokio::test]
async fn a_comparison_runs_beside_an_import() {
    with_app(|_router, ctx| async move {
        let reports = Reports::equal();
        let _import = hold_task_lock(&ctx.db, "import_mysql").await;
        reports.compare(&ctx).await.expect("compared");
    })
    .await;
}
