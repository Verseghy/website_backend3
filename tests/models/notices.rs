//! The `notices` model (parity NEW-01; ADR 0010, ADR 0011 §3, ADR 0020 §3
//! and §4): the live finders leave trashed notices out; the public read takes
//! a live notice until just before the end of its visibility; a page of the list
//! comes newest first, sorted by the message and the link in the Hungarian
//! alphabet and by the stored instant of the end of the visibility, with the
//! id tie-break, and filtered and searched as the checked query asks; and
//! `App::truncate` empties the table. Rows are written in SQL with explicit
//! ids. Every message is invented.
//!
//! The window and the snapshot of a page are `models::list_page`'s, which
//! `labels.rs` covers.

use backend3::{
    app::App,
    domain::{list_query, notices::LIST, public_notices::StoredNotice},
    models::notices::{Entity, Model},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait};

use crate::support::with_app;

/// Inserts a live notice of `low` priority; `link` and `visible_until`
/// `None` are NULL, and `visible_until` is a PostgreSQL `timestamptz` text.
async fn notice(
    db: &DatabaseConnection,
    id: i64,
    message: &str,
    link: Option<&str>,
    visible_until: Option<&str>,
) {
    let quoted = |text: Option<&str>| text.map_or("NULL".to_owned(), |text| format!("'{text}'"));
    db.execute_unprepared(&format!(
        "INSERT INTO notices (id, message, link, priority, visible_until) \
         VALUES ({id}, '{message}', {}, 'low', {})",
        quoted(link),
        quoted(visible_until)
    ))
    .await
    .unwrap_or_else(|error| panic!("{message}: {error}"));
}

/// Moves the notice `id` to the trash. Only whether `deleted_at` is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE notices SET deleted_at = TIMESTAMPTZ '2026-12-18 08:00:00+00' WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The ids of a page of the live notices for the query `raw`, and the total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

/// The ids of a page of the trashed notices for the query `raw`, and the
/// total.
async fn trashed_page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_trashed_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (
        page.rows.iter().map(|(row, _)| row.id).collect(),
        page.total,
    )
}

/// The instant of an RFC 3339 text.
fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("RFC 3339")
        .to_utc()
}

#[tokio::test]
async fn the_live_finders_leave_trashed_notices_out_and_the_trashed_ones_the_live() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        notice(
            db,
            1,
            "Alma próba",
            Some("/pages/alma"),
            Some("2026-12-24 12:00:00+01"),
        )
        .await;
        notice(db, 2, "Barack próba", None, None).await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live notices");
        assert_eq!(live.iter().map(|row| row.id).collect::<Vec<_>>(), [1]);
        let found = Model::find_live_by_id(db, 1).await.expect("live");
        assert_eq!(
            (
                found.message.as_str(),
                found.link.as_deref(),
                found.priority.as_str(),
                found.visible_until.map(|instant| instant.to_utc()),
            ),
            (
                "Alma próba",
                Some("/pages/alma"),
                "low",
                Some(utc("2026-12-24T11:00:00Z")),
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
        let trashed = Model::find_trashed_by_id(db, 2).await.expect("trashed");
        assert_eq!(trashed.message, "Barack próba");
        for missing in [1, 3] {
            assert!(
                matches!(
                    Model::find_trashed_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
        assert_eq!(page(db, "").await, (vec![1], 1));
        assert_eq!(page(db, "q=barack").await, (vec![], 0));
        assert_eq!(trashed_page(db, "trashed=true").await, (vec![2], 1));
        assert_eq!(trashed_page(db, "trashed=true&q=alma").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn the_public_read_takes_a_live_notice_until_just_before_its_end() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let end = utc("2026-12-24T11:00:00Z");
        notice(
            db,
            1,
            "Alma próba",
            Some("/pages/alma"),
            Some("2026-12-24 12:00:00+01"),
        )
        .await;
        notice(db, 2, "Barack próba", None, None).await;
        // In the trash: one that would be shown before the end, one always.
        notice(db, 3, "Cékla próba", None, Some("2026-12-24 12:00:00+01")).await;
        notice(db, 4, "Dió próba", None, None).await;
        trash(db, 3).await;
        trash(db, 4).await;

        let shown = |now: DateTime<Utc>| async move {
            let mut rows = Model::live_public_notices(db, now)
                .await
                .expect("the visible notices");
            // The read promises no order.
            rows.sort_by_key(|row| row.id);
            rows
        };
        // Every value of the rows, without the audit columns.
        let first = StoredNotice {
            id: 1,
            message: "Alma próba".to_owned(),
            link: Some("/pages/alma".to_owned()),
            priority: "low".to_owned(),
            visible_until: Some(end),
        };
        let second = StoredNotice {
            id: 2,
            message: "Barack próba".to_owned(),
            link: None,
            priority: "low".to_owned(),
            visible_until: None,
        };
        // The system clock has nanoseconds and the column microseconds, so
        // the smallest step on each side of the end is a nanosecond.
        for (now, before_the_end) in [
            (end - TimeDelta::days(400), true),
            (end - TimeDelta::microseconds(1), true),
            (end - TimeDelta::nanoseconds(1), true),
            (end, false),
            (end + TimeDelta::nanoseconds(1), false),
            (end + TimeDelta::days(400), false),
        ] {
            let expected = if before_the_end {
                vec![first.clone(), second.clone()]
            } else {
                vec![second.clone()]
            };
            assert_eq!(shown(now).await, expected, "{now:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn notices_come_newest_first_by_default() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for id in [3, 1, 5, 2, 4] {
            notice(db, id, &format!("Próba {id}"), None, None).await;
        }
        assert_eq!(page(db, "").await, (vec![5, 4, 3, 2, 1], 5));
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4, 5]);
    })
    .await;
}

#[tokio::test]
async fn the_end_sorts_by_the_instant_and_a_notice_that_never_expires_as_null() {
    // ADR 0010: the stored instant decides, whatever offset wrote it; NULL
    // comes last ascending and first descending, PostgreSQL's order, with
    // the id tie-break descending in both directions (SHR-03).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        notice(db, 1, "Nyári idő", None, Some("2026-10-25 02:45:00+02")).await;
        notice(db, 2, "Téli idő", None, Some("2026-10-25 02:15:00+01")).await;
        notice(db, 3, "Soha", None, None).await;
        notice(db, 4, "Szintén soha", None, None).await;
        notice(db, 5, "Ugyanakkor", None, Some("2026-10-25 00:45:00+00")).await;
        assert_eq!(
            page(db, "sort=visible_until&order=ASC").await.0,
            [5, 1, 2, 4, 3]
        );
        assert_eq!(
            page(db, "sort=visible_until&order=DESC").await.0,
            [4, 3, 2, 5, 1]
        );
    })
    .await;
}

#[tokio::test]
async fn the_message_and_the_link_sort_in_the_hungarian_alphabet() {
    // ADR 0020, the probe's ten words; each id is the word's place in the
    // Hungarian alphabet.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, word) in [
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
            notice(db, id, word, Some(&format!("/{word}")), None).await;
        }
        let ascending: Vec<i64> = (1..=10).collect();
        let descending: Vec<i64> = (1..=10).rev().collect();
        assert_eq!(
            page(db, "sort=message&order=ASC").await,
            (ascending.clone(), 10)
        );
        assert_eq!(
            page(db, "sort=message&order=DESC").await,
            (descending.clone(), 10)
        );
        assert_eq!(page(db, "sort=link&order=ASC").await, (ascending, 10));
        assert_eq!(page(db, "sort=link&order=DESC").await, (descending, 10));
        // A notice without a link sorts as PostgreSQL sorts NULL.
        notice(db, 11, "Nincs link", None, None).await;
        assert_eq!(page(db, "sort=link&order=ASC").await.0.last(), Some(&11));
        assert_eq!(page(db, "sort=link&order=DESC").await.0.first(), Some(&11));
    })
    .await;
}

#[tokio::test]
async fn a_search_matches_the_message_or_the_link() {
    // SHR-04: the message and the link, without regard to case and accents
    // (ADR 0020 §3).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, message, link) in [
            (1, "Őszi szünet", None),
            (2, "Alma próba", Some("/pages/oszi-programok")),
            (3, "Barack próba", Some("https://example.org/kirandulas")),
            (4, "Citrom 100% próba", Some("/pages/tanar_nap")),
        ] {
            notice(db, id, message, link, None).await;
        }
        assert_eq!(page(db, "q=OSZI").await, (vec![2, 1], 2));
        assert_eq!(page(db, "q=kirandulas").await, (vec![3], 1));
        assert_eq!(page(db, "q=szunet").await, (vec![1], 1));
        // `%` and `_` are plain characters (SHR-04).
        assert_eq!(page(db, "q=100%25").await, (vec![4], 1));
        assert_eq!(page(db, "q=r_n").await, (vec![4], 1));
        // One column must hold the whole term.
        assert_eq!(page(db, "q=alma+oszi").await, (vec![], 0));
        assert_eq!(page(db, "q=proba&id=3&id=4").await, (vec![4, 3], 2));
        // The priority is not searched.
        assert_eq!(page(db, "q=low").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn the_id_filter_reads_up_to_100_notices_on_one_page_of_100() {
    // ra-core's getMany (recipe 11 step 2 of the project skill).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO notices (id, message, priority) \
             SELECT id, 'Próba ' || lpad(id::text, 3, '0'), 'low' \
             FROM generate_series(1, 101) AS id",
        )
        .await
        .expect("101 notices");
        let ids: Vec<String> = (2..=101).map(|id| format!("id={id}")).collect();
        assert_eq!(
            page(db, &format!("{}&perPage=100", ids.join("&"))).await,
            ((2..=101).rev().collect(), 100)
        );
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_notices() {
    with_app(|_router, ctx| async move {
        notice(&ctx.db, 1, "Alma próba", None, None).await;
        notice(&ctx.db, 2, "Barack próba", None, None).await;
        trash(&ctx.db, 2).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(&ctx.db).await.expect("count"), 0);
    })
    .await;
}
