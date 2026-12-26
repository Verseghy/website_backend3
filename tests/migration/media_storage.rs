//! The `media_storage` migration (ADR 0009, ADR 0019 §6; parity NEW-12): the
//! two tables of the dashboard's media storage are empty after it, hold one
//! row about the scans and one row per place, and refuse what a scan cannot
//! have measured. Every name is invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the columns are in the schema snapshot.

use backend3::domain::media_storage::PlaceKind;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};

use crate::support::with_app;

/// How many rows `table` has.
async fn rows(db: &DatabaseConnection, table: &str) -> i64 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT count(*) FROM {table}"),
    ))
    .await
    .expect(table)
    .expect("one row")
    .try_get_by_index(0)
    .expect("a number")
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

#[tokio::test]
async fn one_row_says_how_the_scans_ended() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(rows(db, "media_storage_scans").await, 0);
        assert_refused(
            db,
            "INSERT INTO media_storage_scans (id) VALUES (1)",
            "media_storage_scans_has_an_outcome",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO media_storage_scans (id, failed_at) VALUES (2, now())",
            "media_storage_scans_single_row",
        )
        .await;
        run(
            db,
            "INSERT INTO media_storage_scans (id, failed_at) VALUES (1, now())",
        )
        .await;
        assert_refused(
            db,
            "INSERT INTO media_storage_scans (id, measured_at) VALUES (1, now())",
            "media_storage_scans_pkey",
        )
        .await;
        assert_refused(
            db,
            "UPDATE media_storage_scans SET failed_at = NULL",
            "media_storage_scans_has_an_outcome",
        )
        .await;
        run(
            db,
            "UPDATE media_storage_scans SET measured_at = now(), failed_at = NULL",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn each_place_has_one_row_with_figures_that_can_be() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(rows(db, "media_storage_folders").await, 0);
        let insert = |kind: &str, name: &str, bytes: &str, files: &str| {
            format!(
                "INSERT INTO media_storage_folders (kind, name, bytes, files) \
                 VALUES ('{kind}', '{name}', {bytes}, {files})"
            )
        };
        // The code's kinds are the table's, and only a folder has a name.
        for kind in PlaceKind::ALL.map(PlaceKind::code) {
            let (named, refused) = if kind == "folder" {
                ("mappa", "")
            } else {
                ("", "mappa")
            };
            assert_refused(
                db,
                &insert(kind, refused, "1", "1"),
                "media_storage_folders_only_a_folder_has_a_name",
            )
            .await;
            run(db, &insert(kind, named, "0", "0")).await;
            assert_refused(
                db,
                &insert(kind, named, "1", "1"),
                "media_storage_folders_pkey",
            )
            .await;
        }
        run(
            db,
            &insert(
                "folder",
                "nagy",
                "9223372036854775807",
                "9223372036854775807",
            ),
        )
        .await;
        for (sql, constraint) in [
            (
                insert("tmp", "mappa", "1", "1"),
                "media_storage_folders_kind_known",
            ),
            (
                insert("folder", "a", "-1", "1"),
                "media_storage_folders_bytes_not_negative",
            ),
            (
                insert("folder", "a", "1", "-1"),
                "media_storage_folders_files_not_negative",
            ),
        ] {
            assert_refused(db, &sql, constraint).await;
        }
    })
    .await;
}
