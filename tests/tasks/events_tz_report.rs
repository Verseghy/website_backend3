//! Tests of the read-only `events_tz_report` task (ADR 0010, Consequences;
//! ADR 0041 §3 step 5), on a per-test database with a stopped app clock.
//!
//! The task writes its report to stdout, where no test in this process reads
//! it, so the tests of the report call `write_report` with a buffer, and the
//! tests of the task run it as the CLI runs it, through
//! `loco_rs::boot::run_task` with the app's own task registry: the argument
//! refusal, and the lock-held path (recipe 6), which must not even read the
//! events. What the built binary prints on stdout, log lines included, is
//! `tests/cli/events_tz_report.rs`'s. The report's form, line by line, is
//! tested in `src/domain/events_tz_report.rs`. Every title is invented.

use std::time::Duration;

use backend3::{
    app::App,
    domain::{budapest, events_tz_report::ReportCut},
    tasks::events_tz_report::{TASK_NAME, read_only_transaction, write_report},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::ConnectionTrait;
use tokio::time::timeout;

use crate::support::{hold_task_lock, time_limit, with_app_at};

/// The instant of the runs: 10:00 in Budapest on 18 December 2026, whose
/// midnight is 2026-12-17T23:00:00Z.
fn instant() -> DateTime<Utc> {
    "2026-12-18T09:00:00Z".parse().expect("RFC 3339")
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

/// Writes the events of the tests: one that ended before the cut, one that
/// ends at it, one that is under way, one in next summer, and one in the
/// trash.
async fn write_events(ctx: &AppContext) {
    let sql = "INSERT INTO events (id, title, color, starts_at, ends_at, deleted_at) VALUES \
               (1, 'Tegnapi', '#111111', '2026-12-17 07:00:00+00', '2026-12-17 22:59:59+00', \
               NULL), \
               (2, 'Éjfélig', '#111111', '2026-12-17 20:00:00+00', '2026-12-17 23:00:00+00', \
               NULL), \
               (5, 'Téli szünet', '#111111', '2026-12-01 07:00:00+00', \
               '2026-12-21 22:59:52+00', NULL), \
               (4, 'Nyári tábor', '#111111', '2027-06-14 21:30:00+00', \
               '2027-06-20 21:59:00+00', NULL), \
               (3, 'Lomtárban', '#111111', '2027-10-31 00:30:00+00', '2027-10-31 01:30:00+00', \
               '2026-12-01 10:00:00+00')";
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The report of [`write_events`] at [`instant`], with the build's tz data
/// version, which a chrono-tz bump moves (ADR 0041 §3 step 1).
fn report() -> String {
    format!(
        "# events_tz_report: the Europe/Budapest wall times of the events that end on or after \
         2026-12-18 00:00:00\n\
         # tz data: {}\n\
         # id\tstarts_at\tends_at\tstate\n\
         2\t2026-12-17 21:00:00\t2026-12-18 00:00:00\tlive\n\
         3\t2027-10-31 02:30:00\t2027-10-31 02:30:00\ttrashed\n\
         4\t2027-06-14 23:30:00\t2027-06-20 23:59:00\tlive\n\
         5\t2026-12-01 08:00:00\t2026-12-21 23:59:52\tlive\n\
         # 4 events\n",
        budapest::TZ_DATA_VERSION
    )
}

#[tokio::test]
async fn the_report_lists_the_events_that_are_not_over_by_id_with_their_wall_times() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        write_events(&ctx).await;
        let cut = ReportCut::at(instant()).expect("a cut");
        let mut out = Vec::new();
        let listed = write_report(&ctx.db, &cut, &mut out)
            .await
            .expect("the report");
        assert_eq!(listed, 4);
        assert_eq!(String::from_utf8(out).expect("UTF-8"), report());

        // Any hour of the same Budapest day lists the same events, so the
        // runs under the old and the new build can be hours apart.
        for later in [
            TimeDelta::hours(13),
            TimeDelta::hours(13) + TimeDelta::seconds(59 * 60 + 59),
        ] {
            let cut = ReportCut::at(instant() + later).expect("a cut");
            let mut out = Vec::new();
            write_report(&ctx.db, &cut, &mut out)
                .await
                .expect("the report");
            assert_eq!(String::from_utf8(out).expect("UTF-8"), report(), "{later}");
        }

        // The task itself runs, and only reads: the events stay as they are.
        run(&ctx, &[]).await.expect("the task");
        let mut out = Vec::new();
        write_report(&ctx.db, &cut, &mut out)
            .await
            .expect("the report");
        assert_eq!(String::from_utf8(out).expect("UTF-8"), report());
    })
    .await;
}

#[tokio::test]
async fn an_empty_table_gives_the_header_and_a_count_of_zero() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let cut = ReportCut::at(instant()).expect("a cut");
        let mut out = Vec::new();
        let listed = write_report(&ctx.db, &cut, &mut out)
            .await
            .expect("the report");
        assert_eq!(listed, 0);
        let text = String::from_utf8(out).expect("UTF-8");
        assert!(
            text.ends_with("# id\tstarts_at\tends_at\tstate\n# 0 events\n"),
            "{text}"
        );
    })
    .await;
}

/// A stdout that does not take the report fails the run, so that a report
/// cut short never passes for a whole one.
#[tokio::test]
async fn a_report_that_cannot_be_written_fails_the_run() {
    struct Closed;
    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    with_app_at(instant(), |_router, ctx, _clock| async move {
        write_events(&ctx).await;
        let cut = ReportCut::at(instant()).expect("a cut");
        let error = write_report(&ctx.db, &cut, &mut Closed)
            .await
            .expect_err("a closed stdout");
        assert_eq!(
            error.to_string(),
            "events_tz_report: the report could not be written to stdout (broken pipe)"
        );
    })
    .await;
}

/// The report reads on a transaction that PostgreSQL holds to reading: a
/// write in it is refused, and leaves the table as it was.
#[tokio::test]
async fn the_reports_transaction_refuses_every_write() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let txn = read_only_transaction(&ctx.db).await.expect("a transaction");
        let error = txn
            .execute_unprepared(
                "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES (9, 'Írás', \
                 '#111111', '2027-01-01 08:00:00+00', '2027-01-01 09:00:00+00')",
            )
            .await
            .expect_err("a read-only transaction");
        assert!(
            error
                .to_string()
                .contains("cannot execute INSERT in a read-only transaction"),
            "{error}"
        );
        txn.rollback().await.expect("end it");
        let cut = ReportCut::at(instant()).expect("a cut");
        let mut out = Vec::new();
        let listed = write_report(&ctx.db, &cut, &mut out)
            .await
            .expect("the report");
        assert_eq!(listed, 0);
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6). The
/// other run also holds `events` exclusively, so a run that read the events
/// would wait for it: the skipped run returns at once.
#[tokio::test]
async fn the_task_reads_nothing_while_another_run_holds_the_lock() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        write_events(&ctx).await;
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        other_run
            .execute_unprepared("LOCK TABLE events IN ACCESS EXCLUSIVE MODE")
            .await
            .expect("hold the events");
        timeout(time_limit(Duration::from_secs(10)), run(&ctx, &[]))
            .await
            .expect("a skipped run does not wait for the events")
            .expect("exit 0 while the lock is held");

        other_run.rollback().await.expect("release the other run");
        run(&ctx, &[]).await.expect("a free lock runs the task");
    })
    .await;
}

#[tokio::test]
async fn an_argument_is_refused() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let error = run(&ctx, &[("from", "2026-12-01"), ("all", "yes")])
            .await
            .expect_err("refused");
        assert_eq!(
            error.to_string(),
            "events_tz_report takes no arguments, but got: all, from; run it without them"
        );
    })
    .await;
}
