//! `GET /api/v1/events/{year}/{month}`, the events on a month's calendar grid
//! (public-api.md §6.7, §7.10; ADR 0010; parity EVT-05, PUB-09), one test per
//! rule.
//!
//! §7.10's tests: an event on the last Sunday of the grid is returned; one
//! that starts before the grid and ends inside is; one that ends exactly at
//! its start is, and one that starts exactly at its end is not, each beside
//! an event a second on the other side of the bound; summer-time and
//! winter-time events, and those of the hour that the clocks repeat in
//! autumn, render their wall times; equal starts are ordered by id; an event
//! in the trash is absent; `month=13` is a `400`.
//!
//! Beyond those: an event that starts before the grid and ends after it is on
//! every grid between; the bounds follow the clocks when they change inside a
//! grid; the first and the last month of the API hold events; a month is
//! listed whole, by one query, however many events it has; an edit is in the
//! next answer, with a new `ETag`; and a stored time that no write path
//! leaves behind, a closed pool and a pool without a free connection are
//! `500`s, while a refused month stays a `400`.
//!
//! Every `200` is checked against the schema that the served OpenAPI document
//! declares, for the headers of §16.2 and for the soft-deleted twins that
//! every fixture has beside its rows. The rules that every public route
//! shares (trailing slash, methods and `HEAD`, unknown parameters, `304`) are
//! the global suites', whose route sample loads two of the fixtures. The grid
//! itself is `domain::calendar_month`'s, tested there for every month. Every
//! title is invented.

use std::time::Duration;

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH},
};
use axum_test::TestServer;
use backend3::controllers::v1::{self, events::ROUTE};
use sea_orm::{ConnectOptions, TransactionTrait};
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    request_log::Log,
};
use crate::support::{
    admin_probe::probe_server,
    assert_public_cors,
    concurrent::with_pool,
    fixtures::{
        self,
        events::{
            ACROSS_START, ALL_DAY, ENDS_AT_START, ENDS_BEFORE_START, FIRST_PASS, FixtureEvent,
            LAST_SUNDAY, NAMES, ODD_SECONDS, SAME_START_HIGH, SAME_START_LOW, SECOND_PASS,
            STARTS_AT_END, STARTS_BEFORE_END, SUMMER, WINTER,
        },
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, time_limit, with_server,
};

/// The path of the month `year`/`month`, the segments as given.
fn month_path(year: &str, month: &str) -> String {
    ROUTE.replace("{year}", year).replace("{month}", month)
}

/// The events of the month `year`/`month`, checked by [`assert_cacheable`].
async fn month(server: &TestServer, year: &str, month: &str) -> Vec<Value> {
    let path = month_path(year, month);
    let response = public_get(server, &path).await;
    match assert_cacheable(server, &response, ROUTE, &format!("GET {path}")).await {
        Value::Array(items) => items,
        other => panic!("GET {path}: not an array: {other}"),
    }
}

/// The ids of the events of the month `year`/`month`, in order.
async fn ids_of(server: &TestServer, year: &str, number: &str) -> Vec<i64> {
    month(server, year, number)
        .await
        .iter()
        .map(|event| event["id"].as_i64().expect("an id"))
        .collect()
}

/// A fixture's event as §6.7 writes it, all six members, with the wall times
/// that the fixture states.
fn listed(event: &FixtureEvent) -> Value {
    json!({
        "id": event.id,
        "dateFrom": event.from.1,
        "dateTo": event.to.1,
        "title": event.title,
        "description": event.description,
        "color": event.color,
    })
}

/// The ids of `events`, in the order given.
fn ids(events: &[FixtureEvent]) -> Vec<i64> {
    events.iter().map(|event| event.id).collect()
}

/// An `INSERT` of live events from `(id, starts_at, ends_at)`, the instants as
/// PostgreSQL `timestamptz` texts.
fn insert(events: &[(i64, &str, &str)]) -> String {
    let rows: Vec<_> = events
        .iter()
        .map(|(id, starts_at, ends_at)| {
            format!("({id}, 'Próba {id}', '#1E88E5', '{starts_at}', '{ends_at}')")
        })
        .collect();
    format!(
        "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES {}",
        rows.join(", ")
    )
}

#[tokio::test]
async fn a_month_lists_the_events_that_touch_its_grid_by_start_and_then_by_id() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &NAMES).await;
        // The whole answer: the day of October on the grid, the event from
        // August, the inclusive start and the exclusive end with their
        // neighbours a second away, the wall times as stored, seconds
        // included, and neither the trashed event nor a twin.
        let september = [
            ACROSS_START,
            ENDS_AT_START,
            SAME_START_LOW,
            SAME_START_HIGH,
            ALL_DAY,
            ODD_SECONDS,
            LAST_SUNDAY,
            STARTS_BEFORE_END,
        ];
        assert_eq!(
            month(&server, "2026", "9").await,
            september.iter().map(listed).collect::<Vec<_>>()
        );
    })
    .await;
}

#[tokio::test]
async fn an_event_is_on_the_grid_of_every_month_that_it_touches() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &NAMES).await;
        // August's grid runs from 2026-07-27 to 2026-09-07, and October's
        // from 2026-09-28 to 2026-11-02: each shares a week with September's.
        assert_eq!(
            ids_of(&server, "2026", "8").await,
            ids(&[ACROSS_START, ENDS_AT_START, ENDS_BEFORE_START])
        );
        assert_eq!(
            ids_of(&server, "2026", "10").await,
            ids(&[
                LAST_SUNDAY,
                STARTS_BEFORE_END,
                STARTS_AT_END,
                FIRST_PASS,
                SECOND_PASS
            ])
        );
        // November's starts on 2026-10-26, the day after the clocks changed.
        assert_eq!(ids_of(&server, "2026", "11").await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn summer_and_winter_events_render_their_wall_times() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Summer and winter"]).await;
        assert_eq!(month(&server, "2026", "7").await, [listed(&SUMMER)]);
        assert_eq!(month(&server, "2026", "1").await, [listed(&WINTER)]);
    })
    .await;
}

#[tokio::test]
async fn the_repeated_autumn_hour_renders_its_wall_times_in_the_order_of_the_instants() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Autumn overlap"]).await;
        let events = month(&server, "2026", "10").await;
        assert_eq!(events, [listed(&FIRST_PASS), listed(&SECOND_PASS)]);
        // The order is the stored instant's, so the texts go back here; by
        // the text, or by the id, the second pass would come first.
        assert!(events[0]["dateFrom"].as_str() > events[1]["dateFrom"].as_str());
        assert!(events[0]["id"].as_i64() > events[1]["id"].as_i64());
    })
    .await;
}

#[tokio::test]
async fn an_event_longer_than_the_grid_is_on_every_grid_between_its_ends() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            // From the last day of July's grid to the first of December's.
            &insert(&[(1, "2026-08-02 10:00:00+00", "2026-11-30 11:00:00+00")]),
        )
        .await;
        for (number, expected) in [
            ("6", vec![]),
            ("7", vec![1]),
            ("8", vec![1]),
            ("9", vec![1]),
            ("10", vec![1]),
            ("11", vec![1]),
            ("12", vec![1]),
        ] {
            assert_eq!(
                ids_of(&server, "2026", number).await,
                expected,
                "2026/{number}"
            );
        }
        assert_eq!(ids_of(&server, "2027", "1").await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn the_bounds_follow_the_clocks_that_change_inside_a_grid() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &insert(&[
                // October 2026 starts in summer time and ends in winter time:
                // its grid is [2026-09-27 22:00, 2026-11-01 23:00) in UTC. An
                // end with the start's offset would lose the second event, on
                // the grid's last evening. An event without a length counts
                // like any other.
                (1, "2026-09-27 22:00:00+00", "2026-09-27 22:00:00+00"),
                (2, "2026-11-01 22:30:00+00", "2026-11-01 22:30:00+00"),
                (3, "2026-11-01 23:00:00+00", "2026-11-01 23:00:00+00"),
                // March 2026 the other way round:
                // [2026-02-22 23:00, 2026-04-05 22:00).
                (4, "2026-02-22 22:59:59+00", "2026-02-22 22:59:59+00"),
                (5, "2026-02-22 23:00:00+00", "2026-02-22 23:00:00+00"),
                (6, "2026-04-05 22:00:00+00", "2026-04-05 22:30:00+00"),
            ]),
        )
        .await;
        assert_eq!(ids_of(&server, "2026", "10").await, [1, 2]);
        assert_eq!(ids_of(&server, "2026", "3").await, [5]);
    })
    .await;
}

#[tokio::test]
async fn every_year_from_1_to_9999_has_its_grids() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            &insert(&[
                // 0001-01-01 00:00:00 in Budapest's local mean time, the
                // first instant that a wall time can name: in UTC it is the
                // year 1 BC.
                (1, "0001-12-31 22:43:40+00 BC", "0001-01-01 09:00:00+00"),
                // 9999-12-31 23:59:59 in Budapest, the last one.
                (2, "9999-12-31 08:00:00+00", "9999-12-31 22:59:59+00"),
                // After the last change of the clocks that chrono-tz knows.
                (3, "2150-07-01 08:00:00+00", "2150-07-01 09:00:00+00"),
            ]),
        )
        .await;
        for (year, number, expected) in [
            ("1", "1", vec![1]),
            ("0001", "01", vec![1]),
            ("1", "2", vec![]),
            ("9999", "11", vec![]),
            ("9999", "12", vec![2]),
            ("2150", "7", vec![3]),
            // The months of the Sundays whose midnight the clocks skipped or
            // gave twice.
            ("1980", "4", vec![]),
            ("1980", "9", vec![]),
        ] {
            assert_eq!(
                ids_of(&server, year, number).await,
                expected,
                "{year}/{number}"
            );
        }
        let first = month(&server, "1", "1").await;
        assert_eq!(first[0]["dateFrom"], "0001-01-01 00:00:00");
        let last = month(&server, "9999", "12").await;
        assert_eq!(last[0]["dateTo"], "9999-12-31 23:59:59");
    })
    .await;
}

#[tokio::test]
async fn a_refused_year_or_month_is_its_400_and_the_year_is_reported_first() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Last grid Sunday"]).await;
        let document = served_document(&server).await;
        let year = "year must be between 1 and 9999";
        let number = "month must be between 1 and 12";
        for (path, description) in [
            // §7.10's case and the bounds of its table.
            (month_path("2026", "13"), number),
            (month_path("2026", "0"), number),
            (month_path("0", "9"), year),
            (month_path("10000", "9"), year),
            // Other texts that are no number of the range.
            (month_path("2026", "ab"), number),
            (month_path("2026", "+9"), number),
            (month_path("2026", "%2B9"), number),
            (month_path("2026", "-9"), number),
            (month_path("2026", "%209"), number),
            (month_path("2026", "9%00"), number),
            (month_path("2026", "9.0"), number),
            // 2^32 + 9, which would be 9 in 32 bits.
            (month_path("2026", "4294967305"), number),
            (month_path("+2026", "9"), year),
            // Both are wrong: the year, the first in the path, is reported.
            (month_path("0", "13"), year),
            // Bytes that are not UTF-8, which axum refuses first.
            (month_path("%FF", "9"), year),
            (month_path("2026", "%FF"), number),
        ] {
            let response = public_get(&server, &path).await;
            assert_eq!(
                response.status_code(),
                StatusCode::BAD_REQUEST,
                "{path}: {}",
                response.text()
            );
            let body: Value = response.json();
            assert_eq!(
                body,
                json!({ "error": "invalid_date", "description": description }),
                "{path}"
            );
            assert_eq!(
                header_text(&response, &CACHE_CONTROL).as_deref(),
                Some("no-store"),
                "{path}"
            );
            assert_eq!(header_text(&response, &ETAG), None, "{path}");
            assert_public_cors(&response, &path);
            assert_matches_operation(&document, ROUTE, StatusCode::BAD_REQUEST, &body, &path);
        }
        // Leading zeros are accepted, as for every number of a path (§2.5).
        for (year, number) in [("2026", "09"), ("02026", "0009")] {
            assert_eq!(
                ids_of(&server, year, number).await,
                ids(&[LAST_SUNDAY]),
                "{year}/{number}"
            );
        }
        // A year alone is no route: the public `404` of an unknown path.
        let response = public_get(&server, "/api/v1/events/2026").await;
        assert_eq!(response.status_code(), StatusCode::NOT_FOUND);
        assert_eq!(response.json::<Value>()["error"], "not_found");
    })
    .await;
}

#[tokio::test]
async fn a_month_is_listed_whole_by_one_query_however_many_events_it_has() {
    // More than the 100 items that a page of any list has.
    const EVENTS: i64 = 150;
    with_server(|_server, ctx| async move {
        write(
            &ctx,
            &format!(
                "INSERT INTO events (id, title, color, starts_at, ends_at) \
                 SELECT n, 'Próba ' || n, '#1E88E5', t, t + interval '1 hour' \
                 FROM (SELECT n, TIMESTAMPTZ '2026-09-01 06:00:00+00' + n * interval '1 hour' \
                       AS t FROM generate_series(1, {EVENTS}) n) s"
            ),
        )
        .await;
        with_counted_server(&ctx, |server, statements| async move {
            let full = month_path("2026", "9");
            let body: Value = public_get(&server, &full).await.json();
            let ids: Vec<_> = body
                .as_array()
                .expect("an array")
                .iter()
                .map(|event| event["id"].as_i64().expect("an id"))
                .collect();
            assert_eq!(ids, (1..=EVENTS).collect::<Vec<_>>());
            for path in [full, month_path("2020", "5")] {
                let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
                assert_eq!(sent.len(), 1, "{path}: {sent:#?}");
                assert!(sent[0].contains(r#"FROM "events""#), "{path}: {sent:#?}");
            }
            // §8: a refused parameter is answered before the database is
            // asked.
            let refused = month_path("2026", "13");
            let sent = statements_of(&server, &statements, &refused, StatusCode::BAD_REQUEST).await;
            assert_eq!(sent, Vec::<String>::new());
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_edit_and_a_move_to_the_trash_are_in_the_next_answer_with_a_new_tag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Odd seconds"]).await;
        let path = month_path("2026", "9");
        let mut tag = header_text(&public_get(&server, &path).await, &ETAG).expect("a tag");
        for (change, titles) in [
            ("title = 'Új cím'", vec!["Új cím"]),
            ("deleted_at = now()", vec![]),
        ] {
            write(
                &ctx,
                &format!("UPDATE events SET {change} WHERE id = {}", ODD_SECONDS.id),
            )
            .await;
            // ADR 0016: no server-side cache, so the old tag no longer
            // matches and the whole new answer comes.
            let response = server
                .get(&path)
                .add_header(IF_NONE_MATCH, tag.clone())
                .await;
            assert_eq!(response.status_code(), StatusCode::OK, "{change}");
            let body: Value = response.json();
            let answered: Vec<_> = body
                .as_array()
                .expect("an array")
                .iter()
                .map(|event| event["title"].as_str().expect("a title"))
                .collect();
            assert_eq!(answered, titles, "{change}");
            let next = header_text(&response, &ETAG).expect("a tag");
            assert_ne!(next, tag, "{change}");
            tag = next;
        }
    })
    .await;
}

#[tokio::test]
async fn a_stored_time_without_a_wall_time_is_a_500_whose_log_line_names_the_event() {
    with_server(|server, ctx| async move {
        // A fraction of a second, which no write path stores: a defect in
        // the stored data, reported and never rounded.
        write(
            &ctx,
            &insert(&[
                (1, "2026-09-01 06:00:00+00", "2026-09-01 07:00:00+00"),
                (2, "2026-09-02 06:00:00+00", "2026-09-02 07:00:00.5+00"),
            ]),
        )
        .await;
        let (log, guard) = Log::capture();
        assert_internal_error(
            &server,
            &month_path("2026", "9"),
            ROUTE,
            "a fraction of a second",
        )
        .await;
        drop(guard);
        let lines = log.take();
        assert!(
            lines.iter().any(|(text, line)| line["level"] == "ERROR"
                && text.contains("event 2: the stored ends_at has no wall time to send")),
            "{lines:?}"
        );
        // A grid without the event is answered.
        assert_eq!(ids_of(&server, "2026", "7").await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_is_a_500_without_internal_details() {
    with_server(|server, ctx| async move {
        // The app's pool stays closed until the test's end, which closes it
        // again.
        ctx.db.close_by_ref().await.expect("close the pool");
        let path = month_path("2026", "9");
        assert_internal_error(&server, &path, ROUTE, "a closed pool").await;
        // §8: a refused parameter needs no database, so it stays a `400`.
        let refused = public_get(&server, &month_path("2026", "13")).await;
        assert_eq!(refused.status_code(), StatusCode::BAD_REQUEST);
    })
    .await;
}

#[tokio::test]
async fn a_pool_without_a_free_connection_is_a_500_until_one_is_free() {
    with_server(|_server, ctx| async move {
        fixtures::load(&ctx.db, &["Last grid Sunday"]).await;
        // Short, because a request waits it out. `with_pool` opens the pool
        // again when its first connection takes longer.
        let wait = time_limit(Duration::from_secs(2));
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1).acquire_timeout(wait);
        Box::pin(with_pool(options, |pool| async move {
            let mut busy = ctx.clone();
            busy.db = pool.clone();
            let server = probe_server(&busy, v1::routes());
            let other = pool.begin().await.expect("the only connection");
            let path = month_path("2026", "9");
            assert_internal_error(&server, &path, ROUTE, "a busy pool").await;
            // A refused month waits for no connection.
            let refused = public_get(&server, &month_path("2026", "13")).await;
            assert_eq!(refused.status_code(), StatusCode::BAD_REQUEST);
            other.rollback().await.expect("give the connection back");
            assert_eq!(ids_of(&server, "2026", "9").await, ids(&[LAST_SUNDAY]));
        }))
        .await;
    })
    .await;
}
