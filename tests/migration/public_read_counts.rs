//! The `public_read_counts` migration (ADR 0019 §6, ADR 0010, ADR 0041; parity
//! NEW-13): its columns, the Budapest midnight check, the two resources, the
//! positive count, one row per record and day, and rows that outlive their
//! record.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the constraints are in the schema snapshot
//! too.

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};

use crate::support::with_app;

/// The text in the first column of each row that `sql` returns.
async fn texts(db: &DatabaseConnection, sql: &str) -> Vec<String> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index(0).expect("text"))
        .collect()
}

/// Inserts one row with the values `values`, in the order of the columns.
async fn insert(db: &DatabaseConnection, values: &str) -> Result<(), String> {
    db.execute_unprepared(&format!(
        "INSERT INTO public_read_counts (day, resource, resource_id, reads) VALUES ({values})"
    ))
    .await
    .map(|_| ())
    .map_err(|error| error.to_string())
}

/// Checks that PostgreSQL refuses the row `values` and names `constraint`.
async fn assert_refused(db: &DatabaseConnection, values: &str, constraint: &str) {
    let error = insert(db, values)
        .await
        .expect_err(&format!("refused by {constraint}: {values}"));
    assert!(
        error.contains(constraint),
        "expected {constraint}, got: {error}"
    );
}

#[tokio::test]
async fn the_table_has_exactly_the_planned_columns_and_no_foreign_key() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = 'public_read_counts' \
                 ORDER BY ordinal_position",
            )
            .await,
            [
                "day timestamp with time zone NO",
                "resource text NO",
                "resource_id bigint NO",
                "reads bigint NO",
            ]
        );
        // A permanent delete of a post or a page neither waits for the counts
        // nor removes them.
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT conname::text FROM pg_constraint \
                 WHERE contype = 'f' AND conrelid = 'public_read_counts'::regclass",
            )
            .await,
            Vec::<String>::new()
        );
    })
    .await;
}

#[tokio::test]
async fn a_day_is_a_budapest_midnight() {
    // ADR 0010 point 2; the same instants as `canteen_days.date`'s test.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for midnight in [
            // Winter (+01:00) and summer (+02:00).
            "'2026-01-14 23:00:00+00'",
            "'2026-07-14 22:00:00+00'",
            // The two days of 2026 on which the clocks change, later in the
            // night, and the days after them.
            "'2026-03-28 23:00:00+00'",
            "'2026-03-29 22:00:00+00'",
            "'2026-10-24 22:00:00+00'",
            "'2026-10-25 23:00:00+00'",
        ] {
            assert_eq!(
                insert(db, &format!("{midnight}, 'post', 1, 1")).await,
                Ok(()),
                "{midnight}"
            );
        }
        for other in [
            // UTC midnights.
            "'2026-02-15 00:00:00+00'",
            "'2026-08-15 00:00:00+00'",
            // The winter offset in summer, and the summer offset in winter.
            "'2026-08-14 23:00:00+00'",
            "'2026-02-14 22:00:00+00'",
            "'2026-02-14 23:00:00.000001+00'",
        ] {
            assert_refused(
                db,
                &format!("{other}, 'post', 1, 1"),
                "public_read_counts_day_budapest_midnight",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_row_is_one_known_kind_of_record_on_one_day_with_at_least_one_read() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let day = "'2027-01-14 23:00:00+00'";
        // A post and a page with one id are two records, and neither has to
        // exist.
        for row in ["'post', 7, 1", "'page', 7, 9223372036854775807"] {
            assert_eq!(insert(db, &format!("{day}, {row}")).await, Ok(()), "{row}");
        }
        assert_refused(
            db,
            &format!("{day}, 'post', 7, 2"),
            "public_read_counts_pkey",
        )
        .await;
        for resource in ["'label'", "'Post'", "''"] {
            assert_refused(
                db,
                &format!("{day}, {resource}, 7, 1"),
                "public_read_counts_resource_known",
            )
            .await;
        }
        for reads in ["0", "-1"] {
            assert_refused(
                db,
                &format!("{day}, 'post', 8, {reads}"),
                "public_read_counts_reads_positive",
            )
            .await;
        }
        for row in [
            "NULL, 'post', 9, 1".to_owned(),
            format!("{day}, NULL, 9, 1"),
            format!("{day}, 'post', NULL, 1"),
            format!("{day}, 'post', 9, NULL"),
        ] {
            assert_refused(db, &row, "null value").await;
        }
    })
    .await;
}
