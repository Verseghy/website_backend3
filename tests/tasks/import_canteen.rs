//! The canteen steps of the `import_mysql` task (data-migration.md
//! §6.6-§6.8, §5.2), run as Loco runs the task, from a legacy MySQL database
//! with synthetic rows into the test's own database: the dishes with their
//! course codes, duplicate names and an unused dish kept (parity DSH-03),
//! the canteen days with their dates as Budapest midnights and their audit
//! values read on both sides of `canteen_audit_local_before`, the days'
//! dishes positioned by course, then id, the revisions, activity entries and
//! sequences, V11 on both entity tables, D6's duplicate dates resolved by
//! the resolution list (one day per date kept, the others dropped with their
//! links, their menus side by side on the sign-off sheet only), D7's days
//! listed on the sign-off sheet with their dates and exempted in the report,
//! the refused rows, the cut-off argument, the admin API, which shows an
//! imported day's date and dishes in slot order, and of D6 only the kept
//! days, and the public API, which lists the imported days of a week with
//! their dishes by course, D7's included, and of D6 only the kept days
//! (public-api.md §7.8, §17.2).
//!
//! Every dish name is invented.

use std::{collections::BTreeMap, fs};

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
    public_get, with_app_at, with_server,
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
        run.table_without_digests("dishes"),
        json!({
            "table": "dishes", "source_table": "canteen_menus", "source_rows": 6,
            "rows": 6, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
            "exempted": [], "next_id": 10,
            "checks": {
                "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed", "V11": "passed",
            },
            "files": null,
        })
    );
    assert_eq!(
        run.table_without_digests("canteen_days"),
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
            "checks": {
                "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed", "V11": "passed",
            },
            "files": null,
        })
    );
    assert_eq!(
        run.table_without_digests("canteen_day_dishes"),
        json!({
            "table": "canteen_day_dishes", "source_table": "canteen_pivot_menus_data",
            "source_rows": 11, "rows": 11, "dropped": [], "dropped_rows": 0,
            "merged": [], "refused": [], "exempted": [], "next_id": null,
            "checks": { "V1": "passed", "V4": "passed" }, "files": null,
        })
    );
    for line in [
        "\n| dishes | canteen\\_menus | 6 | 6 | 0 | 0 | 10 | passed | passed | passed | \
         passed | - | passed |\n",
        "\n| canteen\\_days | canteen\\_data | 6 | 6 | 0 | 0 | 20 | passed | passed | \
         passed | passed | - | passed |\n",
        "\n| canteen\\_days | id 15 | dish\\_ids | a canteen day with 1 dish; its next \
         save asks for 2 or 3 |\n",
    ] {
        assert!(run.markdown.contains(line), "{line} in {}", run.markdown);
    }
}

/// D7 (§8.1): both days with fewer than two dishes are listed in the
/// report's Defects part and on the sign-off sheet as imported unchanged,
/// each with its date, no problem; D6 ran and found no date with two days,
/// and no dish name reaches the sheet.
fn assert_d7_listed(run: &Run) {
    let defects = &run.summary["defects"];
    assert_eq!(
        defects["checked"],
        json!(["D8", "D1", "D5", "D4", "N7", "D6", "D7", "D10", "D9"])
    );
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
            "\n## D6: Többször szereplő menzanapok\n\nAz import nem talált ilyen esetet.\n\n\
             ## D7: A 2-3 ételes szabálytól eltérő menzanapok\n\n\
             | Azonosítók | Megnyitás az élő honlapon | Dátum a jelenlegi adatbázisban | \
             Javasolt megoldás |\n|---|---|---|---|\n\
             | 15 | - | 2019-09-03 | változatlanul átvéve |\n\
             | 16 | - | 2019-09-04 | változatlanul átvéve |\n"
        ),
        "{}",
        run.sheet
    );
    assert!(!run.sheet.contains("leves"), "{}", run.sheet);
    // No menus side by side either, which only a date of D6 has.
    let menus = "a menzanapok ételei egymás mellett";
    assert!(!run.sheet.contains(menus), "{}", run.sheet);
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
/// unknown course, a wall time that the spring change skips, links to a
/// refused and a missing dish and to a refused day, and a fourth dish of one
/// day. A second day on one date is D6's, which resolves it before the
/// unique index `canteen_days_live_date` could refuse it
/// (`d6_keeps_one_day_per_date_and_drops_the_others_with_their_links`).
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
                            (12, '2021-03-29', '2021-03-28 02:30:00', '2021-03-28 08:00:00'), \
                            (13, '2019-09-04', '2019-08-30 08:00:00', '2019-08-30 08:00:00'); \
                            INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES \
                            (10, 1), (10, 3), (10, 99), (12, 3), \
                            (13, 3), (13, 4), (13, 5), (13, 6);";

/// The rows of [`REFUSED_ROWS`] that a dry run leaves out, each with the
/// rule that refuses it, in the order in which the run meets them.
const REFUSALS: [(&str, &str); 7] = [
    (
        "`dishes` id 1",
        "field rule: name is required, but it is empty or only white space",
    ),
    ("`dishes` id 2", "CHECK dishes_course_known"),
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
        "`canteen_day_dishes` data_id 12, menu_id 3",
        "FOREIGN KEY canteen_day_dishes_canteen_day_id_fkey",
    ),
    // Bableves, Sült hús, Rizses hús, Palacsinta: the dessert is fourth.
    (
        "`canteen_day_dishes` data_id 13, menu_id 5",
        "CHECK canteen_day_dishes_position_slot",
    ),
];

/// data-migration.md §4.2: a blank dish name and an unknown course are the
/// step's to refuse, a wall time that the spring change skips the day's
/// field rule's, a link to a missing dish or day the foreign keys' and a
/// fourth dish of one day the position CHECK's. A dry run lists them all,
/// writes the rest and fails at its end; `apply` stops at the first, naming
/// the table, the row and the rule, never a value.
#[tokio::test]
async fn rows_that_a_rule_of_the_target_refuses_are_named_with_their_rule() {
    with_legacy_rows(REFUSED_ROWS, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run").await;
            let message = run.error.clone().expect("a refused row fails the dry run");
            assert!(
                message.starts_with("a rule of the target refuses 7 rows"),
                "{message}"
            );
            for (row, rule) in &REFUSALS {
                let line = format!("\n- {row} is refused by {rule}");
                assert!(message.contains(&line), "{line} in {message}");
            }
            for (table, source_rows, rows) in [
                ("dishes", 6, 4),
                ("canteen_days", 3, 2),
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

/// The legacy rows of D6 (data-migration.md §6.7, §8.1; public-api.md
/// §17.2): four dates with two days each and one with a day of its own.
/// 2021-11-24's menus are identical, 2022-04-01's differ (a soup and a main
/// dish against three dishes), 2023-01-24 has a day with two dishes and a
/// day with one, and 2023-02-01 a day without a dish beside a day with two.
const DUPLICATE_ROWS: &str = "INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) \
                              VALUES \
                              (1, 'Húsleves', 0, '2021-11-01 06:00:00', '2021-11-01 06:00:00'), \
                              (2, 'Rántott hús', 1, '2021-11-01 06:00:00', '2021-11-01 06:00:00'), \
                              (3, 'Palacsinta', 2, '2021-11-01 06:00:00', '2021-11-01 06:00:00'), \
                              (4, 'Bableves', 0, '2021-11-01 06:00:00', '2021-11-01 06:00:00'), \
                              (5, 'Rakott | krumpli', 1, '2021-11-01 06:00:00', \
                              '2021-11-01 06:00:00'); \
                              INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
                              (21, '2021-11-24', '2021-11-20 08:00:00', '2021-11-20 08:00:00'), \
                              (22, '2021-11-24', '2021-11-20 09:00:00', '2021-11-20 09:00:00'), \
                              (23, '2022-04-01', '2022-03-28 08:00:00', '2022-03-28 08:00:00'), \
                              (24, '2022-04-01', '2022-03-28 09:00:00', '2022-03-28 09:00:00'), \
                              (25, '2023-01-24', '2023-01-20 08:00:00', '2023-01-20 08:00:00'), \
                              (26, '2023-01-24', '2023-01-20 09:00:00', '2023-01-20 09:00:00'), \
                              (27, '2023-02-01', '2023-01-27 08:00:00', '2023-01-27 08:00:00'), \
                              (28, '2023-02-01', '2023-01-27 09:00:00', '2023-01-27 09:00:00'), \
                              (29, '2023-03-01', '2023-02-24 08:00:00', '2023-02-24 08:00:00'); \
                              INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES \
                              (21, 2), (21, 1), (22, 1), (22, 2), (23, 2), (23, 4), \
                              (24, 3), (24, 2), (24, 1), (25, 5), (25, 1), (26, 4), \
                              (28, 5), (28, 4), (29, 1), (29, 2);";

/// The signed entries of three of [`DUPLICATE_ROWS`]' dates: the identical
/// pair keeps the earlier day, which the default would drop, the differing
/// pair the day with three dishes, and 2023-02-01 the day with dishes.
/// 2023-01-24 has none.
const SIGNED_PAIRS: &str = "[[canteen_duplicate]]\ndate = 2021-11-24\nexpect_ids = [22, 21]\n\
                            keep = 21\n\
                            [[canteen_duplicate]]\ndate = 2022-04-01\nexpect_ids = [23, 24]\n\
                            keep = 24\n\
                            [[canteen_duplicate]]\ndate = 2023-02-01\nexpect_ids = [27, 28]\n\
                            keep = 28\n";

/// [`SIGNED_PAIRS`] and the entry of 2023-01-24, which keeps the day with
/// one dish: D7 then lists it.
fn signed_dates() -> String {
    format!(
        "{SIGNED_PAIRS}[[canteen_duplicate]]\ndate = 2023-01-24\nexpect_ids = [25, 26]\nkeep = 26\n"
    )
}

/// Runs the task in `mode` with `entries` as the resolution list.
async fn import_with(ctx: &AppContext, mode: &str, entries: &str) -> Run {
    let paths = Paths::new();
    fs::write(paths.resolutions(), format!("version = 1\n{entries}")).expect("resolutions");
    run_reported(ctx, mode, &paths).await
}

/// Every D6 record of `run`'s Defects part: its subject, its outcome, its
/// rows, what the source has and the proposed day.
fn d6_records(run: &Run) -> Vec<Value> {
    run.summary["defects"]["records"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|record| record["defect"] == "D6")
        .map(|record| {
            json!({
                "subject": record["subject"], "outcome": record["outcome"],
                "rows": record["rows"], "found": record["found"], "proposed": record["proposed"],
            })
        })
        .collect()
}

/// A D6 record as [`d6_records`] shows it.
fn d6_record(date: &str, outcome: &str, rows: [i64; 2], keep: i64) -> Value {
    json!({
        "subject": format!("canteen date {date}"), "outcome": outcome, "rows": rows,
        "found": format!("[{}, {}]", rows[0], rows[1]), "proposed": keep.to_string(),
    })
}

/// The D6 section of the sign-off sheet of [`DUPLICATE_ROWS`], each date's
/// row with `keep` as its proposed day, then the menus of the four dates
/// side by side: the dishes by course, the pipe of a name escaped.
fn d6_section(keep: [i64; 4]) -> String {
    format!(
        "\n## D6: Többször szereplő menzanapok\n\n\
         | Azonosítók | Megnyitás az élő honlapon | Javasolt megoldás |\n|---|---|---|\n\
         | 21, 22 | - | {} |\n| 23, 24 | - | {} |\n| 25, 26 | - | {} |\n| 27, 28 | - | {} |\n\
         \n### 2021-11-24: a menzanapok ételei egymás mellett\n\n| 21 | 22 |\n| --- | --- |\n\
         | Húsleves | Húsleves |\n| Rántott hús | Rántott hús |\n\
         \n### 2022-04-01: a menzanapok ételei egymás mellett\n\n| 23 | 24 |\n| --- | --- |\n\
         | Bableves | Húsleves |\n| Rántott hús | Rántott hús |\n| - | Palacsinta |\n\
         \n### 2023-01-24: a menzanapok ételei egymás mellett\n\n| 25 | 26 |\n| --- | --- |\n\
         | Húsleves | Bableves |\n| Rakott \\| krumpli | - |\n\
         \n### 2023-02-01: a menzanapok ételei egymás mellett\n\n| 27 | 28 |\n| --- | --- |\n\
         | - | Bableves |\n| - | Rakott \\| krumpli |\n\n",
        keep[0], keep[1], keep[2], keep[3]
    )
}

/// public-api.md §17.2, D6: with an identical and a differing pair signed
/// and a third pair without an entry, a dry run keeps the proposed default
/// there (the day with more dishes), writes one day per date, drops the
/// others with their links through both routes (V1 and V2 of
/// `canteen_days` take the dropped days off, V1 of `canteen_day_dishes`
/// their links), lists the uncovered date and fails at its end, while
/// `apply` stops at it before anything is written. Both sheets show the
/// menus side by side, which neither `report.md` nor `summary.json` holds.
#[tokio::test]
async fn an_unresolved_duplicate_date_stops_apply_and_fails_the_dry_run_at_its_end() {
    with_legacy_rows(DUPLICATE_ROWS, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import_with(&ctx, "dry-run", SIGNED_PAIRS).await;
            let message = run.error.clone().expect("an uncovered date");
            assert!(
                message.starts_with("the run found 1 defect problem"),
                "{message}"
            );
            assert!(
                message.contains(
                    "\n- D6 canteen date 2023-01-24 is not covered by the resolution file (its \
                     source value is [25, 26]): add a canteen_duplicate entry for it"
                ),
                "{message}"
            );
            assert!(!message.contains("refuses"), "no row refused: {message}");
            assert_eq!(
                run.summary["defects"]["checked"],
                json!(["D8", "D1", "D5", "D4", "N7", "D6", "D7", "D10", "D9"])
            );
            assert_eq!(
                d6_records(&run),
                [
                    d6_record("2021-11-24", "covered", [21, 22], 21),
                    d6_record("2022-04-01", "covered", [23, 24], 24),
                    d6_record("2023-01-24", "uncovered", [25, 26], 25),
                    d6_record("2023-02-01", "covered", [27, 28], 28),
                ]
            );
            // The kept days have two or three dishes; day 27, which has
            // none, is dropped, so D7 does not judge it.
            assert_eq!(run.summary["defects"]["uncovered"], 1);
            assert!(
                !run.summary["defects"]["records"]
                    .as_array()
                    .expect("a list")
                    .iter()
                    .any(|record| record["defect"] == "D7"),
                "{}",
                run.summary["defects"]
            );

            // Both drop routes: the days by D6, which V1 and V2 take off as
            // §10's delta, and their links, which V1 takes off.
            assert_eq!(
                run.table_without_digests("canteen_days"),
                json!({
                    "table": "canteen_days", "source_table": "canteen_data", "source_rows": 9,
                    "rows": 5, "dropped": [22, 23, 26, 27], "dropped_rows": 4, "merged": [],
                    "refused": [], "exempted": [], "next_id": 30,
                    "checks": {
                        "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                        "V11": "passed",
                    },
                    "files": null,
                })
            );
            assert_eq!(
                run.table_without_digests("canteen_day_dishes"),
                json!({
                    "table": "canteen_day_dishes", "source_table": "canteen_pivot_menus_data",
                    "source_rows": 16, "rows": 11, "dropped": [], "dropped_rows": 5,
                    "merged": [], "refused": [], "exempted": [], "next_id": null,
                    "checks": { "V1": "passed", "V4": "passed" }, "files": null,
                })
            );
            assert!(
                run.sheet.contains(&d6_section([21, 24, 25, 28])),
                "{}",
                run.sheet
            );
            // The dish names are on the sheet only (ADR 0047 §3).
            for text in [&run.markdown, &run.summary.to_string(), &message] {
                for name in ["Húsleves", "Bableves", "Palacsinta", "krumpli", "Rántott"] {
                    assert!(!text.contains(name), "{name} in {text}");
                }
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }

            let run = import_with(&ctx, "apply", SIGNED_PAIRS).await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with(
                    "refusing to import: D6 canteen date 2023-01-24 is not covered by the \
                     resolution file (its source value is [25, 26])"
                ),
                "{message}"
            );
            assert_eq!(run.table("dishes"), Value::Null, "nothing was written");
            // The sheet of the stopped run still shows the menus of the
            // dates that D6 recorded before it stopped.
            assert!(
                run.sheet.contains(
                    "\n### 2023-01-24: a menzanapok ételei egymás mellett\n\n| 25 | 26 |\n"
                ),
                "{}",
                run.sheet
            );
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }
        })
        .await;
    })
    .await;
}

/// The rows that `apply` wrote with every D6 date signed: one day per date,
/// the kept days' links in their slots, an `import` revision for each kept
/// day and none for a dropped one, and the activity entries of both tables,
/// that of `canteen_days` with the days of every resolved date under `D6`
/// (`d6_keeps_one_day_per_date_and_drops_the_others_with_their_links`).
///
/// - `ctx`: the application context of the test's target database.
async fn assert_d6_rows(ctx: &AppContext) {
    let days = canteen_days::Entity::find()
        .order_by_asc(canteen_days::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the days");
    assert_eq!(
        days.iter()
            .map(|row| (row.id, row.day().expect("a stored midnight")))
            .collect::<Vec<_>>(),
        [
            (21, day("2021-11-24")),
            (24, day("2022-04-01")),
            (26, day("2023-01-24")),
            (28, day("2023-02-01")),
            (29, day("2023-03-01")),
        ]
    );
    let links = canteen_day_dishes::Entity::find()
        .order_by_asc(canteen_day_dishes::Column::CanteenDayId)
        .order_by_asc(canteen_day_dishes::Column::Position)
        .all(&ctx.db)
        .await
        .expect("the links");
    assert_eq!(
        links
            .iter()
            .map(|link| (link.canteen_day_id, link.dish_id, link.position))
            .collect::<Vec<_>>(),
        [
            (21, 1, 0),
            (21, 2, 1),
            (24, 1, 0),
            (24, 2, 1),
            (24, 3, 2),
            (26, 4, 0),
            (28, 4, 0),
            (28, 5, 1),
            (29, 1, 0),
            (29, 2, 1),
        ]
    );
    for (id, date, dish_ids) in [
        (21, "2021-11-24", vec![1, 2]),
        (24, "2022-04-01", vec![1, 2, 3]),
        (26, "2023-01-24", vec![4]),
    ] {
        let revision = import_revision(ctx, "canteen_days", id).await;
        assert_eq!(
            revision.read_snapshot::<CanteenDayRevision>(),
            Ok(CanteenDayRevision {
                date: day(date),
                dish_ids,
            }),
            "day {id}"
        );
    }
    for dropped in [22, 23, 25, 27] {
        let history = revisions::Model::for_record(&ctx.db, "canteen_days", dropped)
            .await
            .expect("revisions");
        assert!(history.is_empty(), "day {dropped}");
    }
    let details = import_entry(ctx, "canteen_days").await;
    assert_eq!(
        (
            &details["source_rows"],
            &details["rows"],
            &details["resolved"]
        ),
        (
            &json!(9),
            &json!(5),
            &json!({ "D6": [21, 22, 23, 24, 25, 26, 27, 28] })
        )
    );
    let details = import_entry(ctx, "canteen_day_dishes").await;
    assert_eq!(
        (
            &details["source_rows"],
            &details["rows"],
            &details["resolved"]
        ),
        (&json!(16), &json!(10), &json!({}))
    );
}

/// public-api.md §17.2, D6 with every date signed: `apply` keeps one day
/// per date with its dishes, drops the others with their links, records the
/// days of every resolved date in the `import` entry of `canteen_days`, and
/// writes no revision for a dropped day. The day with one dish that an
/// entry keeps is D7's, which a dropped day without a dish is not. A dry
/// run with the same entries reports the same tables.
#[tokio::test]
async fn d6_keeps_one_day_per_date_and_drops_the_others_with_their_links() {
    with_legacy_rows(DUPLICATE_ROWS, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let entries = signed_dates();
            let dry_run = import_with(&ctx, "dry-run", &entries).await;
            assert_eq!(dry_run.error, None);
            let run = import_with(&ctx, "apply", &entries).await;
            assert_eq!(run.error, None);
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);

            assert_d6_rows(&ctx).await;

            assert_eq!(
                run.table_without_digests("canteen_days"),
                json!({
                    "table": "canteen_days", "source_table": "canteen_data", "source_rows": 9,
                    "rows": 5, "dropped": [22, 23, 25, 27], "dropped_rows": 4, "merged": [],
                    "refused": [],
                    "exempted": [{
                        "row": "id 26", "field": "dish_ids", "exemption": "dish_count",
                        "detail": "a canteen day with 1 dish; its next save asks for 2 or 3",
                    }],
                    "next_id": 30,
                    "checks": {
                        "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                        "V11": "passed",
                    },
                    "files": null,
                })
            );
            // V1 of the join table takes off the six links of the four
            // dropped days, the delta that §10 documents for it.
            assert_eq!(
                run.table_without_digests("canteen_day_dishes"),
                json!({
                    "table": "canteen_day_dishes", "source_table": "canteen_pivot_menus_data",
                    "source_rows": 16, "rows": 10, "dropped": [], "dropped_rows": 6,
                    "merged": [], "refused": [], "exempted": [], "next_id": null,
                    "checks": { "V1": "passed", "V4": "passed" }, "files": null,
                })
            );
            assert!(
                run.markdown.contains(
                    "\n| canteen\\_day\\_dishes | canteen\\_pivot\\_menus\\_data | 16 | 10 | 6 | \
                     0 | - | passed | - | - | passed | - | - |\n"
                ),
                "{}",
                run.markdown
            );

            assert_eq!(
                d6_records(&run),
                [
                    d6_record("2021-11-24", "covered", [21, 22], 21),
                    d6_record("2022-04-01", "covered", [23, 24], 24),
                    d6_record("2023-01-24", "covered", [25, 26], 26),
                    d6_record("2023-02-01", "covered", [27, 28], 28),
                ]
            );
            let d7: Vec<&Value> = run.summary["defects"]["records"]
                .as_array()
                .expect("a list")
                .iter()
                .filter(|record| record["defect"] == "D7")
                .map(|record| &record["subject"])
                .collect();
            assert_eq!(d7, ["canteen day 26"]);
            assert!(
                run.sheet.contains(&format!(
                    "{}## D7: A 2-3 ételes szabálytól eltérő menzanapok\n\n\
                     | Azonosítók | Megnyitás az élő honlapon | Dátum a jelenlegi adatbázisban | \
                     Javasolt megoldás |\n|---|---|---|---|\n\
                     | 26 | - | 2023-01-24 | változatlanul átvéve |\n",
                    d6_section([21, 24, 26, 28])
                )),
                "{}",
                run.sheet
            );
        })
        .await;
    })
    .await;
}

/// public-api.md §17.2, D6, through the admin API, the one that reads a
/// canteen day so far: with every date signed, each kept day answers with
/// its date and the dishes of its own legacy links in slot order (2022-04-01
/// keeps the day with three dishes, not the other day's two), and each
/// dropped day answers `404 not_found`, as a day that never existed does.
/// The import runs first: it refuses a target that holds an account (§4.2).
#[tokio::test]
async fn the_admin_api_shows_each_kept_d6_day_with_its_dishes_and_no_dropped_one() {
    with_legacy_rows(DUPLICATE_ROWS, |url| async move {
        // The system clock: Loco's JWT reads it (recipe 7).
        with_server(|server, ctx| async move {
            let source = with_source(&ctx, &url);
            let run = import_with(&source, "apply", &signed_dates()).await;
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
            let read = |id: i64| {
                server
                    .get(&format!("/api/admin/canteen-days/{id}"))
                    .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
            };
            for (id, date, dish_ids) in [
                (21, "2021-11-24", json!([1, 2])),
                (24, "2022-04-01", json!([1, 2, 3])),
                (26, "2023-01-24", json!([4])),
                (28, "2023-02-01", json!([4, 5])),
            ] {
                let response = read(id).await;
                assert_eq!(response.status_code(), StatusCode::OK, "day {id}");
                let body = response.json::<Value>();
                assert_eq!(
                    (&body["date"], &body["dish_ids"]),
                    (&json!(date), &dish_ids),
                    "day {id}"
                );
            }
            for dropped in [22, 23, 25, 27] {
                let response = read(dropped).await;
                assert_eq!(
                    response.status_code(),
                    StatusCode::NOT_FOUND,
                    "day {dropped}"
                );
                assert_eq!(
                    response.json::<Value>()["error"],
                    "not_found",
                    "day {dropped}"
                );
            }
        })
        .await;
    })
    .await;
}

/// The public API lists each kept D6 day in its ISO week with the dishes of
/// its own legacy links, by course, and no dropped day: each week of a
/// duplicate date holds one day, the kept one (public-api.md §7.8,
/// data-migration.md §8.2). The one-dish day of 2023-01-24, which D7 lists,
/// is listed too. The public API needs no account, so nothing stands in the
/// import's way (§4.2).
#[tokio::test]
async fn the_public_api_lists_each_kept_d6_day_with_its_dishes_and_no_dropped_one() {
    with_legacy_rows(DUPLICATE_ROWS, |url| async move {
        with_server(|server, ctx| async move {
            let source = with_source(&ctx, &url);
            let run = import_with(&source, "apply", &signed_dates()).await;
            assert_eq!(run.error, None);
            let soup = json!({ "id": 1, "menu": "Húsleves", "type": 0 });
            let main = json!({ "id": 2, "menu": "Rántott hús", "type": 1 });
            let dessert = json!({ "id": 3, "menu": "Palacsinta", "type": 2 });
            let beans = json!({ "id": 4, "menu": "Bableves", "type": 0 });
            let layered = json!({ "id": 5, "menu": "Rakott | krumpli", "type": 1 });
            for (iso_year, iso_week, days) in [
                // 2021-11-24, a Wednesday: the identical pair kept day 21.
                (
                    2021,
                    47,
                    json!([{ "id": 21, "date": "2021-11-24", "menus": [&soup, &main] }]),
                ),
                // 2022-04-01, a Friday: the day with three dishes, not the
                // other day's two.
                (
                    2022,
                    13,
                    json!([{ "id": 24, "date": "2022-04-01", "menus": [&soup, &main, &dessert] }]),
                ),
                // 2023-01-24, a Tuesday: the day with one dish.
                (
                    2023,
                    4,
                    json!([{ "id": 26, "date": "2023-01-24", "menus": [&beans] }]),
                ),
                // 2023-02-01, a Wednesday: the day with dishes, the soup
                // first although its link came second.
                (
                    2023,
                    5,
                    json!([{ "id": 28, "date": "2023-02-01", "menus": [&beans, &layered] }]),
                ),
                // 2023-03-01, a date without a duplicate.
                (
                    2023,
                    9,
                    json!([{ "id": 29, "date": "2023-03-01", "menus": [&soup, &main] }]),
                ),
            ] {
                let path = format!("/api/v1/canteen/{iso_year}/{iso_week}");
                let response = public_get(&server, &path).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
                assert_eq!(response.json::<Value>(), days, "{path}");
            }
        })
        .await;
    })
    .await;
}

/// An entry whose `expect_ids` no longer name every day on its date stops
/// `apply`: a day that was added to the date since the sign-off is not
/// dropped by an entry that never saw it (data-migration.md §8.2).
#[tokio::test]
async fn a_day_added_to_a_signed_date_stops_apply() {
    let rows = format!(
        "{DUPLICATE_ROWS} INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
         (30, '2021-11-24', '2021-11-22 08:00:00', '2021-11-22 08:00:00');"
    );
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import_with(&ctx, "apply", &signed_dates()).await;
            let message = run.error.expect("the precondition no longer holds");
            assert!(
                message.starts_with(
                    "refusing to import: D6 canteen date 2021-11-24: the precondition of \
                     canteen_duplicate[1] does not hold: expect_ids is [22, 21], but the source \
                     has [21, 22, 30]. The row changed since the sign-off"
                ),
                "{message}"
            );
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

/// The public API lists the imported days of a week by date, each with its
/// dishes by course, the D7 days with one dish and with none included
/// (`menus: []`, public-api.md §6.6, §7.8): 2019-W36 holds days 11, 15 and
/// 16, and 2020-W03 the day whose two main dishes the import positioned by
/// id, with the name whose spaces the import kept.
#[tokio::test]
async fn the_public_api_lists_the_imported_days_of_a_week_with_their_dishes_by_course() {
    let rows = legacy_rows();
    with_legacy_rows(&rows, |url| async move {
        with_server(|server, ctx| async move {
            let run = import(&with_source(&ctx, &url), "apply").await;
            assert_eq!(run.error, None);
            let response = public_get(&server, "/api/v1/canteen/2019/36").await;
            assert_eq!(response.status_code(), StatusCode::OK);
            assert_eq!(
                response.json::<Value>(),
                json!([
                    {
                        "id": 11,
                        "date": "2019-09-02",
                        "menus": [
                            { "id": 1, "menu": "Gulyásleves", "type": 0 },
                            { "id": 2, "menu": "Rántott sajt", "type": 1 },
                            { "id": 4, "menu": "Palacsinta", "type": 2 },
                        ],
                    },
                    {
                        "id": 15,
                        "date": "2019-09-03",
                        "menus": [{ "id": 2, "menu": "Rántott sajt", "type": 1 }],
                    },
                    { "id": 16, "date": "2019-09-04", "menus": [] },
                ])
            );
            let response = public_get(&server, "/api/v1/canteen/2020/3").await;
            assert_eq!(response.status_code(), StatusCode::OK);
            assert_eq!(
                response.json::<Value>(),
                json!([{
                    "id": 12,
                    "date": "2020-01-13",
                    "menus": [
                        { "id": 3, "menu": "Gulyásleves", "type": 0 },
                        { "id": 2, "menu": "Rántott sajt", "type": 1 },
                        { "id": 6, "menu": " Túrós csusza ", "type": 1 },
                    ],
                }])
            );
        })
        .await;
    })
    .await;
}
