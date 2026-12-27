//! Task tests; `cargo loco generate task` adds a module per task here.

pub(crate) mod compare_import_reports;
mod content_normalize;
mod create_account;
mod enqueue_media_storage_scan;
mod enqueue_media_trash_purge;
mod enqueue_sitemap;
mod events_tz_report;
mod export_activity;
mod export_rich_text_bodies;
mod import_feature;
// The legacy import exists only with its Cargo feature (data-migration.md §3.3).
#[cfg(feature = "import-mysql")]
mod import_accounts;
#[cfg(feature = "import-mysql")]
mod import_authors;
#[cfg(feature = "import-mysql")]
mod import_body_checks;
#[cfg(feature = "import-mysql")]
mod import_canteen;
#[cfg(feature = "import-mysql")]
mod import_colleagues;
#[cfg(feature = "import-mysql")]
mod import_defects;
#[cfg(feature = "import-mysql")]
mod import_determinism;
#[cfg(feature = "import-mysql")]
mod import_events;
#[cfg(feature = "import-mysql")]
mod import_inline_images;
#[cfg(feature = "import-mysql")]
mod import_invariants;
#[cfg(feature = "import-mysql")]
mod import_labels;
#[cfg(feature = "import-mysql")]
mod import_menu_items;
#[cfg(feature = "import-mysql")]
pub(crate) mod import_mysql;
#[cfg(feature = "import-mysql")]
mod import_mysql_session;
#[cfg(feature = "import-mysql")]
mod import_mysql_source;
#[cfg(feature = "import-mysql")]
mod import_mysql_target;
#[cfg(feature = "import-mysql")]
mod import_pages;
#[cfg(feature = "import-mysql")]
mod import_post_bodies;
#[cfg(feature = "import-mysql")]
mod import_post_dates;
#[cfg(feature = "import-mysql")]
mod import_posts;
#[cfg(feature = "import-mysql")]
mod import_public_api;
#[cfg(feature = "import-mysql")]
mod import_published_posts;
#[cfg(feature = "import-mysql")]
mod import_row;
#[cfg(feature = "import-mysql")]
mod import_shapes;
#[cfg(feature = "import-mysql")]
mod import_source_counts;
#[cfg(feature = "import-mysql")]
mod import_writer;
#[cfg(feature = "import-mysql")]
mod legacy_rows;
mod orphan_sweep;
mod purge_login_throttle;
mod rebuild_search_text;
pub mod rich_text_manifest;
mod seed_release1;
pub(crate) mod smoke_public_api;
mod staging_seed;
