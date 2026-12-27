//! Pure logic of backend3 (ADR 0008).
//!
//! Loco's doctrine puts logic on models. backend3 overrides it in one narrow
//! place: logic that needs neither the database nor any other external system
//! lives here, where it is tested directly, without a database, by unit tests
//! and proptest properties.
//!
//! The rules for everything under `src/domain/` (ADR 0008, rule 1):
//!
//! - No I/O, no `AppContext`, no `async`. Nothing here reads files, the
//!   network, the database, environment variables, the clock or a random
//!   number generator; "now", "today", random input and environment values
//!   are function arguments.
//! - Nothing here names another module of this crate. Callers outside
//!   (controllers, `app.rs`, `bin/main.rs`) translate framework types into the
//!   plain values these functions take.
//! - Every public function has unit tests, and every function with a
//!   non-trivial input space (strings, collections, integers, ...) also has at
//!   least one proptest property.
//!
//! `tests/architecture.rs` enforces the mechanical part of these rules.

pub mod activity;
pub mod activity_export;
pub mod admin_path;
pub mod api_path;
pub mod authors;
pub mod authz;
pub mod banners;
pub mod base_url;
pub mod budapest;
pub mod calendar_month;
pub mod canteen;
pub mod cli_guard;
pub mod clock;
pub mod colleagues;
pub mod configured_key;
pub mod connection_share;
pub mod content_normalize;
pub mod create_account;
pub mod credentials;
pub mod cursor;
pub mod dashboard;
pub mod database_failure;
pub mod database_target;
pub mod date_text;
pub mod diaktoll;
pub mod dish_picker;
pub mod dishes;
pub mod email_address;
pub mod etag;
pub mod events;
pub mod events_tz_report;
pub mod hashing_limits;
pub mod history;
pub mod http_metrics;
pub mod image_optimise;
pub mod import_mysql;
pub mod input;
pub mod labels;
pub mod library_refs;
pub mod library_types;
pub mod list_query;
pub mod media_paths;
pub mod media_references;
pub mod media_rules;
pub mod media_storage;
pub mod media_trash;
pub mod menu;
pub mod migration_locks;
pub mod normalise;
pub mod notices;
pub mod origin;
pub mod orphan_sweep;
pub mod owned_files;
pub mod pages;
pub mod password_hash;
pub mod password_rule;
pub mod password_step;
pub mod post_links;
pub mod posts;
pub mod proc_stat;
pub mod public_banners;
pub mod public_diaktoll;
pub mod public_media;
pub mod public_menu;
pub mod public_notices;
pub mod public_pages;
pub mod public_posts;
pub mod public_urls;
pub mod queue_setup;
pub mod read_count;
pub mod recovery_codes;
pub mod release1_seed;
pub mod revision;
pub mod rich_text;
pub mod rich_text_export;
pub mod route_coverage;
pub mod runtime_metrics;
pub mod schema_snapshot;
pub mod search_term;
pub mod seed;
pub mod session;
pub mod session_cookie;
pub mod session_jwt;
pub mod site_settings;
pub mod sitemap;
pub mod slug;
pub mod smoke;
pub mod staging_seed;
pub mod stale_save;
pub mod storage_rules;
pub mod task_arguments;
pub mod task_lock_key;
pub mod throttle;
pub mod totp;
pub mod totp_enrolment;
pub mod totp_secret;
pub mod trash;
pub mod tree;
pub mod users;
pub mod v1_params;
