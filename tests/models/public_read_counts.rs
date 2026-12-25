//! `models::public_read_counts`: the additive write of the public read counts
//! (ADR 0019 §6, public-api.md §15, parity NEW-13).
//!
//! - Several processes, each with counts of its own, add to the same rows,
//!   one after the other and at the same time.
//! - Two days in one flush are two rows, and a second flush adds.
//! - A flush that the database refuses, that finds no connection or no table,
//!   or that waits too long for a lock, keeps its counts, and the next one
//!   writes them with the newer ones.
//! - More counts than one statement takes go in several.
//! - `App::truncate` empties the table.

use std::time::Duration;

use backend3::{
    app::App,
    domain::{database_failure::FailureKind, read_count::Resource},
    models::public_read_counts::{
        BATCH_KEYS, FlushFailure, FlushLimits, Flushed, NotWritten, ReadCounts,
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::Hooks;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait};

use crate::support::{
    read_counts::{another_pool, count_rows, generous},
    with_app,
};

fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect("an instant")
}

/// Counts `reads` reads of one record at `now`.
fn count(counts: &ReadCounts, now: &str, resource: Resource, id: i64, reads: usize) {
    for _ in 0..reads {
        counts.count_read(instant(now), resource, id);
    }
}

/// Checks that the flush of `counts` on `db` fails with `failure` and that
/// `reads` reads wait on.
async fn assert_fails(
    counts: &ReadCounts,
    db: &DatabaseConnection,
    limits: FlushLimits,
    reads: i64,
    is_expected: impl Fn(&FlushFailure) -> bool,
) {
    let NotWritten {
        failure,
        reads: back,
    } = counts
        .flush(db, limits)
        .await
        .expect_err("the flush cannot write");
    assert!(is_expected(&failure), "{failure:?}");
    assert_eq!(back, reads, "{failure:?}");
}

/// Whether `failure` is the server's error `code`.
fn is_sqlstate(failure: &FlushFailure, code: &str) -> bool {
    matches!(failure, FlushFailure::Database(failure)
        if failure.kind == FailureKind::ServerError
            && failure.sqlstate.as_ref().is_some_and(|found| found.as_str() == code))
}

#[tokio::test]
async fn two_processes_two_days_and_a_second_flush_add_up() {
    with_app(|_router, ctx| async move {
        let (one, two) = (ReadCounts::default(), ReadCounts::default());
        // The last second of 2027-01-14 in Budapest and the first of the
        // next day: one flush, two days.
        let (before, after) = ("2027-01-14T22:59:59Z", "2027-01-14T23:00:00Z");
        count(&one, before, Resource::Post, 7, 2);
        count(&one, after, Resource::Post, 7, 3);
        count(&one, after, Resource::Page, 7, 1);
        count(&two, after, Resource::Post, 7, 10);
        count(&two, after, Resource::Post, 8, 1);
        assert_eq!(
            one.flush(&ctx.db, generous()).await,
            Ok(Flushed {
                keys: 3,
                reads: 6,
                left_out: 0
            })
        );
        assert_eq!(
            two.flush(&ctx.db, generous()).await.map(|it| it.reads),
            Ok(11)
        );
        assert_eq!(
            count_rows(&ctx.db).await,
            [
                "2027-01-14 post 7 2",
                "2027-01-15 page 7 1",
                "2027-01-15 post 7 13",
                "2027-01-15 post 8 1",
            ]
        );
        // What was written is gone from memory, and the next flush adds.
        assert_eq!(one.flush(&ctx.db, generous()).await, Ok(Flushed::default()));
        count(&one, after, Resource::Post, 7, 1);
        assert_eq!(
            one.flush(&ctx.db, generous()).await.map(|it| it.keys),
            Ok(1)
        );
        assert_eq!(count_rows(&ctx.db).await[2], "2027-01-15 post 7 14");
    })
    .await;
}

#[tokio::test]
async fn processes_that_flush_at_the_same_time_neither_deadlock_nor_lose_a_read() {
    with_app(|_router, ctx| async move {
        let other = another_pool(&ctx, "-c application_name=another").await;
        let (one, two) = (ReadCounts::default(), ReadCounts::default());
        let now = "2027-01-15T12:00:00Z";
        for round in 1..=20 {
            // The same 200 records, counted in opposite orders.
            for id in 1..=200 {
                count(&one, now, Resource::Post, id, 1);
                count(&two, now, Resource::Post, 201 - id, 1);
            }
            let (first, second) = tokio::join!(
                one.flush(&ctx.db, generous()),
                two.flush(&other, generous())
            );
            assert_eq!(first.map(|it| it.reads), Ok(200), "round {round}");
            assert_eq!(second.map(|it| it.reads), Ok(200), "round {round}");
        }
        let rows = count_rows(&ctx.db).await;
        assert_eq!(rows.len(), 200);
        assert!(rows.iter().all(|row| row.ends_with(" 40")), "{rows:?}");
        other.close().await.expect("close the other pool");
    })
    .await;
}

#[tokio::test]
async fn more_counts_than_one_statement_takes_are_written_in_batches() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::default();
        let start = instant("2027-01-15T12:00:00Z");
        let keys = 2 * BATCH_KEYS + 1;
        for key in 0..keys {
            let key = i64::try_from(key).expect("a small number");
            // Three days, so that the batches cross them.
            counts.count_read(
                start + TimeDelta::days(key % 3),
                Resource::Post,
                1 + key / 3,
            );
        }
        assert_eq!(
            counts.flush(&ctx.db, generous()).await,
            Ok(Flushed {
                keys,
                reads: i64::try_from(keys).expect("a small number"),
                left_out: 0
            })
        );
        assert_eq!(count_rows(&ctx.db).await.len(), keys);
    })
    .await;
}

#[tokio::test]
async fn a_full_memory_says_how_many_reads_it_left_out_once() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::with_room(1);
        let now = "2027-01-15T12:00:00Z";
        count(&counts, now, Resource::Post, 1, 2);
        count(&counts, now, Resource::Post, 2, 3);
        assert_eq!(
            counts.flush(&ctx.db, generous()).await,
            Ok(Flushed {
                keys: 1,
                reads: 2,
                left_out: 3
            })
        );
        assert_eq!(
            counts.flush(&ctx.db, generous()).await,
            Ok(Flushed::default())
        );
    })
    .await;
}

#[tokio::test]
async fn a_refused_flush_keeps_its_counts_for_the_next_one() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::default();
        let now = "2027-01-15T12:00:00Z";
        count(&counts, now, Resource::Post, 7, 2);

        // A database that takes no writes, as in the reverse move of the
        // cut-over (ADR 0003).
        let read_only = another_pool(&ctx, "-c default_transaction_read_only=on").await;
        assert_fails(&counts, &read_only, generous(), 2, |failure| {
            is_sqlstate(failure, "25006")
        })
        .await;
        read_only.close().await.expect("close the read-only pool");

        // A database that an older image migrated.
        count(&counts, now, Resource::Page, 1, 1);
        ctx.db
            .execute_unprepared("ALTER TABLE public_read_counts RENAME TO elsewhere")
            .await
            .expect("move the table away");
        assert_fails(&counts, &ctx.db, generous(), 3, |failure| {
            is_sqlstate(failure, "42P01")
        })
        .await;
        ctx.db
            .execute_unprepared("ALTER TABLE elsewhere RENAME TO public_read_counts")
            .await
            .expect("bring the table back");
        assert_eq!(count_rows(&ctx.db).await, Vec::<String>::new());

        // The old counts arrive with a newer one.
        count(&counts, now, Resource::Post, 7, 1);
        assert_eq!(
            counts.flush(&ctx.db, generous()).await.map(|it| it.reads),
            Ok(4)
        );
        assert_eq!(
            count_rows(&ctx.db).await,
            ["2027-01-15 page 1 1", "2027-01-15 post 7 3"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_flush_without_a_free_connection_gives_up_and_keeps_its_counts() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::default();
        count(&counts, "2027-01-15T12:00:00Z", Resource::Post, 7, 1);
        // The whole pool of the test configuration.
        let first = ctx.db.begin().await.expect("a connection");
        let second = ctx.db.begin().await.expect("the other connection");
        let short = FlushLimits {
            connection: Duration::from_millis(50),
            ..generous()
        };
        assert_fails(&counts, &ctx.db, short, 1, |failure| {
            *failure == FlushFailure::NoConnection
        })
        .await;
        first.rollback().await.expect("give it back");
        second.rollback().await.expect("give it back");
        assert_eq!(
            counts.flush(&ctx.db, generous()).await.map(|it| it.reads),
            Ok(1)
        );
    })
    .await;
}

#[tokio::test]
async fn a_flush_that_waits_too_long_for_a_lock_is_ended_by_the_server_or_by_itself() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::default();
        let now = "2027-01-15T12:00:00Z";
        count(&counts, now, Resource::Post, 7, 1);
        counts
            .flush(&ctx.db, generous())
            .await
            .expect("the first flush");

        // Another session holds the row, as another process's flush does for
        // a moment.
        let other = another_pool(&ctx, "-c application_name=another").await;
        let holder = other.begin().await.expect("begin");
        holder
            .execute_unprepared("UPDATE public_read_counts SET reads = reads + 100")
            .await
            .expect("hold the row");
        count(&counts, now, Resource::Post, 7, 1);

        // PostgreSQL cancels the statement (57014), so that the connection
        // is free again.
        let server_side = FlushLimits {
            statement: Duration::from_millis(50),
            ..generous()
        };
        assert_fails(&counts, &ctx.db, server_side, 1, |failure| {
            is_sqlstate(failure, "57014")
        })
        .await;
        // The flush's own limit, for a server that does not answer at all.
        let own_side = FlushLimits {
            statement: Duration::from_secs(2),
            whole: Duration::from_millis(300),
            ..generous()
        };
        assert_fails(&counts, &ctx.db, own_side, 1, |failure| {
            *failure == FlushFailure::TooSlow
        })
        .await;

        holder.commit().await.expect("release the row");
        other.close().await.expect("close the other pool");
        // Neither attempt added anything, and the read is not lost.
        assert_eq!(
            counts.flush(&ctx.db, generous()).await.map(|it| it.reads),
            Ok(1)
        );
        assert_eq!(count_rows(&ctx.db).await, ["2027-01-15 post 7 102"]);
        // The limit was the transaction's: the pool's sessions keep none.
        let timeout: String = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT current_setting('statement_timeout')",
            ))
            .await
            .expect("query")
            .expect("one row")
            .try_get_by_index(0)
            .expect("text");
        assert_eq!(timeout, "0");
    })
    .await;
}

#[tokio::test]
async fn a_flush_that_is_dropped_halfway_loses_nothing() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::default();
        let now = "2027-01-15T12:00:00Z";
        count(&counts, now, Resource::Post, 7, 2);
        let other = another_pool(&ctx, "-c application_name=another").await;
        let holder = other.begin().await.expect("begin");
        holder
            .execute_unprepared("LOCK TABLE public_read_counts IN ACCESS EXCLUSIVE MODE")
            .await
            .expect("hold the table");
        let limits = FlushLimits {
            statement: Duration::from_secs(1),
            ..generous()
        };
        let cut_off =
            tokio::time::timeout(Duration::from_millis(100), counts.flush(&ctx.db, limits)).await;
        assert!(cut_off.is_err(), "the flush cannot have ended: {cut_off:?}");
        holder.rollback().await.expect("release the table");
        other.close().await.expect("close the other pool");
        count(&counts, now, Resource::Post, 7, 1);
        assert_eq!(
            counts.flush(&ctx.db, generous()).await.map(|it| it.reads),
            Ok(3)
        );
        assert_eq!(count_rows(&ctx.db).await, ["2027-01-15 post 7 3"]);
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_counts() {
    with_app(|_router, ctx| async move {
        let counts = ReadCounts::default();
        count(&counts, "2027-01-15T12:00:00Z", Resource::Post, 7, 1);
        count(&counts, "2027-01-15T12:00:00Z", Resource::Page, 7, 1);
        counts.flush(&ctx.db, generous()).await.expect("flush");
        assert_eq!(count_rows(&ctx.db).await.len(), 2);
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(count_rows(&ctx.db).await, Vec::<String>::new());
    })
    .await;
}
