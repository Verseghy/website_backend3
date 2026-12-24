//! The `events` model (parity EVT-01, EVT-03; ADR 0010, ADR 0011 §3,
//! ADR 0020 §3 and §4): the live finders leave trashed events out; the
//! public calendar's finder takes an event that ends at the start of its range
//! and none that starts at the end, by start and then by id; a page of
//! the list comes by start, the latest first, with the id tie-break, sorted
//! by the stored instant even in the repeated autumn hour, and filtered and
//! searched as the checked query asks; `App::truncate` empties the table;
//! and the seed's events are created once each, at the instants of their
//! Budapest wall times. Rows are written in SQL with explicit ids, as the
//! importer will write them. Every title is invented.
//!
//! The window and the snapshot of a page are `models::list_page`'s, which
//! `labels.rs` covers.

use backend3::{
    app::App,
    domain::{events::LIST, list_query, seed::SeedEvent},
    models::events::{Entity, Model},
};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait};

use crate::support::with_app;

/// Inserts a live event with the colour `#1E88E5`; `description` `None` is
/// NULL, and `starts_at` and `ends_at` are PostgreSQL `timestamptz` texts.
async fn event(
    db: &DatabaseConnection,
    id: i64,
    title: &str,
    description: Option<&str>,
    (starts_at, ends_at): (&str, &str),
) {
    let description = description.map_or("NULL".to_owned(), |text| format!("'{text}'"));
    db.execute_unprepared(&format!(
        "INSERT INTO events (id, title, description, color, starts_at, ends_at) \
         VALUES ({id}, '{title}', {description}, '#1E88E5', '{starts_at}', '{ends_at}')"
    ))
    .await
    .unwrap_or_else(|error| panic!("{title}: {error}"));
}

/// One hour of a September day, as the start and the end of an event.
fn at(hour: u32) -> (String, String) {
    (
        format!("2026-09-01 {hour:02}:00:00+00"),
        format!("2026-09-01 {hour:02}:30:00+00"),
    )
}

/// Moves the event `id` to the trash. Only whether `deleted_at` is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE events SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The ids of a page of the live events for the query `raw`, and the total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

/// A wall time of a seed event.
fn wall(day: (i32, u32, u32), (hour, minute): (u32, u32)) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(day.0, day.1, day.2)
        .and_then(|date| date.and_hms_opt(hour, minute, 0))
        .expect("a wall time")
}

/// The instant of an RFC 3339 text.
fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("RFC 3339")
        .to_utc()
}

#[tokio::test]
async fn the_live_finders_leave_trashed_events_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let (start, end) = at(8);
        event(db, 1, "Alma próba", Some("Tanévnyitó"), (&start, &end)).await;
        event(db, 2, "Barack próba", None, (&start, &end)).await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live events");
        assert_eq!(live.iter().map(|row| row.id).collect::<Vec<_>>(), [1]);
        let found = Model::find_live_by_id(db, 1).await.expect("live");
        assert_eq!(
            (
                found.title.as_str(),
                found.description.as_deref(),
                found.color.as_str(),
                found.starts_at.to_utc(),
                found.ends_at.to_utc(),
            ),
            (
                "Alma próba",
                Some("Tanévnyitó"),
                "#1E88E5",
                utc("2026-09-01T08:00:00Z"),
                utc("2026-09-01T08:30:00Z"),
            )
        );
        for missing in [2, 3, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
        assert_eq!(page(db, "").await, (vec![1], 1));
        assert_eq!(page(db, "q=barack").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn the_events_that_touch_a_range_end_in_it_or_later_and_start_before_its_end() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let range = utc("2026-09-01T08:00:00Z")..utc("2026-09-01T10:00:00Z");
        for (id, start, end) in [
            // Out: it ends a microsecond, the smallest step of the column,
            // before the range, and the other starts exactly at its end.
            (1, "07:00:00", "07:59:59.999999"),
            (2, "10:00:00", "11:00:00"),
            // In: it ends exactly at the start, starts a microsecond before
            // the end, holds the whole range, and lies inside it.
            (3, "07:00:00", "08:00:00"),
            (4, "09:59:59.999999", "11:00:00"),
            (5, "06:00:00", "12:00:00"),
            (8, "09:00:00", "09:30:00"),
            // The same start as the one before, with a lower id.
            (7, "09:00:00", "09:00:00"),
            // In the trash.
            (6, "09:00:00", "09:30:00"),
        ] {
            let (start, end) = (
                format!("2026-09-01 {start}+00"),
                format!("2026-09-01 {end}+00"),
            );
            event(db, id, &format!("Próba {id}"), None, (&start, &end)).await;
        }
        trash(db, 6).await;
        let touching = |instants| async move {
            Model::find_live_touching(db, instants)
                .await
                .expect("the events")
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(touching(range).await, [5, 3, 7, 8, 4]);
        let later = utc("2026-09-02T08:00:00Z")..utc("2026-09-02T10:00:00Z");
        assert_eq!(touching(later).await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn events_come_by_start_the_latest_first_then_by_id_descending() {
    // EVT-01, "ordered by start, descending", and SHR-03's tie-break, which
    // stays descending when the start is sorted ascending (D157).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, hour) in [(1, 9), (2, 7), (3, 9), (4, 11), (5, 8)] {
            let (start, end) = at(hour);
            event(db, id, &format!("Próba {id}"), None, (&start, &end)).await;
        }
        assert_eq!(page(db, "").await, (vec![4, 3, 1, 5, 2], 5));
        assert_eq!(
            page(db, "sort=starts_at&order=DESC").await.0,
            [4, 3, 1, 5, 2]
        );
        assert_eq!(
            page(db, "sort=starts_at&order=ASC").await.0,
            [2, 5, 3, 1, 4]
        );
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4, 5]);
    })
    .await;
}

#[tokio::test]
async fn the_start_and_the_end_sort_by_the_instant_in_the_repeated_autumn_hour() {
    // ADR 0010: on 2026-10-25 the Budapest clocks show 02:00 to 02:59 twice.
    // 02:45 summer time (00:45 UTC) comes before 02:15 winter time (01:15
    // UTC), so the list orders by the instant, never by the wall time.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        event(
            db,
            1,
            "Nyári idő",
            None,
            ("2026-10-25 02:45:00+02", "2026-10-25 02:50:00+02"),
        )
        .await;
        event(
            db,
            2,
            "Téli idő",
            None,
            ("2026-10-25 02:15:00+01", "2026-10-25 02:20:00+01"),
        )
        .await;
        assert_eq!(page(db, "sort=starts_at&order=ASC").await.0, [1, 2]);
        assert_eq!(page(db, "").await.0, [2, 1]);
        assert_eq!(page(db, "sort=ends_at&order=ASC").await.0, [1, 2]);
    })
    .await;
}

#[tokio::test]
async fn the_end_title_and_description_sort_with_the_id_tie_break() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO events (id, title, description, color, starts_at, ends_at) VALUES \
             (1, 'Cukor', 'Zsák', '#1E88E5', '2026-09-01 08:00+00', '2026-09-03 08:00+00'), \
             (2, 'Csiga', NULL, '#1E88E5', '2026-09-02 08:00+00', '2026-09-02 09:00+00'), \
             (3, 'Ábra', 'Zúgó', '#1E88E5', '2026-09-01 08:00+00', '2026-09-03 08:00+00'), \
             (4, 'Csiga', 'Alma', '#1E88E5', '2026-08-01 08:00+00', '2026-08-01 09:00+00')",
        )
        .await
        .expect("the events");
        // Equal ends and titles fall back to the id descending in both
        // directions (SHR-03).
        assert_eq!(page(db, "sort=ends_at&order=ASC").await.0, [4, 2, 3, 1]);
        assert_eq!(page(db, "sort=ends_at&order=DESC").await.0, [3, 1, 2, 4]);
        // The Hungarian alphabet: „Cu” before „Cs” (ADR 0020 §4).
        assert_eq!(page(db, "sort=title&order=ASC").await.0, [3, 1, 4, 2]);
        assert_eq!(page(db, "sort=title&order=DESC").await.0, [4, 2, 1, 3]);
        // A missing description sorts as PostgreSQL sorts NULL: last
        // ascending, first descending; „Zú” before „Zs”.
        assert_eq!(page(db, "sort=description&order=ASC").await.0, [4, 3, 1, 2]);
        assert_eq!(
            page(db, "sort=description&order=DESC").await.0,
            [2, 1, 3, 4]
        );
    })
    .await;
}

#[tokio::test]
async fn the_ten_words_come_in_hungarian_order_by_title() {
    // ADR 0020, the probe's ten words; each id is the word's place in the
    // Hungarian alphabet.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let (start, end) = at(8);
        for (id, title) in [
            (10, "zsák"),
            (2, "alma"),
            (6, "óra"),
            (4, "csiga"),
            (8, "őz"),
            (3, "cukor"),
            (9, "zúgó"),
            (5, "olló"),
            (1, "ábra"),
            (7, "öröm"),
        ] {
            event(db, id, title, None, (&start, &end)).await;
        }
        let ascending: Vec<i64> = (1..=10).collect();
        let descending: Vec<i64> = (1..=10).rev().collect();
        assert_eq!(page(db, "sort=title&order=ASC").await, (ascending, 10));
        assert_eq!(page(db, "sort=title&order=DESC").await, (descending, 10));
    })
    .await;
}

#[tokio::test]
async fn a_search_matches_the_title_or_the_description() {
    // EVT-01: the title and the description, without regard to case and
    // accents (ADR 0020 §3).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, title, description, hour) in [
            (1, "Őszi tanévnyitó", None, 8),
            (2, "Alma próba", Some("ŐSZI kirándulás"), 9),
            (3, "Barack próba", Some("Kirándulás a hegyekbe"), 10),
            (4, "Citrom 100% próba", Some("Tanár_nap"), 11),
        ] {
            let (start, end) = at(hour);
            event(db, id, title, description, (&start, &end)).await;
        }
        assert_eq!(page(db, "q=oszi").await, (vec![2, 1], 2));
        assert_eq!(page(db, "q=KIRANDULAS").await, (vec![3, 2], 2));
        assert_eq!(page(db, "q=tanevnyito").await, (vec![1], 1));
        // `%` and `_` are plain characters (SHR-04).
        assert_eq!(page(db, "q=100%25").await, (vec![4], 1));
        assert_eq!(page(db, "q=r_n").await, (vec![4], 1));
        assert_eq!(page(db, "q=0%25+p").await, (vec![4], 1));
        // One column must hold the whole term.
        assert_eq!(page(db, "q=alma+oszi").await, (vec![], 0));
        assert_eq!(page(db, "q=kirandulas&id=3&id=4").await, (vec![3], 1));
        // The colour is not searched.
        assert_eq!(page(db, "q=1E88E5").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn the_id_filter_reads_up_to_100_events_on_one_page_of_100() {
    // ra-core's getMany (recipe 11 step 2 of the project skill).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO events (id, title, color, starts_at, ends_at) \
             SELECT id, 'Próba ' || lpad(id::text, 3, '0'), '#1E88E5', \
                    TIMESTAMPTZ '2026-09-01 00:00+00' + id * interval '1 day', \
                    TIMESTAMPTZ '2026-09-01 00:00+00' + id * interval '1 day' \
             FROM generate_series(1, 101) AS id",
        )
        .await
        .expect("101 events");
        let ids: Vec<String> = (2..=101).map(|id| format!("id={id}")).collect();
        assert_eq!(
            page(db, &format!("{}&perPage=100", ids.join("&"))).await,
            ((2..=101).rev().collect(), 100)
        );
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_events() {
    with_app(|_router, ctx| async move {
        let (start, end) = at(8);
        event(&ctx.db, 1, "Alma próba", None, (&start, &end)).await;
        event(&ctx.db, 2, "Barack próba", None, (&start, &end)).await;
        trash(&ctx.db, 2).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(&ctx.db).await.expect("count"), 0);
    })
    .await;
}

#[tokio::test]
async fn seed_events_creates_the_missing_titles_once_at_their_budapest_instants() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let (start, end) = at(8);
        event(db, 900, "Alma próba", Some("Marad"), (&start, &end)).await;
        event(db, 901, "Barack próba", None, (&start, &end)).await;
        trash(db, 901).await;
        let seed = [
            SeedEvent {
                title: "Alma próba",
                description: Some("Kitalált"),
                color: "#43A047",
                starts_at: wall((2026, 7, 1), (8, 0)),
                ends_at: wall((2026, 7, 1), (12, 0)),
            },
            // Winter time, and an end in the repeated autumn hour, which
            // takes its first instant, summer time (ADR 0010 point 6).
            SeedEvent {
                title: "Barack próba",
                description: None,
                color: "#E53935",
                starts_at: wall((2026, 1, 15), (0, 0)),
                ends_at: wall((2026, 10, 25), (2, 30)),
            },
        ];

        // The live title is taken, the trashed one is not.
        assert_eq!(Model::seed_events(db, &seed).await.expect("first"), 1);
        assert_eq!(Model::seed_events(db, &seed).await.expect("second"), 0);

        let kept = Model::find_live_by_id(db, 900).await.expect("still live");
        assert_eq!(kept.description.as_deref(), Some("Marad"));
        let created = Model::find_live()
            .all(db)
            .await
            .expect("live")
            .into_iter()
            .find(|row| row.id != 900)
            .expect("the new one");
        assert_eq!(
            (
                created.title.as_str(),
                created.description.as_deref(),
                created.color.as_str(),
                created.starts_at.to_utc(),
                created.ends_at.to_utc(),
                created.created_by,
            ),
            (
                "Barack próba",
                None,
                "#E53935",
                utc("2026-01-14T23:00:00Z"),
                utc("2026-10-25T00:30:00Z"),
                None,
            )
        );
        assert_eq!(Entity::find().count(db).await.expect("count"), 3);
    })
    .await;
}

#[tokio::test]
async fn a_seed_event_in_the_spring_gap_is_refused_and_nothing_is_written() {
    // 2026-03-29 02:30 does not exist in Budapest: the clocks skip it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let seed = [
            SeedEvent {
                title: "Rendben",
                description: None,
                color: "#43A047",
                starts_at: wall((2026, 3, 28), (8, 0)),
                ends_at: wall((2026, 3, 28), (9, 0)),
            },
            SeedEvent {
                title: "Kihagyott óra",
                description: None,
                color: "#43A047",
                starts_at: wall((2026, 3, 29), (2, 30)),
                ends_at: wall((2026, 3, 29), (4, 0)),
            },
        ];
        let error = Model::seed_events(db, &seed)
            .await
            .expect_err("a skipped wall time");
        assert!(
            matches!(&error, ModelError::Message(message)
                if message.contains("Kihagyott óra") && message.contains("does not exist")),
            "{error}"
        );
        assert_eq!(Entity::find().count(db).await.expect("count"), 0);
    })
    .await;
}
