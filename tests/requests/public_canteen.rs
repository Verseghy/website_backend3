//! `GET /api/v1/canteen/{isoYear}/{isoWeek}`, one ISO week of the canteen's
//! menus, and `GET /api/v1/canteen/current`, this week's and the next's
//! (public-api.md §6.6, §7.8, §7.9; parity CAN-05, PUB-08), one test per rule.
//!
//! §7.8's tests: the week that spans the new year returns days from both
//! calendar years; 2026-W53 exists and 2025-W53 does not; weeks 0 and 54
//! give `400`; a legacy day with no dishes gives `menus: []`; two dishes of
//! one course are ordered by their slot position, not by id; a dish in the
//! trash is absent; a Saturday row inside the week is returned. Each reads
//! the §17.1 fixture of its shape (`tests/support/fixtures/canteen_days.rs`).
//! Beyond them: the year-end requests of §7.8's table, at the five dates
//! that §7.9 tests (2025-12-22, 2025-12-30, 2026-12-28, 2027-01-02 and
//! 2027-01-04), get the answers that the table gives; a day in the trash and
//! every soft-deleted twin are absent (ADR 0011); a week without days is
//! `[]`, also in the years that backend3 stores no day of (§2.5: 1 to 9999);
//! the refusal of a week is the public `400 invalid_week` body, never stored
//! (§8, §9); and the answer holds exactly the fields of §6.6 (ADR 0005).
//!
//! §7.9's tests, with the app clock at a chosen instant: the two weeks at
//! each of those five dates; the change at Monday 00:00 in Budapest, one
//! second before it and at it, in winter, in summer and on the Sundays on
//! which the clocks change; the weekend, which still belongs to this week;
//! and the days, which are those that the week endpoint lists, a day and a
//! dish in the trash left out. Beyond them: the day before and the day after
//! the weeks are in neither answer; a week without days keeps its place with
//! `[]`; a client that revalidates last week's answer in the new week gets the
//! new one, never a `304`, although no row changed (§9); the clock is read
//! once for both weeks; the path is no week's path (§2.1); and a clock past
//! the last week that the API has is a `500` without details.
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares and for the headers of §16.2. The rules every public
//! route shares (trailing slash, methods, unknown and repeated parameters,
//! random path values, `304`) are the global suite's,
//! `tests/requests/public_global.rs`, which loads the `New-year week` and the
//! `Weekend row`.
//! Every value is invented.

use std::sync::Arc;

use axum::http::{
    Method, StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::set_clock,
    controllers::v1::canteen::{CURRENT_ROUTE, ROUTE},
    domain::etag::weak_etag,
    dtos::shared::CalendarDate,
};
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Utc};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};

use crate::support::{
    RunawayClock, SITE_ORIGIN, assert_public_cors, assert_public_not_found,
    fixtures::{
        self,
        canteen_days::{
            APPLE_PIE, BEAN_GOULASH, BEIGLI, BROTH, CAULIFLOWER_SOUP, CHICKEN_PAPRIKASH,
            CURD_PASTA, DAY_WITH_ONE_DISH, DAY_WITH_TRASHED_DISH, DAY_WITHOUT_DISHES, Day, Dish,
            FRANKFURTER_SOUP, FRIED_CHICKEN, GOULASH_SOUP, LAYERED_POTATOES, LECSO, LENTILS,
            LONG_YEAR_W01_FRIDAY, LONG_YEAR_W01_MONDAY, LONG_YEAR_W53_FRIDAY, LONG_YEAR_W53_MONDAY,
            LONG_YEAR_W53_THURSDAY, NEW_YEAR_W01_FRIDAY, NEW_YEAR_W01_MONDAY,
            NEW_YEAR_W01_WEDNESDAY, NEW_YEAR_W02_MONDAY, NEW_YEAR_W52_MONDAY, PAPRIKA_POTATOES,
            PEA_SOUP, PORK_STEW, SAME_COURSE_TWICE, SOMLOI, SPAGHETTI, STUFFED_CABBAGE,
            TOMATO_SOUP, TRASHED_DAY, TRASHED_DAY_WEEK_THURSDAY, TRASHED_DESSERT, WEEKEND_FRIDAY,
            WEEKEND_SATURDAY,
        },
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server, with_server_at,
};

/// Every canteen fixture of public-api.md §17.1.
const CANTEEN_FIXTURES: [&str; 8] = [
    "New-year week",
    "Long year",
    "Day without dishes",
    "Day with one dish",
    "Same course twice",
    "Trashed dish",
    "Trashed day",
    "Weekend row",
];

/// The path of the week `iso_year`/`iso_week`, the segments as given.
fn week_path(iso_year: &str, iso_week: &str) -> String {
    ROUTE
        .replace("{isoYear}", iso_year)
        .replace("{isoWeek}", iso_week)
}

/// The wire form of `day` with `menus`, the dishes in the order the answer
/// must list them.
fn listed(day: &Day, menus: &[Dish]) -> Value {
    let menus: Vec<Value> = menus
        .iter()
        .map(|dish| json!({ "id": dish.id, "menu": dish.name, "type": dish.course }))
        .collect();
    json!({ "id": day.id, "date": day.date, "menus": menus })
}

/// The `New-year week`'s 2026-W01: Monday and Wednesday in December 2025,
/// Friday in January 2026.
fn new_year_w01() -> Value {
    json!([
        listed(&NEW_YEAR_W01_MONDAY, &[TOMATO_SOUP, STUFFED_CABBAGE]),
        listed(
            &NEW_YEAR_W01_WEDNESDAY,
            &[GOULASH_SOUP, STUFFED_CABBAGE, BEIGLI]
        ),
        listed(&NEW_YEAR_W01_FRIDAY, &[TOMATO_SOUP, FRIED_CHICKEN]),
    ])
}

/// The `Long year`'s 2026-W53: Monday and Thursday in 2026, Friday in 2027.
fn long_year_w53() -> Value {
    json!([
        listed(&LONG_YEAR_W53_MONDAY, &[PEA_SOUP, LENTILS]),
        listed(&LONG_YEAR_W53_THURSDAY, &[PEA_SOUP, LENTILS, APPLE_PIE]),
        listed(&LONG_YEAR_W53_FRIDAY, &[PEA_SOUP, APPLE_PIE]),
    ])
}

/// The `Long year`'s 2027-W01.
fn long_year_w01() -> Value {
    json!([
        listed(&LONG_YEAR_W01_MONDAY, &[PEA_SOUP, LENTILS]),
        listed(&LONG_YEAR_W01_FRIDAY, &[LENTILS, APPLE_PIE]),
    ])
}

/// Asserts what every `200` of `route`, one of the two of the canteen,
/// carries (public-api.md §9, §16.2): JSON, `no-cache`, the weak `ETag` of
/// exactly its body and the CORS header, no twin, and a body that matches the
/// operation's declared schema; and returns the body.
async fn assert_answer(
    server: &TestServer,
    route: &str,
    response: &TestResponse,
    context: &str,
) -> Value {
    assert_eq!(response.status_code(), StatusCode::OK, "{context}");
    assert_eq!(
        header_text(response, &CONTENT_TYPE).as_deref(),
        Some("application/json"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-cache"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &ETAG),
        Some(weak_etag(response.as_bytes())),
        "{context}"
    );
    assert_public_cors(response, context);
    let body: Value = response.json();
    assert_eq!(
        fixtures::twin_ids_in(&body),
        Vec::<String>::new(),
        "{context}"
    );
    let document = served_document(server).await;
    assert_matches_operation(&document, route, StatusCode::OK, &body, context);
    body
}

/// One Budapest date of public-api.md §7.8's table, as
/// `(today, answers, correct)`: the date, the answers to the Angular site's two
/// requests on it (`None` for `400 invalid_week`), and the two correct weeks
/// (§7.9) with their answers.
type YearEnd = (
    &'static str,
    [Option<Value>; 2],
    [(&'static str, &'static str, Value); 2],
);

/// The body of the week `iso_year`/`iso_week`, checked as every `200` is.
async fn week(server: &TestServer, iso_year: &str, iso_week: &str) -> Value {
    let path = week_path(iso_year, iso_week);
    let response = public_get(server, &path).await;
    assert_answer(server, ROUTE, &response, &format!("GET {path}")).await
}

/// An instant of the tests, RFC 3339.
fn utc(text: &str) -> DateTime<Utc> {
    text.parse().expect("an instant")
}

/// The body of `/canteen/current`, checked as every `200` is, as the ISO
/// year, the ISO week and the days of each of its two weeks.
async fn current(server: &TestServer) -> [(i64, i64, Value); 2] {
    let response = public_get(server, CURRENT_ROUTE).await;
    weeks_of(&assert_answer(server, CURRENT_ROUTE, &response, "GET /canteen/current").await)
}

/// The two weeks of `body`, an answer of `/canteen/current`: exactly two, each
/// with exactly the fields of §6.6 (ADR 0005).
fn weeks_of(body: &Value) -> [(i64, i64, Value); 2] {
    let members: Vec<&String> = body.as_object().expect("an object").keys().collect();
    assert_eq!(members, ["weeks"], "{body}");
    let weeks: Vec<(i64, i64, Value)> = body["weeks"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|week| {
            let mut members: Vec<&String> = week.as_object().expect("an object").keys().collect();
            members.sort();
            assert_eq!(members, ["days", "isoWeek", "isoYear"], "{week}");
            (
                week["isoYear"].as_i64().expect("an ISO year"),
                week["isoWeek"].as_i64().expect("an ISO week"),
                week["days"].clone(),
            )
        })
        .collect();
    weeks.try_into().expect("exactly two weeks")
}

/// The ISO years and weeks of the two weeks, without their days.
fn numbers(weeks: &[(i64, i64, Value); 2]) -> [(i64, i64); 2] {
    weeks
        .each_ref()
        .map(|(iso_year, iso_week, _)| (*iso_year, *iso_week))
}

/// Asserts the public `400 invalid_week` of `GET path` (public-api.md §8):
/// the code and its description, `no-store` without an `ETag`, the CORS
/// header and the declared schema of the operation's `400`.
async fn assert_invalid_week(server: &TestServer, path: &str) {
    let response = public_get(server, path).await;
    let context = format!("GET {path}");
    assert_eq!(response.status_code(), StatusCode::BAD_REQUEST, "{context}");
    let body: Value = response.json();
    assert_eq!(
        body,
        json!({
            "error": "invalid_week",
            "description": "isoYear must be between 1 and 9999 and isoWeek must exist in that year",
        }),
        "{context}"
    );
    assert_eq!(
        header_text(&response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(header_text(&response, &ETAG), None, "{context}");
    assert_public_cors(&response, &context);
    let document = served_document(server).await;
    assert_matches_operation(&document, ROUTE, StatusCode::BAD_REQUEST, &body, &context);
}

#[tokio::test]
async fn the_week_that_spans_the_new_year_returns_days_from_both_calendar_years() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["New-year week"]).await;
        // ISO week 1 of 2026 runs from 2025-12-29 to 2026-01-04 (§7.8).
        assert_eq!(week(&server, "2026", "1").await, new_year_w01());
        // The weeks on both sides of it.
        assert_eq!(
            week(&server, "2025", "52").await,
            json!([listed(
                &NEW_YEAR_W52_MONDAY,
                &[GOULASH_SOUP, FRIED_CHICKEN, SOMLOI]
            )])
        );
        assert_eq!(
            week(&server, "2026", "2").await,
            json!([listed(&NEW_YEAR_W02_MONDAY, &[GOULASH_SOUP, FRIED_CHICKEN])])
        );
        // Leading zeros name the same week (§2.5).
        assert_eq!(week(&server, "02026", "01").await, new_year_w01());
    })
    .await;
}

#[tokio::test]
async fn week_53_exists_in_2026_and_not_in_2025_or_2027() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["New-year week", "Long year"]).await;
        // 2026-W53 runs from 2026-12-28 to 2027-01-03.
        assert_eq!(week(&server, "2026", "53").await, long_year_w53());
        assert_eq!(week(&server, "2027", "1").await, long_year_w01());
        // 2025 and 2027 have 52 weeks: never a 500 and never [] (§7.8).
        assert_invalid_week(&server, &week_path("2025", "53")).await;
        assert_invalid_week(&server, &week_path("2027", "53")).await;
    })
    .await;
}

#[tokio::test]
async fn weeks_0_and_54_and_years_outside_1_to_9999_are_invalid() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &CANTEEN_FIXTURES).await;
        for (iso_year, iso_week) in [
            ("2026", "0"),
            ("2026", "00"),
            ("2026", "54"),
            ("2025", "54"),
            ("2027", "54"),
            ("2026", "99999999999999999999"),
            ("0", "1"),
            ("0000", "1"),
            ("10000", "1"),
            ("99999999999999999999", "1"),
        ] {
            assert_invalid_week(&server, &week_path(iso_year, iso_week)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn segments_that_are_not_digits_are_invalid_weeks() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["New-year week"]).await;
        // §2.5: ASCII digits only. A sign, a space, a fraction, a week
        // written as `W01`, digits of another script, and a segment that
        // does not decode to UTF-8 at all (`%FF`) are the same 400.
        for (iso_year, iso_week) in [
            ("%2B2026", "1"),
            ("2026", "%2B1"),
            ("-2026", "1"),
            ("2026", "%201"),
            ("2026", "1%20"),
            ("2026.0", "1"),
            ("2026", "W01"),
            ("2026", "1e0"),
            ("%EF%BC%92%EF%BC%90%EF%BC%92%EF%BC%96", "1"),
            ("2026", "%D9%A1"),
            ("2026", "%00"),
            ("2026", "%FF"),
            ("abc", "def"),
        ] {
            assert_invalid_week(&server, &week_path(iso_year, iso_week)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_year_end_requests_of_the_angular_site_get_the_documented_answers() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["New-year week", "Long year"]).await;
        // The Angular site sends the calendar year with the ISO week of
        // today and the next week number (§7.8's table); the correct weeks
        // are those of /canteen/current (§7.9). `None` is `400`.
        let w52_2025 = json!([listed(
            &NEW_YEAR_W52_MONDAY,
            &[GOULASH_SOUP, FRIED_CHICKEN, SOMLOI]
        )]);
        let w02_2026 = json!([listed(&NEW_YEAR_W02_MONDAY, &[GOULASH_SOUP, FRIED_CHICKEN])]);
        let cases: [YearEnd; 5] = [
            // (2025, 52) is right, (2025, 53) does not exist.
            (
                "2025-12-22",
                [Some(w52_2025.clone()), None],
                [
                    ("2025", "52", w52_2025.clone()),
                    ("2026", "1", new_year_w01()),
                ],
            ),
            // (2025, 1) and (2025, 2) are valid weeks of January 2025: the
            // request is wrong, the answer is the week it names.
            (
                "2025-12-30",
                [Some(json!([])), Some(json!([]))],
                [
                    ("2026", "1", new_year_w01()),
                    ("2026", "2", w02_2026.clone()),
                ],
            ),
            // (2026, 53) is right, (2026, 54) does not exist.
            (
                "2026-12-28",
                [Some(long_year_w53()), None],
                [
                    ("2026", "53", long_year_w53()),
                    ("2027", "1", long_year_w01()),
                ],
            ),
            // 2027 has neither week 53 nor 54.
            (
                "2027-01-02",
                [None, None],
                [
                    ("2026", "53", long_year_w53()),
                    ("2027", "1", long_year_w01()),
                ],
            ),
            // The first Monday of 2027-W01: the calendar year is the ISO
            // year again, and the Angular requests are right.
            (
                "2027-01-04",
                [Some(long_year_w01()), Some(json!([]))],
                [("2027", "1", long_year_w01()), ("2027", "2", json!([]))],
            ),
        ];
        for (today, answers, correct) in cases {
            let date: NaiveDate = today.parse().expect("a date");
            let sent = date.iso_week().week();
            let requests = [sent, sent + 1]
                .map(|iso_week| week_path(&date.year().to_string(), &iso_week.to_string()));
            for (path, answer) in requests.iter().zip(answers) {
                match answer {
                    Some(expected) => {
                        let response = public_get(&server, path).await;
                        let context = format!("{today}: GET {path}");
                        assert_eq!(
                            assert_answer(&server, ROUTE, &response, &context).await,
                            expected,
                            "{context}"
                        );
                    }
                    None => assert_invalid_week(&server, path).await,
                }
            }
            for (iso_year, iso_week, expected) in correct {
                assert_eq!(
                    week(&server, iso_year, iso_week).await,
                    expected,
                    "{today}: {iso_year}-W{iso_week}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_legacy_day_without_dishes_has_an_empty_menu_list() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Day without dishes"]).await;
        assert_eq!(
            week(&server, "2026", "10").await,
            json!([listed(&DAY_WITHOUT_DISHES, &[])])
        );
    })
    .await;
}

#[tokio::test]
async fn a_day_with_one_dish_lists_that_dish() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Day with one dish"]).await;
        assert_eq!(
            week(&server, "2026", "11").await,
            json!([listed(&DAY_WITH_ONE_DISH, &[PAPRIKA_POTATOES])])
        );
    })
    .await;
}

#[tokio::test]
async fn two_dishes_of_one_course_are_ordered_by_their_slot_position_not_by_id() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same course twice"]).await;
        // The slots hold the main dish 503, the soup and the main dish 502:
        // by course the soup comes first, then the main dishes in their
        // slot order, the higher id first.
        const { assert!(LAYERED_POTATOES.id > PORK_STEW.id) };
        assert_eq!(
            week(&server, "2026", "12").await,
            json!([listed(
                &SAME_COURSE_TWICE,
                &[BEAN_GOULASH, LAYERED_POTATOES, PORK_STEW]
            )])
        );
    })
    .await;
}

#[tokio::test]
async fn a_dish_in_the_trash_is_absent_from_its_day() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Trashed dish"]).await;
        let body = week(&server, "2026", "13").await;
        assert_eq!(
            body,
            json!([listed(&DAY_WITH_TRASHED_DISH, &[BROTH, SPAGHETTI])])
        );
        // The dessert is still linked to the day: only the read leaves it
        // out.
        assert!(
            DAY_WITH_TRASHED_DISH
                .dishes
                .iter()
                .any(|(dish, _)| *dish == TRASHED_DESSERT)
        );
        assert!(!body.to_string().contains(TRASHED_DESSERT.name), "{body}");
    })
    .await;
}

#[tokio::test]
async fn a_day_whose_dishes_are_all_in_the_trash_is_listed_without_dishes() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Trashed dish"]).await;
        // Only a direct write leaves a live day with every dish in the
        // trash (the dish trash refuses it, ADR 0011 §3). The day stays a day
        // of the week, with no dish, as a legacy day without dishes (§6.6).
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE dishes SET deleted_at = '2026-03-21T08:00:00Z' WHERE id IN ($1, $2)",
                [BROTH.id.into(), SPAGHETTI.id.into()],
            ))
            .await
            .expect("trash the other dishes");
        assert_eq!(
            week(&server, "2026", "13").await,
            json!([listed(&DAY_WITH_TRASHED_DISH, &[])])
        );
    })
    .await;
}

#[tokio::test]
async fn a_day_in_the_trash_is_absent() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Trashed day"]).await;
        assert_eq!(
            week(&server, "2026", "14").await,
            json!([listed(
                &TRASHED_DAY_WEEK_THURSDAY,
                &[CAULIFLOWER_SOUP, CHICKEN_PAPRIKASH]
            )])
        );
        // The trashed day is in the same week, two days earlier.
        assert!(TRASHED_DAY.date < TRASHED_DAY_WEEK_THURSDAY.date);
    })
    .await;
}

#[tokio::test]
async fn a_saturday_row_inside_the_week_is_returned() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Weekend row"]).await;
        let date: NaiveDate = WEEKEND_SATURDAY.date.parse().expect("a date");
        assert_eq!(date.weekday(), chrono::Weekday::Sat);
        assert_eq!(
            week(&server, "2026", "42").await,
            json!([
                listed(&WEEKEND_FRIDAY, &[FRANKFURTER_SOUP, LECSO]),
                listed(&WEEKEND_SATURDAY, &[FRANKFURTER_SOUP, CURD_PASTA]),
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn no_soft_deleted_twin_is_listed_in_any_week_of_the_fixtures() {
    with_server(|server, ctx| async move {
        let loaded = fixtures::load(&ctx.db, &CANTEEN_FIXTURES).await;
        assert_ne!(loaded.twin_ids("canteen_days"), Vec::<i64>::new());
        assert_ne!(loaded.twin_ids("dishes"), Vec::<i64>::new());
        // Every twin day is on its live day's date, linked to the twins of
        // its dishes; `assert_answer` finds any twin id in a body.
        let mut listed_days = 0;
        for (iso_year, iso_week) in [
            ("2025", "52"),
            ("2026", "1"),
            ("2026", "2"),
            ("2026", "10"),
            ("2026", "11"),
            ("2026", "12"),
            ("2026", "13"),
            ("2026", "14"),
            ("2026", "42"),
            ("2026", "53"),
            ("2027", "1"),
        ] {
            let body = week(&server, iso_year, iso_week).await;
            listed_days += body.as_array().expect("a list").len();
        }
        // Every live day of the fixtures, each once: 5 + 5 + 1 + 1 + 1 + 1
        // + 1 (the trashed day's week) + 2.
        assert_eq!(listed_days, 17);
    })
    .await;
}

#[tokio::test]
async fn a_week_without_days_is_an_empty_list() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &CANTEEN_FIXTURES).await;
        // A week of the calendar, unlike a week that does not exist, is a
        // 200 with nothing to list: no padding (§7.8). The first and the
        // last week of §2.5's years too.
        for (iso_year, iso_week) in [("2026", "30"), ("1", "1"), ("9999", "52")] {
            assert_eq!(
                week(&server, iso_year, iso_week).await,
                json!([]),
                "{iso_year}-W{iso_week}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_weeks_after_the_last_storable_day_are_weeks_too() {
    with_server(|server, ctx| async move {
        // 2099-W53 runs from 2099-12-28 to 2100-01-03, past the last day
        // that backend3 stores (ADR 0041 §2). Its Monday can be stored, and
        // the public API lists it, while the admin's week view refuses the
        // week; the weeks after it are empty weeks, never a 400 (§2.5).
        let monday: CalendarDate = "2099-12-28".parse().expect("a calendar day");
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO canteen_days (id, date) VALUES ($1, $2)",
                [
                    991.into(),
                    monday.to_midnight().expect("a stored midnight").into(),
                ],
            ))
            .await
            .expect("store the day");
        assert_eq!(
            week(&server, "2099", "53").await,
            json!([{ "id": 991, "date": "2099-12-28", "menus": [] }])
        );
        assert_eq!(week(&server, "2100", "1").await, json!([]));
        assert_eq!(week(&server, "5000", "20").await, json!([]));
    })
    .await;
}

#[tokio::test]
async fn the_answer_holds_exactly_the_fields_of_section_6_6() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["New-year week"]).await;
        let body = week(&server, "2026", "1").await;
        // ADR 0005: neither a day's audit columns, its version nor its
        // trash state reach the public site, nor a dish's.
        for day in body.as_array().expect("a list") {
            let mut members: Vec<&String> = day.as_object().expect("an object").keys().collect();
            members.sort();
            assert_eq!(members, ["date", "id", "menus"], "{day}");
            for menu in day["menus"].as_array().expect("a list") {
                let mut members: Vec<&String> =
                    menu.as_object().expect("an object").keys().collect();
                members.sort();
                assert_eq!(members, ["id", "menu", "type"], "{menu}");
            }
        }
    })
    .await;
}

// `GET /api/v1/canteen/current` (public-api.md §7.9).

#[tokio::test]
async fn the_current_weeks_are_this_iso_week_and_the_next_around_the_new_year() {
    with_server_at(
        utc("2025-12-22T09:00:00Z"),
        |server, ctx, clock| async move {
            fixtures::load(&ctx.db, &["New-year week", "Long year"]).await;
            let w52_2025 = json!([listed(
                &NEW_YEAR_W52_MONDAY,
                &[GOULASH_SOUP, FRIED_CHICKEN, SOMLOI]
            )]);
            let w02_2026 = json!([listed(&NEW_YEAR_W02_MONDAY, &[GOULASH_SOUP, FRIED_CHICKEN])]);
            // §7.9's five dates, the correct weeks of §7.8's table.
            for (now, weeks) in [
                (
                    "2025-12-22T09:00:00Z",
                    [(2025, 52, w52_2025), (2026, 1, new_year_w01())],
                ),
                (
                    "2025-12-30T09:00:00Z",
                    [(2026, 1, new_year_w01()), (2026, 2, w02_2026)],
                ),
                (
                    "2026-12-28T09:00:00Z",
                    [(2026, 53, long_year_w53()), (2027, 1, long_year_w01())],
                ),
                (
                    "2027-01-02T09:00:00Z",
                    [(2026, 53, long_year_w53()), (2027, 1, long_year_w01())],
                ),
                (
                    "2027-01-04T09:00:00Z",
                    [(2027, 1, long_year_w01()), (2027, 2, json!([]))],
                ),
            ] {
                clock.set(utc(now));
                assert_eq!(current(&server).await, weeks, "{now}");
            }
        },
    )
    .await;
}

#[tokio::test]
async fn the_current_weeks_change_at_monday_midnight_in_budapest() {
    with_server_at(
        utc("2026-01-11T12:00:00Z"),
        |server, ctx, clock| async move {
            fixtures::load(&ctx.db, &CANTEEN_FIXTURES).await;
            // The Monday 00:00 in Budapest, in UTC, with the weeks one second
            // before it; the weeks at it are one week later.
            for (monday, before, after) in [
                // Winter time, UTC+1.
                (
                    "2026-01-11T23:00:00Z",
                    [(2026, 2), (2026, 3)],
                    [(2026, 3), (2026, 4)],
                ),
                // Winter time, from a long ISO year to the next.
                (
                    "2027-01-03T23:00:00Z",
                    [(2026, 53), (2027, 1)],
                    [(2027, 1), (2027, 2)],
                ),
                // Summer time, UTC+2.
                (
                    "2026-07-05T22:00:00Z",
                    [(2026, 27), (2026, 28)],
                    [(2026, 28), (2026, 29)],
                ),
                // The Sunday of the spring change starts in winter time and
                // ends in summer time; the autumn one the other way round.
                (
                    "2026-03-29T22:00:00Z",
                    [(2026, 13), (2026, 14)],
                    [(2026, 14), (2026, 15)],
                ),
                (
                    "2026-10-25T23:00:00Z",
                    [(2026, 43), (2026, 44)],
                    [(2026, 44), (2026, 45)],
                ),
            ] {
                clock.set(utc(monday) - TimeDelta::seconds(1));
                assert_eq!(
                    numbers(&current(&server).await),
                    before,
                    "a second before {monday}"
                );
                clock.advance(TimeDelta::seconds(1));
                assert_eq!(numbers(&current(&server).await), after, "{monday}");
            }
            // §7.9's last case: Sunday 23:30 UTC in summer time is already
            // Monday in Budapest.
            clock.set(utc("2026-07-05T23:30:00Z"));
            assert_eq!(
                numbers(&current(&server).await),
                [(2026, 28), (2026, 29)],
                "Sunday 23:30 UTC in summer"
            );
        },
    )
    .await;
}

#[tokio::test]
async fn on_saturday_and_sunday_this_week_is_still_the_week_that_contains_today() {
    with_server_at(
        utc("2026-10-17T08:00:00Z"),
        |server, ctx, clock| async move {
            fixtures::load(&ctx.db, &["Weekend row"]).await;
            let w42 = json!([
                listed(&WEEKEND_FRIDAY, &[FRANKFURTER_SOUP, LECSO]),
                listed(&WEEKEND_SATURDAY, &[FRANKFURTER_SOUP, CURD_PASTA]),
            ]);
            for (now, weeks) in [
                // Saturday, and Sunday to its last second.
                (
                    "2026-10-17T08:00:00Z",
                    [(2026, 42, w42.clone()), (2026, 43, json!([]))],
                ),
                (
                    "2026-10-18T21:59:59Z",
                    [(2026, 42, w42.clone()), (2026, 43, json!([]))],
                ),
                // The week before, the days are the next week's.
                (
                    "2026-10-11T08:00:00Z",
                    [(2026, 41, json!([])), (2026, 42, w42)],
                ),
            ] {
                clock.set(utc(now));
                assert_eq!(current(&server).await, weeks, "{now}");
            }
        },
    )
    .await;
}

#[tokio::test]
async fn a_day_and_a_dish_in_the_trash_are_absent_from_the_current_weeks() {
    // Tuesday of 2026-W13, whose day has a dessert in the trash; a day of the
    // next week is in the trash itself.
    with_server_at(
        utc("2026-03-24T09:00:00Z"),
        |server, ctx, _clock| async move {
            let loaded = fixtures::load(&ctx.db, &["Trashed dish", "Trashed day"]).await;
            // The live rows' twins, which `assert_answer` finds in a body.
            assert_eq!(loaded.twin_ids("canteen_days").len(), 2);
            assert_eq!(loaded.twin_ids("dishes").len(), 4);
            assert_eq!(
                current(&server).await,
                [
                    (
                        2026,
                        13,
                        json!([listed(&DAY_WITH_TRASHED_DISH, &[BROTH, SPAGHETTI])])
                    ),
                    (
                        2026,
                        14,
                        json!([listed(
                            &TRASHED_DAY_WEEK_THURSDAY,
                            &[CAULIFLOWER_SOUP, CHICKEN_PAPRIKASH]
                        )])
                    ),
                ]
            );
        },
    )
    .await;
}

#[tokio::test]
async fn the_current_weeks_list_the_days_that_the_week_endpoint_lists() {
    with_server_at(
        utc("2026-03-04T09:00:00Z"),
        |server, ctx, clock| async move {
            fixtures::load(&ctx.db, &CANTEEN_FIXTURES).await;
            // Every live day of the fixtures is in one of these weeks or in
            // the week after it: §7.8's rules hold for `days` because the two
            // endpoints give the same lists.
            let mut listed_days = 0;
            for now in [
                "2025-12-22T09:00:00Z",
                "2026-01-05T09:00:00Z",
                "2026-03-04T09:00:00Z",
                "2026-03-17T09:00:00Z",
                "2026-03-31T09:00:00Z",
                "2026-10-14T09:00:00Z",
                "2026-12-31T09:00:00Z",
            ] {
                clock.set(utc(now));
                for (iso_year, iso_week, days) in current(&server).await {
                    assert_eq!(
                        week(&server, &iso_year.to_string(), &iso_week.to_string()).await,
                        days,
                        "{now}: {iso_year}-W{iso_week}"
                    );
                    listed_days += days.as_array().expect("a list").len();
                }
            }
            // As in `no_soft_deleted_twin_is_listed_in_any_week_of_the_fixtures`.
            assert_eq!(listed_days, 17);
        },
    )
    .await;
}

#[tokio::test]
async fn the_days_beside_the_weeks_are_in_neither_answer() {
    // Wednesday of 2026-W42. Each week has its Monday and its Sunday, and the
    // days beside them, one day outside, are the Sunday before the first and
    // the Monday after the second (ADR 0023 §4; parity PLT-38).
    with_server_at(
        utc("2026-10-14T09:00:00Z"),
        |server, ctx, _clock| async move {
            let sql = "INSERT INTO canteen_days (id, date) \
                       SELECT 900 + n, (DATE '2026-10-11' + n)::timestamp \
                       AT TIME ZONE 'Europe/Budapest' \
                       FROM unnest(ARRAY[0, 1, 7, 8, 14, 15]) AS n";
            ctx.db.execute_unprepared(sql).await.expect("insert days");
            let dates = |days: &Value| -> Vec<String> {
                let days = days.as_array().expect("a list").iter();
                days.map(|day| day["date"].as_str().expect("a date").to_owned())
                    .collect()
            };
            let this_week = ["2026-10-12", "2026-10-18"];
            let next_week = ["2026-10-19", "2026-10-25"];
            assert_eq!(dates(&week(&server, "2026", "42").await), this_week);
            assert_eq!(dates(&week(&server, "2026", "43").await), next_week);
            let weeks = current(&server).await;
            assert_eq!(numbers(&weeks), [(2026, 42), (2026, 43)]);
            assert_eq!(dates(&weeks[0].2), this_week);
            assert_eq!(dates(&weeks[1].2), next_week);
        },
    )
    .await;
}

#[tokio::test]
async fn a_current_week_without_days_is_listed_with_an_empty_list() {
    with_server_at(
        utc("2026-12-30T09:00:00Z"),
        |server, _ctx, _clock| async move {
            let response = public_get(&server, CURRENT_ROUTE).await;
            // §7.9's example, byte for byte.
            assert_eq!(
                response.text(),
                concat!(
                    r#"{"weeks":[{"isoYear":2026,"isoWeek":53,"days":[]},"#,
                    r#"{"isoYear":2027,"isoWeek":1,"days":[]}]}"#
                )
            );
            assert_answer(&server, CURRENT_ROUTE, &response, "an empty database").await;
        },
    )
    .await;
}

#[tokio::test]
async fn last_weeks_answer_is_never_revalidated_in_the_new_week() {
    // §9: a client may keep the answer, but asks before every use. The answer
    // changes at Monday 00:00 although no row does, so its tag must change
    // then, and the 304 that kept it valid on Sunday must end.
    let sunday = utc("2026-10-11T21:59:59Z");
    with_server_at(sunday, |server, ctx, clock| async move {
        // Without a row first: two empty weeks, and two other empty weeks.
        for fixture in [None, Some("Weekend row")] {
            if let Some(fixture) = fixture {
                fixtures::load(&ctx.db, &[fixture]).await;
            }
            clock.set(sunday);
            let kept = public_get(&server, CURRENT_ROUTE).await;
            let context = format!("{fixture:?}");
            let body = assert_answer(&server, CURRENT_ROUTE, &kept, &context).await;
            assert_eq!(numbers(&weeks_of(&body)), [(2026, 41), (2026, 42)]);
            let tag = header_text(&kept, &ETAG).expect("a 200 carries an ETag");
            let revalidate = |method: Method, tag: &str| {
                server
                    .method(method, CURRENT_ROUTE)
                    .add_header(ORIGIN, SITE_ORIGIN)
                    .add_header(IF_NONE_MATCH, tag)
            };

            // On Sunday, to its last second, the kept answer is current.
            let unchanged = revalidate(Method::GET, &tag).await;
            assert_eq!(
                unchanged.status_code(),
                StatusCode::NOT_MODIFIED,
                "{context}"
            );

            // From Monday 00:00 it is not, for GET and for HEAD.
            clock.advance(TimeDelta::seconds(1));
            let head = revalidate(Method::HEAD, &tag).await;
            assert_eq!(head.status_code(), StatusCode::OK, "HEAD: {context}");
            let renewed = revalidate(Method::GET, &tag).await;
            let body = assert_answer(&server, CURRENT_ROUTE, &renewed, &context).await;
            assert_eq!(numbers(&weeks_of(&body)), [(2026, 42), (2026, 43)]);
            let new_tag = header_text(&renewed, &ETAG).expect("a 200 carries an ETag");
            assert_ne!(new_tag, tag, "{context}");
            assert_eq!(header_text(&head, &ETAG).as_ref(), Some(&new_tag));

            // The new answer is current for the week that starts.
            clock.advance(TimeDelta::days(6));
            let unchanged = revalidate(Method::GET, &new_tag).await;
            assert_eq!(
                unchanged.status_code(),
                StatusCode::NOT_MODIFIED,
                "{context}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn both_current_weeks_come_from_one_reading_of_the_clock() {
    with_server(|server, ctx| async move {
        // The last second of a week: the next reading is in another one.
        let clock = Arc::new(RunawayClock::new(
            utc("2027-01-03T22:59:59Z"),
            TimeDelta::weeks(1),
        ));
        set_clock(&ctx, clock.clone());
        let response = public_get(&server, CURRENT_ROUTE).await;
        assert_eq!(
            numbers(&weeks_of(&response.json())),
            [(2026, 53), (2027, 1)]
        );
        assert_eq!(clock.readings(), 1);
    })
    .await;
}

#[tokio::test]
async fn the_current_path_is_a_path_of_its_own_beside_the_weeks() {
    with_server_at(
        utc("2025-12-30T09:00:00Z"),
        |server, ctx, _clock| async move {
            fixtures::load(&ctx.db, &["New-year week"]).await;
            let response = public_get(&server, CURRENT_ROUTE).await;
            let body = assert_answer(&server, CURRENT_ROUTE, &response, CURRENT_ROUTE).await;
            assert_eq!(numbers(&weeks_of(&body)), [(2026, 1), (2026, 2)]);
            let tag = header_text(&response, &ETAG);

            // §2.1: the trailing slash is trimmed, and a query parameter is
            // ignored, one with the name of a week's path parameter too: no
            // request chooses the weeks.
            for path in [
                "/api/v1/canteen/current/",
                "/api/v1/canteen/current?isoYear=2025&isoWeek=52",
                "/api/v1/canteen/current?isoWeek=54",
                "/api/v1/canteen/current/?now=2020-01-01&x",
            ] {
                let same = public_get(&server, path).await;
                assert_eq!(
                    assert_answer(&server, CURRENT_ROUTE, &same, path).await,
                    body,
                    "{path}"
                );
            }
            // HEAD gets the headers of GET and no body.
            for path in ["/api/v1/canteen/current", "/api/v1/canteen/current/"] {
                let head = server
                    .method(Method::HEAD, path)
                    .add_header(ORIGIN, SITE_ORIGIN)
                    .await;
                assert_eq!(head.status_code(), StatusCode::OK, "HEAD {path}");
                assert_eq!(head.as_bytes().as_ref(), b"", "HEAD {path}");
                assert_eq!(header_text(&head, &ETAG), tag, "HEAD {path}");
                assert_public_cors(&head, &format!("HEAD {path}"));
            }
            // Two segments are a week's path, whatever the first one is, so
            // these reach the week endpoint, which refuses them.
            for path in [
                "/api/v1/canteen/current/1",
                "/api/v1/canteen/current/current",
                "/api/v1/canteen/2026/current",
            ] {
                assert_invalid_week(&server, path).await;
            }
            // Any other single segment is no path of the API.
            for path in [
                "/api/v1/canteen",
                "/api/v1/canteen/2026",
                "/api/v1/canteen/Current",
                "/api/v1/canteen/current/2026/1",
            ] {
                let missing = public_get(&server, path).await;
                assert_public_not_found(&missing, path);
                assert_public_cors(&missing, path);
            }
        },
    )
    .await;
}

#[tokio::test]
async fn a_clock_past_the_last_week_of_the_api_is_a_500_without_details() {
    // 9999-W52 is the last week that the API names (§2.5), so on its Monday
    // there is no next week to answer. No real clock gets there; a broken one
    // must not make up a year or panic.
    with_server_at(
        utc("9999-12-26T22:59:59Z"),
        |server, _ctx, clock| async move {
            assert_eq!(
                numbers(&current(&server).await),
                [(9999, 51), (9999, 52)],
                "the last answer"
            );
            clock.advance(TimeDelta::seconds(1));
            let response = public_get(&server, CURRENT_ROUTE).await;
            assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            let body: Value = response.json();
            assert_eq!(
                body,
                json!({"error": "internal_server_error", "description": "Internal Server Error"})
            );
            assert_eq!(
                header_text(&response, &CACHE_CONTROL).as_deref(),
                Some("no-store")
            );
            assert_eq!(header_text(&response, &ETAG), None);
            let document = served_document(&server).await;
            assert_matches_operation(
                &document,
                CURRENT_ROUTE,
                StatusCode::INTERNAL_SERVER_ERROR,
                &body,
                "a clock in 9999-W52",
            );
        },
    )
    .await;
}
