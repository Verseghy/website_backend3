//! The dashboard's canteen coverage at the model level (ADR 0019 §6; parity
//! NEW-12): which weekdays of the next fourteen days have no canteen day.
//!
//! A live canteen day covers its Budapest date, whatever its dishes are; one in
//! the trash does not. The dates are stored as Budapest midnights, 23:00 UTC of
//! the day before in winter and 22:00 in summer, so a comparison in another
//! zone would miss every day by one (ADR 0010 point 10).

use backend3::{
    controllers::admin::dashboard::dashboard_reads,
    domain::dashboard::{CanteenCoverage, UncoveredWeek, days::CoverageDays},
    models::dashboard,
};
use chrono::NaiveDate;
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection};

use crate::support::{caches::null_cache, with_app};

/// Runs `sql`.
async fn write(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The coverage of the fourteen days that begin at `now`, an RFC 3339 instant.
async fn coverage(ctx: &AppContext, now: &str) -> CanteenCoverage {
    let days = CoverageDays::at(now.parse().expect("an instant")).expect("the days");
    let reads = dashboard_reads(ctx).expect("stored");
    dashboard::canteen_coverage(&reads, &null_cache(), days)
        .await
        .expect("the coverage")
}

/// A calendar day.
fn day(date: &str) -> NaiveDate {
    date.parse().expect("a day")
}

/// The missing days as texts, over all weeks.
fn missing(coverage: &CanteenCoverage) -> Vec<String> {
    coverage
        .weeks
        .iter()
        .flat_map(|week| week.days.iter().map(ToString::to_string))
        .collect()
}

#[tokio::test]
async fn a_weekday_without_a_live_canteen_day_is_missing() {
    with_app(|_router, ctx| async move {
        // Saturday, 26 December 2026. The stored midnights are winter's.
        write(
            &ctx.db,
            "INSERT INTO dishes (id, name, course) VALUES (1, 'Zöldborsóleves', 0), \
             (2, 'Főzelék', 1); \
             INSERT INTO canteen_days (id, date, deleted_at) VALUES \
             (1, '2026-12-27 23:00+00', NULL), \
             (2, '2026-12-28 23:00+00', NULL), \
             (3, '2026-12-29 23:00+00', '2026-12-20 08:00+00'), \
             (4, '2027-01-01 23:00+00', NULL), \
             (5, '2027-01-07 23:00+00', NULL), \
             (6, '2027-01-10 23:00+00', NULL); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 1, 0), (1, 2, 1)",
        )
        .await;
        let coverage = coverage(&ctx, "2026-12-26T09:00:00Z").await;
        // Covered: Monday 28 with its dishes, Tuesday 29 without one, and
        // Friday 8 January, the last day looked at. Not covered: Wednesday 30,
        // whose day is in the trash. The Saturday is no weekday, and the day of
        // 11 January lies behind the last.
        assert_eq!(
            coverage,
            CanteenCoverage {
                first: day("2026-12-26"),
                last: day("2027-01-08"),
                weeks: vec![
                    UncoveredWeek {
                        iso_year: 2026,
                        iso_week: 53,
                        days: vec![day("2026-12-30"), day("2026-12-31"), day("2027-01-01")],
                    },
                    UncoveredWeek {
                        iso_year: 2027,
                        iso_week: 1,
                        days: vec![
                            day("2027-01-04"),
                            day("2027-01-05"),
                            day("2027-01-06"),
                            day("2027-01-07"),
                        ],
                    },
                ],
            }
        );
    })
    .await;
}

#[tokio::test]
async fn the_first_and_the_last_day_are_looked_at_in_summer_time_too() {
    with_app(|_router, ctx| async move {
        // From Monday, 19 October 2026, the last week of summer time, to
        // Sunday, 1 November. Every weekday but the first and the last has a
        // canteen day.
        write(
            &ctx.db,
            "INSERT INTO canteen_days (date) \
             SELECT day AT TIME ZONE 'Europe/Budapest' \
             FROM generate_series(TIMESTAMP '2026-10-20', '2026-10-29', '1 day') AS day",
        )
        .await;
        let monday = coverage(&ctx, "2026-10-19T09:00:00Z").await;
        assert_eq!(missing(&monday), ["2026-10-19", "2026-10-30"]);
        // The day before, that Friday is the last weekday and still inside;
        // the day after, the Monday is gone.
        let sunday = coverage(&ctx, "2026-10-18T09:00:00Z").await;
        assert_eq!(missing(&sunday), ["2026-10-19", "2026-10-30"]);
        let tuesday = coverage(&ctx, "2026-10-20T09:00:00Z").await;
        assert_eq!(missing(&tuesday), ["2026-10-30", "2026-11-02"]);
        write(
            &ctx.db,
            "INSERT INTO canteen_days (date) VALUES ('2026-10-18 22:00+00'), \
             ('2026-10-29 23:00+00')",
        )
        .await;
        let monday = coverage(&ctx, "2026-10-19T09:00:00Z").await;
        assert_eq!(monday.weeks, [], "every weekday has a canteen day");
    })
    .await;
}
