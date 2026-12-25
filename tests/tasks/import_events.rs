//! The events step of the `import_mysql` task (data-migration.md §6.9, ADR
//! 0010 point 6), run as Loco runs the task, from a legacy MySQL database with
//! synthetic rows into the test's own database: the start and the end read as
//! Europe/Budapest wall times and stored as their instants, their seconds
//! kept, the revisions, activity entry and sequence, V11, which reads every
//! stored time back against the legacy value (§10), the refused rows, the
//! admin API, which renders an imported event's times back to the legacy
//! `DATETIME` to the second (parity EVT-03), and a failure of V11, through
//! the shared writer with rows made here.
//!
//! The times are public-api.md §17.2's event fixtures (`00:00:52`,
//! `23:59:00`, `00:01:00`), both clock-change days and 23:30 in summer and in
//! winter, the evening hour that a UTC reading would move to the next day.
//! Every title is invented.

use std::{num::NonZeroU32, path::Path};

use axum::http::{StatusCode, header::COOKIE};
use backend3::{
    domain::{
        authz::Permission,
        events::EventRevision,
        import_mysql::{
            digests::{DigestValue, ExpectedCell},
            events::DIGESTS,
            options::Mode,
            resolutions::FileDigest,
            source_session::{AutoIncrement, SourceFacts},
            source_tables::SourceTable,
            tables::{CheckOutcome, SourceRows},
            times::{ExpectedTimes, SourceTime},
        },
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, events, revisions},
    tasks::import_mysql::{
        target::in_import_transaction,
        writer::{EntityRow, EntityTable, TableWriter, TimesPlan},
    },
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder,
};
use serde_json::json;

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::{
    admin_probe::{account_with, session_token},
    with_app, with_app_at, with_server,
};

/// The legacy rows of the round trip: the id, the start and the end as the
/// legacy `DATETIME`s hold them, and the instants that they are stored as.
const TIMES: [(i64, &str, &str, &str, &str); 7] = [
    // public-api.md §17.2: the old picker's seconds, in winter time.
    (
        3,
        "2019-03-15 00:00:52",
        "2019-03-15 23:59:00",
        "2019-03-14T23:00:52Z",
        "2019-03-15T22:59:00Z",
    ),
    // §17.2: a whole-day event in summer time.
    (
        5,
        "2019-07-01 00:00:00",
        "2019-07-01 23:59:00",
        "2019-06-30T22:00:00Z",
        "2019-07-01T21:59:00Z",
    ),
    // §17.2: one minute past midnight, in winter time.
    (
        8,
        "2019-12-01 00:01:00",
        "2019-12-01 23:59:59",
        "2019-11-30T23:01:00Z",
        "2019-12-01T22:59:59Z",
    ),
    // The spring change day: 23 hours long, so 23:59 is 21:59 UTC.
    (
        9,
        "2019-03-31 00:00:00",
        "2019-03-31 23:59:00",
        "2019-03-30T23:00:00Z",
        "2019-03-31T21:59:00Z",
    ),
    // The autumn change day: the repeated 02:30 takes its earlier instant,
    // summer time (ADR 0010 point 6).
    (
        11,
        "2019-10-27 02:30:00",
        "2019-10-27 03:15:00",
        "2019-10-27T00:30:00Z",
        "2019-10-27T02:15:00Z",
    ),
    // 23:30 in summer and in winter.
    (
        12,
        "2019-06-14 23:30:00",
        "2019-06-14 23:30:00",
        "2019-06-14T21:30:00Z",
        "2019-06-14T21:30:00Z",
    ),
    (
        13,
        "2019-01-14 23:30:00",
        "2019-01-15 00:30:00",
        "2019-01-14T22:30:00Z",
        "2019-01-14T23:30:00Z",
    ),
];

/// [`TIMES`] as legacy rows, each with its own title, colour, description
/// and audit instants, and an `AUTO_INCREMENT` above every row: event 39 was
/// deleted.
fn legacy_rows() -> String {
    let values: Vec<String> = TIMES
        .iter()
        .map(|(id, from, to, _, _)| {
            let description = match id {
                // Kept verbatim, entities and line breaks included.
                3 => "'Első sor\\r\\nmásodik &amp; harmadik '",
                // Empty and blank: NULL, as a save stores them (SHR-09).
                5 => "''",
                9 => "' \\n '",
                _ => "NULL",
            };
            format!(
                "({id}, '{from}', '{to}', ' Esemény  {id} ', {description}, '#1e88E5', \
                 '2019-01-0{} 08:30:00', '2019-02-0{} 10:00:59')",
                id % 9 + 1,
                id % 9 + 1
            )
        })
        .collect();
    format!(
        "INSERT INTO events_data (id, date_from, date_to, title, description, color, \
         created_at, updated_at) VALUES {}; ALTER TABLE events_data AUTO_INCREMENT = 40;",
        values.join(", ")
    )
}

fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect("RFC 3339")
}

/// Runs the task in `mode`, with no file below `storage_root`: no event
/// names one.
async fn import(ctx: &AppContext, mode: &str) -> Run {
    run_reported(ctx, mode, &Paths::new()).await
}

/// The imported state of event `id` of [`legacy_rows`].
fn expected(id: i64, starts_at: &str, ends_at: &str) -> EventRevision {
    let description = match id {
        3 => Some("Első sor\r\nmásodik &amp; harmadik ".to_owned()),
        _ => None,
    };
    EventRevision {
        title: format!(" Esemény  {id} "),
        description,
        color: "#1e88E5".to_owned(),
        starts_at: instant(starts_at),
        ends_at: instant(ends_at),
    }
}

#[tokio::test]
async fn apply_imports_the_events_as_the_instants_of_their_budapest_wall_times() {
    let rows = legacy_rows();
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let dry_run = import(&ctx, "dry-run").await;
            assert_eq!(dry_run.error, None);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }
            let run = import(&ctx, "apply").await;
            assert_eq!(run.error, None);

            let imported = events::Entity::find()
                .order_by_asc(events::Column::Id)
                .all(&ctx.db)
                .await
                .expect("the events");
            assert_eq!(
                imported
                    .iter()
                    .map(|event| (event.id, event.revision_snapshot()))
                    .collect::<Vec<_>>(),
                TIMES
                    .iter()
                    .map(|&(id, _, _, starts_at, ends_at)| (id, expected(id, starts_at, ends_at)))
                    .collect::<Vec<_>>()
            );
            for event in &imported {
                // The audit instants are the legacy UTC values (§5.2), not
                // `snapshot_at`.
                let day = event.id % 9 + 1;
                assert_eq!(
                    event.created_at.to_utc(),
                    instant(&format!("2019-01-0{day}T08:30:00Z")),
                    "event {}",
                    event.id
                );
                assert_eq!(
                    event.updated_at.to_utc(),
                    instant(&format!("2019-02-0{day}T10:00:59Z"))
                );
                assert_eq!((event.created_by, event.updated_by), (None, None));
                assert_eq!((event.deleted_at, event.deleted_by), (None, None));
                let history = revisions::Model::for_record(&ctx.db, "events", event.id)
                    .await
                    .expect("revisions");
                assert_eq!(history.len(), 1, "event {}", event.id);
                assert_eq!(
                    (history[0].reason.as_str(), history[0].schema_version),
                    ("import", 1)
                );
                assert_eq!(
                    history[0].read_snapshot::<EventRevision>(),
                    Ok(event.revision_snapshot())
                );
            }

            let entries = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("events"))
                .all(&ctx.db)
                .await
                .expect("entries");
            assert_eq!(entries.len(), 1, "one entry per table");
            let details = entries[0].details.as_ref().expect("details");
            assert_eq!(
                (&details["source_table"], &details["rows"]),
                (&json!("events_data"), &json!(7))
            );

            // Both runs report the same tables (data-migration.md §11.2).
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
            assert_eq!(
                run.table_without_digests("events"),
                json!({
                    "table": "events", "source_table": "events_data", "source_rows": 7,
                    "rows": 7, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
                    "exempted": [], "next_id": 40,
                    "checks": {
                        "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                        "V11": "passed",
                    },
                    "files": null,
                })
            );
            assert!(
                run.markdown.contains(
                    "\n| events | events\\_data | 7 | 7 | 0 | 0 | 40 | passed | passed | passed \
                     | passed | - | passed |\n"
                ),
                "{}",
                run.markdown
            );

            let again = import(&ctx, "apply").await;
            let message = again.error.expect("a second run");
            assert!(
                message.starts_with(
                    "refusing to import: the target table `events` already holds a row."
                ),
                "{message}"
            );
        })
        .await;
    })
    .await;
}

/// V11 end to end, and the closing test of parity EVT-03: the admin API
/// renders every imported start and end back to the legacy `DATETIME`, to
/// the second (ADR 0010, "What must be true"). The import runs first: it
/// refuses a target that holds an account (§4.2).
#[tokio::test]
async fn the_admin_api_renders_the_imported_times_as_the_legacy_datetimes() {
    let rows = legacy_rows();
    with_legacy_rows(&rows, |url| async move {
        // The system clock: Loco's JWT reads it (recipe 7).
        with_server(|server, ctx| async move {
            let run = import(&with_source(&ctx, &url), "apply").await;
            assert_eq!(run.error, None);
            let editor = account_with(
                &ctx,
                "esemenyek@example.test",
                &[],
                &[Permission::EditEvents],
                |_| {},
            )
            .await;
            let token = session_token(&ctx, &editor, SessionScope::Admin);
            for (id, from, to, _, _) in TIMES {
                let response = server
                    .get(&format!("/api/admin/events/{id}"))
                    .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                    .await;
                assert_eq!(response.status_code(), StatusCode::OK, "event {id}");
                let body = response.json::<serde_json::Value>();
                assert_eq!(
                    (&body["starts_at"], &body["ends_at"]),
                    (&json!(from), &json!(to)),
                    "event {id}"
                );
            }
        })
        .await;
    })
    .await;
}

/// ADR 0010 point 6: a time that the spring change skips refuses its row on
/// its field, as a save refuses it, and so do a blank title and a colour off
/// the pattern; the table's CHECK refuses an end before the start. A dry run
/// lists them all and writes the rest, which V11 checks; `apply` stops at
/// the first, naming the table, the row and the rule, never the time.
#[tokio::test]
async fn rows_that_a_rule_of_the_target_refuses_are_named_with_their_rule() {
    let rows = "INSERT INTO events_data (id, date_from, date_to, title, color, created_at, \
                updated_at) VALUES \
                (1, '2019-05-02 10:00:00', '2019-05-02 11:00:00', 'Rendben', '#111111', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00'), \
                (2, '2019-03-31 02:30:00', '2019-03-31 04:00:00', 'Kihagyott kezdet', \
                '#111111', '2019-03-01 08:00:00', '2019-03-01 08:00:00'), \
                (4, '2019-03-31 01:00:00', '2019-03-31 02:00:00', 'Kihagyott vég', '#111111', \
                '2019-03-01 08:00:00', '2019-03-01 08:00:00'), \
                (6, '2019-05-02 10:00:00', '2019-05-02 09:59:59', 'Fordított', '#111111', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00'), \
                (7, '2019-05-02 10:00:00', '2019-05-02 11:00:00', 'Rossz szín', '#12345g', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00'), \
                (10, '2019-05-02 10:00:00', '2019-05-02 11:00:00', ' ', '#111111', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00');";
    let invalid_time = "is a Europe/Budapest wall time that cannot be stored: one that the \
                        clocks skip when summer time starts, or one that is not a whole second";
    let refusals = [
        (2, format!("field rule: starts_at {invalid_time}")),
        (4, format!("field rule: ends_at {invalid_time}")),
        (6, "CHECK events_ends_after_start".to_owned()),
        (
            7,
            "field rule: color is not a colour of the form #rrggbb".to_owned(),
        ),
        (
            10,
            "field rule: title is required, but it is empty or only white space".to_owned(),
        ),
    ];
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run").await;
            let message = run.error.clone().expect("a refused row fails the dry run");
            assert!(
                message.starts_with("a rule of the target refuses 5 rows"),
                "{message}"
            );
            for (id, rule) in &refusals {
                let line = format!("\n- `events` id {id} is refused by {rule}");
                assert!(message.contains(&line), "{line} in {message}");
            }
            let table = run.table("events");
            assert_eq!(
                (&table["source_rows"], &table["rows"], &table["next_id"]),
                (&json!(6), &json!(1), &json!(11))
            );
            let mut refused: Vec<(String, String)> = table["refused"]
                .as_array()
                .expect("the refused rows")
                .iter()
                .map(|row| {
                    let text = |key: &str| row[key].as_str().expect(key).to_owned();
                    (text("row"), text("rule"))
                })
                .collect();
            refused.sort();
            let mut expected: Vec<(String, String)> = refusals
                .iter()
                .map(|(id, rule)| (format!("id {id}"), rule.clone()))
                .collect();
            expected.sort();
            assert_eq!(refused, expected);
            // The checks describe what the dry run wrote (ADR 0047 §2).
            assert_eq!(
                table["checks"],
                json!({
                    "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                    "V11": "passed",
                })
            );
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }

            let run = import(&ctx, "apply").await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with(&format!(
                    "refusing to import: `events` id 2 is refused by field rule: starts_at \
                     {invalid_time}"
                )),
                "{message}"
            );
            assert_eq!(run.table("events")["checks"]["V11"], "not_run");
            for text in [&message, &run.summary.to_string(), &run.markdown] {
                assert!(!text.contains("02:30"), "the time in {text}");
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }
        })
        .await;
    })
    .await;
}

/// A zero `DATETIME`, which a server without `NO_ZERO_DATE` stores, reads as
/// NULL in a `NOT NULL` column and stops both modes, naming the row and the
/// column (data-migration.md §5.3).
#[tokio::test]
async fn a_zero_datetime_stops_the_run() {
    let rows = "SET SESSION sql_mode = ''; \
                INSERT INTO events_data (id, date_from, date_to, title, color, created_at, \
                updated_at) VALUES (5, '0000-00-00 00:00:00', '2019-05-02 11:00:00', 'Nulla', \
                '#111111', '2019-04-01 08:00:00', '2019-04-01 08:00:00');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, mode).await;
                let message = run.error.clone().expect(mode);
                assert!(
                    message.starts_with(
                        "refusing to import: the legacy table `events_data`, id 5, column \
                         `date_from`: the value is NULL, but the legacy column is NOT NULL"
                    ),
                    "{mode}: {message}"
                );
                assert_eq!(run.summary["tables"], json!([]), "{mode}");
            }
        })
        .await;
    })
    .await;
}

/// The compared columns of [`v11_fails_a_stored_time_that_does_not_give_back_the_legacy_one`].
const STARTS_AND_ENDS: [&str; 2] = ["starts_at", "ends_at"];

/// The id, start and end of a row read back from `events`.
fn starts_and_ends(row: &events::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![Some(row.starts_at.to_utc()), Some(row.ends_at.to_utc())],
    )
}

/// A complete row of `events` for event `id`, starting and ending at `at`,
/// as the events step makes it, with the cells that V4 expects of it: the same
/// `at`, as a step computes both from one conversion.
fn event_row(id: i64, at: DateTime<Utc>) -> EntityRow<events::ActiveModel, EventRevision> {
    let snapshot = EventRevision {
        title: format!("Esemény {id}"),
        description: None,
        color: "#111111".to_owned(),
        starts_at: at,
        ends_at: at,
    };
    let mut expected: Vec<ExpectedCell> = vec![
        DigestValue::Integer(id).into(),
        DigestValue::text(&snapshot.title).into(),
        DigestValue::Null.into(),
        DigestValue::text(&snapshot.color).into(),
        DigestValue::Instant(at).into(),
        DigestValue::Instant(at).into(),
        DigestValue::Instant(start()).into(),
        DigestValue::Instant(start()).into(),
    ];
    expected.extend(ExpectedCell::unset_audit());
    EntityRow {
        id: NonZeroU32::new(u32::try_from(id).expect("small")).expect("an id"),
        row: events::ActiveModel {
            id: Set(id),
            title: Set(snapshot.title.clone()),
            description: Set(None),
            color: Set(snapshot.color.clone()),
            starts_at: Set(at.fixed_offset()),
            ends_at: Set(at.fixed_offset()),
            created_at: Set(start().fixed_offset()),
            updated_at: Set(start().fixed_offset()),
            created_by: Set(None),
            updated_by: Set(None),
            deleted_at: Set(None),
            deleted_by: Set(None),
        },
        snapshot,
        expected: expected.into(),
    }
}

/// V11 itself, through the shared writer with rows made here: a stored time
/// that does not give back the legacy one fails the run at once, in both
/// modes, after V1 to V3, naming the column and the row and never the time.
/// Event 2 is stored as the step would store it if it read the wall time as
/// UTC, the mistake that V11 is there to catch.
#[tokio::test]
async fn v11_fails_a_stored_time_that_does_not_give_back_the_legacy_one() {
    with_app(|_router, ctx| async move {
        let source_table = SourceTable::from_name("events_data").expect("allow-listed");
        let source = SourceFacts::checked(
            vec![AutoIncrement {
                table: source_table,
                next_id: Some(3),
            }],
            None,
            start(),
        )
        .expect("no timestamp");
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut table = EntityTable::new(SourceRows::new(source_table, [1, 2]), &DIGESTS);
            let mut expected = ExpectedTimes::new(&STARTS_AND_ENDS);
            for (id, wall, stored) in [
                (1, "2019-06-14 23:30:00", "2019-06-14T21:30:00Z"),
                (2, "2019-01-14 23:30:00", "2019-01-14T23:30:00Z"),
            ] {
                let wall = chrono::NaiveDateTime::parse_from_str(wall, "%Y-%m-%d %H:%M:%S")
                    .expect("a wall time");
                expected
                    .insert(
                        id,
                        vec![
                            SourceTime::BudapestWall(wall),
                            SourceTime::BudapestWall(wall),
                        ],
                    )
                    .expect("two values");
                table.add(event_row(id, instant(stored)));
            }
            let mut reports = Vec::new();
            let result = in_import_transaction(&ctx.db, mode, async |txn| {
                TableWriter {
                    txn,
                    mode,
                    snapshot_at: start(),
                    resolutions: FileDigest::of(b"version = 1\n"),
                    source: &source,
                    storage_root: Path::new("no-such-storage-root"),
                }
                .write(
                    table,
                    Some(TimesPlan {
                        expected,
                        found: starts_and_ends,
                    }),
                    &mut reports,
                )
                .await
            })
            .await;
            let message = result.expect_err("V11").to_string();
            assert_eq!(
                message,
                "refusing to import: V11 failed for `events`: `starts_at` does not give back the \
                 legacy value in id 2; `ends_at` does not give back the legacy value in id 2 \
                 (data-migration.md §10)",
                "{mode:?}"
            );
            assert!(!message.contains("23:30"), "{message}");
            let report = &reports[0];
            assert_eq!(report.times, Some(CheckOutcome::Failed), "{mode:?}");
            // V4 compares with what the step computed, so it cannot see a
            // conversion that the step gets wrong; V11 is there for that.
            assert_eq!(report.digests.outcome(), CheckOutcome::Passed, "{mode:?}");
            assert_eq!(
                (report.checks.v1, report.checks.v2, report.checks.v3),
                (
                    CheckOutcome::Passed,
                    CheckOutcome::Passed,
                    CheckOutcome::Passed
                ),
                "{mode:?}"
            );
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{mode:?}: rolled back, {table}");
            }
        }
    })
    .await;
}

/// V4 and V11 come from one read-back, and one call of the writer runs both:
/// a time that a trigger moves after the write fails V4 and V11, the report
/// has both outcomes, and the error is V4's, which names more columns.
#[tokio::test]
async fn one_write_runs_v4_and_v11_and_reports_both() {
    with_app(|_router, ctx| async move {
        ctx.db
            .execute_unprepared(
                "CREATE FUNCTION postpone() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF \
                 NEW.id = 2 THEN UPDATE events SET ends_at = ends_at + interval '1 second' WHERE \
                 id = 2; END IF; RETURN NULL; END $$; CREATE TRIGGER postpone AFTER INSERT ON \
                 events FOR EACH ROW EXECUTE FUNCTION postpone()",
            )
            .await
            .expect("a trigger");
        let source_table = SourceTable::from_name("events_data").expect("allow-listed");
        let source = SourceFacts::checked(
            vec![AutoIncrement {
                table: source_table,
                next_id: Some(3),
            }],
            None,
            start(),
        )
        .expect("no timestamp");
        let at = instant("2019-06-14T21:30:00Z");
        let mut table = EntityTable::new(SourceRows::new(source_table, [1, 2]), &DIGESTS);
        let mut expected = ExpectedTimes::new(&STARTS_AND_ENDS);
        for id in [1, 2] {
            table.add(event_row(id, at));
            expected
                .insert(id, vec![SourceTime::Instant(at), SourceTime::Instant(at)])
                .expect("two values");
        }
        let mut reports = Vec::new();
        let result = in_import_transaction(&ctx.db, Mode::DryRun, async |txn| {
            TableWriter {
                txn,
                mode: Mode::DryRun,
                snapshot_at: start(),
                resolutions: FileDigest::of(b"version = 1\n"),
                source: &source,
                storage_root: Path::new("no-such-storage-root"),
            }
            .write(
                table,
                Some(TimesPlan {
                    expected,
                    found: starts_and_ends,
                }),
                &mut reports,
            )
            .await
        })
        .await;
        let message = result.expect_err("V4").to_string();
        assert!(
            message.starts_with(
                "refusing to import: V4 failed for `events`: column `ends_at` holds other values"
            ) && message.contains("(id 2)"),
            "{message}"
        );
        assert_eq!(
            (reports[0].digests.outcome(), reports[0].times),
            (CheckOutcome::Failed, Some(CheckOutcome::Failed))
        );
    })
    .await;
}
