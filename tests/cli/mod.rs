//! The code-level guards of ADR 0024 §4 (layer 3) and the settings check of
//! `App::load_config`, end to end through the built `backend3-cli` binary.
//!
//! Each test points the database URI at a [`ConnectionProbe`] and checks
//! afterwards whether the process tried to connect. A positive control in
//! each module shows that the probe does see a connection when no guard
//! stops the command, so "no connection" really means "stopped before
//! connecting".
//!
//! [`ConnectionProbe`]: crate::support::ConnectionProbe

mod admin_origin;
mod compare_import_reports;
mod create_account;
mod database_guard;
mod events_tz_report;
mod export_activity;
// The legacy import exists only with its Cargo feature (data-migration.md §3.3).
#[cfg(feature = "import-mysql")]
mod import_mysql;
mod log_writer;
mod media_public_base_url;
mod metrics_port;
// `pub(crate)`: `workers::migration_locks` reads the same error.
pub(crate) mod migration_locks;
mod orphan_sweep;
mod password_hashing;
mod png_effort;
mod precheck;
mod public_site_url;
mod queue_table;
mod read_counts;
mod seed_release1;
mod session_secret;
mod sitemap_without_import;
mod smoke_public_api;
mod staging_seed;
mod task_arguments;
mod vacuum_truncate;
