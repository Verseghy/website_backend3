//! Boot-time behaviour: the app clock every context carries, the admin UI
//! directory check, the configuration files, the database-target guard on
//! loaded configurations, the timeouts of the job queue's connection pool,
//! the start on a read-only database, the session settings every connection
//! gets, the TOTP encryption key and the content MAC key that production
//! requires, and the production refusal of every key value that the local
//! configurations and the tests commit.

mod admin_dist;
mod clock;
mod config_files;
mod content_mac_key;
mod database_guard;
mod published_keys;
mod queue_timeouts;
mod read_only_database;
mod session_settings;
mod totp_encryption_key;
