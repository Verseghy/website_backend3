//! Sea-ORM migrations of backend3.
//!
//! Every schema change is a migration in this crate (ADR 0009). Loco runs them
//! through `backend3-cli db migrate`, or at boot when `database.auto_migrate`
//! is on. `cargo loco generate migration` (and `generate model`) adds the new
//! file and edits this one in two places, so both anchors below must stay:
//! the `mod` line goes above the first line that mentions the struct
//! declaration (the comment in front of its doc comment), and the
//! `Box::new(...)` line goes above the marker comment inside
//! [`Migrator::migrations`]. loco-gen 1.4.0 inserts before the *first*
//! matching line of the file, so no other line may contain either anchor
//! text.
//!
//! Migrations run in the order of [`Migrator::migrations`]. Their file names
//! start with a UTC timestamp, which keeps that order stable across branches.

pub use sea_orm_migration::prelude::*;

mod m20261024_000001_search_support;
mod m20261025_044606_users;
mod m20261031_223930_activity_log;
mod m20261101_012003_revisions;
mod m20261101_015728_roles_and_grants;
mod m20261115_090000_labels;
mod m20261207_090000_login_throttle_accounts;
mod m20261207_180000_authors;
mod m20261207_200000_posts;
mod m20261207_230000_pages;
mod m20261208_000000_login_throttle_addresses;
mod m20261208_000100_activity_account_locked;
mod m20261208_060400_activity_media_folder_create;
mod m20261209_010000_password_reset_tokens;
mod m20261210_090000_user_recovery_codes;
mod m20261210_120000_users_temp_password_issuer;
mod m20261210_200000_menu_items;
mod m20261211_010000_colleagues;
mod m20261211_030000_events;
mod m20261211_100000_dishes;
mod m20261211_140000_canteen_days;
mod m20261211_150000_site_settings;
mod m20261211_160000_banners;
mod m20261218_070000_diaktoll_issues;
mod m20261218_080000_notices;
mod m20261218_200000_posts_content_policy_mac;
mod m20261221_090000_no_vacuum_truncate;
mod m20261225_160000_public_read_counts;
mod m20261226_050000_media_storage;
// Generated `mod` lines go above the first line naming `pub struct Migrator`,
// which is this one, so the doc comment below stays attached to the struct
// (the `missing_docs` lint requires that).

/// The migrator that Loco's `create_app::<App, Migrator>` and the `db`
/// subcommands drive.
pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261024_000001_search_support::Migration),
            Box::new(m20261025_044606_users::Migration),
            Box::new(m20261031_223930_activity_log::Migration),
            Box::new(m20261101_012003_revisions::Migration),
            Box::new(m20261101_015728_roles_and_grants::Migration),
            Box::new(m20261115_090000_labels::Migration),
            Box::new(m20261207_090000_login_throttle_accounts::Migration),
            Box::new(m20261207_180000_authors::Migration),
            Box::new(m20261207_200000_posts::Migration),
            Box::new(m20261207_230000_pages::Migration),
            Box::new(m20261208_000000_login_throttle_addresses::Migration),
            Box::new(m20261208_000100_activity_account_locked::Migration),
            Box::new(m20261208_060400_activity_media_folder_create::Migration),
            Box::new(m20261209_010000_password_reset_tokens::Migration),
            Box::new(m20261210_090000_user_recovery_codes::Migration),
            Box::new(m20261210_120000_users_temp_password_issuer::Migration),
            Box::new(m20261210_200000_menu_items::Migration),
            Box::new(m20261211_010000_colleagues::Migration),
            Box::new(m20261211_030000_events::Migration),
            Box::new(m20261211_100000_dishes::Migration),
            Box::new(m20261211_140000_canteen_days::Migration),
            Box::new(m20261211_150000_site_settings::Migration),
            Box::new(m20261211_160000_banners::Migration),
            Box::new(m20261218_070000_diaktoll_issues::Migration),
            Box::new(m20261218_080000_notices::Migration),
            Box::new(m20261218_200000_posts_content_policy_mac::Migration),
            Box::new(m20261221_090000_no_vacuum_truncate::Migration),
            Box::new(m20261225_160000_public_read_counts::Migration),
            Box::new(m20261226_050000_media_storage::Migration),
            // inject-above (do not remove this comment)
        ]
    }
}
