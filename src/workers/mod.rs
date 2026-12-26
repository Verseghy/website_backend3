//! Background workers on Loco's Postgres queue (ADR 0016 §3).
//!
//! `cargo loco generate worker` appends its module here and registers it in
//! `App::connect_workers`. Every worker is idempotent and takes small
//! arguments. A worker that works on a row, or writes one, records its outcome
//! there; a worker whose work is files has no such row, so its outcome is the
//! state of the files, a failure leaves only orphans or, for the sitemap, the
//! last whole file, and the recovery is `jobs retry` (ADR 0016 §3, ADR 0011
//! §6; `AGENTS.md`, "Queue workers").
//!
//! - [`delete_owned_files`]: `DeleteOwnedFiles`, which removes the owned
//!   files that a purge left unreferenced (ADR 0011 §6).
//! - [`generate_sitemap`]: `GenerateSitemap`, which brings the public site's
//!   `/storage/sitemap.xml` up to date (ADR 0019 §4, ADR 0136).
//! - [`purge_media_trash`]: `PurgeMediaTrash`, which deletes for good what
//!   has been in the media trash for more than 30 days (ADR 0015 §5).
//! - [`scan_media_storage`]: `ScanMediaStorage`, which measures the uploads
//!   volume for the dashboard (ADR 0019 §6).
//! - [`read_only_queue`]: not a worker, but the queue of a server that starts
//!   on a read-only database (ADR 0003).
//! - [`read_count_flush`]: not a worker either, but the loop of a running
//!   server that adds the public read counts to the database every minute and
//!   at its end (ADR 0019 §6, public-api.md §15).
//! - [`queue_table`]: not a worker either, but the set-up of the queue's
//!   table that `backend3-cli` runs after `db migrate` (ADR 0075), with a
//!   bound on its wait for a lock (ADR 0076).
//! - [`migration_locks`]: not a worker either, but the bound on the lock
//!   wait of the migrations that `backend3-cli db migrate` applies, and the
//!   error that names the migration, its lock and its table when one gave up
//!   (ADR 0079).

pub mod delete_owned_files;
pub mod generate_sitemap;
pub mod migration_locks;
pub mod purge_media_trash;
pub mod queue_table;
pub mod read_count_flush;
pub mod read_only_queue;
pub mod scan_media_storage;
