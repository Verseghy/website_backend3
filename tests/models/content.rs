//! `models::content::rebuild_post_search_text`, the recompute of every post's
//! search text (ADR 0020 §2), and its step for one post,
//! `refresh_post_search_text`: the rebuild rewrites only the rows whose
//! `content_text` is not what `html_to_search_text` makes of their body,
//! trashed posts included, gives a post without a body the empty text, reads
//! in batches by id that hold at most so many posts and, past their first
//! post, so many bytes, touches no other column, writes no revision or
//! activity entry, and a second run rewrites nothing. A rewrite compares the
//! body in its own `UPDATE`, so a save that changed the body after the read,
//! also one that the rewrite waited for, keeps the search text that it
//! stored. The write service itself is covered by the unit tests of
//! `src/models/content.rs` and by `tests/requests/admin_posts_content.rs`.
//! Every post is invented.

use std::num::NonZeroU64;

use backend3::models::content::{
    SearchTextBatches, SearchTextRebuild, SearchTextStep, rebuild_post_search_text,
    refresh_post_search_text,
};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait};

use crate::support::{
    concurrent::{commit_once_one_waits, with_second_pool},
    with_app,
};

/// The task's batches.
const TASK: SearchTextBatches = SearchTextBatches::TASK;

/// Batches of at most `rows` posts and, past their first post, `bytes`
/// bytes.
fn batches(rows: u64, bytes: u64) -> SearchTextBatches {
    SearchTextBatches {
        rows: NonZeroU64::new(rows).expect("positive"),
        bytes,
    }
}

/// Runs `sql`, panicking with it on an error.
async fn execute(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Every post as `id|content_text|kept`, by id, where `kept` says that its
/// `updated_at` is still the one that the test wrote.
async fn rows(db: &DatabaseConnection) -> Vec<String> {
    let sql = "SELECT concat_ws('|', id, content_text, CASE WHEN updated_at = \
               '2026-12-01 08:00+00' THEN 'kept' ELSE 'changed' END) FROM posts ORDER BY id";
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index::<String>(0).expect("text"))
        .collect()
}

/// The number of revisions and activity entries.
async fn history_rows(db: &DatabaseConnection) -> i64 {
    let sql = "SELECT (SELECT count(*) FROM revisions) + (SELECT count(*) FROM activity_log)";
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// Inserts post `id` with `content` (SQL: a quoted text or `NULL`) and
/// `content_text`, last saved at the instant that [`rows`] calls kept.
async fn post(db: &DatabaseConnection, id: i64, content: &str, content_text: &str) {
    execute(
        db,
        &format!(
            "INSERT INTO posts (id, title, color, preview_token, content, content_text, \
             updated_at) VALUES ({id}, 'Hír', '#123456', 'token-{id}', {content}, \
             '{content_text}', '2026-12-01 08:00+00')"
        ),
    )
    .await;
}

#[tokio::test]
async fn the_rebuild_rewrites_only_stale_search_texts_and_nothing_else() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // 1 is in step; 2 holds an old copy; 3 has no body but a text; 4 is in
        // the trash with an old copy; 5 holds markup that an old function
        // would have kept.
        execute(
            db,
            "INSERT INTO posts (id, title, color, preview_token, content, content_text, \
             deleted_at, updated_at) VALUES \
             (1, 'Egy', '#123456', 'egy', '<p>Rendben</p>', 'Rendben', NULL, '2026-12-01 08:00+00'), \
             (2, 'Kettő', '#123456', 'ketto', '<h2>Cím</h2><p>Első&nbsp;sor</p>', 'régi', NULL, \
              '2026-12-01 08:00+00'), \
             (3, 'Három', '#123456', 'harom', NULL, 'maradék', NULL, '2026-12-01 08:00+00'), \
             (4, 'Négy', '#123456', 'negy', '<p>Lomtár</p>', '', '2026-12-02 08:00+00', \
              '2026-12-01 08:00+00'), \
             (5, 'Öt', '#123456', 'ot', '<p><a href=\"/x\">Link</a> szöveg</p>', \
              '<a href=\"/x\">Link</a> szöveg', NULL, '2026-12-01 08:00+00')",
        )
        .await;
        let history = history_rows(db).await;

        let done = rebuild_post_search_text(db, TASK)
            .await
            .expect("the rebuild");
        assert_eq!(
            done,
            SearchTextRebuild {
                batches: 1,
                posts: 5,
                rewritten: 4,
                skipped: 0,
            }
        );
        assert_eq!(
            rows(db).await,
            [
                "1|Rendben|kept",
                "2|Cím Első sor|kept",
                "3||kept",
                "4|Lomtár|kept",
                "5|Link szöveg|kept",
            ]
        );
        assert_eq!(history_rows(db).await, history);

        // Idempotent: a second run reads them all and rewrites none.
        let again = rebuild_post_search_text(db, TASK).await.expect("again");
        assert_eq!(
            again,
            SearchTextRebuild {
                batches: 1,
                posts: 5,
                ..SearchTextRebuild::default()
            }
        );
    })
    .await;
}

#[tokio::test]
async fn the_rebuild_reads_every_batch_and_an_empty_table() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(
            rebuild_post_search_text(db, TASK).await.expect("no posts"),
            SearchTextRebuild::default()
        );
        // Two batches and a part, with gaps in the ids.
        let total = 2 * TASK.rows.get() + 7;
        execute(
            db,
            &format!(
                "INSERT INTO posts (id, title, color, preview_token, content) \
                 SELECT 3 * n, 'Hír', '#123456', 'token-' || n, '<p>Hír ' || n || '</p>' \
                 FROM generate_series(1, {total}) AS n"
            ),
        )
        .await;
        let done = rebuild_post_search_text(db, TASK)
            .await
            .expect("the rebuild");
        assert_eq!(
            done,
            SearchTextRebuild {
                batches: 3,
                posts: total,
                rewritten: total,
                skipped: 0,
            }
        );
        let stale = "SELECT count(*) FROM posts WHERE content_text <> 'Hír ' || (id / 3)";
        let left: i64 = db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, stale))
            .await
            .expect(stale)
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
        assert_eq!(left, 0);
    })
    .await;
}

#[tokio::test]
async fn a_batch_holds_at_most_its_bytes_and_always_one_post() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Six bodies of 1000 bytes each, without a search text yet: their
        // text is the 993 letters, so afterwards each post holds 1993 bytes.
        let letters = "a".repeat(993);
        for id in 1..=6 {
            post(db, id, &format!("'<p>{letters}</p>'"), "").await;
        }
        let read = |batches: u64, rewritten: u64| SearchTextRebuild {
            batches,
            posts: 6,
            rewritten,
            skipped: 0,
        };
        // 2000 bytes fit 2500, 3000 do not: two posts a batch.
        let done = rebuild_post_search_text(db, batches(100, 2500))
            .await
            .expect("the rebuild");
        assert_eq!(done, read(3, 6));
        assert!(
            rows(db)
                .await
                .iter()
                .all(|row| row.ends_with(&format!("|{letters}|kept")))
        );
        // With their texts, one post a batch; nothing to rewrite.
        let again = rebuild_post_search_text(db, batches(100, 2500))
            .await
            .expect("again");
        assert_eq!(again, read(6, 0));
        // A post over the budget is still read, alone.
        let alone = rebuild_post_search_text(db, batches(100, 10))
            .await
            .expect("alone");
        assert_eq!(alone, read(6, 0));
        // The row limit holds whatever the bytes.
        let by_rows = rebuild_post_search_text(db, batches(4, u64::MAX))
            .await
            .expect("by rows");
        assert_eq!(by_rows, read(2, 0));
    })
    .await;
}

#[tokio::test]
async fn a_rewrite_sets_the_text_only_while_the_body_is_the_one_read() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        post(db, 1, "'<p>Első&nbsp;hír</p>'", "régi").await;
        post(db, 2, "NULL", "maradék").await;
        post(db, 3, "'<p>Új szöveg</p>'", "régi").await;
        post(db, 4, "'<p>Rendben</p>'", "Rendben").await;
        let history = history_rows(db).await;

        // In step: nothing to write.
        let step = refresh_post_search_text(db, 4, Some("<p>Rendben</p>"), "Rendben").await;
        assert_eq!(step.expect("in step"), SearchTextStep::InStep);
        // A stale text of the body that was read, and of no body.
        let step = refresh_post_search_text(db, 1, Some("<p>Első&nbsp;hír</p>"), "régi").await;
        assert_eq!(step.expect("rewritten"), SearchTextStep::Rewritten);
        let step = refresh_post_search_text(db, 2, None, "maradék").await;
        assert_eq!(step.expect("rewritten"), SearchTextStep::Rewritten);
        // A body that a save changed after the read, from one body to another
        // and from none to one: the save's text stays.
        let step = refresh_post_search_text(db, 3, Some("<p>Régi szöveg</p>"), "régi").await;
        assert_eq!(step.expect("skipped"), SearchTextStep::Skipped);
        let step = refresh_post_search_text(db, 3, None, "régi").await;
        assert_eq!(step.expect("skipped"), SearchTextStep::Skipped);
        // A post that is gone.
        let step = refresh_post_search_text(db, 9, Some("<p>x</p>"), "").await;
        assert_eq!(step.expect("skipped"), SearchTextStep::Skipped);

        assert_eq!(
            rows(db).await,
            [
                "1|Első hír|kept",
                "2||kept",
                "3|régi|kept",
                "4|Rendben|kept"
            ]
        );
        assert_eq!(history_rows(db).await, history);
    })
    .await;
}

#[tokio::test]
async fn a_save_that_the_rewrite_waits_for_keeps_its_search_text() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        post(db, 1, "'<p>Régi szöveg</p>'", "elavult").await;
        // A save of a new body, with the search text that it stores, holds
        // the row while the rewrite of the old body's text comes.
        let save = db.begin().await.expect("begin the save");
        execute(
            &save,
            "UPDATE posts SET content = '<p>Új szöveg</p>', content_text = 'Új szöveg' \
             WHERE id = 1",
        )
        .await;
        with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| async move {
            let (step, ()) = tokio::join!(
                refresh_post_search_text(&pool, 1, Some("<p>Régi szöveg</p>"), "elavult"),
                commit_once_one_waits(db, save)
            );
            // The rewrite waited for the save, then found another body.
            assert_eq!(step.expect("the rewrite"), SearchTextStep::Skipped);
        })
        .await;
        assert_eq!(rows(db).await, ["1|Új szöveg|kept"]);
    })
    .await;
}
