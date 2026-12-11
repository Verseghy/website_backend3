//! The `events` migration (ADR 0009, ADR 0010, ADR 0011; parity EVT-01 to
//! EVT-03): the column set, the identity that takes legacy ids, titles that
//! may repeat, the end that is never before the start, the colour's form,
//! the calendar's index and the audit columns' references to `users`. Every
//! title is invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the indexes are in the schema snapshot.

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

/// The values of an event's other required columns, after its title: a
/// colour and a start and an end in that order, an hour apart.
const TIMES: &str = "'#1E88E5', '2026-09-01 06:00:00+00', '2026-09-01 07:00:00+00'";

#[tokio::test]
async fn the_table_has_exactly_the_planned_columns() {
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = 'events' ORDER BY 1",
            )
            .await,
            [
                "color text NO",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "description text YES",
                "ends_at timestamp with time zone NO",
                "id bigint NO",
                "starts_at timestamp with time zone NO",
                "title text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn legacy_ids_are_kept_and_titles_may_repeat_but_every_other_value_is_required() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // ADR 0009, primary-key rules 1 and 2: the importer inserts legacy
        // ids. No uniqueness rule covers event titles or times.
        db.execute_unprepared(&format!(
            "INSERT INTO events (id, title, color, starts_at, ends_at) \
             VALUES (42, 'Próbanap', {TIMES}), (7, 'Próbanap', {TIMES})"
        ))
        .await
        .expect("explicit ids and one event twice");
        assert_eq!(
            texts(db, "SELECT id::text FROM events ORDER BY events.id").await,
            ["7", "42"]
        );
        // The description and the audit columns may be empty.
        db.execute_unprepared(&format!(
            "INSERT INTO events (title, description, color, starts_at, ends_at) \
             VALUES ('Próbaest', NULL, {TIMES})"
        ))
        .await
        .expect("no description");
        for (column, sql) in [
            (
                "title",
                "INSERT INTO events (color, starts_at, ends_at) \
                 VALUES ('#1E88E5', now(), now())",
            ),
            (
                "color",
                "INSERT INTO events (title, starts_at, ends_at) VALUES ('Más', now(), now())",
            ),
            (
                "starts_at",
                "INSERT INTO events (title, color, ends_at) VALUES ('Más', '#1E88E5', now())",
            ),
            (
                "ends_at",
                "INSERT INTO events (title, color, starts_at) VALUES ('Más', '#1E88E5', now())",
            ),
        ] {
            assert_refused(db, sql, &format!("\"{column}\"")).await;
        }
    })
    .await;
}

#[tokio::test]
async fn an_event_never_ends_before_it_starts() {
    // ADR 0009, "Constraints": `CHECK (ends_at >= starts_at)`, compared as
    // instants (ADR 0010).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES \
             (1, 'Pillanat', '#1E88E5', '2026-09-01 06:00:00+00', '2026-09-01 06:00:00+00'), \
             (2, 'Hosszú', '#1E88E5', '2026-09-01 06:00:00+00', '2026-09-03 06:00:00+00')",
        )
        .await
        .expect("an end at the start, and one after it");
        // In the repeated autumn hour, 02:15 winter time ends after 02:45
        // summer time, although its wall time reads earlier.
        db.execute_unprepared(
            "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES \
             (3, 'Óraátállítás', '#1E88E5', '2026-10-25 02:45:00+02', '2026-10-25 02:15:00+01')",
        )
        .await
        .expect("the end is the later instant");
        for sql in [
            "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES \
             (4, 'Fordított', '#1E88E5', '2026-09-01 06:00:00+00', '2026-09-01 05:59:59+00')",
            "INSERT INTO events (id, title, color, starts_at, ends_at) VALUES \
             (5, 'Fordított', '#1E88E5', '2026-10-25 02:15:00+01', '2026-10-25 02:45:00+02')",
            "UPDATE events SET ends_at = starts_at - interval '1 microsecond' WHERE id = 2",
            "UPDATE events SET starts_at = ends_at + interval '1 day' WHERE id = 1",
        ] {
            assert_refused(db, sql, "events_ends_after_start").await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_colour_is_rrggbb() {
    // ADR 0009, "Column types": every legacy event colour has the form.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for color in ["#000000", "#ffffff", "#FDD835", "#a1B2c3"] {
            db.execute_unprepared(&format!(
                "INSERT INTO events (title, color, starts_at, ends_at) \
                 VALUES ('Próba', '{color}', now(), now())"
            ))
            .await
            .unwrap_or_else(|error| panic!("{color}: {error}"));
        }
        for color in [
            "",
            "#FFF",
            "FDD835",
            "#FDD8355",
            "#GGGGGG",
            "#FDD835\n",
            " #FDD835",
            "red",
        ] {
            assert_refused(
                db,
                &format!(
                    "INSERT INTO events (title, color, starts_at, ends_at) \
                     VALUES ('Más', E'{}', now(), now())",
                    color.replace('\n', "\\n")
                ),
                "events_color_format",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_calendar_index_covers_the_start_and_the_end() {
    // ADR 0009, "Constraints": `events (starts_at, ends_at)`, for the public
    // calendar's overlap query (ADR 0010 point 8).
    with_app(|_router, ctx| async move {
        assert_eq!(
            texts(
                &ctx.db,
                "SELECT indexdef FROM pg_indexes \
                 WHERE tablename = 'events' AND indexname = 'events_starts_at_ends_at_idx'",
            )
            .await,
            [
                "CREATE INDEX events_starts_at_ends_at_idx ON public.events \
                 USING btree (starts_at, ends_at)"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_audit_columns_reference_accounts_that_cannot_be_deleted() {
    // ADR 0011 §2, §6: ON DELETE RESTRICT, as `users`' own audit columns.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO users (pid, name, email) \
             VALUES (gen_random_uuid(), 'Próba', 'titkar@example.test')",
        )
        .await
        .expect("an account");
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("events_{column}_fkey");
            db.execute_unprepared(&format!(
                "DELETE FROM events; \
                 INSERT INTO events (title, color, starts_at, ends_at, {column}) \
                 SELECT 'Próbanap', {TIMES}, id FROM users"
            ))
            .await
            .unwrap_or_else(|error| panic!("{column}: {error}"));
            assert_refused(db, "DELETE FROM users", &constraint).await;
            // An id that names no account is refused too.
            assert_refused(
                db,
                &format!(
                    "INSERT INTO events (title, color, starts_at, ends_at, {column}) \
                     VALUES ('Más', {TIMES}, -1)"
                ),
                &constraint,
            )
            .await;
        }
    })
    .await;
}
