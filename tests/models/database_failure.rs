//! `backend3::models::database_failure` on errors that PostgreSQL reports
//! (ADR 0023 §9, "Logs"): the SQLSTATE and the names of the constraint, the
//! table and the column are read from the server's report, and nothing of
//! the refused row, which the report's `Debug` form shows.
//!
//! Each case runs a statement that the server refuses on a table of the
//! test's own database, with [`MARKER`] in the row.

use std::sync::Arc;

use backend3::{
    domain::database_failure::{DatabaseFailure, FailureKind},
    models::database_failure::{in_chain, of_db_err, of_error},
};
use loco_rs::{Error, model::ModelError};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, RuntimeErr, SqlxPostgresError, Statement};

use crate::support::with_app;

/// The value of the refused rows, which no failure may hold.
const MARKER: &str = "titkos-ertek-4521";

/// The failure that the server reports with these facts.
fn reported(
    code: &str,
    constraint: Option<&str>,
    table: Option<&str>,
    column: Option<&str>,
) -> DatabaseFailure {
    DatabaseFailure::reported(Some(code), constraint, table, column)
}

#[tokio::test]
async fn a_refused_row_gives_its_code_and_names_and_nothing_of_the_row() {
    with_app(|_router, ctx| async move {
        let setup = format!(
            "CREATE TABLE probe (
                 id integer PRIMARY KEY,
                 name text NOT NULL CONSTRAINT probe_name_check CHECK (name <> '{MARKER}'),
                 note text,
                 parent integer CONSTRAINT probe_parent_fkey REFERENCES probe (id)
             );
             INSERT INTO probe (id, name) VALUES (1, 'első')"
        );
        ctx.db
            .execute_unprepared(&setup)
            .await
            .expect("the probe table");
        // Whether the driver's report quotes the value: the `DETAIL` of a
        // CHECK or NOT NULL violation holds the whole row, and the message
        // of an invalid input the input.
        for (sql, expected, report_quotes_it) in [
            (
                format!("INSERT INTO probe (id, name) VALUES (2, '{MARKER}')"),
                reported("23514", Some("probe_name_check"), Some("probe"), None),
                true,
            ),
            (
                format!("INSERT INTO probe (id, name, note) VALUES (2, NULL, '{MARKER}')"),
                reported("23502", None, Some("probe"), Some("name")),
                true,
            ),
            (
                format!("INSERT INTO probe (id, name, note) VALUES (1, 'x', '{MARKER}')"),
                reported("23505", Some("probe_pkey"), Some("probe"), None),
                false,
            ),
            (
                format!(
                    "INSERT INTO probe (id, name, note, parent) VALUES (3, 'x', '{MARKER}', 99)"
                ),
                reported("23503", Some("probe_parent_fkey"), Some("probe"), None),
                false,
            ),
            (
                "SELECT * FROM nincs_ilyen_tabla".to_owned(),
                reported("42P01", None, None, None),
                false,
            ),
            (
                format!("SELECT '{MARKER}'::integer"),
                reported("22P02", None, None, None),
                true,
            ),
        ] {
            let error = ctx.db.execute_unprepared(&sql).await.expect_err(&sql);
            let failure = of_db_err(&error);
            assert_eq!(failure, expected, "{sql}");
            assert!(!failure.to_string().contains(MARKER), "{sql}: {failure}");
            // The reason for reading only these facts.
            assert_eq!(
                format!("{error:?}").contains(MARKER),
                report_quotes_it,
                "{error:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_kind_follows_the_sqlstate_of_class_23() {
    with_app(|_router, ctx| async move {
        let setup =
            "CREATE TABLE probe (id integer PRIMARY KEY, name text NOT NULL CHECK (name <> ''));
                     INSERT INTO probe VALUES (1, 'első')";
        ctx.db
            .execute_unprepared(setup)
            .await
            .expect("the probe table");
        for (sql, kind) in [
            (
                "INSERT INTO probe VALUES (2, '')",
                FailureKind::CheckViolation,
            ),
            (
                "INSERT INTO probe VALUES (2, NULL)",
                FailureKind::NotNullViolation,
            ),
            (
                "INSERT INTO probe VALUES (1, 'x')",
                FailureKind::UniqueViolation,
            ),
            ("SELECT * FROM nincs_ilyen_tabla", FailureKind::ServerError),
        ] {
            let error = ctx.db.execute_unprepared(sql).await.expect_err(sql);
            assert_eq!(of_db_err(&error).kind, kind, "{sql}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_query_is_read_like_a_refused_execution() {
    with_app(|_router, ctx| async move {
        // A statement with a result fails as `DbErr::Query`, one without as
        // `DbErr::Exec` (sea-orm 2.0.4).
        let sql = format!("SELECT '{MARKER}'::integer");
        let error = ctx
            .db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
            .await
            .expect_err(&sql);
        assert!(matches!(error, DbErr::Query(_)), "{error:?}");
        assert_eq!(of_db_err(&error), reported("22P02", None, None, None));
    })
    .await;
}

#[tokio::test]
async fn the_failure_is_found_inside_loco_s_and_the_models_errors() {
    with_app(|_router, ctx| async move {
        let setup = format!(
            "CREATE TABLE probe (name text CONSTRAINT probe_name_check CHECK (name <> '{MARKER}'))"
        );
        ctx.db
            .execute_unprepared(&setup)
            .await
            .expect("the probe table");
        let sql = format!("INSERT INTO probe VALUES ('{MARKER}')");
        let refused = || async { ctx.db.execute_unprepared(&sql).await.expect_err(&sql) };
        let expected = Some(reported(
            "23514",
            Some("probe_name_check"),
            Some("probe"),
            None,
        ));
        assert_eq!(of_error(&Error::DB(refused().await)), expected);
        assert_eq!(
            of_error(&Error::Model(ModelError::DbErr(refused().await))),
            expected
        );
        assert_eq!(of_error(&Error::wrap(refused().await)), expected);
        // The driver's report on its own, as a wrapper that is transparent
        // around the driver's error hands it on: boxed, as the driver holds
        // it, and unboxed.
        let error = refused().await;
        let DbErr::Exec(RuntimeErr::SqlxError(driver)) = error else {
            panic!("an execution error: {error:?}");
        };
        let report = std::error::Error::source(driver.as_ref()).expect("the server's report");
        assert_eq!(in_chain(report), expected);
        let boxed = Arc::try_unwrap(driver)
            .expect("the only handle on the driver's error")
            .into_database_error()
            .expect("a report of the server");
        let unboxed = boxed
            .try_downcast::<SqlxPostgresError>()
            .expect("the Postgres driver's report");
        assert_eq!(in_chain(unboxed.as_ref()), expected);
    })
    .await;
}
