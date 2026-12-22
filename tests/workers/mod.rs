//! Worker tests; `cargo loco generate worker` adds a module per worker here.

pub mod delete_owned_files;
pub mod migration_locks;
pub mod purge_media_trash;
pub mod queue_table;
