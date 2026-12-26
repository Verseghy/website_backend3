//! Worker tests; `cargo loco generate worker` adds a module per worker here.

pub mod delete_owned_files;
pub mod generate_sitemap;
pub mod migration_locks;
pub mod purge_media_trash;
pub mod queue_table;
pub mod read_count_flush;
pub mod scan_media_storage;
