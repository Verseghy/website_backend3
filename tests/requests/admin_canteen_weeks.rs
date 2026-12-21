//! `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}` and
//! `GET /api/admin/canteen-weeks/defaults`, the canteen's week view „Heti
//! étlap” (ADR 0005 §3, ADR 0007 §4, ADR 0010, ADR 0011 §3, ADR 0018 §4.1,
//! §4.2, §4.4, §4.7, ADR 0041 §2).
//!
//! Who may read: `edit canteens`, the secretary's permission; nobody else
//! (`403`), and nobody without a session (`401`). What a week answers: its
//! Monday to Friday, each with its live day as the single-day form's record
//! route sends it or `null`, the Saturday and Sunday days that exist, and the
//! weeks before and after it; a day belongs to the week of its Budapest
//! calendar day, in summer time and in winter time, and a day in the trash
//! to none: the canteen days' trash routes take a day out of its week and
//! bring it back, and a new day on the date that a delete freed takes its
//! place. A path that names no week that backend3 can hold, 2027-W53 and
//! 2099-W53 among them, is `404 not_found`. The opening week is the one
//! after today's by the app clock in Budapest. The week save, `PUT` on the
//! week's path, is `admin_canteen_weeks_save.rs`'s; every other method is
//! `405`. Every account, day and dish is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::users::Model as User,
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    trash::post_json,
    with_server, with_server_at,
};

/// The routes' common path.
const WEEKS: &str = "/api/admin/canteen-weeks";

/// The canteen days' list route, whose record routes hold the single day's
/// trash steps.
const DAYS: &str = "/api/admin/canteen-days";

/// The route of the opening week.
const DEFAULTS: &str = "/api/admin/canteen-weeks/defaults";

/// `method path` with a full session of `user`, or without a session, from
/// the admin origin.
async fn call(
    server: &TestServer,
    ctx: &AppContext,
    method: Method,
    path: &str,
    user: Option<&User>,
) -> TestResponse {
    let request = server.method(method, path).add_header(ORIGIN, ADMIN_ORIGIN);
    match user {
        Some(user) => {
            let token = session_token(ctx, user, SessionScope::Admin);
            request
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .await
        }
        None => request.await,
    }
}

/// `GET path` with a full session of `user`, or without a session.
async fn get(
    server: &TestServer,
    ctx: &AppContext,
    path: &str,
    user: Option<&User>,
) -> TestResponse {
    call(server, ctx, Method::GET, path, user).await
}

/// Runs `sql`, which writes the test's days and dishes.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// An account with `edit canteens` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "menza@example.test",
        &[],
        &[Permission::EditCanteens],
        |_| {},
    )
    .await
}

/// Asserts the admin error envelope of `code` without a field, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, case: &str) {
    assert_eq!(response.status_code(), status, "{case}");
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{case}: {body}");
    assert_eq!(body["field"], Value::Null, "{case}: {body}");
}

/// The dates of a week's weekday rows, and whether each has a day.
fn rows(body: &Value) -> Vec<(String, Option<i64>)> {
    body["weekdays"]
        .as_array()
        .expect("weekdays is a list")
        .iter()
        .map(|row| {
            (
                row["date"].as_str().expect("a date").to_owned(),
                row["day"]["id"].as_i64(),
            )
        })
        .collect()
}

/// The ids of a week's weekend days, in their order.
fn weekend(body: &Value) -> Vec<i64> {
    body["weekend"]
        .as_array()
        .expect("weekend is a list")
        .iter()
        .map(|day| day["id"].as_i64().expect("an id"))
        .collect()
}

/// An instant of the tests, from its RFC 3339 text.
fn at(instant: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(instant)
        .expect("an RFC 3339 instant")
        .to_utc()
}

/// The test server, its context and the signed-in editor of a test.
type App<'a> = (&'a TestServer, &'a AppContext, &'a User);

/// The day that 2027-W01 holds on its Tuesday, 2027-01-05, as the week
/// route answers it to the editor of `app`: its id and its dish ids in slot
/// order, or `None` and `null` for a Tuesday without a day. The week holds
/// no other day.
async fn tuesday((server, ctx, user): App<'_>) -> (Option<i64>, Value) {
    let response = get(server, ctx, &format!("{WEEKS}/2027/1"), Some(user)).await;
    assert_eq!(response.status_code(), StatusCode::OK);
    let body = response.json::<Value>();
    let days: Vec<Option<i64>> = rows(&body).into_iter().map(|(_, day)| day).collect();
    assert_eq!(rows(&body)[1].0, "2027-01-05");
    assert_eq!([days[0], days[2], days[3], days[4]], [None; 4]);
    assert_eq!(weekend(&body), [] as [i64; 0]);
    (days[1], body["weekdays"][1]["day"]["dish_ids"].clone())
}

/// Creates a canteen day on 2027-01-05 with the slots `dish_ids` through
/// the single-day form's route as the editor of `app`, and returns its id.
async fn create_tuesday((server, ctx, user): App<'_>, dish_ids: Value) -> i64 {
    let body = json!({"date": "2027-01-05", "dish_ids": dish_ids});
    let created = post_json(server, ctx, DAYS, user, &body).await;
    assert_eq!(created.status_code(), StatusCode::CREATED, "{body}");
    created.json::<Value>()["id"].as_i64().expect("an id")
}

/// Takes `step` of canteen day `id` through its own trash route as the
/// editor of `app`: `delete`, or `restore`.
async fn trash_step((server, ctx, user): App<'_>, step: &str, id: i64) -> TestResponse {
    let record = format!("{DAYS}/{id}");
    let (method, path) = match step {
        "delete" => (Method::DELETE, record),
        step => (Method::POST, format!("{record}/{step}")),
    };
    call(server, ctx, method, &path, Some(user)).await
}

#[tokio::test]
async fn edit_canteens_may_read_the_week_view_and_nobody_else() {
    // ADR 0007 §2, §4, ADR 0018 §4.8: the secretary and the admin hold
    // `edit canteens`, which covers the week editor; the content roles do
    // not.
    with_server(|server, ctx| async move {
        let paths = [DEFAULTS.to_owned(), format!("{WEEKS}/2026/53")];
        for (email, roles, extra, reads) in [
            ("titkar@example.test", &[Role::Secretary][..], &[][..], true),
            ("admin@example.test", &[Role::Admin], &[], true),
            (
                "menzahet@example.test",
                &[],
                &[Permission::EditCanteens],
                true,
            ),
            ("iro@example.test", &[Role::Writer], &[], false),
            ("felugyelo@example.test", &[Role::Supervisor], &[], false),
            (
                "esemenyek@example.test",
                &[],
                &[Permission::EditEvents, Permission::EditColleagues],
                false,
            ),
            ("senki@example.test", &[], &[], false),
        ] {
            let user = account_with(&ctx, email, roles, extra, |_| {}).await;
            for path in &paths {
                let response = get(&server, &ctx, path, Some(&user)).await;
                if reads {
                    assert_eq!(response.status_code(), StatusCode::OK, "{email} {path}");
                    assert_eq!(response.header("cache-control"), "no-store", "{path}");
                } else {
                    // Never an empty week and never a 404 (ADR 0007 §5).
                    assert_envelope(&response, StatusCode::FORBIDDEN, "forbidden", path);
                }
            }
            // Before the path is read: a week that does not exist is not
            // told apart from one that does.
            let response = get(&server, &ctx, &format!("{WEEKS}/2027/53"), Some(&user)).await;
            let status = if reads {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(response.status_code(), status, "{email}");
            let me = get(&server, &ctx, "/api/admin/auth/me", Some(&user)).await;
            // `list` reads the weeks and `edit` saves one (ADR 0018 §4.4).
            let offered = if reads {
                json!(["list", "edit"])
            } else {
                Value::Null
            };
            let access = &me.json::<Value>()["access"];
            assert_eq!(access["canteen_weeks"], offered, "{email}");
            // The access map names the screen, never the route's hyphen.
            assert_eq!(access["canteen-weeks"], Value::Null, "{email}");
        }
        for path in &paths {
            assert_envelope(
                &get(&server, &ctx, path, None).await,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                path,
            );
        }
    })
    .await;
}

/// The answer of 2026-W53 in
/// `a_week_answers_its_weekdays_with_their_days_and_gaps_and_its_weekend`:
/// exactly the week DTO, each day as `GET /canteen-days/{id}` sends it, with
/// the version that a save of it states.
fn week_53() -> Value {
    json!({
        "iso_year": 2026,
        "iso_week": 53,
        "weekdays": [
            {
                "date": "2026-12-28",
                "weekday": "monday",
                "day": {
                    "id": 1,
                    "date": "2026-12-28",
                    "weekday": "monday",
                    "dishes": [
                        {"id": 11, "name": "Zöldborsóleves", "course": "soup"},
                        {"id": 12, "name": "Lencsefőzelék", "course": "main_dish"},
                        {"id": 10, "name": "Rakott krumpli", "course": "main_dish"},
                    ],
                    "dish_ids": [12, 11, 10],
                    "version": "2026-12-01T08:00:00.123456Z",
                },
            },
            {"date": "2026-12-29", "weekday": "tuesday", "day": null},
            {
                "date": "2026-12-30",
                "weekday": "wednesday",
                "day": {
                    "id": 2,
                    "date": "2026-12-30",
                    "weekday": "wednesday",
                    "dishes": [
                        {"id": 14, "name": "Húsleves", "course": "soup"},
                        {"id": 13, "name": "Palacsinta", "course": "dessert"},
                    ],
                    "dish_ids": [14, 13],
                    "version": "2026-12-02T08:00:00Z",
                },
            },
            {"date": "2026-12-31", "weekday": "thursday", "day": null},
            {
                "date": "2027-01-01",
                "weekday": "friday",
                "day": {
                    "id": 3,
                    "date": "2027-01-01",
                    "weekday": "friday",
                    "dishes": [
                        {"id": 11, "name": "Zöldborsóleves", "course": "soup"},
                        {"id": 10, "name": "Rakott krumpli", "course": "main_dish"},
                        {"id": 13, "name": "Palacsinta", "course": "dessert"},
                    ],
                    "dish_ids": [11, 10, 13],
                    "version": "2026-12-03T08:00:00Z",
                },
            },
        ],
        "weekend": [
            {
                "id": 5,
                "date": "2027-01-02",
                "weekday": "saturday",
                "dishes": [
                    {"id": 11, "name": "Zöldborsóleves", "course": "soup"},
                    {"id": 12, "name": "Lencsefőzelék", "course": "main_dish"},
                ],
                "dish_ids": [11, 12],
                "version": "2026-12-05T08:00:00Z",
            },
            {
                "id": 4,
                "date": "2027-01-03",
                "weekday": "sunday",
                "dishes": [
                    {"id": 14, "name": "Húsleves", "course": "soup"},
                    {"id": 10, "name": "Rakott krumpli", "course": "main_dish"},
                ],
                "dish_ids": [14, 10],
                "version": "2026-12-04T08:00:00Z",
            },
        ],
        "previous": {"iso_year": 2026, "iso_week": 52},
        "next": {"iso_year": 2027, "iso_week": 1},
    })
}

#[tokio::test]
async fn a_week_answers_its_weekdays_with_their_days_and_gaps_and_its_weekend() {
    // ADR 0018 §4.2, §4.4: 2026-W53 runs from Monday 2026-12-28 to Sunday
    // 2027-01-03. Its Monday, Wednesday and Friday have days, its Tuesday
    // none, and its Thursday's day is in the trash, which reads like none.
    // Its Saturday and Sunday days are the weekend's, by date. The Sunday
    // before and the Monday after belong to the weeks beside it. Day 1's
    // main dishes stand in slots 0 and 2 with the higher id first, so an
    // answer that ordered them by id would put them the other way round.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO dishes (id, name, course) VALUES \
             (10, 'Rakott krumpli', 1), (11, 'Zöldborsóleves', 0), \
             (12, 'Lencsefőzelék', 1), (13, 'Palacsinta', 2), (14, 'Húsleves', 0); \
             INSERT INTO canteen_days (id, date, deleted_at, updated_at) VALUES \
             (1, '2026-12-27 23:00:00+00', NULL, '2026-12-01 08:00:00.123456+00'), \
             (2, '2026-12-29 23:00:00+00', NULL, '2026-12-02 08:00:00+00'), \
             (3, '2026-12-31 23:00:00+00', NULL, '2026-12-03 08:00:00+00'), \
             (4, '2027-01-02 23:00:00+00', NULL, '2026-12-04 08:00:00+00'), \
             (5, '2027-01-01 23:00:00+00', NULL, '2026-12-05 08:00:00+00'), \
             (6, '2026-12-30 23:00:00+00', TIMESTAMPTZ '2026-12-11 08:00:00+00', \
             '2026-12-06 08:00:00+00'), \
             (7, '2026-12-26 23:00:00+00', NULL, '2026-12-07 08:00:00+00'), \
             (8, '2027-01-03 23:00:00+00', NULL, '2026-12-08 08:00:00+00'); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 12, 0), (1, 11, 1), (1, 10, 2), \
             (2, 14, 0), (2, 13, 1), \
             (3, 11, 0), (3, 10, 1), (3, 13, 2), \
             (4, 14, 0), (4, 10, 1), \
             (5, 11, 0), (5, 12, 1), \
             (6, 14, 0), (6, 12, 1), \
             (7, 14, 0), (7, 10, 1), \
             (8, 11, 0), (8, 10, 1)",
        )
        .await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{WEEKS}/2026/53"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(response.json::<Value>(), week_53());
        // The week the record route agrees with, for every day it sends.
        let record = get(&server, &ctx, "/api/admin/canteen-days/1", Some(&user)).await;
        assert_eq!(
            response.json::<Value>()["weekdays"][0]["day"],
            record.json::<Value>()
        );
        // 2027-W01 starts on Monday 2027-01-04 and has that day alone.
        let next = get(&server, &ctx, &format!("{WEEKS}/2027/1"), Some(&user)).await;
        let body = next.json::<Value>();
        assert_eq!(
            rows(&body),
            [
                ("2027-01-04".to_owned(), Some(8)),
                ("2027-01-05".to_owned(), None),
                ("2027-01-06".to_owned(), None),
                ("2027-01-07".to_owned(), None),
                ("2027-01-08".to_owned(), None),
            ]
        );
        assert_eq!(weekend(&body), [] as [i64; 0]);
        assert_eq!(body["previous"], json!({"iso_year": 2026, "iso_week": 53}));
        // The Sunday before 2026-W53 is 2026-W52's.
        let before = get(&server, &ctx, &format!("{WEEKS}/2026/52"), Some(&user)).await;
        assert_eq!(weekend(&before.json::<Value>()), [7]);
    })
    .await;
}

#[tokio::test]
async fn the_trash_routes_take_a_day_out_of_its_week_and_bring_it_back() {
    // ADR 0011 §3, ADR 0018 §4.1, §4.2: the week holds the live days only,
    // as the canteen days' own trash routes leave them. A day moved to the
    // trash leaves its weekday without a menu, and its restore puts it back.
    // A delete frees the date: a new day on it is the week's day, and the
    // first day's restore is refused while that one is live. Once the new
    // day is in the trash too, the first comes back to its weekday.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO dishes (id, name, course) VALUES \
             (10, 'Gulyásleves', 0), (11, 'Rakott krumpli', 1), (12, 'Palacsinta', 2)",
        )
        .await;
        let user = editor(&ctx).await;
        let app = (&server, &ctx, &user);
        let first = create_tuesday(app, json!([10, 11, null])).await;
        assert_eq!(tuesday(app).await, (Some(first), json!([10, 11])));
        assert_eq!(
            trash_step(app, "delete", first).await.status_code(),
            StatusCode::OK
        );
        assert_eq!(tuesday(app).await, (None, Value::Null));
        assert_eq!(
            trash_step(app, "restore", first).await.status_code(),
            StatusCode::OK
        );
        assert_eq!(tuesday(app).await, (Some(first), json!([10, 11])));

        // The freed date takes a new day, which the week shows in its place.
        assert_eq!(
            trash_step(app, "delete", first).await.status_code(),
            StatusCode::OK
        );
        let again = create_tuesday(app, json!([11, 12, null])).await;
        assert_eq!(tuesday(app).await, (Some(again), json!([11, 12])));
        let refused = trash_step(app, "restore", first).await;
        assert_eq!(refused.status_code(), StatusCode::CONFLICT);
        assert_eq!(
            refused.json::<Value>()["error"],
            json!("canteen.restore_date_taken")
        );
        assert_eq!(tuesday(app).await, (Some(again), json!([11, 12])));
        assert_eq!(
            trash_step(app, "delete", again).await.status_code(),
            StatusCode::OK
        );
        assert_eq!(
            trash_step(app, "restore", first).await.status_code(),
            StatusCode::OK
        );
        assert_eq!(tuesday(app).await, (Some(first), json!([10, 11])));
    })
    .await;
}

#[tokio::test]
async fn a_day_belongs_to_the_week_of_its_budapest_calendar_day() {
    // ADR 0010 points 2 and 10: a day is stored as its Budapest midnight,
    // 22:00 UTC the day before in summer time and 23:00 UTC in winter time,
    // so its UTC date is the day before. 2026-W43 (19 to 25 October) ends on
    // the Sunday the clocks go back, and 2026-W13 (23 to 29 March) on the
    // Sunday they go forward: each week has its own days and none of the
    // days beside it.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO canteen_days (id, date) VALUES \
             (1, '2026-10-17 22:00:00+00'), \
             (2, '2026-10-18 22:00:00+00'), \
             (3, '2026-10-24 22:00:00+00'), \
             (4, '2026-10-25 23:00:00+00'), \
             (5, '2026-03-21 23:00:00+00'), \
             (6, '2026-03-22 23:00:00+00'), \
             (7, '2026-03-28 23:00:00+00'), \
             (8, '2026-03-29 22:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        for (week, monday, sunday) in [("2026/43", 2, 3), ("2026/13", 6, 7)] {
            let response = get(&server, &ctx, &format!("{WEEKS}/{week}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{week}");
            let body = response.json::<Value>();
            let days: Vec<Option<i64>> = rows(&body).into_iter().map(|(_, day)| day).collect();
            assert_eq!(days, [Some(monday), None, None, None, None], "{week}");
            assert_eq!(weekend(&body), [sunday], "{week}");
            assert_eq!(body["weekend"][0]["weekday"], json!("sunday"), "{week}");
        }
        let response = get(&server, &ctx, &format!("{WEEKS}/2026/44"), Some(&user)).await;
        let body = response.json::<Value>();
        assert_eq!(rows(&body)[0], ("2026-10-26".to_owned(), Some(4)));
    })
    .await;
}

#[tokio::test]
async fn a_path_that_names_no_week_of_the_view_is_not_found() {
    // ADR 0018 §4.7: a week that does not exist is refused; ADR 0041 §2: no
    // day after 2099-12-31 is stored, so 2099-W53, whose Friday is
    // 2100-01-01, is refused like it. Every refusal of the path is `404
    // not_found`, as a record route answers an id that cannot name a record
    // (recipe 11 step 4), never axum's plain-text `400`.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO canteen_days (id, date) VALUES (1, '2099-12-30 23:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        for path in [
            "2027/53",
            "2025/53",
            "2026/0",
            "2026/54",
            "2099/53",
            "2100/1",
            "9999/52",
            "0/1",
            "10000/1",
            "99999999999999999999/1",
            "2026/99999999999999999999",
            "2147483647/2147483647",
            "-2026/1",
            "+2026/1",
            "%202026/1",
            "2026/1%20",
            "2026/W1",
            "2026/1.0",
            "abc/1",
            // Arabic-Indic digits, and a segment that is not UTF-8 once
            // decoded.
            "%D9%A2%D9%A0%D9%A2%D9%A6/1",
            "%FF/1",
        ] {
            let response = get(&server, &ctx, &format!("{WEEKS}/{path}"), Some(&user)).await;
            assert_envelope(&response, StatusCode::NOT_FOUND, "not_found", path);
        }
        // The first and the last weeks of the view: no week before the one,
        // none after the other.
        for (path, iso_year, iso_week, previous, next) in [
            (
                "1/1",
                1,
                1,
                Value::Null,
                json!({"iso_year": 1, "iso_week": 2}),
            ),
            (
                "2099/52",
                2099,
                52,
                json!({"iso_year": 2099, "iso_week": 51}),
                Value::Null,
            ),
            // Leading zeros are read, as the public `{id}` reads them.
            (
                "02026/009",
                2026,
                9,
                json!({"iso_year": 2026, "iso_week": 8}),
                json!({"iso_year": 2026, "iso_week": 10}),
            ),
        ] {
            let response = get(&server, &ctx, &format!("{WEEKS}/{path}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            let body = response.json::<Value>();
            assert_eq!(body["iso_year"], json!(iso_year), "{path}");
            assert_eq!(body["iso_week"], json!(iso_week), "{path}");
            assert_eq!(body["previous"], previous, "{path}");
            assert_eq!(body["next"], next, "{path}");
        }
        let first = get(&server, &ctx, &format!("{WEEKS}/1/1"), Some(&user)).await;
        assert_eq!(
            first.json::<Value>()["weekdays"][0]["date"],
            json!("0001-01-01")
        );
        // 2099-W52 ends on 2099-12-27; the day after it has no week.
        let last = get(&server, &ctx, &format!("{WEEKS}/2099/52"), Some(&user)).await;
        let body = last.json::<Value>();
        assert_eq!(rows(&body)[4], ("2099-12-25".to_owned(), None));
        assert_eq!(weekend(&body), [] as [i64; 0]);
    })
    .await;
}

#[tokio::test]
async fn a_week_is_read_and_saved_and_nothing_else() {
    // ADR 0018 §4.4: `GET` and `PUT` on the week's path, whose save
    // `admin_canteen_weeks_save.rs` tests; a week is never created, deleted
    // or patched.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        for method in [Method::POST, Method::DELETE, Method::PATCH] {
            let response = call(
                &server,
                &ctx,
                method.clone(),
                &format!("{WEEKS}/2026/53"),
                Some(&user),
            )
            .await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_stored_week_that_cannot_be_sent_is_a_server_error() {
    // A date that is no Budapest midnight, and two live days of one date,
    // which the table's check and the one-live-day index refuse, are
    // defects in the stored data: reported, never guessed at. The test lifts
    // them in its own database to store them.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "ALTER TABLE canteen_days DROP CONSTRAINT canteen_days_date_budapest_midnight; \
             DROP INDEX canteen_days_live_date; \
             INSERT INTO canteen_days (id, date) VALUES \
             (1, '2026-12-29 12:00:00+00'), \
             (2, '2027-01-04 23:00:00+00'), (3, '2027-01-04 23:00:00+00'), \
             (4, '2027-01-12 23:00:00+00')",
        )
        .await;
        let user = editor(&ctx).await;
        for week in ["2026/53", "2027/1"] {
            let response = get(&server, &ctx, &format!("{WEEKS}/{week}"), Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{week}"
            );
            // Why it failed goes to the log, never to the client.
            assert_eq!(
                response.json::<Value>(),
                json!({"error": "internal_server_error", "description": "Internal Server Error"}),
                "{week}"
            );
        }
        let response = get(&server, &ctx, &format!("{WEEKS}/2027/2"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn the_week_view_opens_on_the_week_after_todays_by_the_app_clock() {
    // ADR 0018 §4.2, ADR 0010 point 7: the server's Budapest day decides,
    // never the browser's; the page opens on the next ISO week. Budapest's
    // midnight of 2026-12-28 is 23:00 UTC the day before.
    with_server_at(
        at("2026-12-19T12:00:00Z"),
        |server, ctx, clock| async move {
            let user = editor(&ctx).await;
            for (now, iso_year, iso_week) in [
                // A Saturday: the coming Monday's week.
                ("2026-12-19T12:00:00Z", 2026, 52),
                // The last second of Sunday 2026-12-27 in Budapest.
                ("2026-12-27T22:59:59Z", 2026, 53),
                // Monday 2026-12-28 in Budapest, still the 27th in UTC.
                ("2026-12-27T23:00:00Z", 2027, 1),
                ("2027-01-03T23:00:00Z", 2027, 2),
                // Summer time: Monday 2026-10-19 starts at 22:00 UTC.
                ("2026-10-18T22:00:00Z", 2026, 44),
                // The end of the view: its last week.
                ("2099-12-28T12:00:00Z", 2099, 52),
            ] {
                clock.set(at(now));
                let response = get(&server, &ctx, DEFAULTS, Some(&user)).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{now}");
                assert_eq!(response.header("cache-control"), "no-store", "{now}");
                assert_eq!(
                    response.json::<Value>(),
                    json!({"week": {"iso_year": iso_year, "iso_week": iso_week}}),
                    "{now}"
                );
            }
        },
    )
    .await;
}
