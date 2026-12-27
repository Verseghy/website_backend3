//! The dashboard's most-read posts and pages at the model level (ADR 0019 §6,
//! public-api.md §15; parity NEW-12, NEW-13): which stored counts reach the
//! two lists, and in which order.
//!
//! **Which records.** Those that the public website shows now. The counts of
//! any other id stay in the table and out of the lists: a draft, a hidden page,
//! a record in the trash, and an id that no record has any more. Each stands
//! here with more reads than anything else, so that one that got in would be
//! first.
//!
//! **Which days.** The last 7 and the last 30 days in Budapest, today included.
//! Now is 26 December 2026: from 20 December, and from 27 November.
//!
//! Every title is invented.

use backend3::{
    controllers::admin::dashboard::dashboard_reads,
    domain::{
        dashboard::{LARGEST_READS, MostRead, RecordReads, days::ReadPeriods},
        read_count::Resource,
    },
    models::dashboard,
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection};

use crate::support::{caches::null_cache, with_app};

/// Runs `sql`.
async fn write(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Adds a published post with this id and title.
async fn post(db: &DatabaseConnection, id: i64, title: &str) {
    write(
        db,
        &format!(
            "INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
             preview_token) VALUES ({id}, '{title}', '2026-10-23 22:00+00', '#123456', true, 1, \
             'index/a.jpg', 't{id}')"
        ),
    )
    .await;
}

/// Adds the author of every post.
async fn author(db: &DatabaseConnection) {
    write(db, "INSERT INTO authors (id, name) VALUES (1, 'Próba')").await;
}

/// Adds the reads of one record on the Budapest day `day`.
async fn reads(db: &DatabaseConnection, day: &str, resource: &str, id: i64, count: i64) {
    write(
        db,
        &format!(
            "INSERT INTO public_read_counts (day, resource, resource_id, reads) \
             VALUES (TIMESTAMP '{day}' AT TIME ZONE 'Europe/Budapest', '{resource}', {id}, {count})"
        ),
    )
    .await;
}

/// The lists of `resource` on 26 December 2026.
async fn most_read(ctx: &AppContext, resource: Resource) -> MostRead {
    let now = "2026-12-26T09:00:00Z".parse().expect("an instant");
    let periods = ReadPeriods::at(now).expect("the periods");
    let reads = dashboard_reads(ctx).expect("stored");
    match resource {
        Resource::Post => dashboard::most_read_posts(&reads, &null_cache(), periods).await,
        Resource::Page => dashboard::most_read_pages(&reads, &null_cache(), periods).await,
    }
    .expect("the lists")
}

/// The ids and the reads of a list.
fn listed(records: &[RecordReads]) -> Vec<(i64, i64)> {
    records
        .iter()
        .map(|record| (record.id, record.reads))
        .collect()
}

#[tokio::test]
async fn the_reads_of_the_days_are_added_up_for_each_post() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(
            most_read(&ctx, Resource::Post).await,
            MostRead::default(),
            "nothing was read"
        );
        author(db).await;
        for id in 1..=5 {
            post(db, id, &format!("Hír {id}")).await;
        }
        for (day, id, count) in [
            // Today and the first of the 7 days; the day before it is of the
            // 30 only.
            ("2026-12-26", 1, 1),
            ("2026-12-20", 1, 10),
            ("2026-12-19", 1, 100),
            // The first of the 30 days, and the day before it, of none.
            ("2026-11-27", 2, 1),
            ("2026-11-26", 3, 1000),
            // Tomorrow, which no clock that is right has counted.
            ("2026-12-27", 4, 1000),
        ] {
            reads(db, day, "post", id, count).await;
        }
        // The page with the id of a post that nobody read.
        reads(db, "2026-12-26", "page", 5, 1000).await;
        let posts = most_read(&ctx, Resource::Post).await;
        assert_eq!(listed(&posts.short), [(1, 11)]);
        assert_eq!(listed(&posts.long), [(1, 111), (2, 1)]);
        assert_eq!(posts.short[0].title, "Hír 1");
        assert_eq!(most_read(&ctx, Resource::Page).await, MostRead::default());
    })
    .await;
}

#[tokio::test]
async fn a_post_that_the_website_does_not_show_is_left_out_without_a_hole() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db).await;
        for (id, title) in [(1, "Látható"), (2, "Piszkozat"), (3, "Lomtárban")] {
            post(db, id, title).await;
            reads(db, "2026-12-26", "post", id, id * 10).await;
        }
        // An id whose post was deleted for good.
        reads(db, "2026-12-26", "post", 4, 40).await;
        write(
            db,
            "UPDATE posts SET published = false WHERE id = 2; \
             UPDATE posts SET deleted_at = '2026-12-26 08:00+00' WHERE id = 3",
        )
        .await;
        let posts = most_read(&ctx, Resource::Post).await;
        for list in [&posts.short, &posts.long] {
            assert_eq!(listed(list), [(1, 10)]);
        }
        // Back on the website, its reads are there again.
        write(db, "UPDATE posts SET published = true WHERE id = 2").await;
        assert_eq!(
            listed(&most_read(&ctx, Resource::Post).await.short),
            [(2, 20), (1, 10)]
        );
    })
    .await;
}

#[tokio::test]
async fn the_pages_have_lists_of_their_own_without_the_hidden_ones() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        write(
            db,
            "INSERT INTO pages (id, title, slug, published, deleted_at) VALUES \
             (1, 'Rólunk', 'rolunk', true, NULL), \
             (2, 'Rejtett', 'rejtett', false, NULL), \
             (3, 'Lomtárban', 'lomtarban', true, '2026-12-26 08:00+00'), \
             (4, 'Felvételi', 'felveteli', true, NULL)",
        )
        .await;
        for (id, count) in [(1, 5), (2, 50), (3, 60), (4, 7), (9, 70)] {
            reads(db, "2026-12-01", "page", id, count).await;
        }
        reads(db, "2026-12-26", "page", 1, 1).await;
        let pages = most_read(&ctx, Resource::Page).await;
        assert_eq!(listed(&pages.short), [(1, 1)]);
        assert_eq!(listed(&pages.long), [(4, 7), (1, 6)]);
        assert_eq!(pages.long[0].title, "Felvételi");
        assert_eq!(most_read(&ctx, Resource::Post).await, MostRead::default());
    })
    .await;
}

#[tokio::test]
async fn ten_are_named_and_a_tie_goes_by_title_and_then_by_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db).await;
        // The ids run against the order. The Hungarian alphabet puts „Cs”
        // after every other „C” and „Ö” after „O”; two posts share a title.
        let titles = [
            "Zebra", "Zebra", "Ö", "Csiga", "Cz", "Alma", "O", "Dió", "Eper", "Fa", "Gomb", "Hal",
        ];
        for (id, title) in (1..).zip(titles) {
            post(db, id, title).await;
            reads(db, "2026-12-26", "post", id, 3).await;
        }
        post(db, 13, "Zárójelben").await;
        reads(db, "2026-12-26", "post", 13, 4).await;
        let posts = most_read(&ctx, Resource::Post).await;
        let ids: Vec<i64> = posts.short.iter().map(|record| record.id).collect();
        assert_eq!(ids, [13, 6, 5, 4, 8, 9, 10, 11, 12, 7]);
        assert_eq!(posts.long, posts.short);
        write(db, "UPDATE posts SET published = false WHERE id > 5").await;
        let posts = most_read(&ctx, Resource::Post).await;
        let ids: Vec<i64> = posts.short.iter().map(|record| record.id).collect();
        assert_eq!(ids, [5, 4, 3, 1, 2]);
    })
    .await;
}

#[tokio::test]
async fn a_sum_that_a_browser_cannot_hold_is_shown_as_the_largest_it_can() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        author(db).await;
        for (id, title) in [(1, "Kettő"), (2, "Egy")] {
            post(db, id, title).await;
        }
        // The sum of the first is beyond a bigint, the second one above what
        // JSON's reader keeps; the order is still that of the sums.
        reads(db, "2026-12-26", "post", 1, i64::MAX).await;
        reads(db, "2026-12-25", "post", 1, i64::MAX).await;
        reads(db, "2026-12-26", "post", 2, LARGEST_READS + 1).await;
        let posts = most_read(&ctx, Resource::Post).await;
        assert_eq!(
            listed(&posts.short),
            [(1, LARGEST_READS), (2, LARGEST_READS)]
        );
    })
    .await;
}
