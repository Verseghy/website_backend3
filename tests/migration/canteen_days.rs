//! The `canteen_days` migration (ADR 0009, ADR 0010, ADR 0011, ADR 0018
//! §4.1; parity CAN-01, CAN-02): the column sets of the days and of their
//! dishes, the Budapest midnight check, one live day per date whatever the
//! offset a value is written with, the dish slots, and the references to
//! days, dishes and accounts. Every name is invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the indexes are in the schema snapshot too.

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

/// Runs `sql` and panics with its error when PostgreSQL refuses it.
async fn run(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Runs `sql`, expects PostgreSQL to refuse it, and checks that the refusal
/// names `constraint`.
async fn assert_refused(db: &DatabaseConnection, sql: &str, constraint: &str) {
    let error = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("refused by {constraint}: {sql}"));
    assert!(
        error.to_string().contains(constraint),
        "expected {constraint}, got: {error}"
    );
}

/// Inserts a day on 2026-09-01 (id 1) and three dishes, a soup (id 10), a
/// main dish (id 11) and a dessert (id 12).
async fn a_day_and_three_dishes(db: &DatabaseConnection) {
    run(
        db,
        "INSERT INTO canteen_days (id, date) VALUES (1, '2026-09-01 00:00:00+02'); \
         INSERT INTO dishes (id, name, course) VALUES \
         (10, 'Gulyásleves', 0), (11, 'Rántott sajt', 1), (12, 'Palacsinta', 2)",
    )
    .await;
}

#[tokio::test]
async fn the_tables_have_exactly_the_planned_columns() {
    with_app(|_router, ctx| async move {
        let columns = |table: &'static str| {
            let db = ctx.db.clone();
            async move {
                texts(
                    &db,
                    &format!(
                        "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                         FROM information_schema.columns WHERE table_name = '{table}' \
                         ORDER BY 1"
                    ),
                )
                .await
            }
        };
        assert_eq!(
            columns("canteen_days").await,
            [
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "date timestamp with time zone NO",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "id bigint NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
        // A join table: no id and no audit columns (ADR 0009 rule 5, ADR
        // 0011 §1).
        assert_eq!(
            columns("canteen_day_dishes").await,
            [
                "canteen_day_id bigint NO",
                "dish_id bigint NO",
                "position smallint NO",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_date_is_a_budapest_midnight() {
    // ADR 0010 point 2; the same instants as `posts.date`'s test.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for midnight in [
            // Winter (+01:00) and summer (+02:00).
            "'2026-01-14 23:00:00+00'",
            "'2026-07-14 22:00:00+00'",
            // The two days of 2026 on which the clocks change, later in the
            // night.
            "'2026-03-28 23:00:00+00'",
            "'2026-10-24 22:00:00+00'",
            // Another offset: the midnight that starts 2026-01-16.
            "'2026-01-16 12:45:00+13:45'",
        ] {
            run(
                db,
                &format!("INSERT INTO canteen_days (date) VALUES ({midnight})"),
            )
            .await;
        }
        for other in [
            // UTC midnights.
            "'2026-02-15 00:00:00+00'",
            "'2026-08-15 00:00:00+00'",
            // The winter offset in summer, and the summer offset in winter.
            "'2026-08-14 23:00:00+00'",
            "'2026-02-14 22:00:00+00'",
            "'2026-02-14 23:00:00.000001+00'",
            "'2026-02-14 22:59:59.999999+00'",
            "'2026-02-15 11:00:00+00'",
        ] {
            assert_refused(
                db,
                &format!("INSERT INTO canteen_days (date) VALUES ({other})"),
                "canteen_days_date_budapest_midnight",
            )
            .await;
        }
        // Every canteen day has a date.
        assert_refused(db, "INSERT INTO canteen_days (date) VALUES (NULL)", "date").await;
        assert_refused(db, "INSERT INTO canteen_days DEFAULT VALUES", "date").await;
    })
    .await;
}

#[tokio::test]
async fn a_second_live_day_of_a_date_is_refused_whatever_its_utc_offset() {
    // ADR 0018 §4.1: the index takes the Budapest date of the stored
    // midnight (ADR 0010 point 10), so the offset that a value is written
    // with changes nothing.
    // The explicit ids stay clear of the identity's, which the inserts
    // below take.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO canteen_days (id, date) VALUES \
             (101, '2026-09-01 00:00:00+02'), (102, '2026-12-14 00:00:00+01')",
        )
        .await;
        for same_day in [
            // 2026-09-01, summer time.
            "'2026-09-01 00:00:00+02'",
            "'2026-08-31 22:00:00+00'",
            "'2026-08-31 17:00:00-05'",
            "'2026-09-01 11:45:00+13:45'",
            // 2026-12-14, winter time.
            "'2026-12-14 00:00:00+01'",
            "'2026-12-13 23:00:00+00'",
            "'2026-12-13 18:00:00-05'",
            "'2026-12-14 12:45:00+13:45'",
        ] {
            assert_refused(
                db,
                &format!("INSERT INTO canteen_days (date) VALUES ({same_day})"),
                "canteen_days_live_date",
            )
            .await;
        }
        // An edit that moves a day onto another live day's date is refused
        // too.
        assert_refused(
            db,
            "UPDATE canteen_days SET date = '2026-08-31 22:00:00+00' WHERE id = 102",
            "canteen_days_live_date",
        )
        .await;
        // The days on either side are free.
        run(
            db,
            "INSERT INTO canteen_days (date) VALUES \
             ('2026-08-30 22:00:00+00'), ('2026-09-01 22:00:00+00')",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT ((date AT TIME ZONE 'Europe/Budapest')::date)::text \
                 FROM canteen_days ORDER BY date"
            )
            .await,
            ["2026-08-31", "2026-09-01", "2026-09-02", "2026-12-14"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_trashed_day_frees_its_date_and_is_not_restored_over_a_live_one() {
    // ADR 0011 §3: the index holds over the live rows only.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO canteen_days (id, date) VALUES (1, '2026-09-01 00:00:00+02'); \
             UPDATE canteen_days SET deleted_at = now() WHERE id = 1; \
             INSERT INTO canteen_days (id, date) VALUES (2, '2026-08-31 22:00:00+00'); \
             UPDATE canteen_days SET deleted_at = now() WHERE id = 2; \
             INSERT INTO canteen_days (id, date) VALUES (3, '2026-09-01 00:00:00+02')",
        )
        .await;
        assert_refused(
            db,
            "UPDATE canteen_days SET deleted_at = NULL WHERE id = 1",
            "canteen_days_live_date",
        )
        .await;
        assert_eq!(
            texts(
                db,
                "SELECT count(*)::text FROM canteen_days WHERE deleted_at IS NULL"
            )
            .await,
            ["1"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_day_holds_a_dish_once_in_one_of_three_slots() {
    // ADR 0018 §4.1: `position` 0 to 2, one dish per slot, a dish at most
    // once a day.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        a_day_and_three_dishes(db).await;
        for position in ["-1", "3", "32767"] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) \
                     VALUES (1, 10, {position})"
                ),
                "canteen_day_dishes_position_slot",
            )
            .await;
        }
        run(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 11, 0), (1, 10, 1)",
        )
        .await;
        // Slot 2 is free: only the dish is on the day already.
        assert_refused(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (1, 11, 2)",
            "canteen_day_dishes_pkey",
        )
        .await;
        // The dessert is not on the day: only its slot is taken.
        assert_refused(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (1, 12, 1)",
            "canteen_day_dishes_canteen_day_id_position_key",
        )
        .await;
        run(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (1, 12, 2)",
        )
        .await;
        for column in ["canteen_day_id", "dish_id", "position"] {
            let values = match column {
                "canteen_day_id" => "NULL, 12, 0",
                "dish_id" => "1, NULL, 0",
                _ => "1, 12, NULL",
            };
            assert_refused(
                db,
                &format!(
                    "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) \
                     VALUES ({values})"
                ),
                column,
            )
            .await;
        }
        // Another day has slots of its own and may hold the same dishes.
        run(
            db,
            "INSERT INTO canteen_days (id, date) VALUES (2, '2026-09-02 00:00:00+02'); \
             INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (2, 11, 0), (2, 10, 1)",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_purged_day_takes_its_links_and_a_used_dish_stays() {
    // ADR 0011 §6: a permanent delete of a day removes its links; ADR 0009,
    // "Constraints": a dish that a day uses, live or trashed, is never
    // deleted under it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        a_day_and_three_dishes(db).await;
        run(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
             (1, 10, 0), (1, 11, 1)",
        )
        .await;
        assert_refused(
            db,
            "DELETE FROM dishes WHERE id = 10",
            "canteen_day_dishes_dish_id_fkey",
        )
        .await;
        run(
            db,
            "UPDATE canteen_days SET deleted_at = now() WHERE id = 1",
        )
        .await;
        assert_refused(
            db,
            "DELETE FROM dishes WHERE id = 11",
            "canteen_day_dishes_dish_id_fkey",
        )
        .await;
        // A dish that no day uses goes.
        run(db, "DELETE FROM dishes WHERE id = 12").await;
        run(db, "DELETE FROM canteen_days WHERE id = 1").await;
        assert_eq!(
            texts(db, "SELECT count(*)::text FROM canteen_day_dishes").await,
            ["0"]
        );
        run(db, "DELETE FROM dishes").await;
        // A link names an existing day and an existing dish.
        run(
            db,
            "INSERT INTO dishes (id, name, course) VALUES (10, 'Gulyásleves', 0)",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (1, 10, 0)",
            "canteen_day_dishes_canteen_day_id_fkey",
        )
        .await;
        run(
            db,
            "INSERT INTO canteen_days (id, date) VALUES (2, '2026-09-02 00:00:00+02')",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (2, 99, 0)",
            "canteen_day_dishes_dish_id_fkey",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_audit_columns_reference_accounts_that_cannot_be_deleted() {
    // ADR 0011 §2, §6: ON DELETE RESTRICT, as the other entities' audit
    // columns.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        run(
            db,
            "INSERT INTO users (pid, name, email) \
             VALUES (gen_random_uuid(), 'Próba', 'menza@example.test')",
        )
        .await;
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("canteen_days_{column}_fkey");
            run(
                db,
                &format!(
                    "DELETE FROM canteen_days; \
                     INSERT INTO canteen_days (date, {column}) \
                     SELECT '2026-09-01 00:00:00+02', id FROM users"
                ),
            )
            .await;
            assert_refused(db, "DELETE FROM users", &constraint).await;
            assert_refused(
                db,
                &format!(
                    "INSERT INTO canteen_days (date, {column}) \
                     VALUES ('2026-09-02 00:00:00+02', -1)"
                ),
                &constraint,
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn every_reference_and_the_date_have_an_index() {
    // PostgreSQL does not index foreign keys by itself. `canteen_day_id`
    // leads the primary key and the slot key; `date` has the live-date
    // index and the range index of ADR 0009.
    with_app(|_router, ctx| async move {
        let indexes = |table: &'static str| {
            let db = ctx.db.clone();
            async move {
                texts(
                    &db,
                    &format!(
                        "SELECT indexname FROM pg_indexes WHERE tablename = '{table}' ORDER BY 1"
                    ),
                )
                .await
            }
        };
        assert_eq!(
            indexes("canteen_days").await,
            [
                "canteen_days_created_by_idx",
                "canteen_days_date_idx",
                "canteen_days_deleted_by_idx",
                "canteen_days_live_date",
                "canteen_days_pkey",
                "canteen_days_updated_by_idx",
            ]
        );
        assert_eq!(
            indexes("canteen_day_dishes").await,
            [
                "canteen_day_dishes_canteen_day_id_position_key",
                "canteen_day_dishes_dish_id_idx",
                "canteen_day_dishes_pkey",
            ]
        );
    })
    .await;
}
