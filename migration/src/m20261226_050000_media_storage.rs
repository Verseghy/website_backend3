//! The two tables of the dashboard's section "Media storage" (ADR 0019 §6;
//! parity NEW-12): what the daily scan of the uploads volume measured, and
//! how the last scan ended.
//!
//! `media_storage_scans` holds one row at most, about the scans themselves:
//!
//! - `measured_at` is when the last good scan began, the one that the rows of
//!   `media_storage_folders` are from; NULL while no scan has succeeded.
//! - `failed_at` is when the last failed scan began; NULL while none has
//!   failed. A later `failed_at` than `measured_at` says that the figures are
//!   older than the last try.
//!
//! `media_storage_folders` holds the figures of the last good scan, one row
//! per place:
//!
//! - `kind`: `folder` for a folder at the top of the served tree, `root` for
//!   the files that lie beside those folders, `trash` for the media trash.
//! - `name`: the folder's own name, never a path; empty for the other two
//!   kinds, of which there is one each.
//! - `bytes` and `files`: the sizes of its files added up, and how many they
//!   are.
//!
//! **Why two tables.** A scan that fails before any has succeeded has no
//! folder to stand on, and its outcome must still be kept: the page tells
//! "not measured yet" from "could not be measured". And when the figures are
//! from is one fact of the whole scan, which a column on every folder's row
//! would only repeat.
//!
//! **A reader never sees half a scan.** One transaction replaces the figures
//! and sets `measured_at`, and a failed scan writes `failed_at` alone, so the
//! last good figures stay with their own time
//! (`backend3::models::media_storage`). The single row is also the lock on
//! which two scans that end at the same time wait for each other.
//!
//! **No foreign key** between the two, and none to another table: the figures
//! are measurements, belong to no record and go with none. The tables hold no
//! personal data: the folders at the top of the served tree are made by the
//! application and its operator, and no file is named.
//!
//! **No `vacuum_truncate` parameter** (`m20261221_090000_no_vacuum_truncate`
//! has the reasons for the four tables that have it). Both tables are a page
//! or two, are written once a day, and are read only by the dashboard's own
//! section, through a cache. So a truncation of their last pages is rare and
//! short, and neither a sign-in nor a save ever waits for one: the reason that
//! leaves the entities' tables alone too.
//!
//! Plain SQL and no `created_at` or `updated_at`, as for the tables of the
//! sign-in throttle (`m20261207_090000_login_throttle_accounts`): the rows are
//! bookkeeping, and `measured_at` says when they were written.

use sea_orm_migration::prelude::*;

/// Creates `media_storage_scans` and `media_storage_folders`.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The outcome of the scans. The CHECKs get descriptive names, so a refused
/// row's error says which rule refused it.
const CREATE_SCANS: &str = "CREATE TABLE media_storage_scans (\
         id bigint NOT NULL, \
         measured_at timestamptz, \
         failed_at timestamptz, \
         CONSTRAINT media_storage_scans_pkey PRIMARY KEY (id), \
         CONSTRAINT media_storage_scans_single_row CHECK (id = 1), \
         CONSTRAINT media_storage_scans_has_an_outcome \
             CHECK (measured_at IS NOT NULL OR failed_at IS NOT NULL))";

/// The figures. The key keeps each place to one row, so the total that the
/// page adds up counts none twice.
const CREATE_FOLDERS: &str = "CREATE TABLE media_storage_folders (\
         kind text NOT NULL, \
         name text NOT NULL, \
         bytes bigint NOT NULL, \
         files bigint NOT NULL, \
         CONSTRAINT media_storage_folders_pkey PRIMARY KEY (kind, name), \
         CONSTRAINT media_storage_folders_kind_known \
             CHECK (kind IN ('folder', 'root', 'trash')), \
         CONSTRAINT media_storage_folders_only_a_folder_has_a_name \
             CHECK ((kind = 'folder') = (name <> '')), \
         CONSTRAINT media_storage_folders_bytes_not_negative CHECK (bytes >= 0), \
         CONSTRAINT media_storage_folders_files_not_negative CHECK (files >= 0))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        for statement in [CREATE_SCANS, CREATE_FOLDERS] {
            db.execute_unprepared(statement).await?;
        }
        Ok(())
    }

    /// Drops both tables, and with them the last figures. The next scan
    /// measures them again.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        for table in ["media_storage_folders", "media_storage_scans"] {
            db.execute_unprepared(&format!("DROP TABLE {table}"))
                .await?;
        }
        Ok(())
    }
}
