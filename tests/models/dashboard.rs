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
//! **The edits per user, the canteen coverage and the most-read posts and
//! pages** have files of their own (`dashboard_edits.rs`,
//! `dashboard_canteen.rs`, `dashboard_reads.rs`); here they are only as the
//! cache keeps them. How the requests take turns when nothing is cached has a
//! file of its own too (`dashboard_turns.rs`).
//!
//! **The cache** (ADR 0016 §2): the answers are the same with the `Null` cache
//! and with the in-memory one, which then answers without the database; every
//! insert has its expiry; a cache whose reads fail is a miss with a warning;
//! the statistics of a new month are not those cached in the last one, and the
//! figures of a new day not those of the day before; and a section that cannot
//! be read is an error that no other section's value hides.
//!
//! Every name is invented.

use backend3::{
    controllers::admin::dashboard::dashboard_reads,
    domain::{
        dashboard::{
            CACHE_TTL, CanteenCoverage, EditsPerUser, MEDIA_STORAGE_KEY, MostRead, NamedCount,
            PostStatistics, Ranking, StatisticsWindow, WAITING_DRAFTS_KEY, WaitingDraft,
            WaitingDrafts,
            days::{CoverageDays, EditPeriods, ReadPeriods},
        },
        media_storage::MediaStorage,
        read_count::Resource,
    },
    models::{
        dashboard::{self, DashboardReads},
        posts::Model,
    },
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

/// The instant at which the tests read: 22 December 2026, a Tuesday.
const NOW: &str = "2026-12-22T09:00:00Z";

/// The window of 22 December 2026: the months of 2026.
fn window() -> StatisticsWindow {
    StatisticsWindow::at(at(NOW)).expect("a window")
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
        let reads = dashboard_reads(&ctx).expect("stored");
        let read = || dashboard::media_storage(&reads, &ctx.cache);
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

/// Something for every section that has no row in `ROWS` or `SCANS`, as of 22
/// December 2026: a canteen day on the next day, a page, reads of the page and
/// of two posts, and an edit.
const DAYS: &str = "INSERT INTO canteen_days (id, date) VALUES (1, '2026-12-22 23:00+00'); \
     INSERT INTO pages (id, title, slug, published) VALUES (1, 'Rólunk', 'rolunk', true); \
     INSERT INTO public_read_counts (day, resource, resource_id, reads) VALUES \
     ('2026-12-20 23:00+00', 'post', 1, 5), ('2026-12-20 23:00+00', 'post', 2, 6), \
     ('2026-12-20 23:00+00', 'page', 1, 7); \
     INSERT INTO users (id, pid, name, email) VALUES \
     (1, gen_random_uuid(), 'Minta Mária', 'minta@example.test'); \
     INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
     occurred_at, request_id) VALUES \
     ('user', 1, 'update', 'posts', 1, '2026-12-21 08:00+00', 'r1')";

/// Every section, as [`read`] reads it.
#[derive(Debug, PartialEq)]
struct Sections {
    /// The post statistics.
    statistics: PostStatistics,
    /// The waiting drafts.
    drafts: WaitingDrafts,
    /// The canteen coverage.
    coverage: CanteenCoverage,
    /// The most-read posts.
    posts: MostRead,
    /// The most-read pages.
    pages: MostRead,
    /// The edits per user.
    edits: EditsPerUser,
    /// The media storage.
    storage: MediaStorage,
}

/// Every section on 22 December 2026 through `cache`.
async fn read(reads: &DashboardReads, cache: &Cache) -> Sections {
    let now = at(NOW);
    let periods = ReadPeriods::at(now).expect("the periods");
    let days = CoverageDays::at(now).expect("the days");
    let edits = EditPeriods::at(now).expect("the periods");
    Sections {
        statistics: dashboard::post_statistics(reads, cache, &window())
            .await
            .expect("the statistics"),
        drafts: dashboard::waiting_drafts(reads, cache)
            .await
            .expect("the drafts"),
        coverage: dashboard::canteen_coverage(reads, cache, days)
            .await
            .expect("the coverage"),
        posts: dashboard::most_read_posts(reads, cache, periods)
            .await
            .expect("the posts"),
        pages: dashboard::most_read_pages(reads, cache, periods)
            .await
            .expect("the pages"),
        edits: dashboard::edits_per_user(reads, cache, edits)
            .await
            .expect("the edits"),
        storage: dashboard::media_storage(reads, cache)
            .await
            .expect("the media storage"),
    }
}

/// The names of the sections that cannot be read through `cache`, each asked
/// for by itself.
async fn failed(reads: &DashboardReads, cache: &Cache) -> Vec<&'static str> {
    let now = at(NOW);
    let periods = ReadPeriods::at(now).expect("the periods");
    let days = CoverageDays::at(now).expect("the days");
    let edits = EditPeriods::at(now).expect("the periods");
    let statistics = dashboard::post_statistics(reads, cache, &window()).await;
    let drafts = dashboard::waiting_drafts(reads, cache).await;
    let coverage = dashboard::canteen_coverage(reads, cache, days).await;
    let posts = dashboard::most_read_posts(reads, cache, periods).await;
    let pages = dashboard::most_read_pages(reads, cache, periods).await;
    let edits = dashboard::edits_per_user(reads, cache, edits).await;
    let storage = dashboard::media_storage(reads, cache).await;
    [
        ("statistics", statistics.is_err()),
        ("drafts", drafts.is_err()),
        ("coverage", coverage.is_err()),
        ("posts", posts.is_err()),
        ("pages", pages.is_err()),
        ("edits", edits.is_err()),
        ("storage", storage.is_err()),
    ]
    .into_iter()
    .filter_map(|(name, failed)| failed.then_some(name))
    .collect()
}

/// The reads of the first record of a list, and how many records it has.
fn first_reads(records: &MostRead) -> (i64, usize) {
    (records.short[0].reads, records.short.len())
}

#[tokio::test]
async fn the_answers_are_the_same_without_a_cache_and_the_cache_spares_the_database() {
    with_app(|_router, ctx| async move {
        for rows in [ROWS, SCANS, DAYS] {
            write(&ctx.db, rows).await;
        }
        let reads = dashboard_reads(&ctx).expect("stored");
        let without = read(&reads, &null_cache()).await;
        assert_eq!(
            (without.statistics.months[0].posts, without.drafts.total),
            (2, 1)
        );
        assert_eq!(without.coverage.weeks[0].days.len(), 3, "of four");
        assert_eq!(first_reads(&without.posts), (6, 2));
        assert_eq!(first_reads(&without.pages), (7, 1));
        assert_eq!(without.edits.rows[0].short, 1);
        assert_eq!(stored_bytes(&without.storage), Some(739));
        let cache = memory_cache();
        // The first read fills the cache; the second comes from it.
        assert_eq!(read(&reads, &cache).await, without);
        assert_eq!(read(&reads, &cache).await, without);

        // Once something of every section is changed, the database answers
        // something else, and the cache goes on answering what it keeps until
        // its expiry.
        write(
            &ctx.db,
            "UPDATE posts SET published = true WHERE id = 8; \
             INSERT INTO canteen_days (id, date) VALUES (99, '2026-12-23 23:00+00'); \
             UPDATE public_read_counts SET reads = reads + 10; \
             INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
             occurred_at, request_id) VALUES \
             ('user', 1, 'update', 'posts', 1, '2026-12-21 09:00+00', 'r2'); \
             DELETE FROM media_storage_folders WHERE kind = 'trash'",
        )
        .await;
        let after = read(&reads, &null_cache()).await;
        assert_eq!(
            (after.statistics.months[0].posts, after.drafts.total),
            (3, 0)
        );
        assert_eq!(after.coverage.weeks[0].days.len(), 2);
        assert_eq!(first_reads(&after.posts), (16, 2));
        assert_eq!(first_reads(&after.pages), (17, 1));
        assert_eq!(after.edits.rows[0].short, 2);
        assert_eq!(stored_bytes(&after.storage), Some(730));
        assert_eq!(read(&reads, &cache).await, without);
    })
    .await;
}

#[tokio::test]
async fn a_new_month_is_not_answered_from_the_last_ones_figures() {
    with_app(|_router, ctx| async move {
        write(&ctx.db, ROWS).await;
        let reads = dashboard_reads(&ctx).expect("stored");
        let cache = memory_cache();
        read(&reads, &cache).await;
        // 23:00 UTC of 31 December is the first of January in Budapest.
        let january = StatisticsWindow::at(at("2026-12-31T23:00:00Z")).expect("a window");
        let statistics = dashboard::post_statistics(&reads, &cache, &january)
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
async fn a_new_day_is_not_answered_from_the_day_befores_figures() {
    with_app(|_router, ctx| async move {
        for rows in [ROWS, DAYS] {
            write(&ctx.db, rows).await;
        }
        // The last second of 27 December in Budapest and the first of the
        // 28th. The reads of the 21st are of the last 7 days on the 27th and
        // no longer on the day after, the edit of the 21st stays, and Monday
        // the 28th is a missing day on both.
        let reads = dashboard_reads(&ctx).expect("stored");
        let cache = memory_cache();
        for (now, posts, first) in [
            ("2026-12-27T22:59:59Z", 2, "2026-12-27"),
            ("2026-12-27T23:00:00Z", 0, "2026-12-28"),
        ] {
            let now = at(now);
            let periods = ReadPeriods::at(now).expect("the periods");
            let read = dashboard::most_read_posts(&reads, &cache, periods)
                .await
                .expect("the posts");
            assert_eq!(read.short.len(), posts, "{now}");
            let days = CoverageDays::at(now).expect("the days");
            let coverage = dashboard::canteen_coverage(&reads, &cache, days)
                .await
                .expect("the coverage");
            assert_eq!(coverage.first.to_string(), first);
        }
        // The 90 days that hold the edit end with 20 March 2027.
        for (now, people) in [("2027-03-20T22:59:59Z", 1), ("2027-03-20T23:00:00Z", 0)] {
            let periods = EditPeriods::at(at(now)).expect("the periods");
            let edits = dashboard::edits_per_user(&reads, &cache, periods)
                .await
                .expect("the edits");
            assert_eq!(edits.rows.len(), people, "{now}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_insert_has_its_expiry_and_a_cache_that_fails_is_a_miss() {
    with_app(|_router, ctx| async move {
        for rows in [ROWS, DAYS] {
            write(&ctx.db, rows).await;
        }
        let reads = dashboard_reads(&ctx).expect("stored");
        let expected = read(&reads, &null_cache()).await;
        let periods = ReadPeriods::at(at(NOW)).expect("the periods");
        let inserts = [
            window().cache_key(),
            WAITING_DRAFTS_KEY.to_owned(),
            CoverageDays::at(at(NOW)).expect("the days").cache_key(),
            periods.cache_key(Resource::Post),
            periods.cache_key(Resource::Page),
            EditPeriods::at(at(NOW)).expect("the periods").cache_key(),
            MEDIA_STORAGE_KEY.to_owned(),
        ]
        .map(|key| (key, Some(CACHE_TTL)));
        let driver = Recording::default();
        let cache = Cache::new(Box::new(driver.clone()));
        assert_eq!(read(&reads, &cache).await, expected);
        assert_eq!(driver.inserts(), inserts);

        let failing = Recording::failing();
        let cache = Cache::new(Box::new(failing.clone()));
        let (log, guard) = Log::capture();
        assert_eq!(read(&reads, &cache).await, expected);
        drop(guard);
        let lines = log.take();
        let misses: Vec<_> = lines
            .iter()
            .filter(|(text, _)| text.contains("could not read a dashboard section"))
            .collect();
        // One before the turn and one after it.
        assert_eq!(misses.len(), 14, "two warnings for each section: {lines:?}");
        for (text, line) in misses {
            assert_eq!(line["level"], "WARN", "{text}");
        }
        // Whoever reads the log learns nothing of the values: not who edits.
        for (text, line) in &lines {
            assert!(!line.to_string().contains("Minta"), "{text}");
        }
        assert_eq!(failing.inserts(), inserts);
    })
    .await;
}

#[tokio::test]
async fn a_failed_read_is_an_error_and_is_not_cached() {
    with_app(|_router, ctx| async move {
        for rows in [ROWS, SCANS, DAYS] {
            write(&ctx.db, rows).await;
        }
        let reads = dashboard_reads(&ctx).expect("stored");
        let filled = read(&reads, &null_cache()).await;
        for (table, sections) in [
            ("posts", &["statistics", "drafts", "posts"][..]),
            ("canteen_days", &["coverage"]),
            ("public_read_counts", &["posts", "pages"]),
            ("activity_log", &["edits"]),
            ("media_storage_scans", &["storage"]),
        ] {
            // With the table away, exactly the sections that need it fail,
            // whatever the others have put into the cache.
            let cache = memory_cache();
            write(&ctx.db, &format!("ALTER TABLE {table} RENAME TO away")).await;
            assert_eq!(failed(&reads, &cache).await, sections, "{table}");
            write(&ctx.db, &format!("ALTER TABLE away RENAME TO {table}")).await;
            // The error was not kept: the same cache answers the figures.
            assert_eq!(read(&reads, &cache).await, filled, "{table}");
        }
    })
    .await;
}
