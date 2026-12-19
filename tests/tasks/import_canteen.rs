//! The canteen steps of the `import_mysql` task (data-migration.md
//! §6.6-§6.8, §5.2), run as Loco runs the task, from a legacy MySQL database
//! with synthetic rows into the test's own database: the dishes with their
//! course codes, duplicate names and an unused dish kept (parity DSH-03),
//! the canteen days with their dates as Budapest midnights and their audit
//! values read on both sides of `canteen_audit_local_before`, the days'
//! dishes positioned by course, then id, the revisions, activity entries and
//! sequences, V11 on both entity tables, D7's days listed on the sign-off
//! sheet and exempted in the report, the refused rows, the cut-off argument
//! and the admin API, which shows an imported day's date and dishes in slot
//! order.
//!
//! Every dish name is invented.

use std::collections::BTreeMap;

use axum::http::{StatusCode, header::COOKIE};
use backend3::{
    domain::{
        authz::Permission,
        canteen::CanteenDayRevision,
        dishes::{DishCourse, DishRevision},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, canteen_day_dishes, canteen_days, dishes, revisions},
};
use chrono::{DateTime, NaiveDate, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::{
    admin_probe::{account_with, session_token},
    with_app_at, with_server,
};

/// The legacy dishes: two soups with one name, which stay apart, a dish
/// that no day uses, and a name with the spaces that a save would trim. The
/// audit values are UTC (§5.2).
const DISHES: &str = "INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
                      (1, 'Gulyásleves', 0, '2019-08-29 06:00:00', '2019-08-29 06:00:30'), \
                      (2, 'Rántott sajt', 1, '2019-08-29 06:01:00', '2019-08-29 06:01:00'), \
                      (3, 'Gulyásleves', 0, '2019-08-29 06:02:00', '2019-09-01 10:00:59'), \
                      (4, 'Palacsinta', 2, '2019-08-29 06:03:00', '2019-08-29 06:03:00'), \
                      (5, 'Bableves', 0, '2019-08-29 06:04:00', '2019-08-29 06:04:00'), \
                      (6, ' Túrós csusza ', 1, '2023-04-01 21:30:00', '2023-04-01 21:30:00'); \
                      ALTER TABLE canteen_menus AUTO_INCREMENT = 10;";

/// The legacy days: the id, the date, the two audit values as stored, and
/// the instants they stand for under the default cut-off,
/// `2022-01-21T00:00:00Z`.
const DAYS: [(i64, &str, &str, &str, &str, &str); 6] = [
    // Summer time: the wall times before the cut-off are +02:00.
    (
        11,
        "2019-09-02",
        "2019-08-30 08:15:00",
        "2019-08-30 08:15:30",
        "2019-08-30T06:15:00Z",
        "2019-08-30T06:15:30Z",
    ),
    // Winter time, +01:00.
    (
        12,
        "2020-01-13",
        "2020-01-10 07:00:00",
        "2020-01-10 07:00:00",
        "2020-01-10T06:00:00Z",
        "2020-01-10T06:00:00Z",
    ),
    // Both sides of the cut-off in one row: the last second before it is
    // wall time, the cut-off itself UTC.
    (
        13,
        "2022-01-24",
        "2022-01-20 23:59:59",
        "2022-01-21 00:00:00",
        "2022-01-20T22:59:59Z",
        "2022-01-21T00:00:00Z",
    ),
    // The repeated autumn hour takes its earlier instant, summer time; the
    // later value is UTC, so 02:30 on a spring change day is no gap.
    (
        14,
        "2021-11-02",
        "2021-10-31 02:30:00",
        "2023-03-26 02:30:00",
        "2021-10-31T00:30:00Z",
        "2023-03-26T02:30:00Z",
    ),
    // D7: one dish, and none.
    (
        15,
        "2019-09-03",
        "2019-08-30 08:20:00",
        "2019-08-30 08:20:00",
        "2019-08-30T06:20:00Z",
        "2019-08-30T06:20:00Z",
    ),
    (
        16,
        "2019-09-04",
        "2019-08-30 08:25:00",
        "2019-08-30 08:25:00",
        "2019-08-30T06:25:00Z",
        "2019-08-30T06:25:00Z",
    ),
];

/// The legacy links, `(data_id, menu_id)`, in no slot order, and each day's
/// dishes as the import positions them: by course, then by dish id.
const LINKS: [(i64, i64); 11] = [
    (11, 4),
    (11, 2),
    (11, 1),
    (12, 6),
    (12, 3),
    (12, 2),
    (13, 6),
    (13, 1),
    (14, 2),
    (14, 3),
    (15, 2),
];

/// The dish ids of each day in position order.
fn positioned(day: i64) -> Vec<i64> {
    match day {
        11 => vec![1, 2, 4],
        // The soup first, then the two main dishes by id.
        12 => vec![3, 2, 6],
        13 => vec![1, 6],
        14 => vec![3, 2],
        15 => vec![2],
        _ => Vec::new(),
    }
}

/// [`DISHES`], [`DAYS`] and [`LINKS`] as the legacy statements.
fn legacy_rows() -> String {
    let days: Vec<String> = DAYS
        .iter()
        .map(|(id, date, created_at, updated_at, _, _)| {
            format!("({id}, '{date}', '{created_at}', '{updated_at}')")
        })
        .collect();
    let links: Vec<String> = LINKS
        .iter()
        .map(|(day, dish)| format!("({day}, {dish})"))
        .collect();
    format!(
        "{DISHES} INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES {}; \
         ALTER TABLE canteen_data AUTO_INCREMENT = 20; \
         INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES {};",
        days.join(", "),
        links.join(", ")
    )
}

fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect("RFC 3339")
}

fn day(text: &str) -> NaiveDate {
    text.parse().expect("a day")
}

/// Runs the task in `mode` with the default cut-off.
async fn import(ctx: &AppContext, mode: &str) -> Run {
    run_reported(ctx, mode, &Paths::new()).await
}

/// The `import` revision of record `id` of `entity_type`, its only one.
async fn import_revision(ctx: &AppContext, entity_type: &str, id: i64) -> revisions::Model {
    let history = revisions::Model::for_record(&ctx.db, entity_type, id)
        .await
        .expect("revisions");
    assert_eq!(history.len(), 1, "{entity_type} {id}");
    assert_eq!(
        (history[0].reason.as_str(), history[0].schema_version),
        ("import", 1),
        "{entity_type} {id}"
    );
    history[0].clone()
}

/// The details of the one `import` activity entry of `table`.
async fn import_entry(ctx: &AppContext, table: &str) -> Value {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq(table))
        .all(&ctx.db)
        .await
        .expect("entries");
    assert_eq!(entries.len(), 1, "one entry for {table}");
    assert_eq!(entries[0].action, "import", "{table}");
    entries[0].details.clone().expect("details")
}

#[tokio::test]
async fn apply_imports_the_dishes_the_days_and_their_dishes_in_slot_order() {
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

            assert_dishes(&ctx).await;
            assert_days(&ctx).await;
            assert_links(&ctx).await;
            assert_import_entries(&ctx).await;
            // Both runs report the same tables (data-migration.md §11.2).
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
            assert_table_reports(&run);
            assert_d7_listed(&run);

            let again = import(&ctx, "apply").await;
            let message = again.error.expect("a second run");
            assert!(
                message.starts_with(
                    "refusing to import: the target table `dishes` already holds a row."
                ),
                "{message}"
            );
        })
        .await;
    })
    .await;
}

/// §6.6: every dish of [`DISHES`], the unused one and both soups of one
/// name included, verbatim, with its legacy UTC instants and its `import`
/// revision.
async fn assert_dishes(ctx: &AppContext) {
    let imported = dishes::Entity::find()
        .order_by_asc(dishes::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the dishes");
    let expected = [
        (1, "Gulyásleves", DishCourse::Soup),
        (2, "Rántott sajt", DishCourse::MainDish),
        (3, "Gulyásleves", DishCourse::Soup),
        (4, "Palacsinta", DishCourse::Dessert),
        (5, "Bableves", DishCourse::Soup),
        (6, " Túrós csusza ", DishCourse::MainDish),
    ];
    assert_eq!(
        imported
            .iter()
            .map(|dish| (dish.id, dish.revision_snapshot().expect("a known course")))
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|(id, name, course)| (
                *id,
                DishRevision {
                    name: (*name).to_owned(),
                    course: *course
                }
            ))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        imported[2].created_at.to_utc(),
        instant("2019-08-29T06:02:00Z")
    );
    assert_eq!(
        imported[2].updated_at.to_utc(),
        instant("2019-09-01T10:00:59Z")
    );
    assert_eq!(
        imported[5].created_at.to_utc(),
        instant("2023-04-01T21:30:00Z")
    );
    for dish in &imported {
        assert_eq!((dish.created_by, dish.updated_by), (None, None));
        assert_eq!((dish.deleted_at, dish.deleted_by), (None, None));
        let revision = import_revision(ctx, "dishes", dish.id).await;
        assert_eq!(
            revision.read_snapshot::<DishRevision>(),
            Ok(dish.revision_snapshot().expect("a known course"))
        );
    }
}

/// §6.7: each day of [`DAYS`] at its Budapest midnight, its audit values
/// read by the default cut-off, and its `import` revision with its dishes in
/// position order.
async fn assert_days(ctx: &AppContext) {
    let days = canteen_days::Entity::find()
        .order_by_asc(canteen_days::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the days");
    assert_eq!(days.len(), DAYS.len());
    for (row, (id, date, _, _, created_at, updated_at)) in days.iter().zip(DAYS) {
        assert_eq!(row.id, id);
        assert_eq!(row.day().expect("a stored midnight"), day(date), "day {id}");
        assert_eq!(row.created_at.to_utc(), instant(created_at), "day {id}");
        assert_eq!(row.updated_at.to_utc(), instant(updated_at), "day {id}");
        assert_eq!((row.created_by, row.updated_by), (None, None));
        assert_eq!((row.deleted_at, row.deleted_by), (None, None));
        let revision = import_revision(ctx, "canteen_days", id).await;
        assert_eq!(
            revision.read_snapshot::<CanteenDayRevision>(),
            Ok(CanteenDayRevision {
                date: day(date),
                dish_ids: positioned(id),
            }),
            "day {id}"
        );
    }
    assert_eq!(days[0].date.to_utc(), instant("2019-09-01T22:00:00Z"));
    assert_eq!(days[1].date.to_utc(), instant("2020-01-12T23:00:00Z"));
}

/// §6.8: every link of [`LINKS`], at the positions 0 to n-1 of its day by
/// course, then dish id.
async fn assert_links(ctx: &AppContext) {
    let links = canteen_day_dishes::Entity::find()
        .order_by_asc(canteen_day_dishes::Column::CanteenDayId)
        .order_by_asc(canteen_day_dishes::Column::Position)
        .all(&ctx.db)
        .await
        .expect("the links");
    let mut by_day: BTreeMap<i64, Vec<(i64, i16)>> = BTreeMap::new();
    for link in &links {
        by_day
            .entry(link.canteen_day_id)
            .or_default()
            .push((link.dish_id, link.position));
    }
    for (id, ..) in DAYS {
        let expected: Vec<(i64, i16)> = positioned(id).into_iter().zip(0..).collect();
        assert_eq!(by_day.remove(&id).unwrap_or_default(), expected, "day {id}");
    }
    assert_eq!(links.len(), LINKS.len());
}

/// One `import` entry per table, with its legacy table and rows (§5.4), in
/// the form that every step writes.
async fn assert_import_entries(ctx: &AppContext) {
    for (table, source_table, rows) in [
        ("dishes", "canteen_menus", 6),
        ("canteen_days", "canteen_data", 6),
        ("canteen_day_dishes", "canteen_pivot_menus_data", 11),
    ] {
        let details = import_entry(ctx, table).await;
        assert_eq!(
            (
                &details["source_table"],
                &details["rows"],
                &details["source_rows"]
            ),
            (&json!(source_table), &json!(rows), &json!(rows)),
            "{table}"
        );
        assert_eq!(details["resolved"], json!({}), "{table}");
    }
}

/// The report's Tables part for the three tables, in `summary.json` and in
/// `report.md`: V1 to V3 and V11 passed, and D7's days exempted from the
/// 2-3 dish rule (§4.3).
fn assert_table_reports(run: &Run) {
    assert_eq!(
        run.table("dishes"),
        json!({
            "table": "dishes", "source_table": "canteen_menus", "source_rows": 6,
            "rows": 6, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
            "exempted": [], "next_id": 10,
            "checks": { "V1": "passed", "V2": "passed", "V3": "passed", "V11": "passed" },
            "files": null, "digests": null,
        })
    );
    assert_eq!(
        run.table("canteen_days"),
        json!({
            "table": "canteen_days", "source_table": "canteen_data", "source_rows": 6,
            "rows": 6, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
            "exempted": [
                {
                    "row": "id 15", "field": "dish_ids", "exemption": "dish_count",
                    "detail": "a canteen day with 1 dish; its next save asks for 2 or 3",
                },
                {
                    "row": "id 16", "field": "dish_ids", "exemption": "dish_count",
                    "detail": "a canteen day with 0 dishes; its next save asks for 2 or 3",
                },
            ],
            "next_id": 20,
            "checks": { "V1": "passed", "V2": "passed", "V3": "passed", "V11": "passed" },
            "files": null, "digests": null,
        })
    );
    assert_eq!(
        run.table("canteen_day_dishes"),
        json!({
            "table": "canteen_day_dishes", "source_table": "canteen_pivot_menus_data",
            "source_rows": 11, "rows": 11, "dropped": [], "dropped_rows": 0,
            "merged": [], "refused": [], "exempted": [], "next_id": null,
            "checks": { "V1": "passed" }, "files": null, "digests": null,
        })
    );
    for line in [
        "\n| dishes | canteen\\_menus | 6 | 6 | 0 | 0 | 10 | passed | passed | passed | - \
         | - | passed |\n",
        "\n| canteen\\_days | canteen\\_data | 6 | 6 | 0 | 0 | 20 | passed | passed | \
         passed | - | - | passed |\n",
        "\n| canteen\\_days | id 15 | dish\\_ids | a canteen day with 1 dish; its next \
         save asks for 2 or 3 |\n",
    ] {
        assert!(run.markdown.contains(line), "{line} in {}", run.markdown);
    }
}

/// D7 (§8.1): both days with fewer than two dishes are listed in the
/// report's Defects part and on the sign-off sheet as imported unchanged,
/// no problem, and no dish name reaches the sheet.
fn assert_d7_listed(run: &Run) {
    let defects = &run.summary["defects"];
    assert_eq!(defects["checked"], json!(["D8", "D1", "D5", "D7"]));
    assert_eq!(defects["uncovered"], 0);
    assert_eq!(
        defects["records"],
        json!([
            {
                "defect": "D7", "subject": "canteen day 15", "outcome": "unchanged",
                "rows": [15], "paths": [], "entry": null, "expected": null,
                "found": "2019-09-03", "proposed": null,
            },
            {
                "defect": "D7", "subject": "canteen day 16", "outcome": "unchanged",
                "rows": [16], "paths": [], "entry": null, "expected": null,
                "found": "2019-09-04", "proposed": null,
            },
        ])
    );
    assert!(
        run.sheet.contains(
            "\n## D7: A 2-3 ételes szabálytól eltérő menzanapok\n\n\
             | Azonosítók | Megnyitás az élő honlapon | Javasolt megoldás |\n\
             |---|---|---|\n| 15 | - | változatlanul átvéve |\n\
             | 16 | - | változatlanul átvéve |\n"
        ),
        "{}",
        run.sheet
    );
    assert!(!run.sheet.contains("leves"), "{}", run.sheet);
}

/// The cut-off argument decides how every `canteen_data` audit value is
/// read (§5.2): `all` reads each as Budapest wall time, and an earlier
/// instant reads the values from it on as UTC. V11 checks each run by its
/// own cut-off.
#[tokio::test]
async fn the_cut_off_argument_decides_how_the_audit_values_are_read() {
    let rows = legacy_rows();
    with_legacy_rows(&rows, |url| async move {
        for (cutoff, day_13, day_14) in [
            // Day 14's later value is 02:30 on a spring change day, which a
            // wall-time reading cannot store: `all` refuses the row.
            ("all", None, None),
            (
                "2019-09-01T00:00:00Z",
                Some(("2022-01-20T23:59:59Z", "2022-01-21T00:00:00Z")),
                Some(("2021-10-31T02:30:00Z", "2023-03-26T02:30:00Z")),
            ),
        ] {
            let url = &url;
            with_app_at(start(), |_router, ctx, _clock| async move {
                let ctx = with_source(&ctx, url);
                let paths = Paths::new();
                let mut arguments = paths.arguments();
                arguments.insert("mode".to_owned(), "apply".to_owned());
                arguments.insert("canteen_audit_local_before".to_owned(), cutoff.to_owned());
                let result = run(&ctx, arguments).await;
                let Some((created_at, updated_at)) = day_13 else {
                    let message = result.expect_err("apply stops").to_string();
                    assert!(
                        message.starts_with(
                            "refusing to import: `canteen_days` id 14 is refused by field \
                             rule: updated_at is a Europe/Budapest wall time that cannot be \
                             stored"
                        ),
                        "{cutoff}: {message}"
                    );
                    assert!(!message.contains("02:30"), "{message}");
                    return;
                };
                result.unwrap_or_else(|error| panic!("{cutoff}: {error}"));
                let days = canteen_days::Entity::find()
                    .order_by_asc(canteen_days::Column::Id)
                    .all(&ctx.db)
                    .await
                    .expect("the days");
                // Day 11's values precede the cut-off: wall time, +02:00.
                assert_eq!(days[0].created_at.to_utc(), instant("2019-08-30T06:15:00Z"));
                assert_eq!(
                    (days[2].created_at.to_utc(), days[2].updated_at.to_utc()),
                    (instant(created_at), instant(updated_at)),
                    "{cutoff}"
                );
                let (created_at, updated_at) = day_14.expect("both");
                assert_eq!(
                    (days[3].created_at.to_utc(), days[3].updated_at.to_utc()),
                    (instant(created_at), instant(updated_at)),
                    "{cutoff}"
                );
            })
            .await;
        }
    })
    .await;
}

/// `all` reads every audit value as Budapest wall time; V11 reads each back
/// to the legacy value.
#[tokio::test]
async fn under_all_every_audit_value_is_budapest_wall_time() {
    let rows = "INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
                (1, '2023-05-02', '2023-05-02 06:15:00', '2024-01-08 07:00:00');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let paths = Paths::new();
            let mut arguments = paths.arguments();
            arguments.insert("mode".to_owned(), "apply".to_owned());
            arguments.insert("canteen_audit_local_before".to_owned(), "all".to_owned());
            run(&ctx, arguments).await.expect("the run");
            let day = canteen_days::Entity::find_by_id(1)
                .one(&ctx.db)
                .await
                .expect("a query")
                .expect("the day");
            assert_eq!(day.created_at.to_utc(), instant("2023-05-02T04:15:00Z"));
            assert_eq!(day.updated_at.to_utc(), instant("2024-01-08T06:00:00Z"));
        })
        .await;
    })
    .await;
}

/// Legacy rows that the rules of the target refuse: a blank dish name, an
/// unknown course, a second day on one date, a wall time that the spring
/// change skips, links to a refused, a missing and a refused day's dish,
/// and a fourth dish of one day.
const REFUSED_ROWS: &str = "INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) \
                            VALUES \
                            (1, '  ', 0, '2019-08-29 06:00:00', '2019-08-29 06:00:00'), \
                            (2, 'Ismeretlen fogás', 7, '2019-08-29 06:00:00', \
                            '2019-08-29 06:00:00'), \
                            (3, 'Sült hús', 1, '2019-08-29 06:00:00', '2019-08-29 06:00:00'), \
                            (4, 'Bableves', 0, '2019-08-29 06:00:00', '2019-08-29 06:00:00'), \
                            (5, 'Palacsinta', 2, '2019-08-29 06:00:00', '2019-08-29 06:00:00'), \
                            (6, 'Rizses hús', 1, '2019-08-29 06:00:00', '2019-08-29 06:00:00'); \
                            INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
                            (10, '2019-09-02', '2019-08-30 08:00:00', '2019-08-30 08:00:00'), \
                            (11, '2019-09-02', '2019-08-30 09:00:00', '2019-08-30 09:00:00'), \
                            (12, '2021-03-29', '2021-03-28 02:30:00', '2021-03-28 08:00:00'), \
                            (13, '2019-09-04', '2019-08-30 08:00:00', '2019-08-30 08:00:00'); \
                            INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES \
                            (10, 1), (10, 3), (10, 99), (11, 3), \
                            (13, 3), (13, 4), (13, 5), (13, 6);";

/// The rows of [`REFUSED_ROWS`] that a dry run leaves out, each with the
/// rule that refuses it, in the order in which the run meets them.
const REFUSALS: [(&str, &str); 8] = [
    (
        "`dishes` id 1",
        "field rule: name is required, but it is empty or only white space",
    ),
    ("`dishes` id 2", "CHECK dishes_course_known"),
    ("`canteen_days` id 11", "UNIQUE canteen_days_live_date"),
    (
        "`canteen_days` id 12",
        "field rule: created_at is a Europe/Budapest wall time that cannot be stored: one that \
         the clocks skip when summer time starts, or one that is not a whole second",
    ),
    (
        "`canteen_day_dishes` data_id 10, menu_id 1",
        "FOREIGN KEY canteen_day_dishes_dish_id_fkey",
    ),
    (
        "`canteen_day_dishes` data_id 10, menu_id 99",
        "FOREIGN KEY canteen_day_dishes_dish_id_fkey",
    ),
    (
        "`canteen_day_dishes` data_id 11, menu_id 3",
        "FOREIGN KEY canteen_day_dishes_canteen_day_id_fkey",
    ),
    // Bableves, Sült hús, Rizses hús, Palacsinta: the dessert is fourth.
    (
        "`canteen_day_dishes` data_id 13, menu_id 5",
        "CHECK canteen_day_dishes_position_slot",
    ),
];

/// data-migration.md §4.2: a blank dish name and an unknown course are the
/// step's to refuse, a second day on one date the unique index's, a wall
/// time that the spring change skips the day's field rule's, a link to a
/// missing dish or day the foreign keys' and a fourth dish of one day the
/// position CHECK's. A dry run lists them all, writes the rest and fails at
/// its end; `apply` stops at the first, naming the table, the row and the
/// rule, never a value.
#[tokio::test]
async fn rows_that_a_rule_of_the_target_refuses_are_named_with_their_rule() {
    with_legacy_rows(REFUSED_ROWS, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run").await;
            let message = run.error.clone().expect("a refused row fails the dry run");
            assert!(
                message.starts_with("a rule of the target refuses 8 rows"),
                "{message}"
            );
            for (row, rule) in &REFUSALS {
                let line = format!("\n- {row} is refused by {rule}");
                assert!(message.contains(&line), "{line} in {message}");
            }
            for (table, source_rows, rows) in [
                ("dishes", 6, 4),
                ("canteen_days", 4, 2),
                ("canteen_day_dishes", 8, 4),
            ] {
                let report = run.table(table);
                assert_eq!(
                    (&report["source_rows"], &report["rows"]),
                    (&json!(source_rows), &json!(rows)),
                    "{table}"
                );
                // The checks describe what the dry run wrote (ADR 0047 §2).
                assert_eq!(report["checks"]["V1"], "passed", "{table}");
            }
            assert_eq!(run.table("canteen_days")["checks"]["V11"], "passed");
            for text in [
                &message,
                &run.summary.to_string(),
                &run.markdown,
                &run.sheet,
            ] {
                assert!(!text.contains("02:30"), "the time in {text}");
                assert!(!text.contains("Ismeretlen"), "a name in {text}");
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }

            let run = import(&ctx, "apply").await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with(&format!(
                    "refusing to import: {} is refused by {}",
                    REFUSALS[0].0, REFUSALS[0].1
                )),
                "{message}"
            );
            assert_eq!(run.table("dishes")["checks"]["V11"], "not_run");
            assert_eq!(run.table("canteen_days"), Value::Null);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }
        })
        .await;
    })
    .await;
}

/// A zero `DATE`, which a server without `NO_ZERO_DATE` stores, reads as NULL
/// in a `NOT NULL` column and stops both modes, naming the row and the
/// column (data-migration.md §5.3).
#[tokio::test]
async fn a_zero_date_stops_the_run() {
    let rows = "SET SESSION sql_mode = ''; \
                INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
                (5, '0000-00-00', '2019-08-30 08:00:00', '2019-08-30 08:00:00');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, mode).await;
                let message = run.error.clone().expect(mode);
                assert!(
                    message.starts_with(
                        "refusing to import: the legacy table `canteen_data`, id 5, column \
                         `date`: the value is NULL, but the legacy column is NOT NULL"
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

/// The admin API shows an imported day as the canteen form reads it: the
/// calendar day of the stored midnight and the dishes in slot order, a D7
/// day with its one dish included (parity CAN-02). The import runs first:
/// it refuses a target that holds an account (§4.2).
#[tokio::test]
async fn the_admin_api_shows_the_imported_days_with_their_dishes_in_slot_order() {
    let rows = legacy_rows();
    with_legacy_rows(&rows, |url| async move {
        // The system clock: Loco's JWT reads it (recipe 7).
        with_server(|server, ctx| async move {
            let run = import(&with_source(&ctx, &url), "apply").await;
            assert_eq!(run.error, None);
            let editor = account_with(
                &ctx,
                "menza@example.test",
                &[],
                &[Permission::EditCanteens],
                |_| {},
            )
            .await;
            let token = session_token(&ctx, &editor, SessionScope::Admin);
            for (id, date, ..) in DAYS {
                let response = server
                    .get(&format!("/api/admin/canteen-days/{id}"))
                    .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                    .await;
                assert_eq!(response.status_code(), StatusCode::OK, "day {id}");
                let body = response.json::<Value>();
                assert_eq!(
                    (&body["date"], &body["dish_ids"]),
                    (&json!(date), &json!(positioned(id))),
                    "day {id}"
                );
            }
        })
        .await;
    })
    .await;
}
