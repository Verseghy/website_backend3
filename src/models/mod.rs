//! Fat Active Record models on Sea-ORM (ADR 0008, rule 4).
//!
//! Each vertical slice adds its migration, runs `cargo loco db entities` to
//! regenerate `_entities/` (never edited by hand), and adds its model module
//! here. Finders live on `impl Model`, state transitions on
//! `impl ActiveModel`, and both take the connection explicitly. Database code
//! that several callers share and no entity owns, such as `task_lock`, is a
//! model module without an entity (rule 5).
//!
//! - [`activity_export`]: the reads of the `export_activity` task: the entries
//!   that people wrote about content and media since an instant, in bounded
//!   batches, and the numbers of the others (ADR 0011 §5, cutover.md §9.2); a
//!   model module without an entity.
//! - [`activity_log`]: the append-only activity log (ADR 0011 §5).
//! - [`authors`]: the post authors (parity AUT-01), with the live-row finders
//!   every read of them goes through (ADR 0011 §3).
//! - [`banners`]: the partner banners of the home page (parity NEW-02), with
//!   the live-row finders every read of them goes through (ADR 0011 §3), their
//!   writes under the safety net (ADR 0011 §7), their order and their trash.
//! - [`canteen_day_dishes`]: the dishes of each canteen day, one row per day
//!   and dish in its slot (ADR 0018 §4.1).
//! - [`canteen_days`]: the canteen's days (parity CAN-01, CAN-02), with the
//!   live-row finders every read of them goes through (ADR 0011 §3), each
//!   day read with its dishes, and the create and edit of the single-day
//!   form that write a day and its dishes under the safety net (ADR 0011
//!   §7).
//! - [`colleagues`]: the staff directory (parity COL-01, COL-06), with the
//!   live-row finders every read of them goes through (ADR 0011 §3).
//! - [`connection_places`]: how a kind of expensive request uses only a few
//!   connections of the application's database pool at once, which the
//!   sign-ins and the public searches share; a model module without an entity.
//! - [`content`]: the content write service, the one way a rich-text body
//!   reaches a table: the sanitiser on a blocking thread under a few permits,
//!   the checks of an admin write, and the body with its search text and
//!   policy version set in the record's own `UPDATE` (ADR 0013 §5, §6); a
//!   model module without an entity.
//! - [`content_normalize`]: the reads and the compare-and-set writes of the
//!   `content_normalize` task: every stored body of the posts and pages in
//!   bounded batches, a new tag alone, or a new body with its revision and
//!   entry by the system, and the run's entry for each table that counts its
//!   new tags, an `update` by the system about that table (editor.md §8.3;
//!   research: DECISIONS R71 (D339)), and the reads of
//!   `export_rich_text_bodies`; a model module without an entity.
//! - [`content_serve`]: the read path of a stored rich-text body,
//!   `serve_content`: the stored bytes when their integrity tag verifies,
//!   otherwise the sanitiser's copy, cached, counted and logged once, and the
//!   history's display copy of a revision's body (ADR 0013 §6, editor.md
//!   §8.2, §12.3); a model module without an entity.
//! - [`credentials`]: the operating system's random source of the credentials
//!   that backend3 issues, a reset link's token and a temporary password
//!   (ADR 0006 §5); a model module without an entity.
//! - [`dashboard`]: the dashboard's figures through the process's cache, read
//!   by one request at a time on a connection of their own (ADR 0019 §6, ADR
//!   0016 §2); a model module without an entity.
//! - [`database_failure`]: what a failed database statement was, read from
//!   its error without the values of its rows, for the log line of a failed
//!   request (ADR 0023 §9); a model module without an entity.
//! - [`diaktoll_issues`]: the issues of the student paper Diáktoll (parity
//!   NEW-04), with the live-row finders every read of them goes through
//!   (ADR 0011 §3), the create and edit that write an issue under the
//!   safety net (ADR 0011 §7), and their trash.
//! - [`dishes`]: the canteen's dishes (ADR 0018 §4), with the live-row
//!   finders every read of them goes through (ADR 0011 §3), and the create
//!   and edit that write a dish under the safety net (ADR 0011 §7).
//! - [`events`]: the school calendar's events (parity EVT-01), with the
//!   live-row finders every read of them goes through (ADR 0011 §3).
//! - [`global_trash`]: the records in the trash of every type, on one list
//!   (ADR 0011 §8); a model module without an entity.
//! - [`history`]: one record's revisions and activity entries, with the names
//!   of their actors, for the history panel (ADR 0011 §8); a model module
//!   without an entity.
//! - [`job_queue`]: Loco's job queue table, read for `/metrics`; a model
//!   module without an entity.
//! - [`labels`]: the post labels (parity LBL-01, LBL-02), with the live-row
//!   finders every read of them goes through (ADR 0011 §3), the create and
//!   edit that write a label under the safety net (ADR 0011 §7), and their
//!   trash.
//! - [`list_page`]: one page of an admin list and its total, read in one
//!   snapshot (the shared admin list contract); a model module without an
//!   entity.
//! - [`login_throttle`]: the sign-in throttle that every check of a secret
//!   goes through (ADR 0023 §3); a model module without an entity.
//! - [`login_throttle_accounts`]: its counters, one per typed e-mail address.
//! - [`login_throttle_addresses`]: its recent failures per client address,
//!   per /64 network for IPv6.
//! - [`media`]: the uploads volume: an upload streamed to staging, optimised
//!   and renamed into place (ADR 0015 §6, §7); a model module without an
//!   entity.
//! - [`media_library`]: the folders and files of `uploads/`, listed, a new
//!   folder (ADR 0015 §5), and the first bytes of a file that a record names;
//!   a model module without an entity.
//! - [`media_storage`]: the daily scan of the uploads volume and the figures it
//!   leaves for the dashboard (ADR 0019 §6); a model module without an entity.
//! - [`media_storage_folders`]: its figures, one row per folder at the top.
//! - [`media_storage_scans`]: when its last good and its last failed scan
//!   began.
//! - [`notices`]: the home page's notices (parity NEW-01), with the live-row
//!   finders every read of them goes through (ADR 0011 §3), the create and
//!   edit that write a notice under the safety net (ADR 0011 §7), and their
//!   trash.
//! - [`owned_files`]: whether anything still refers to an owned file, and
//!   the removal of those nothing refers to (ADR 0011 §6, ADR 0016 §3); a
//!   model module without an entity.
//! - [`pages`]: the information pages (ADR 0018 §2), with the live-row finders
//!   every read of them goes through (ADR 0011 §3) and the slug of a new one.
//! - [`password_hashing`]: the few permits under which passwords are hashed,
//!   off the request threads; a model module without an entity.
//! - [`password_reset_tokens`]: the one-time reset links issued for the
//!   accounts (ADR 0006 §5).
//! - [`post_labels`]: the labels on each post (parity POS-H11).
//! - [`posts`]: the news posts (ADR 0018 §1), with the live-row finders every
//!   read of them goes through (ADR 0011 §3).
//! - [`private_dir`]: the directory that an operator names for a task's private
//!   output, created for the owner only, and the private files in it; a model
//!   module without an entity.
//! - [`public_read_counts`]: the public reads per day, post and page, counted
//!   in memory and added to their table (ADR 0019 §6, public-api.md §15).
//! - [`revisions`]: the append-only revisions of every admin-editable
//!   entity, and the save that writes a revision with its activity entry
//!   (ADR 0011 §4, §7).
//! - [`roles`]: the four roles that a migration seeds (ADR 0007 §3).
//! - [`search`]: the one case- and accent-insensitive substring match, which
//!   every search and type-ahead uses (ADR 0020 §3); a model module without
//!   an entity.
//! - [`sitemap`]: the sitemap file on the uploads volume, read from the posts
//!   and pages and replaced under one lock (ADR 0019 §4, ADR 0136); a model
//!   module without an entity.
//! - [`stale_save`]: the check that a save of an admin record is based on the
//!   version that is stored, on the locked row (ADR 0064); a model module
//!   without an entity.
//! - [`search_connections`]: the few places under which the public searches
//!   use the application's database pool (ADR 0130); a model module without an
//!   entity.
//! - [`sign_in_connections`]: the few places under which the sign-ins use the
//!   application's database pool (ADR 0057); a model module without an entity.
//! - [`site_settings`]: the site's one settings record (ADR 0019 §5), read
//!   as an empty record until its first save, which writes it under the
//!   safety net (ADR 0011 §7); it has no trash.
//! - [`task_lock`]: the advisory lock every task runs under (ADR 0016 §4); a
//!   model module without an entity.
//! - [`trash`]: the delete, restore and purge that every entity with a trash
//!   shares (ADR 0011 §6); a model module without an entity.
//! - [`unique_index`]: which unique index refused a write, the conflict
//!   that an admin write answers `409` (the write contract); a model module
//!   without an entity.
//! - [`user_permissions`]: each account's extra grants (ADR 0007 §3).
//! - [`user_recovery_codes`]: the recovery codes of each account's two-factor
//!   sign-in, stored as Argon2id hashes (ADR 0006 §6, §7).
//! - [`user_roles`]: the roles each account holds (ADR 0007 §3).
//! - [`users`]: the admin accounts (ADR 0006), with the roles and grants
//!   they hold (`users::Model::grants`).

/// The Sea-ORM entities, generated from the migrated schema by
/// `cargo loco db entities` (sea-orm-cli). Regenerate them after every
/// migration; never edit them by hand.
///
/// The generator writes no doc comments, and every regeneration would drop
/// any added by hand, so the workspace's `missing_docs` lint is allowed for
/// this module only. The tables and columns are documented in their
/// migrations and in the ADRs that define them; the model modules beside
/// this one document the methods built on them.
#[allow(
    missing_docs,
    reason = "generated by sea-orm-cli, which writes no doc comments; see the migrations"
)]
pub mod _entities;
pub mod activity_export;
pub mod activity_log;
pub mod authors;
pub mod banners;
pub mod canteen_day_dishes;
pub mod canteen_days;
pub mod colleagues;
pub mod connection_places;
pub mod content;
pub mod content_normalize;
pub mod content_serve;
pub mod credentials;
pub mod dashboard;
pub mod database_failure;
pub mod diaktoll_issues;
pub mod dishes;
pub mod events;
pub mod global_trash;
pub mod history;
pub mod job_queue;
pub mod labels;
pub mod list_page;
pub mod login_throttle;
pub mod login_throttle_accounts;
pub mod login_throttle_addresses;
pub mod media;
pub mod media_library;
pub mod media_storage;
pub mod media_storage_folders;
pub mod media_storage_scans;
pub mod menu_items;
pub mod notices;
pub mod owned_files;
pub mod pages;
pub mod password_hashing;
pub mod password_reset_tokens;
pub mod post_labels;
pub mod posts;
pub mod private_dir;
pub mod public_read_counts;
pub mod revisions;
pub mod roles;
pub mod search;
pub mod search_connections;
pub mod sign_in_connections;
pub mod site_settings;
pub mod sitemap;
pub mod stale_save;
pub mod task_lock;
pub mod trash;
pub mod unique_index;
pub mod user_permissions;
pub mod user_recovery_codes;
pub mod user_roles;
pub mod users;
