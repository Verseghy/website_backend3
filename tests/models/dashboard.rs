//! The dashboard's figures at the model level (ADR 0019 §6; parity NEW-12):
//! which posts each count holds, and the cache in front of them.
//!
//! **The statistics** count the published posts outside the trash, by the
//! Budapest month of the post's date: a post dated the first of a month, whose
//! stored instant is still in the month before in UTC, counts for its own
//! month (ADR 0010 point 10). They rank the authors and the live labels by
//! posts, then by name in the Hungarian alphabet, name ten and count the rest.
//!
//! **The waiting drafts** are the live posts that are not published, counted,
//! with the ten that were created first.
//!
//! **The media storage** is what the last scans of the uploads volume have
//! stored; `tests/workers/scan_media_storage.rs` tests the scans.
//!
//! **The cache** (ADR 0016 §2): the answers are the same with the `Null` cache
//! and with the in-memory one, which then answers without the database; every
//! insert has its expiry; a cache whose reads fail is a miss with a warning;
//! and the statistics of a new month are not those cached in the last one.
//!
//! Every name is invented.

use backend3::{
    domain::{
        dashboard::{
            CACHE_TTL, MEDIA_STORAGE_KEY, NamedCount, PostStatistics, Ranking, StatisticsWindow,
            WAITING_DRAFTS_KEY, WaitingDraft, WaitingDrafts,
        },
        media_storage::MediaStorage,
    },
    models::{dashboard, posts::Model},
};
use chrono::{DateTime, NaiveDate, Utc};
use loco_rs::cache::Cache;
use sea_orm::{ConnectionTrait, DatabaseConnection};

use crate::{
    requests::request_log::Log,
    support::{
        caches::{Recording, memory_cache, null_cache},
        with_app,
    },
};

/// An RFC 3339 instant.
fn at(instant: &str) -> DateTime<Utc> {
    instant.parse().expect("an RFC 3339 instant")
}

/// The window of 22 December 2026: the months of 2026.
fn window() -> StatisticsWindow {
    StatisticsWindow::at(at("2026-12-22T09:00:00Z")).expect("a window")
}

/// Runs `sql`.
async fn write(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Three authors, three labels (the label 3 in the trash), and posts at the
/// edges of the months and of the window. The dates are Budapest midnights:
/// 23:00 UTC of the day before in winter, 22:00 in summer.
const ROWS: &str = "INSERT INTO authors (id, name) VALUES \
     (1, 'Őz szakkör'), (2, 'Olló szakkör'), (3, 'Nyúl szakkör'); \
     INSERT INTO labels (id, name, color, deleted_at) VALUES \
     (1, 'Hírek', '#123456', NULL), (2, 'Ünnepek', '#123456', NULL), \
     (3, 'Törölt', '#123456', '2026-11-02 08:00+00'); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token, deleted_at) VALUES \
     (1, 'December elseje', '2026-11-30 23:00+00', '#123456', true, 1, 'index/a.jpg', 't1', \
      NULL), \
     (2, 'November vége', '2026-11-29 23:00+00', '#123456', true, 2, 'index/a.jpg', 't2', NULL), \
     (3, 'Szeptember elseje', '2026-08-31 22:00+00', '#123456', true, 1, 'index/a.jpg', 't3', \
      NULL), \
     (4, 'Január elseje', '2025-12-31 23:00+00', '#123456', true, 3, 'index/a.jpg', 't4', NULL), \
     (5, 'Az év vége', '2026-12-30 23:00+00', '#123456', true, 1, 'index/a.jpg', 't5', NULL), \
     (6, 'Tavaly szilveszter', '2025-12-30 23:00+00', '#123456', true, 1, 'index/a.jpg', 't6', \
      NULL), \
     (7, 'Jövő újév', '2026-12-31 23:00+00', '#123456', true, 1, 'index/a.jpg', 't7', NULL), \
     (8, 'Piszkozat', '2026-12-06 23:00+00', '#123456', false, 1, 'index/a.jpg', 't8', NULL), \
     (9, 'Lomtárban', '2026-12-06 23:00+00', '#123456', true, 1, 'index/a.jpg', 't9', \
      '2026-12-07 08:00+00'), \
     (10, 'Piszkozat a lomtárban', NULL, '#123456', false, NULL, NULL, 't10', \
      '2026-12-07 08:00+00'); \
     INSERT INTO post_labels (post_id, label_id) VALUES \
     (1, 1), (1, 2), (1, 3), (2, 2), (3, 3), (6, 1), (8, 1), (9, 1)";

/// The statistics, read without a cache.
async fn statistics(db: &DatabaseConnection) -> PostStatistics {
    Model::dashboard_statistics(db, &window())
        .await
        .expect("the statistics")
}

/// The names and the posts of a ranking, and how many more there are.
fn ranked(ranking: &Ranking) -> (Vec<(&str, i64)>, i64) {
    let rows = ranking
        .rows
        .iter()
        .map(|row| (row.name.as_str(), row.posts))
        .collect();
    (rows, ranking.others)
}

#[tokio::test]
async fn published_live_posts_count_in_the_budapest_month_of_their_date() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let statistics = statistics(&ctx.db).await;
        let months: Vec<(String, i64)> = statistics
            .months
            .iter()
            .map(|count| (count.month.to_string(), count.posts))
            .collect();
        let expected: Vec<(String, i64)> = [
            ("2026-12-01", 2),
            ("2026-11-01", 1),
            ("2026-10-01", 0),
            ("2026-09-01", 1),
            ("2026-08-01", 0),
            ("2026-07-01", 0),
            ("2026-06-01", 0),
            ("2026-05-01", 0),
            ("2026-04-01", 0),
            ("2026-03-01", 0),
            ("2026-02-01", 0),
            ("2026-01-01", 1),
        ]
        .map(|(month, posts)| (month.to_owned(), posts))
        .into();
        assert_eq!(months, expected);
    })
    .await;
}

#[tokio::test]
async fn the_authors_and_the_live_labels_of_the_same_posts_are_ranked() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let statistics = statistics(&ctx.db).await;
        // The posts 1 to 5: „Nyúl” before „Olló”, who have one post each.
        assert_eq!(
            ranked(&statistics.authors),
            (
                vec![("Őz szakkör", 3), ("Nyúl szakkör", 1), ("Olló szakkör", 1)],
                0
            )
        );
        assert_eq!(statistics.authors.rows[0].id, 1);
        // The label in the trash is no public label (parity LBL-05); the
        // draft's, the trashed post's and last year's links do not count.
        assert_eq!(
            ranked(&statistics.labels),
            (vec![("Ünnepek", 2), ("Hírek", 1)], 0)
        );
    })
    .await;
}

#[tokio::test]
async fn a_ranking_names_ten_and_counts_the_rest_in_the_hungarian_order() {
    with_app(|_router, ctx| async move {
        // Thirteen authors with one post each but the last, who has two. The
        // Hungarian alphabet puts „cs” after every „c”, and „ö” after „o”,
        // while a byte order would put both accented names last.
        let names = [
            "Zebra", "Ö", "Csiga", "Cz", "Alma", "O", "Dió", "Eper", "Fa", "Gomb", "Hal", "Ibolya",
            "Ózon",
        ];
        for (index, name) in names.iter().enumerate() {
            write(
                &ctx.db,
                &format!(
                    "INSERT INTO authors (id, name) VALUES ({index}, '{name}'); \
                     INSERT INTO posts (title, date, color, published, author_id, index_image, \
                     preview_token) VALUES ('Hír', '2026-10-23 22:00+00', '#123456', true, \
                     {index}, 'index/a.jpg', 'a{index}')"
                ),
            )
            .await;
        }
        write(
            &ctx.db,
            "INSERT INTO posts (title, date, color, published, author_id, index_image, \
             preview_token) VALUES ('Hír', '2026-10-23 22:00+00', '#123456', true, 12, \
             'index/a.jpg', 'b')",
        )
        .await;
        let statistics = statistics(&ctx.db).await;
        let (rows, others) = ranked(&statistics.authors);
        assert_eq!(
            rows,
            [
                ("Ózon", 2),
                ("Alma", 1),
                ("Cz", 1),
                ("Csiga", 1),
                ("Dió", 1),
                ("Eper", 1),
                ("Fa", 1),
                ("Gomb", 1),
                ("Hal", 1),
                ("Ibolya", 1),
            ]
        );
        assert_eq!(others, 3);
        assert_eq!(ranked(&statistics.labels), (Vec::new(), 0));
    })
    .await;
}

#[tokio::test]
async fn a_school_without_posts_has_empty_figures() {
    with_app(|_router, ctx| async move {
        let statistics = statistics(&ctx.db).await;
        assert_eq!(statistics.months.len(), 12);
        assert!(statistics.months.iter().all(|month| month.posts == 0));
        assert_eq!(statistics.authors, Ranking::default());
        assert_eq!(statistics.labels, Ranking::default());
        assert_eq!(
            Model::waiting_drafts(&ctx.db).await.expect("the drafts"),
            WaitingDrafts::default()
        );
    })
    .await;
}

#[tokio::test]
async fn the_live_drafts_wait_the_oldest_first() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        // The draft 8 of `ROWS`, created last, and two that were created at
        // the same instant, in the order of their ids. A draft's date does not
        // decide: 21 has none, and 20 a late one.
        write(
            &ctx.db,
            "UPDATE posts SET created_at = '2026-12-05 08:00+00' WHERE id = 8; \
             INSERT INTO posts (id, title, date, color, preview_token, created_at) VALUES \
             (20, 'Késői dátummal', '2026-12-30 23:00+00', '#123456', 'd20', \
              '2026-11-02 08:00+00'), \
             (21, 'Dátum nélkül', NULL, '#123456', 'd21', '2026-11-02 08:00+00')",
        )
        .await;
        let draft = |id, title: &str, author: Option<&str>, created: &str| WaitingDraft {
            id,
            title: title.to_owned(),
            author_name: author.map(ToOwned::to_owned),
            created_at: at(created),
        };
        assert_eq!(
            Model::waiting_drafts(&ctx.db).await.expect("the drafts"),
            WaitingDrafts {
                total: 3,
                oldest: vec![
                    draft(20, "Késői dátummal", None, "2026-11-02T08:00:00Z"),
                    draft(21, "Dátum nélkül", None, "2026-11-02T08:00:00Z"),
                    draft(8, "Piszkozat", Some("Őz szakkör"), "2026-12-05T08:00:00Z"),
                ],
            }
        );

        // Ten are named, all are counted.
        write(
            &ctx.db,
            "INSERT INTO posts (id, title, color, preview_token, created_at) \
             SELECT 100 + n, 'Vázlat ' || n, '#123456', 'n' || n, \
             TIMESTAMPTZ '2026-12-06 08:00+00' + n * INTERVAL '1 minute' \
             FROM generate_series(1, 9) AS n",
        )
        .await;
        let drafts = Model::waiting_drafts(&ctx.db).await.expect("the drafts");
        assert_eq!((drafts.total, drafts.oldest.len()), (12, 10));
        assert_eq!(drafts.oldest[9].title, "Vázlat 7");
    })
    .await;
}

/// What two scans of the uploads volume have stored: the figures of the first,
/// of 24 December 2026, and that the second, a day later, failed.
const SCANS: &str = "INSERT INTO media_storage_scans (id, measured_at, failed_at) VALUES \
     (1, '2026-12-24 02:30+00', '2026-12-25 02:30+00'); \
     INSERT INTO media_storage_folders (kind, name, bytes, files) VALUES \
     ('trash', '', 9, 1), ('folder', 'uploads', 700, 3), ('folder', 'pages', 30, 2)";

/// The total of the media storage's figures.
fn stored_bytes(storage: &MediaStorage) -> Option<i64> {
    storage
        .measurement
        .as_ref()
        .map(|measurement| measurement.total_bytes)
}

#[tokio::test]
async fn the_media_storage_is_what_the_last_scans_stored() {
    with_app(|_router, ctx| async move {
        let read = || dashboard::media_storage(&ctx.db, &ctx.cache);
        let storage = read().await.expect("the media storage");
        assert_eq!(storage, MediaStorage::default(), "no scan yet");
        write(&ctx.db, SCANS).await;
        let storage = read().await.expect("the media storage");
        assert_eq!(storage.failed_at, Some(at("2026-12-25T02:30:00Z")));
        let measurement = storage.measurement.expect("figures");
        assert_eq!(measurement.measured_at, at("2026-12-24T02:30:00Z"));
        let names: Vec<_> = measurement
            .places
            .iter()
            .map(|place| (place.name.as_str(), place.bytes, place.files))
            .collect();
        assert_eq!(names, [("uploads", 700, 3), ("pages", 30, 2), ("", 9, 1)]);
        assert_eq!((measurement.total_bytes, measurement.total_files), (739, 6));
    })
    .await;
}

/// Every section through `cache`.
async fn read(
    db: &DatabaseConnection,
    cache: &Cache,
) -> (PostStatistics, WaitingDrafts, MediaStorage) {
    (
        dashboard::post_statistics(db, cache, &window())
            .await
            .expect("the statistics"),
        dashboard::waiting_drafts(db, cache)
            .await
            .expect("the drafts"),
        dashboard::media_storage(db, cache)
            .await
            .expect("the media storage"),
    )
}

#[tokio::test]
async fn the_answers_are_the_same_without_a_cache_and_the_cache_spares_the_database() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        write(&ctx.db, SCANS).await;
        let without = read(&ctx.db, &null_cache()).await;
        assert_eq!((without.0.months[0].posts, without.1.total), (2, 1));
        assert_eq!(stored_bytes(&without.2), Some(739));
        let cache = memory_cache();
        // The first read fills the cache; the second comes from it.
        assert_eq!(read(&ctx.db, &cache).await, without);
        assert_eq!(read(&ctx.db, &cache).await, without);

        // Once a post is published and the volume is measured again, the
        // database answers something else, and the cache goes on answering what
        // it keeps until its expiry.
        write(&ctx.db, "UPDATE posts SET published = true WHERE id = 8").await;
        write(
            &ctx.db,
            "DELETE FROM media_storage_folders WHERE kind = 'trash'",
        )
        .await;
        let after = read(&ctx.db, &null_cache()).await;
        assert_eq!((after.0.months[0].posts, after.1.total), (3, 0));
        assert_eq!(stored_bytes(&after.2), Some(730));
        assert_eq!(read(&ctx.db, &cache).await, without);
    })
    .await;
}

#[tokio::test]
async fn a_new_month_is_not_answered_from_the_last_ones_figures() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let cache = memory_cache();
        read(&ctx.db, &cache).await;
        // 23:00 UTC of 31 December is the first of January in Budapest.
        let january = StatisticsWindow::at(at("2026-12-31T23:00:00Z")).expect("a window");
        let statistics = dashboard::post_statistics(&ctx.db, &cache, &january)
            .await
            .expect("the statistics");
        assert_eq!(
            (statistics.months[0].month, statistics.months[0].posts),
            (NaiveDate::from_ymd_opt(2027, 1, 1).expect("a day"), 1)
        );
        assert_eq!(statistics.months[11].posts, 0, "February 2026");
        assert_eq!(
            statistics.authors.rows,
            [
                NamedCount {
                    id: 1,
                    name: "Őz szakkör".to_owned(),
                    posts: 4
                },
                NamedCount {
                    id: 2,
                    name: "Olló szakkör".to_owned(),
                    posts: 1
                },
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn every_insert_has_its_expiry_and_a_cache_that_fails_is_a_miss() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let expected = read(&ctx.db, &null_cache()).await;
        let inserts = [
            (window().cache_key(), Some(CACHE_TTL)),
            (WAITING_DRAFTS_KEY.to_owned(), Some(CACHE_TTL)),
            (MEDIA_STORAGE_KEY.to_owned(), Some(CACHE_TTL)),
        ];
        let driver = Recording::default();
        let cache = Cache::new(Box::new(driver.clone()));
        assert_eq!(read(&ctx.db, &cache).await, expected);
        assert_eq!(driver.inserts(), inserts);

        let failing = Recording::failing();
        let cache = Cache::new(Box::new(failing.clone()));
        let (log, guard) = Log::capture();
        assert_eq!(read(&ctx.db, &cache).await, expected);
        drop(guard);
        let lines = log.take();
        let misses: Vec<_> = lines
            .iter()
            .filter(|(text, _)| text.contains("could not read a dashboard section"))
            .collect();
        assert_eq!(misses.len(), 3, "one warning for each section: {lines:?}");
        for (text, line) in misses {
            assert_eq!(line["level"], "WARN", "{text}");
        }
        assert_eq!(failing.inserts(), inserts);
    })
    .await;
}

#[tokio::test]
async fn a_failed_read_is_an_error_and_is_not_cached() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, "ALTER TABLE posts RENAME TO posts_away").await;
        let cache = memory_cache();
        assert!(
            dashboard::post_statistics(&ctx.db, &cache, &window())
                .await
                .is_err()
        );
        assert!(dashboard::waiting_drafts(&ctx.db, &cache).await.is_err());
        write(&ctx.db, "ALTER TABLE posts_away RENAME TO posts").await;
        write(&ctx.db, ROWS).await;
        let scans = |from, to| format!("ALTER TABLE {from} RENAME TO {to}");
        write(&ctx.db, &scans("media_storage_scans", "scans_away")).await;
        assert!(dashboard::media_storage(&ctx.db, &cache).await.is_err());
        write(&ctx.db, &scans("scans_away", "media_storage_scans")).await;
        write(&ctx.db, SCANS).await;
        let (statistics, drafts, storage) = read(&ctx.db, &cache).await;
        assert_eq!((statistics.months[0].posts, drafts.total), (2, 1));
        assert_eq!(stored_bytes(&storage), Some(739));
    })
    .await;
}
