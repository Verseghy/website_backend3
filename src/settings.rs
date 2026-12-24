//! Typed application settings: the `settings:` section of `config/<env>.yaml`.
//!
//! Loco hands the section over as untyped JSON (`Config::settings`). backend3
//! deserializes it once into [`Settings`] at boot, from `Hooks::load_config`,
//! so a typo or a missing key stops every command (server, tasks, `db`) with
//! an error that names the full key path, for example
//! `settings.admin_ui.dist_dir` (ADR 0008, "Typed configuration"). Unknown
//! keys are errors too, so a misspelt key cannot silently fall back to a
//! default.
//!
//! Code that talks to an external system receives only the sub-struct it
//! needs, never the whole `Settings` and never `AppContext` (ADR 0008,
//! rule 2). The admin UI router, for example, takes [`AdminUiSettings`].
//!
//! Validation here is structural, plus the parts of a value that need no
//! external system. Whether the configured admin UI directory exists is
//! checked where the router is built, because tasks and the Kubernetes
//! `CronJob`s never serve it (ADR 0004 §4). Likewise, whether the `/metrics`
//! port is free is only known when `App::serve` binds it. The TOTP
//! encryption key is decoded and checked here, so every command refuses a bad
//! key at boot instead of the first sign-in failing (ADR 0006 §6); the
//! settings keep only the derived cipher key, never the configured value.
//! The session limits and credential lifetimes of ADR 0006 §8 are checked
//! here too, each naming its key: every duration at least one second, and
//! the absolute session limit at least the two-hour session lifetime.
//!
//! The admin session's JWT configuration, `auth.jwt`, is Loco's own section
//! and not part of `settings:`, but it is checked here too, by
//! [`check_session_jwt`] from the same hook: the secret must be base64 of at
//! least 64 bytes, the lifetime two hours, and the token read from the
//! session cookie, then the Bearer header (ADR 0006 §1; D92, research:
//! DECISIONS R15). Loco decodes the secret only when it signs a token, so
//! without the check a bad secret would show up as a `500` at the first
//! correct sign-in.
//!
//! The content MAC key and its previous key during a rotation
//! (`settings.content_integrity`, ADR 0013 §6, editor.md §8.1) are decoded
//! and checked here in the same way, so every command refuses a missing,
//! malformed or short key at boot, naming it, instead of the first save of a
//! body failing; the settings keep the keys behind a `Debug` that shows
//! their ids only.
//!
//! Production also refuses every public throwaway key this repository
//! publishes for the local environments, the TOTP key, the JWT secrets and
//! the content MAC key ([`Settings::refuse_published_keys`], ADR 0034 §3).
//!
//! The PNG encoder effort (`settings.image_optimisation.png`, ADR 0033 §5)
//! is checked here in full, through [`PngEffort::new`], so a value that would
//! break the rule stops the boot with a message that names the key and says
//! what to change, before any upload is optimised with it. So is the pixel
//! budget beside it.
//!
//! The sign-in throttle (`settings.login_throttle`, ADR 0023 §3) is checked
//! here in full, through [`AccountThrottle::new`] and the types of
//! [`AddressThrottle::new`]: every number is at least 1, the longest lock is
//! not shorter than the first one, and the failures are not forgotten before
//! their lock ends.
//!
//! The limits of password hashing (`settings.password_hashing`) are checked
//! here through [`HashPermits`] and [`HashWait`]. How many permits `auto`
//! gives is only known in the process, which counts its CPUs.
//!
//! The bound on the lock wait of the job queue's set-up after `db migrate`
//! (`settings.job_queue.setup_lock_timeout_ms`, ADR 0076) is checked here
//! through [`SetupLockTimeout`], so that `db migrate` refuses a bound that
//! PostgreSQL would read as none (0) before it applies any migration, and
//! the server, which never runs that set-up, refuses it all the same: every
//! command reads one configuration.
//!
//! The bound on the lock wait of the migrations that `db migrate` applies
//! (`settings.migrations.lock_timeout_ms`, ADR 0079) is checked the same
//! way, through [`MigrationLockTimeout`], and for the same reasons. It is a
//! key of its own, beside the queue set-up's: the two bounds limit the waits
//! of different statements on different tables, and ADR 0079 lets an
//! operator change one without the other.
//!
//! The legacy import's source (`settings.import.source_database_url`,
//! data-migration.md §4.1) is the opposite case: only the `import_mysql`
//! task uses it, so the boot checks only that it is a string and keeps it
//! behind a type whose `Debug` never shows it, because it holds the source
//! password. The task decides whether it is set and usable, so a bad value
//! there never stops the server.
//!
//! The admin origin (`settings.admin_auth.origin`, ADR 0006 §3 as amended by
//! ADR 0044) is checked in full here: it must be an origin exactly as
//! browsers send it in the `Origin` header, because the check of
//! cookie-authenticated admin writes compares the two byte for byte. A value
//! that no header could match would refuse every admin write, so it stops the
//! boot instead, with the spelling to write.
//!
//! The media settings (`settings.media`, ADR 0015 §3) are checked from their
//! text only: the public base URL must be absolute and canonical without a
//! trailing slash (public-api.md §2.3), and the three directories may not
//! lie inside one another. Whether the directories exist is checked by every
//! upload, not here, so production starts before its volume is mounted and
//! tasks, which never upload, do not need it.
//!
//! The public site address (`settings.public_site_url`) is checked by the
//! same rule as the media base URL, because links are built on it by plain
//! concatenation too (`crate::domain::public_urls`).
//!
//! The switch of the `staging_seed` task (`settings.staging_seed.enabled`,
//! ADR 0113) is a boolean that every file writes out, like
//! `settings.media.serve_storage`. Whether the task may run is not decided
//! here: the task asks `crate::domain::staging_seed`, of which the switch is
//! only the first guard.
//!
//! Whether the sitemap may be written before the legacy import has filled the
//! database (`settings.sitemap.allow_without_import`, ADR 0136) is the one
//! switch that a file may leave out, because missing means no, the safe
//! answer. Only a local environment may say yes: every other one stops at
//! boot ([`Settings::refuse_sitemap_without_import`]).

use std::{
    net::IpAddr,
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
    path::PathBuf,
};

use loco_rs::{
    config::{Auth, JWTLocation, JWTLocationConfig},
    environment::Environment,
};
use serde::{Deserialize, Deserializer, de::Error as _};

use crate::domain::{
    base_url::BaseUrl,
    configured_key::KeyError,
    database_target::{EnvironmentClass, classify_environment},
    hashing_limits::{HashPermits, HashWait, MAX_PERMITS},
    image_optimise::{PixelBudget, PngEffort},
    import_mysql::source::{SOURCE_DATABASE_URL_ENV, SOURCE_DATABASE_URL_KEY, SourceDatabaseUrl},
    media_rules::{MediaDirsError, check_media_dirs},
    migration_locks::{MIGRATION_LOCK_TIMEOUT_MS_KEY, MigrationLockTimeout},
    origin::AdminOrigin,
    queue_setup::SetupLockTimeout,
    rich_text::{
        SanitizePolicy,
        integrity::{ContentIntegrity, MacKey, RingError},
        run_limits::{RunPermits, RunWait},
    },
    session::AbsoluteLimit,
    session_jwt::{
        ExpirationError, JwtSecret, LocationsError, TokenLocation, check_expiration,
        check_locations,
    },
    staging_seed::ENABLED_KEY,
    throttle::{AccountThrottle, AddressThrottle},
    totp_secret::TotpEncryptionKey,
};

/// The root key of the section in `config/<env>.yaml`.
pub const SETTINGS_KEY: &str = "settings";

/// All typed settings of backend3.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Where the built admin UI lives (ADR 0004 §4).
    pub admin_ui: AdminUiSettings,
    /// Where the `/metrics` listener listens (ADR 0023 §9).
    pub metrics: MetricsSettings,
    /// Admin sign-in and the admin session (ADR 0006 §3, §6, §8).
    pub admin_auth: AdminAuthSettings,
    /// When failed sign-in attempts lock an account or a client address
    /// (ADR 0023 §3).
    pub login_throttle: LoginThrottleSettings,
    /// How many passwords are hashed at once
    /// (`crate::models::password_hashing`).
    pub password_hashing: PasswordHashingSettings,
    /// The sanitiser's limits on a rich-text body and on how many admin
    /// writes it cleans at once (editor.md §7.2, `crate::models::content`).
    pub rich_text: RichTextSettings,
    /// The key ring of the integrity tag of every stored rich-text body
    /// (ADR 0013 §6, editor.md §8.1, `crate::models::content`).
    pub content_integrity: ContentIntegritySettings,
    /// The set-up of the job queue's table that `db migrate` runs
    /// (`crate::workers::queue_table`, ADR 0075, ADR 0076).
    pub job_queue: JobQueueSettings,
    /// The migrations that `db migrate` applies
    /// (`crate::workers::migration_locks`, ADR 0079).
    pub migrations: MigrationsSettings,
    /// How uploaded images are optimised (ADR 0015 §7, ADR 0033).
    pub image_optimisation: ImageOptimisationSettings,
    /// The legacy import (data-migration.md §3.3, §4.1).
    pub import: ImportSettings,
    /// Where uploaded media live and how their public URLs start
    /// (ADR 0015 §3, public-api.md §2.3).
    pub media: MediaSettings,
    /// The public website's address, `https://verseghy-gimnazium.net` in
    /// production: absolute, canonical, with no trailing slash. Every link
    /// to the public website that backend3 hands out starts with it, first
    /// the media library's „URL másolása” (ADR 0015 §5), and never with
    /// [`MediaSettings::public_base_url`], the base of the public API's media
    /// URLs. Production reads it from `PUBLIC_SITE_URL`, which has no
    /// default.
    #[serde(deserialize_with = "public_site_url")]
    pub public_site_url: BaseUrl,
    /// Whether the `staging_seed` task may run (ADR 0113).
    pub staging_seed: StagingSeedSettings,
    /// When the sitemap may be written (ADR 0019 §4, ADR 0136). A file
    /// without the section gets its default, which allows nothing.
    #[serde(default)]
    pub sitemap: SitemapSettings,
}

/// The switch of the `staging_seed` task, which fills an empty staging
/// database with invented content (ADR 0113 §2). Only that task reads it,
/// and it is one of four guards: with the switch on, the task still refuses
/// production's addresses, an unconfirmed run and a database that holds a
/// row (`crate::domain::staging_seed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StagingSeedSettings {
    /// `false` in every committed configuration. Production's file reads
    /// `STAGING_SEED_ENABLED`, whose default is `false` too, and only
    /// staging's manifests set it to `true`. A boolean and nothing else: any
    /// other word stops every command, so a misspelt value never counts as
    /// either answer.
    pub enabled: bool,
}

/// The full key of [`StagingSeedSettings::enabled`], for error messages; the
/// same key that the task's refusal names.
pub const STAGING_SEED_ENABLED_KEY: &str = ENABLED_KEY;

/// What the `GenerateSitemap` worker may do (`crate::workers::generate_sitemap`,
/// ADR 0136).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SitemapSettings {
    /// Whether it may write the sitemap although the activity log does not
    /// hold the `import` entries of the posts and pages. `false` when the key
    /// is missing. The local environments set it to `true`, because the
    /// legacy import need not run there; every other environment refuses that
    /// at boot ([`Settings::refuse_sitemap_without_import`]).
    pub allow_without_import: bool,
}

/// The full key of [`SitemapSettings::allow_without_import`], for error
/// messages.
pub const SITEMAP_ALLOW_WITHOUT_IMPORT_KEY: &str = "settings.sitemap.allow_without_import";

/// The full key of [`Settings::public_site_url`], for error messages.
pub const PUBLIC_SITE_URL_KEY: &str = "settings.public_site_url";

/// The environment variable that `config/production.yaml` reads
/// [`Settings::public_site_url`] from, named in error messages.
pub const PUBLIC_SITE_URL_ENV: &str = "PUBLIC_SITE_URL";

/// Reads [`Settings::public_site_url`] and checks it with
/// [`BaseUrl::parse`], as [`public_base_url`] does for the media base URL.
///
/// - `deserializer`: the deserializer at that key.
fn public_site_url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BaseUrl, D::Error> {
    let text = String::deserialize(deserializer)?;
    BaseUrl::parse(&text).map_err(|error| {
        D::Error::custom(format!(
            "the public site address ({PUBLIC_SITE_URL_ENV} in production, such as \
             https://example.org) {error}"
        ))
    })
}

/// The media volume and the base of the public media URLs (ADR 0015 §3).
///
/// The upload model (`src/models/media.rs`) takes this struct as an
/// argument; nothing below it reads the configuration (ADR 0008 rule 2).
/// Relative paths are resolved against the working directory of the
/// process, as the admin UI's `dist_dir` is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaSettings {
    /// The served tree, `/data/app/public` in production: every file the
    /// media server serves as `/storage/<path>`. Every write lands here
    /// through an atomic rename. Uploads refuse to start while it does not
    /// exist (the volume is not mounted).
    pub root: PathBuf,
    /// Upload staging, `/data/backend3/tmp` in production: on the same file
    /// system as `root`, so the rename into place is atomic, and outside the
    /// served tree, so nginx never sees a partial file. Created on the first
    /// upload when it is missing.
    pub tmp_dir: PathBuf,
    /// Deleted files, `/data/backend3/trash` in production, outside the
    /// served tree. The media library's trash uses it.
    pub trash_dir: PathBuf,
    /// The free space, in bytes, below which an upload is refused: 2 GiB
    /// (2,147,483,648) in every committed configuration (ADR 0015 §3).
    pub min_free_bytes: u64,
    /// The base of the absolute media URLs of the public API:
    /// `{public_base_url}/{disk}/{stored path}` (public-api.md §2.3).
    /// Production reads it from `MEDIA_PUBLIC_BASE_URL`, which has no
    /// default. Only `/api/v1` uses it; the admin API's media URLs are
    /// root-relative (ADR 0015 §3).
    #[serde(deserialize_with = "public_base_url")]
    pub public_base_url: BaseUrl,
    /// Whether backend3 serves `/storage` itself: the fallback of ADR 0015
    /// §4, for when the media server cannot share the volume. `false` in
    /// production, development and test, since the separate media server is
    /// the variant in use (research: DECISIONS R9, D43); production reads
    /// `MEDIA_SERVE_STORAGE`, so the fallback can be switched on without a
    /// new image. `true` only in `config/e2e.yaml`, whose server stands in
    /// for the backend3 host with no media server beside it.
    /// `controllers::storage::mount` reads it.
    pub serve_storage: bool,
}

/// The full key of [`MediaSettings::public_base_url`], for error messages.
pub const MEDIA_PUBLIC_BASE_URL_KEY: &str = "settings.media.public_base_url";

/// The environment variable that `config/production.yaml` reads
/// [`MediaSettings::public_base_url`] from, named in error messages.
pub const MEDIA_PUBLIC_BASE_URL_ENV: &str = "MEDIA_PUBLIC_BASE_URL";

/// The key prefix of the media settings, for error messages.
pub const MEDIA_KEY: &str = "settings.media";

/// Reads [`MediaSettings::public_base_url`] and checks it with
/// [`BaseUrl::parse`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path. The example
/// in it ends with `/storage`, which [`BaseUrl::parse`] does not ask for and
/// without which every media URL of the public API would be wrong.
///
/// - `deserializer`: the deserializer at that key.
fn public_base_url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BaseUrl, D::Error> {
    let text = String::deserialize(deserializer)?;
    BaseUrl::parse(&text).map_err(|error| {
        D::Error::custom(format!(
            "the public media base URL ({MEDIA_PUBLIC_BASE_URL_ENV} in production, such as \
             https://example.org/storage) {error}"
        ))
    })
}

/// Settings of admin sign-in and of the admin session (ADR 0006).
///
/// The four values of ADR 0006 §8 have no serde default: every committed
/// configuration writes them out with the ADR's defaults, which the
/// maintainer kept (research: DECISIONS R9, D07), so a missing or misspelt
/// key stops the boot instead of falling back to a value nobody chose. The
/// durations are checked here: each is at least one second, and the
/// absolute session limit at least the two-hour session lifetime. The admin
/// origin has no default either (ADR 0044).
///
/// `Debug` never shows the key: [`TotpEncryptionKey`] prints as redacted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminAuthSettings {
    /// The cipher key of the stored TOTP secrets, derived at boot from the
    /// configured value: base64 of at least 64 random bytes (ADR 0006 §6).
    /// Production reads it from `TOTP_ENCRYPTION_KEY`, which has no default,
    /// and refuses the local environments' value; those use a public
    /// throwaway key that is not a secret.
    #[serde(deserialize_with = "totp_encryption_key")]
    pub totp_encryption_key: TotpEncryptionKey,
    /// `session_absolute_max_secs`: no session refresh sets an expiry later
    /// than the session's `auth_time` plus this (ADR 0006 §1, §8); 43,200 s,
    /// 12 hours, in every committed configuration. At least 7,200 s.
    #[serde(deserialize_with = "absolute_limit")]
    pub session_absolute_max_secs: AbsoluteLimit,
    /// `reset_link_ttl_secs`: how long a one-time reset link stays valid
    /// (ADR 0006 §5, §8); 86,400 s, 24 hours, in every committed
    /// configuration. At least one second.
    #[serde(deserialize_with = "positive_secs")]
    pub reset_link_ttl_secs: NonZeroU64,
    /// `temp_password_ttl_secs`: how long a temporary password stays valid
    /// (ADR 0006 §5, §8); 259,200 s, 72 hours, in every committed
    /// configuration. At least one second.
    #[serde(deserialize_with = "positive_secs")]
    pub temp_password_ttl_secs: NonZeroU64,
    /// `force_change_short_legacy_password`: whether a legacy password
    /// shorter than 12 characters yields only a `password_change` session
    /// (ADR 0006 §6, §8); `true` in every committed configuration.
    pub force_change_short_legacy_password: bool,
    /// The origin the admin UI is served from, written as browsers send it
    /// in the `Origin` header: a cookie-authenticated admin write must carry
    /// exactly this value (ADR 0006 §3, ADR 0044). Production reads it from
    /// `HOST`, the public URL of the app, which ADR 0014 sets to the admin
    /// origin `https://backend3.microshift.verseghy-gimnazium.net`; staging
    /// sets `HOST` to its own host. The local environments write the origin
    /// of their own server (`http://localhost:5150`).
    #[serde(deserialize_with = "admin_origin")]
    pub origin: AdminOrigin,
}

/// The sign-in throttle (ADR 0023 §3).
///
/// No value has a default in the code: every committed configuration writes
/// out the ADR's values, so a missing or misspelt key stops the boot instead
/// of leaving the sign-in with limits nobody chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginThrottleSettings {
    /// The per-account part: `max_failures` consecutive failures (5) lock an
    /// address for `lock_secs` (60); each failure after a lock doubles the
    /// next one, up to `max_lock_secs` (900); the failures are forgotten
    /// `decay_secs` (86,400) after the last one.
    #[serde(deserialize_with = "account_throttle")]
    pub account: AccountThrottle,
    /// The per-address part: after `max_failures` failures (20) from one
    /// client address within `window_secs` (900), its attempts are refused
    /// until the oldest of them is that old. An IPv6 client is counted by its
    /// /64 network (ADR 0050 §3), which is no setting.
    #[serde(deserialize_with = "address_throttle")]
    pub address: AddressThrottle,
}

/// The full key of [`LoginThrottleSettings::account`], for error messages.
pub const LOGIN_THROTTLE_ACCOUNT_KEY: &str = "settings.login_throttle.account";

/// The keys of `settings.login_throttle.account`, as written in the YAML.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountThrottleFields {
    /// The consecutive failures that lock an address.
    max_failures: NonZeroU16,
    /// How long the first lock lasts, in seconds.
    lock_secs: NonZeroU32,
    /// The longest lock, in seconds.
    max_lock_secs: NonZeroU32,
    /// How long after the last failure the failures are forgotten, in
    /// seconds.
    decay_secs: NonZeroU32,
}

/// Reads `settings.login_throttle.account` and checks it with
/// [`AccountThrottle::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the full path: of the one key
/// whose value is 0 or no whole number, or of `account` for two durations
/// that contradict each other, with a message that starts with the key to
/// change.
///
/// - `deserializer`: the deserializer at that key.
fn account_throttle<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<AccountThrottle, D::Error> {
    let fields = AccountThrottleFields::deserialize(deserializer)?;
    AccountThrottle::new(
        fields.max_failures,
        fields.lock_secs,
        fields.max_lock_secs,
        fields.decay_secs,
    )
    .map_err(D::Error::custom)
}

/// The full key of [`LoginThrottleSettings::address`], for error messages.
pub const LOGIN_THROTTLE_ADDRESS_KEY: &str = "settings.login_throttle.address";

/// The keys of `settings.login_throttle.address`, as written in the YAML.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddressThrottleFields {
    /// The failures that fill the window.
    max_failures: NonZeroU16,
    /// How long a failure counts, in seconds.
    window_secs: NonZeroU32,
}

/// Reads `settings.login_throttle.address`. A value that is 0 or no whole
/// number is reported at its key's full path, as for [`account_throttle`].
///
/// - `deserializer`: the deserializer at that key.
fn address_throttle<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<AddressThrottle, D::Error> {
    let fields = AddressThrottleFields::deserialize(deserializer)?;
    Ok(AddressThrottle::new(
        fields.max_failures,
        fields.window_secs,
    ))
}

/// The limits of password hashing (`crate::models::password_hashing`).
///
/// No value has a default in the code, as for the sign-in throttle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordHashingSettings {
    /// How many passwords are hashed at once: `auto` in every committed
    /// configuration, one fewer than the CPUs the process may use and at
    /// least 1, or a number from 1 to 16. Each needs up to 19 MiB
    /// ([`crate::domain::hashing_limits`]). Production reads
    /// `PASSWORD_HASHING_PERMITS`, with `auto` as the default.
    #[serde(deserialize_with = "hash_permits")]
    pub permits: HashPermits,
    /// How many seconds a request waits for its turn before it is answered
    /// `503 server_busy`: 5 in every committed configuration, from 1 to 20.
    #[serde(deserialize_with = "hash_wait")]
    pub wait_secs: HashWait,
}

/// The full key of [`Settings::password_hashing`], for error messages.
pub const PASSWORD_HASHING_KEY: &str = "settings.password_hashing";

/// The environment variable that `config/production.yaml` reads
/// [`PasswordHashingSettings::permits`] from, named in error messages.
pub const PASSWORD_HASHING_PERMITS_ENV: &str = "PASSWORD_HASHING_PERMITS";

/// Reads [`PasswordHashingSettings::permits`]: the text `auto`, or a number
/// that [`HashPermits::fixed`] takes. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn hash_permits<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HashPermits, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    if value == "auto" {
        return Ok(HashPermits::AUTO);
    }
    let fixed = match value.as_u64() {
        Some(permits) => HashPermits::fixed(permits).map_err(|error| error.to_string()),
        None => Err(format!(
            "is {value}, neither `auto` nor a whole number from 1 to {MAX_PERMITS}"
        )),
    };
    fixed.map_err(|problem| {
        D::Error::custom(format!(
            "the number of permits ({PASSWORD_HASHING_PERMITS_ENV} in production) {problem}"
        ))
    })
}

/// Reads [`PasswordHashingSettings::wait_secs`] and checks it with
/// [`HashWait::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn hash_wait<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HashWait, D::Error> {
    HashWait::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// The sanitiser's limits on one rich-text body (editor.md §7.2) and how
/// many admin writes it cleans at once (`crate::models::content`,
/// [`crate::domain::rich_text::run_limits`]).
///
/// The three limits are the ones of [`SanitizePolicy`];
/// [`Settings::from_section`] checks them with [`SanitizePolicy::validate`],
/// so a value that the sanitiser would refuse stops the boot, naming its
/// key. Every other part of the policy (the elements, the embed providers,
/// the image path) is content-v1's, which only a new policy version
/// changes (ADR 0013 §6), so it is no setting. No value has a default in the
/// code, as for the password hashing limits: every committed configuration
/// writes them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RichTextSettings {
    /// The largest body the sanitiser accepts, in bytes: 2 MiB (2097152) in
    /// every committed configuration, from 1 KiB to 16 MiB. A larger one is
    /// refused with `422 content_too_large`.
    pub max_input_bytes: usize,
    /// The deepest element nesting the sanitiser accepts: 256 in every
    /// committed configuration, from 32 to 1024. A deeper one is refused
    /// with `422 content_too_deep`.
    pub max_nesting_depth: usize,
    /// The largest output of one sanitiser pass, in bytes: 8 MiB (8388608) in
    /// every committed configuration, from `max_input_bytes` to 64 MiB.
    pub max_output_bytes: usize,
    /// How many admin writes the sanitiser cleans at once: 2 in every
    /// committed configuration, from 1 to 8 ([`RunPermits`]).
    #[serde(deserialize_with = "run_permits")]
    pub permits: RunPermits,
    /// How many seconds an admin write waits for its turn before it is
    /// answered `503 server_busy`: 5 in every committed configuration, from 1
    /// to 20 ([`RunWait`]).
    #[serde(deserialize_with = "run_wait")]
    pub wait_secs: RunWait,
}

/// The full key of [`Settings::rich_text`], for error messages.
pub const RICH_TEXT_KEY: &str = "settings.rich_text";

impl RichTextSettings {
    /// The sanitiser policy with these limits: content-v1 and the three
    /// limits of the settings.
    #[must_use]
    pub fn policy(&self) -> SanitizePolicy {
        SanitizePolicy {
            max_input_bytes: self.max_input_bytes,
            max_nesting_depth: self.max_nesting_depth,
            max_output_bytes: self.max_output_bytes,
            ..SanitizePolicy::content_v1()
        }
    }
}

/// Reads [`RichTextSettings::permits`] and checks it with
/// [`RunPermits::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn run_permits<'de, D: Deserializer<'de>>(deserializer: D) -> Result<RunPermits, D::Error> {
    RunPermits::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// Reads [`RichTextSettings::wait_secs`] and checks it with
/// [`RunWait::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn run_wait<'de, D: Deserializer<'de>>(deserializer: D) -> Result<RunWait, D::Error> {
    RunWait::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// The key ring of the integrity tag that every stored rich-text body
/// carries (ADR 0013 §6, editor.md §8.1): the current key, which signs, and
/// the previous one, which still verifies during a key rotation (§8.3).
///
/// Neither key has a default in the code. Production reads the current key
/// from `CONTENT_MAC_KEY`, which has no default, and the previous one from
/// `CONTENT_MAC_PREVIOUS_KEY`, whose default, the empty string, means no
/// previous key; the local environments write the public throwaway key and
/// no previous one. Production refuses that throwaway key as either
/// ([`Settings::refuse_published_keys`], ADR 0034 §3). [`Self::ring`]
/// builds the ring, which [`Settings::from_section`] checks once at boot.
///
/// `Debug` never shows a key: [`MacKey`] prints its id only.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentIntegritySettings {
    /// The current key: base64 of at least 32 random bytes (ADR 0023 §11),
    /// the `backend-secrets` key `backend3-content-mac-key` in production.
    #[serde(deserialize_with = "content_mac_key")]
    pub key: MacKey,
    /// The previous key, during a rotation only: the key that was current
    /// before `key`, so that the bodies it tagged are still served verbatim
    /// until `content_normalize` re-tags them. `None` for the empty string,
    /// which every committed configuration but a rotation writes.
    #[serde(deserialize_with = "previous_content_mac_key")]
    pub previous_key: Option<MacKey>,
}

impl ContentIntegritySettings {
    /// The key ring: [`Self::key`] current, then [`Self::previous_key`].
    ///
    /// # Errors
    ///
    /// [`RingError::SameKeyId`] when the previous key is the current one
    /// (or, with a chance of one in four billion, a key whose id collides
    /// with it). [`Settings::from_section`] reports it at
    /// [`CONTENT_MAC_PREVIOUS_KEY_KEY`].
    pub fn ring(&self) -> Result<ContentIntegrity, RingError> {
        let keys = std::iter::once(self.key.clone())
            .chain(self.previous_key.clone())
            .collect();
        ContentIntegrity::new(keys)
    }
}

/// The full key of [`Settings::content_integrity`], for error messages.
pub const CONTENT_INTEGRITY_KEY: &str = "settings.content_integrity";

/// The full key of [`ContentIntegritySettings::key`], for error messages.
pub const CONTENT_MAC_KEY_KEY: &str = "settings.content_integrity.key";

/// The environment variable that `config/production.yaml` reads
/// [`ContentIntegritySettings::key`] from, named in error messages so the
/// operator knows which secret to fix.
pub const CONTENT_MAC_KEY_ENV: &str = "CONTENT_MAC_KEY";

/// The full key of [`ContentIntegritySettings::previous_key`], for error
/// messages.
pub const CONTENT_MAC_PREVIOUS_KEY_KEY: &str = "settings.content_integrity.previous_key";

/// The environment variable that `config/production.yaml` reads
/// [`ContentIntegritySettings::previous_key`] from, named in error messages.
pub const CONTENT_MAC_PREVIOUS_KEY_ENV: &str = "CONTENT_MAC_PREVIOUS_KEY";

/// Reads [`ContentIntegritySettings::key`] with [`MacKey::from_base64`].
///
/// - `deserializer`: the deserializer positioned at the value.
///
/// As for the TOTP key ([`totp_encryption_key`]), the value is read as any
/// JSON value first, so that serde's own type error cannot quote a value
/// that YAML typed as a number or a boolean: the value is the secret. The
/// message names the variable and never the value; `serde_path_to_error`
/// adds the key path.
fn content_mac_key<'de, D: Deserializer<'de>>(deserializer: D) -> Result<MacKey, D::Error> {
    let refuse = |problem: &dyn std::fmt::Display| {
        D::Error::custom(format!(
            "the content MAC key ({CONTENT_MAC_KEY_ENV} in production) {problem}"
        ))
    };
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(configured) => {
            MacKey::from_base64(&configured).map_err(|error| refuse(&error))
        }
        serde_json::Value::Null => Err(refuse(&"is empty")),
        _ => Err(refuse(
            &"is not a string; write it in quotes, as config/production.yaml does",
        )),
    }
}

/// Reads [`ContentIntegritySettings::previous_key`]: `None` for the empty
/// string, otherwise a key as [`content_mac_key`] reads one.
///
/// - `deserializer`: the deserializer positioned at the value.
///
/// A missing key is refused by serde (`deserialize_with` gives the field no
/// default), so a misspelt key cannot pass for "no previous key"; YAML's
/// `null` is refused too, with the spelling to write instead.
fn previous_content_mac_key<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<MacKey>, D::Error> {
    let refuse = |problem: &dyn std::fmt::Display| {
        D::Error::custom(format!(
            "the previous content MAC key ({CONTENT_MAC_PREVIOUS_KEY_ENV} in production) \
             {problem}"
        ))
    };
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(configured) if configured.is_empty() => Ok(None),
        serde_json::Value::String(configured) => MacKey::from_base64(&configured)
            .map(Some)
            .map_err(|error| refuse(&error)),
        _ => Err(refuse(
            &"is not a string; write it in quotes, as config/production.yaml does, or as \"\" \
              when no rotation is under way",
        )),
    }
}

/// The set-up of the job queue's table that `backend3-cli` runs after
/// `db migrate` (`crate::workers::queue_table`, ADR 0075, ADR 0076).
///
/// No value has a default in the code, as for the password hashing limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobQueueSettings {
    /// How many milliseconds the set-up waits for a lock before it gives
    /// up: 2000 in every committed configuration, from 100 to 10000
    /// ([`SetupLockTimeout::new`]). Every reader of `pg_loco_queue`,
    /// `/_readiness` among them, waits behind the set-up for at most this
    /// long (ADR 0076).
    #[serde(deserialize_with = "setup_lock_timeout")]
    pub setup_lock_timeout_ms: SetupLockTimeout,
}

/// The full key of [`JobQueueSettings::setup_lock_timeout_ms`], for error
/// messages.
pub const SETUP_LOCK_TIMEOUT_MS_KEY: &str = "settings.job_queue.setup_lock_timeout_ms";

/// Reads [`JobQueueSettings::setup_lock_timeout_ms`] and checks it with
/// [`SetupLockTimeout::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn setup_lock_timeout<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<SetupLockTimeout, D::Error> {
    SetupLockTimeout::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// The migrations that `backend3-cli db migrate` applies
/// (`crate::workers::migration_locks`, ADR 0079).
///
/// No value has a default in the code, as for the queue's set-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationsSettings {
    /// How many milliseconds each lock request of a migration that
    /// `db migrate` applies waits before the migration gives up: 2000 in
    /// every committed configuration, from 100 to 10000
    /// ([`MigrationLockTimeout::new`]). Every statement that conflicts with
    /// the lock that the migration asks for, the writes of its table and,
    /// for a change of the table's definition, its reads too, waits behind
    /// the migration for at most this long (ADR 0079). Its key for messages
    /// is [`MIGRATION_LOCK_TIMEOUT_MS_KEY`].
    #[serde(deserialize_with = "migration_lock_timeout")]
    pub lock_timeout_ms: MigrationLockTimeout,
}

/// Reads [`MigrationsSettings::lock_timeout_ms`] and checks it with
/// [`MigrationLockTimeout::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn migration_lock_timeout<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<MigrationLockTimeout, D::Error> {
    MigrationLockTimeout::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// The full key of [`AdminAuthSettings::session_absolute_max_secs`], for
/// error messages.
pub const SESSION_ABSOLUTE_MAX_SECS_KEY: &str = "settings.admin_auth.session_absolute_max_secs";
/// The full key of [`AdminAuthSettings::reset_link_ttl_secs`], for error
/// messages.
pub const RESET_LINK_TTL_SECS_KEY: &str = "settings.admin_auth.reset_link_ttl_secs";
/// The full key of [`AdminAuthSettings::temp_password_ttl_secs`], for error
/// messages.
pub const TEMP_PASSWORD_TTL_SECS_KEY: &str = "settings.admin_auth.temp_password_ttl_secs";
/// The full key of [`AdminAuthSettings::force_change_short_legacy_password`],
/// for error messages.
pub const FORCE_CHANGE_SHORT_LEGACY_PASSWORD_KEY: &str =
    "settings.admin_auth.force_change_short_legacy_password";

/// The full key of [`AdminAuthSettings::origin`], for error messages.
pub const ADMIN_ORIGIN_KEY: &str = "settings.admin_auth.origin";

/// The environment variable that `config/production.yaml` reads
/// [`AdminAuthSettings::origin`] from, named in error messages.
pub const ADMIN_ORIGIN_ENV: &str = "HOST";

/// Reads `settings.admin_auth.session_absolute_max_secs` and checks it with
/// [`AbsoluteLimit::new`], whose message says what to set. The error goes
/// back through serde, so [`Settings::from_section`] reports it at the key's
/// full path.
///
/// - `deserializer`: the deserializer at that key.
fn absolute_limit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AbsoluteLimit, D::Error> {
    AbsoluteLimit::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// Reads a lifetime in seconds of `settings.admin_auth` and refuses zero,
/// which would make the credential expire as it is issued (ADR 0006 §8:
/// "each duration must be positive"). A negative or fractional value is
/// already refused as a `u64`. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
fn positive_secs<'de, D: Deserializer<'de>>(deserializer: D) -> Result<NonZeroU64, D::Error> {
    NonZeroU64::new(u64::deserialize(deserializer)?).ok_or_else(|| {
        D::Error::custom(
            "is 0 seconds; a lifetime must be at least 1 second (ADR 0006 §8; see \
             config/production.yaml for the defaults)",
        )
    })
}

/// Reads [`AdminAuthSettings::origin`] and checks it with
/// [`AdminOrigin::parse`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path.
///
/// - `deserializer`: the deserializer at that key.
///
/// A value that is not an origin as browsers send it stops the boot: no
/// `Origin` header would ever match it, so every cookie-authenticated admin
/// write would be refused.
fn admin_origin<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AdminOrigin, D::Error> {
    let text = String::deserialize(deserializer)?;
    AdminOrigin::parse(&text).map_err(|error| {
        D::Error::custom(format!(
            "the admin origin ({ADMIN_ORIGIN_ENV} in production) {error}"
        ))
    })
}

/// The full key of [`AdminAuthSettings::totp_encryption_key`], for error
/// messages.
pub const TOTP_ENCRYPTION_KEY_KEY: &str = "settings.admin_auth.totp_encryption_key";

/// The environment variable that `config/production.yaml` reads
/// [`AdminAuthSettings::totp_encryption_key`] from, named in error messages
/// so the operator knows which secret to fix.
pub const TOTP_ENCRYPTION_KEY_ENV: &str = "TOTP_ENCRYPTION_KEY";

/// Deserializes [`AdminAuthSettings::totp_encryption_key`] from its base64
/// string and derives the cipher key.
///
/// - `deserializer`: the deserializer positioned at the value.
///
/// The error message says what is wrong and which environment variable
/// production reads, but never contains the value. `serde_path_to_error`
/// adds the key path, so [`Settings::from_section`] reports it as
/// `settings.admin_auth.totp_encryption_key`.
///
/// The value is read as any JSON value first, not as a `String`: serde's
/// own type error would quote a value that YAML typed as a number or a
/// boolean, and that value is the secret.
fn totp_encryption_key<'de, D>(deserializer: D) -> Result<TotpEncryptionKey, D::Error>
where
    D: Deserializer<'de>,
{
    let refuse = |problem: &dyn std::fmt::Display| {
        D::Error::custom(format!(
            "the TOTP encryption key ({TOTP_ENCRYPTION_KEY_ENV} in production) {problem}"
        ))
    };
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(configured) => {
            TotpEncryptionKey::from_base64(&configured).map_err(|error| refuse(&error))
        }
        serde_json::Value::Null => Err(refuse(&"is empty")),
        _ => Err(refuse(
            &"is not a string; write it in quotes, as config/production.yaml does",
        )),
    }
}

/// The section that holds the admin session's JWT configuration, for error
/// messages.
pub const JWT_KEY: &str = "auth.jwt";
/// The full key of the session secret, for error messages.
pub const JWT_SECRET_KEY: &str = "auth.jwt.secret";
/// The environment variable that `config/production.yaml` reads
/// [`JWT_SECRET_KEY`] from, named in error messages so the operator knows
/// which secret to fix.
pub const JWT_SECRET_ENV: &str = "JWT_SECRET";
/// The full key of the session token's lifetime, for error messages.
pub const JWT_EXPIRATION_KEY: &str = "auth.jwt.expiration";
/// The full key of where Loco reads the session token, for error messages.
pub const JWT_LOCATION_KEY: &str = "auth.jwt.location";

/// Checks the admin session's JWT configuration, `auth.jwt`, and returns its
/// decoded secret for [`Settings::refuse_published_keys`] (ADR 0006 §1;
/// D92, research: DECISIONS R15). `Hooks::load_config` runs it in every
/// environment, so every command stops before it connects anywhere.
///
/// - `auth`: Loco's `auth` section (`Config::auth`), `None` when the
///   configuration has none.
///
/// The checks run in this order, and the first failure is reported: the
/// section is present; the secret is base64 of at least 64 bytes; the
/// lifetime is two hours; the token is read from the session cookie, then
/// the Bearer header, and nowhere else. The secret comes first because in
/// production it is the one value that comes from the environment; the
/// other two are fixed in `config/production.yaml`.
///
/// # Errors
///
/// [`SettingsError::MissingSessionJwt`], [`SettingsError::SessionSecret`],
/// [`SettingsError::SessionExpiration`] or
/// [`SettingsError::SessionLocations`]. None of them contains the secret.
pub fn check_session_jwt(auth: Option<&Auth>) -> Result<JwtSecret, SettingsError> {
    let jwt = auth
        .and_then(|auth| auth.jwt.as_ref())
        .ok_or(SettingsError::MissingSessionJwt)?;
    let secret = JwtSecret::from_base64(&jwt.secret).map_err(SettingsError::SessionSecret)?;
    check_expiration(jwt.expiration).map_err(SettingsError::SessionExpiration)?;
    let locations = jwt.location.as_ref().map(token_locations);
    check_locations(locations.as_deref()).map_err(SettingsError::SessionLocations)?;
    Ok(secret)
}

/// Copies Loco's token locations into the plain values of
/// [`check_locations`]; a single location is a list of one, as Loco reads
/// it.
///
/// - `config`: the configured `auth.jwt.location`.
fn token_locations(config: &JWTLocationConfig) -> Vec<TokenLocation> {
    let copy = |location: &JWTLocation| match location {
        JWTLocation::Bearer => TokenLocation::Bearer,
        JWTLocation::Cookie { name } => TokenLocation::Cookie { name: name.clone() },
        JWTLocation::Query { name } => TokenLocation::Query { name: name.clone() },
    };
    match config {
        JWTLocationConfig::Single(location) => vec![copy(location)],
        JWTLocationConfig::Multiple(locations) => locations.iter().map(copy).collect(),
    }
}

/// Settings of the `/admin` static router (ADR 0004 §3-§4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminUiSettings {
    /// The Vite build output directory with `index.html` and `assets/`.
    /// Production uses `/app/admin/dist`; tests use the fixture directory
    /// `tests/fixtures/admin-dist`. A relative path is resolved against the
    /// working directory of the process.
    pub dist_dir: PathBuf,
}

/// The full key of [`AdminUiSettings::dist_dir`], for error messages.
pub const ADMIN_UI_DIST_DIR_KEY: &str = "settings.admin_ui.dist_dir";

/// The listener that serves `/metrics`, on a port of its own that no Route
/// targets, so the metrics are never public (ADR 0014, ADR 0023 §9).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsSettings {
    /// The IP address to bind: `0.0.0.0` in production, where the pod's
    /// `metrics` port is reached through its Service, and `127.0.0.1`
    /// elsewhere. An address, not a host name: `localhost` resolves to `::1`
    /// and `127.0.0.1`, and a bind takes the first free one, so a second
    /// server would start on a port the first already holds.
    pub binding: IpAddr,
    /// The port: 9464 in every committed configuration, never 0 and never
    /// `server.port` ([`Settings::check_server_port`]).
    pub port: u16,
}

/// The full key of [`MetricsSettings::binding`], for error messages.
pub const METRICS_BINDING_KEY: &str = "settings.metrics.binding";
/// The full key of [`MetricsSettings::port`], for error messages.
pub const METRICS_PORT_KEY: &str = "settings.metrics.port";

/// How uploaded images are optimised (ADR 0015 §7, ADR 0033). The upload
/// code passes these values to the optimisers; nothing in
/// `src/domain/image_optimise/` reads them itself (ADR 0008).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageOptimisationSettings {
    /// The largest pixel count that is decoded for one image (ADR 0015 §7:
    /// "configurable, default 50 megapixels"); an image above it is refused
    /// from its header. 50,000,000 in every committed configuration; 0 is
    /// refused, because it would refuse every image.
    #[serde(deserialize_with = "pixel_budget")]
    pub pixel_budget: PixelBudget,
    /// The oxipng presets by image size (ADR 0033 §5): `threshold_pixels`,
    /// up to which preset 2 is used, and `large_preset`, the cheaper preset
    /// above it, checked by [`PngEffort::new`]. The production value comes
    /// from a measurement on the production node.
    #[serde(deserialize_with = "png_effort")]
    pub png: PngEffort,
}

/// The full key of [`ImageOptimisationSettings::png`], for error messages.
pub const IMAGE_OPTIMISATION_PNG_KEY: &str = "settings.image_optimisation.png";

/// The full key of [`ImageOptimisationSettings::pixel_budget`], for error
/// messages.
pub const IMAGE_OPTIMISATION_PIXEL_BUDGET_KEY: &str = "settings.image_optimisation.pixel_budget";

/// Reads `settings.image_optimisation.pixel_budget` and checks it with
/// [`PixelBudget::new`], whose message says what to set.
///
/// - `deserializer`: the deserializer at that key.
fn pixel_budget<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PixelBudget, D::Error> {
    PixelBudget::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// The keys of `settings.image_optimisation.png`, as written in the YAML.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PngEffortFields {
    /// [`PngEffort::threshold_pixels`].
    threshold_pixels: u64,
    /// [`PngEffort::large_preset`].
    large_preset: u8,
}

/// Reads `settings.image_optimisation.png` and checks it with
/// [`PngEffort::new`]. The error goes back through serde, so
/// [`Settings::from_section`] reports it at the key's full path, with
/// [`PngEffortError`](crate::domain::image_optimise::PngEffortError)'s
/// message on what to change.
///
/// - `deserializer`: the deserializer at that key.
fn png_effort<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PngEffort, D::Error> {
    let fields = PngEffortFields::deserialize(deserializer)?;
    PngEffort::new(fields.threshold_pixels, fields.large_preset).map_err(D::Error::custom)
}

/// Settings of the legacy import, the `import_mysql` task
/// (data-migration.md §3.3, §4.1). Only that task reads them; it builds the
/// source connection and passes it down (ADR 0008 rules 2 and 3).
///
/// `Debug` never shows the source URL: [`SourceDatabaseUrl`] prints only
/// whether it is set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportSettings {
    /// The connection URL of the legacy MySQL source. Production and
    /// development read it from `IMPORT_SOURCE_DATABASE_URL`, with the empty
    /// string as the default; the empty string and the placeholder
    /// `disabled` both mean unset, and the task then refuses to start.
    #[serde(deserialize_with = "source_database_url")]
    pub source_database_url: SourceDatabaseUrl,
}

/// The full key of [`ImportSettings::source_database_url`], for error
/// messages; the same key that the task's own messages name.
pub const IMPORT_SOURCE_DATABASE_URL_KEY: &str = SOURCE_DATABASE_URL_KEY;

/// Deserializes [`ImportSettings::source_database_url`]: any string, which
/// the task checks when it runs.
///
/// - `deserializer`: the deserializer positioned at the value.
///
/// As for the TOTP key, the value is read as any JSON value first, so that
/// serde's own type error cannot quote a value that YAML typed as a number
/// or a boolean: the value holds the source password. The error names the
/// variable; `serde_path_to_error` adds the key path.
fn source_database_url<'de, D>(deserializer: D) -> Result<SourceDatabaseUrl, D::Error>
where
    D: Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(configured) => Ok(SourceDatabaseUrl::new(configured)),
        _ => Err(D::Error::custom(format!(
            "the import source ({SOURCE_DATABASE_URL_ENV} in production) is not a string; write \
             it in quotes, as config/production.yaml does, or as \"\" when there is no source"
        ))),
    }
}

/// Why the `settings:` section could not be turned into [`Settings`].
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The configuration has no `settings:` section at all.
    #[error(
        "the configuration has no `settings:` section; backend3 needs at least \
         {ADMIN_UI_DIST_DIR_KEY}, {METRICS_BINDING_KEY}, {METRICS_PORT_KEY}, \
         {TOTP_ENCRYPTION_KEY_KEY}, {SESSION_ABSOLUTE_MAX_SECS_KEY}, {RESET_LINK_TTL_SECS_KEY}, \
         {TEMP_PASSWORD_TTL_SECS_KEY}, {FORCE_CHANGE_SHORT_LEGACY_PASSWORD_KEY}, \
         {LOGIN_THROTTLE_ACCOUNT_KEY}, {LOGIN_THROTTLE_ADDRESS_KEY}, \
         {PASSWORD_HASHING_KEY} (permits, wait_secs), {RICH_TEXT_KEY} (max_input_bytes, \
         max_nesting_depth, max_output_bytes, permits, wait_secs), {CONTENT_INTEGRITY_KEY} \
         (key, previous_key), {SETUP_LOCK_TIMEOUT_MS_KEY}, \
         {MIGRATION_LOCK_TIMEOUT_MS_KEY}, \
         {IMAGE_OPTIMISATION_PIXEL_BUDGET_KEY}, \
         {IMAGE_OPTIMISATION_PNG_KEY}, {IMPORT_SOURCE_DATABASE_URL_KEY}, {MEDIA_KEY} \
         (root, tmp_dir, trash_dir, min_free_bytes, public_base_url, serve_storage), \
         {PUBLIC_SITE_URL_KEY} and {STAGING_SEED_ENABLED_KEY}; see config/test.yaml for an example"
    )]
    Missing,
    /// A key is missing, unknown or has the wrong type.
    #[error("invalid configuration at `{path}`: {message}")]
    Invalid {
        /// The full key path, for example `settings.admin_ui.dist_dir`.
        path: String,
        /// What serde found wrong there.
        message: String,
    },
    /// The admin UI directory setting is empty.
    #[error(
        "{ADMIN_UI_DIST_DIR_KEY} is empty; set it to the directory of the built admin UI \
         (for example /app/admin/dist in production)"
    )]
    EmptyDistDir,
    /// Port 0 would make the system pick a random port that nothing knows to
    /// scrape.
    #[error("{METRICS_PORT_KEY} is 0; set a fixed port (9464 in the committed configuration)")]
    MetricsPortZero,
    /// The metrics port is the HTTP server's port.
    #[error(
        "{METRICS_PORT_KEY} and server.port are both {port}; give /metrics a port of its own \
         (9464 in the committed configuration)"
    )]
    MetricsPortIsServerPort {
        /// The port both keys name.
        port: u16,
    },
    /// Production was given the public throwaway TOTP key of the local
    /// environments, which protects nothing (ADR 0034 §3). The message says
    /// where the real key comes from, as ADR 0034 §3 asks; the name of the
    /// `backend-secrets` key is the one ADR 0023 §11 gives, not a value.
    #[error(
        "refusing to start: {TOTP_ENCRYPTION_KEY_KEY} ({TOTP_ENCRYPTION_KEY_ENV}) is the public \
         throwaway key of config/development.yaml, config/test.yaml and config/e2e.yaml, which \
         production refuses; set {TOTP_ENCRYPTION_KEY_ENV} to the key from the secret store \
         (the backend-secrets key backend3-totp-key): base64 of at least 64 random bytes \
         (ADR 0006 §6, ADR 0034 §3)"
    )]
    PublishedTotpKey,
    /// The configuration has no `auth.jwt` section, so no session can be
    /// signed (ADR 0006 §1).
    #[error(
        "the configuration has no `{JWT_KEY}` section; backend3 signs the admin session with it \
         (ADR 0006 §1; see config/test.yaml for an example)"
    )]
    MissingSessionJwt,
    /// The session secret is not base64 of at least 64 bytes (ADR 0006 §1,
    /// ADR 0023 §11). The message has the form of the TOTP key's, and like
    /// it never contains the value.
    #[error(
        "invalid configuration at `{JWT_SECRET_KEY}`: the session secret ({JWT_SECRET_ENV} in \
         production) {0}"
    )]
    SessionSecret(KeyError),
    /// The session lifetime is not two hours (ADR 0006 §1).
    #[error("invalid configuration at `{JWT_EXPIRATION_KEY}`: {0}")]
    SessionExpiration(ExpirationError),
    /// The session token is not read from the session cookie, then the
    /// Bearer header (ADR 0006 §1).
    #[error("invalid configuration at `{JWT_LOCATION_KEY}`: {0}")]
    SessionLocations(LocationsError),
    /// Production was given one of the public throwaway JWT secrets that
    /// this repository publishes (ADR 0034 §3). The message names where it
    /// is published and where the real secret comes from; the name of the
    /// `backend-secrets` key is the one ADR 0023 §11 gives, not a value.
    #[error(
        "refusing to start: {JWT_SECRET_KEY} ({JWT_SECRET_ENV}) is the public throwaway secret \
         of {published_in}, which production refuses; set {JWT_SECRET_ENV} to the secret from \
         the secret store (the backend-secrets key backend3-jwt-secret): base64 of at least 64 \
         random bytes (ADR 0006 §1, ADR 0034 §3)"
    )]
    PublishedJwtSecret {
        /// Where the repository publishes the secret, from
        /// [`PUBLISHED_JWT_SECRETS`](crate::domain::session_jwt::PUBLISHED_JWT_SECRETS).
        /// Not named `source`, which thiserror reads as the error's cause.
        published_in: &'static str,
    },
    /// Production was given the public throwaway content MAC key of the
    /// local environments (ADR 0034 §3): anyone could make a tag that
    /// verifies, so a body written outside backend3 would be served
    /// verbatim. The message names where the real key comes from, the
    /// `backend-secrets` key that ADR 0023 §11 gives, not a value.
    #[error(
        "refusing to start: {CONTENT_MAC_KEY_KEY} ({CONTENT_MAC_KEY_ENV}) is the public throwaway \
         key of config/development.yaml, config/test.yaml and config/e2e.yaml, which production \
         refuses; set {CONTENT_MAC_KEY_ENV} to the key from the secret store (the backend-secrets \
         key backend3-content-mac-key): base64 of at least 32 random bytes (ADR 0013 §6, ADR 0034 \
         §3)"
    )]
    PublishedContentMacKey,
    /// Production was given the public throwaway content MAC key as the
    /// previous key, which verifies like the current one (ADR 0034 §3).
    #[error(
        "refusing to start: {CONTENT_MAC_PREVIOUS_KEY_KEY} ({CONTENT_MAC_PREVIOUS_KEY_ENV}) is the \
         public throwaway key of config/development.yaml, config/test.yaml and config/e2e.yaml, \
         which production refuses; set {CONTENT_MAC_PREVIOUS_KEY_ENV} to the key that was \
         current before the rotation, or leave it empty (ADR 0013 §6, ADR 0034 §3)"
    )]
    PublishedPreviousContentMacKey,
    /// An environment that is not local allows a sitemap before the import
    /// (ADR 0136).
    #[error(
        "refusing to start: {SITEMAP_ALLOW_WITHOUT_IMPORT_KEY} is true in the environment \
         `{environment}`, which only development, test and e2e may set: a sitemap written before \
         the legacy import would replace the one on the media volume with one that lists no post; \
         remove the key or set it to false (ADR 0136)"
    )]
    SitemapWithoutImport {
        /// The environment's name.
        environment: String,
    },
}

impl Settings {
    /// Deserializes and validates the `settings:` section.
    ///
    /// - `section`: the value of `Config::settings`, `None` when the section
    ///   is absent.
    ///
    /// # Errors
    ///
    /// Returns a [`SettingsError`] naming the offending key when the section
    /// is missing, has an unknown or missing key, a value of the wrong type
    /// (a metrics binding that is not an IP address and a metrics port above
    /// 65535 included), an empty `dist_dir`, metrics port 0, a TOTP
    /// encryption key that is not base64 of at least 64 bytes, an absolute
    /// session limit below 7,200 s, a credential lifetime of 0 s, a sign-in
    /// throttle that [`AccountThrottle::new`] refuses, hashing limits that
    /// [`HashPermits::fixed`] or [`HashWait::new`] refuses, rich-text limits
    /// that [`SanitizePolicy::validate`] refuses or run limits that
    /// [`RunPermits::new`] or [`RunWait::new`] refuses, a content MAC key
    /// that is not base64 of at least 32 bytes or a previous one with the
    /// current one's id ([`ContentIntegritySettings::ring`]), a bound of the
    /// queue set-up's lock wait that [`SetupLockTimeout::new`] refuses, a PNG
    /// effort that
    /// [`PngEffort::new`] refuses, a pixel budget of 0, a public media base
    /// URL or a public site address that [`BaseUrl::parse`] refuses, or media
    /// directories that [`check_media_dirs`] refuses.
    pub fn from_section(section: Option<&serde_json::Value>) -> Result<Self, SettingsError> {
        let section = section.ok_or(SettingsError::Missing)?;
        let settings: Self =
            serde_path_to_error::deserialize(section).map_err(|error| SettingsError::Invalid {
                path: match error.path().to_string() {
                    path if path == "." => SETTINGS_KEY.to_owned(),
                    path => format!("{SETTINGS_KEY}.{path}"),
                },
                message: error.inner().to_string(),
            })?;
        if settings.admin_ui.dist_dir.as_os_str().is_empty() {
            return Err(SettingsError::EmptyDistDir);
        }
        if settings.metrics.port == 0 {
            return Err(SettingsError::MetricsPortZero);
        }
        let media = &settings.media;
        check_media_dirs(&media.root, &media.tmp_dir, &media.trash_dir)
            .map_err(media_dirs_error)?;
        // Only the three limits come from the settings, so only they can
        // fail here; the key names the one to fix.
        settings
            .rich_text
            .policy()
            .validate()
            .map_err(|error| SettingsError::Invalid {
                path: format!("{RICH_TEXT_KEY}.{}", error.key),
                message: error.problem,
            })?;
        // The keys were checked one by one; the ring refuses only a previous
        // key that has the current one's id, which is the previous key's
        // fault.
        settings
            .content_integrity
            .ring()
            .map_err(|error| SettingsError::Invalid {
                path: CONTENT_MAC_PREVIOUS_KEY_KEY.to_owned(),
                message: format!(
                    "the previous content MAC key ({CONTENT_MAC_PREVIOUS_KEY_ENV} in production) \
                     has the id of {CONTENT_MAC_KEY_KEY} ({CONTENT_MAC_KEY_ENV}): {error}"
                ),
            })?;
        Ok(settings)
    }

    /// Checks the one rule that spans sections: `settings.metrics.port` is
    /// not `server.port`. `Hooks::load_config` runs it.
    ///
    /// - `server_port`: `server.port` of the same configuration.
    ///
    /// # Errors
    ///
    /// Returns [`SettingsError::MetricsPortIsServerPort`] when the ports are
    /// equal. The bind cannot be relied on to catch it: with
    /// `server.binding: localhost` the HTTP server binds `::1` in
    /// development, so a metrics bind on `127.0.0.1` and the same port
    /// would succeed.
    pub fn check_server_port(&self, server_port: i32) -> Result<(), SettingsError> {
        if i32::from(self.metrics.port) == server_port {
            return Err(SettingsError::MetricsPortIsServerPort {
                port: self.metrics.port,
            });
        }
        Ok(())
    }

    /// Refuses, in production, every key that this public repository
    /// publishes for development, test and e2e (ADR 0034 §2 item 3 allows
    /// them there, §3 refuses them in production): the TOTP encryption key,
    /// the JWT secrets of
    /// [`PUBLISHED_JWT_SECRETS`](crate::domain::session_jwt::PUBLISHED_JWT_SECRETS)
    /// and the content MAC key, as the current key and as the previous one.
    /// `Hooks::load_config` runs it, so every command stops before it
    /// connects anywhere.
    ///
    /// This is the one refusal of published keys that ADR 0034 §3 asks for.
    /// A later slice that publishes a throwaway key adds that key here in
    /// the same PR (ADR 0034 §3, "Who"); `tests/boot/published_keys.rs`
    /// fails on a committed key that this function does not refuse.
    ///
    /// - `environment`: the Loco environment the configuration was loaded
    ///   for. Only [`Environment::Production`] refuses the keys; staging runs
    ///   that environment too. The local environments keep them, because
    ///   fixed values keep their runs reproducible and protect nothing.
    /// - `jwt_secret`: the session secret of the same configuration, from
    ///   [`check_session_jwt`]. It lives in Loco's `auth.jwt` section, which
    ///   these settings do not hold.
    ///
    /// The configuration cannot bring a published key into production by
    /// itself: `config/production.yaml` reads `TOTP_ENCRYPTION_KEY`,
    /// `JWT_SECRET` and `CONTENT_MAC_KEY` with no default, and
    /// `CONTENT_MAC_PREVIOUS_KEY` with the empty one, no previous key. This
    /// check stops the one remaining way, a public value copied into one of
    /// those variables. When several are published, the TOTP key is reported
    /// first, then the JWT secret, then the content MAC keys.
    ///
    /// # Errors
    ///
    /// Returns [`SettingsError::PublishedTotpKey`],
    /// [`SettingsError::PublishedJwtSecret`],
    /// [`SettingsError::PublishedContentMacKey`] or
    /// [`SettingsError::PublishedPreviousContentMacKey`] in production when a
    /// configured key is a published one. The message names the key and the
    /// variable, not the value.
    pub fn refuse_published_keys(
        &self,
        environment: &Environment,
        jwt_secret: &JwtSecret,
    ) -> Result<(), SettingsError> {
        if *environment != Environment::Production {
            return Ok(());
        }
        if self.admin_auth.totp_encryption_key.is_published_local_key() {
            return Err(SettingsError::PublishedTotpKey);
        }
        if let Some(published_in) = jwt_secret.published_in() {
            return Err(SettingsError::PublishedJwtSecret { published_in });
        }
        let integrity = &self.content_integrity;
        if integrity.key.is_published_local_key() {
            return Err(SettingsError::PublishedContentMacKey);
        }
        if integrity
            .previous_key
            .as_ref()
            .is_some_and(MacKey::is_published_local_key)
        {
            return Err(SettingsError::PublishedPreviousContentMacKey);
        }
        Ok(())
    }

    /// Refuses [`SitemapSettings::allow_without_import`] in every environment
    /// but the local ones (ADR 0136): development, test and e2e, the same
    /// list by which the database guard tells them
    /// (`domain::database_target::LOCAL_ONLY_ENVIRONMENTS`). Staging runs the
    /// `production` environment. `Hooks::load_config` runs it, so every
    /// command stops before it connects anywhere.
    ///
    /// - `environment`: the Loco environment the configuration was loaded for.
    ///
    /// # Errors
    ///
    /// Returns [`SettingsError::SitemapWithoutImport`], which names the key
    /// and the environment.
    pub fn refuse_sitemap_without_import(
        &self,
        environment: &Environment,
    ) -> Result<(), SettingsError> {
        let environment = environment.to_string();
        if self.sitemap.allow_without_import
            && classify_environment(&environment) != EnvironmentClass::LocalOnly
        {
            return Err(SettingsError::SitemapWithoutImport { environment });
        }
        Ok(())
    }
}

/// The settings error of a refusal of [`check_media_dirs`]: at the key of
/// the one directory that is empty or has a `..` segment, or at
/// `settings.media` for two that nest, since both keys are at fault then.
///
/// - `error`: the refusal.
fn media_dirs_error(error: MediaDirsError) -> SettingsError {
    let path = match error {
        MediaDirsError::Empty(dir) | MediaDirsError::ParentSegment(dir) => {
            format!("{MEDIA_KEY}.{dir}")
        }
        MediaDirsError::Nested { .. } => MEDIA_KEY.to_owned(),
    };
    SettingsError::Invalid {
        path,
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        rich_text::integrity::PUBLISHED_LOCAL_KEY as PUBLISHED_MAC_KEY,
        session_cookie::SESSION_COOKIE_NAME,
        session_jwt::{PUBLISHED_JWT_SECRETS, SESSION_LIFETIME_SECS},
        totp_secret::{PUBLISHED_LOCAL_KEY, PUBLISHED_LOCAL_KEY_TEXT},
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use loco_rs::config::JWT as JwtConfig;
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use std::net::Ipv4Addr;

    /// A valid metrics sub-section.
    fn metrics() -> Value {
        json!({ "binding": "127.0.0.1", "port": 9464 })
    }

    /// The admin origin of the committed test configuration.
    const ORIGIN: &str = "http://localhost:5150";

    /// A valid `admin_auth` value, with the local environments' key and
    /// the test configuration's admin origin.
    fn admin_auth() -> Value {
        admin_auth_with_key(&json!(PUBLISHED_LOCAL_KEY))
    }

    /// The `admin_auth` value of the committed configurations, with the TOTP
    /// key `key` and the test configuration's admin origin.
    fn admin_auth_with_key(key: &Value) -> Value {
        json!({
            "totp_encryption_key": key,
            "session_absolute_max_secs": 43_200,
            "reset_link_ttl_secs": 86_400,
            "temp_password_ttl_secs": 259_200,
            "force_change_short_legacy_password": true,
            "origin": ORIGIN,
        })
    }

    /// The `login_throttle` value of the committed configurations.
    fn login_throttle() -> Value {
        json!({
            "account": {
                "max_failures": 5,
                "lock_secs": 60,
                "max_lock_secs": 900,
                "decay_secs": 86_400,
            },
            "address": { "max_failures": 20, "window_secs": 900 },
        })
    }

    /// The `password_hashing` value of the committed configurations.
    fn password_hashing() -> Value {
        json!({ "permits": "auto", "wait_secs": 5 })
    }

    /// The `rich_text` value of the committed configurations.
    fn rich_text() -> Value {
        json!({
            "max_input_bytes": 2_097_152,
            "max_nesting_depth": 256,
            "max_output_bytes": 8_388_608,
            "permits": 2,
            "wait_secs": 5,
        })
    }

    /// A content MAC key that this repository does not publish, of
    /// `byte` repeated 32 times: a fixed input of these tests alone. A test
    /// that starts the production configuration makes its key when it runs
    /// (tests/support `cli_content_mac_key`, ADR 0034 §3).
    fn unpublished_mac_key(byte: u8) -> String {
        STANDARD.encode([byte; 32])
    }

    /// A valid `content_integrity` value, with an unpublished key and no
    /// previous one, so that production accepts it unless a test says
    /// otherwise.
    fn content_integrity() -> Value {
        json!({ "key": unpublished_mac_key(0x24), "previous_key": "" })
    }

    /// A complete section whose `content_integrity` is `content_integrity`.
    fn with_content_integrity(content_integrity: Value) -> Value {
        let mut section = section("x", &metrics());
        section["content_integrity"] = content_integrity;
        section
    }

    #[test]
    fn the_content_mac_keys_make_the_ring() {
        let section = with_content_integrity(json!({
            "key": unpublished_mac_key(0x31),
            "previous_key": unpublished_mac_key(0x32),
        }));
        let settings = Settings::from_section(Some(&section)).expect("valid");
        let current = MacKey::new(vec![0x31; 32]).expect("32 bytes");
        let previous = MacKey::new(vec![0x32; 32]).expect("32 bytes");
        assert_eq!(settings.content_integrity.key, current);
        assert_eq!(
            settings.content_integrity.previous_key,
            Some(previous.clone())
        );
        let ring = settings.content_integrity.ring().expect("two keys");
        assert_eq!(ring.current(), &current);
        assert_eq!(
            ring.key_ids().collect::<Vec<_>>(),
            [current.id(), previous.id()]
        );
        // No previous key: a ring of one.
        let section = with_content_integrity(json!({
            "key": PUBLISHED_MAC_KEY,
            "previous_key": "",
        }));
        let settings = Settings::from_section(Some(&section)).expect("valid");
        assert_eq!(settings.content_integrity.previous_key, None);
        let ring = settings.content_integrity.ring().expect("one key");
        assert_eq!(ring.key_ids().count(), 1);
    }

    #[test]
    fn a_missing_malformed_or_short_content_mac_key_names_its_key() {
        let short = STANDARD.encode([0x31_u8; 31]);
        let previous_ok = json!("");
        for (value, problem) in [
            (
                json!(""),
                "the content MAC key (CONTENT_MAC_KEY in production) is empty",
            ),
            (
                json!(null),
                "the content MAC key (CONTENT_MAC_KEY in production) is empty",
            ),
            (
                json!(short),
                "the content MAC key (CONTENT_MAC_KEY in production) decodes to 31 bytes; it \
                 must be base64 of at least 32 random bytes",
            ),
            (
                json!("not base64 at all"),
                "the content MAC key (CONTENT_MAC_KEY in production) is not valid base64",
            ),
            (
                json!(format!("{}\n", unpublished_mac_key(0x31))),
                "the content MAC key (CONTENT_MAC_KEY in production) is not valid base64",
            ),
            (
                json!(12_345),
                "the content MAC key (CONTENT_MAC_KEY in production) is not a string",
            ),
        ] {
            let section = with_content_integrity(json!({
                "key": value,
                "previous_key": previous_ok,
            }));
            let (path, message) = invalid(&section);
            assert_eq!(path, CONTENT_MAC_KEY_KEY, "{value}: {message}");
            assert!(message.starts_with(problem), "{value}: {message}");
            // No message quotes the value.
            assert!(!message.contains("12345"), "{message}");
            assert!(!message.contains(&short), "{message}");
        }
    }

    #[test]
    fn a_malformed_or_short_previous_content_mac_key_or_a_missing_one_names_its_key() {
        let short = STANDARD.encode([0x31_u8; 31]);
        for (value, problem) in [
            (
                json!(short),
                "the previous content MAC key (CONTENT_MAC_PREVIOUS_KEY in production) decodes \
                 to 31 bytes",
            ),
            (
                json!(null),
                "the previous content MAC key (CONTENT_MAC_PREVIOUS_KEY in production) is not a \
                 string",
            ),
            (
                json!("Pasted Secret"),
                "the previous content MAC key (CONTENT_MAC_PREVIOUS_KEY in production) is not \
                 valid base64",
            ),
        ] {
            let section = with_content_integrity(json!({
                "key": unpublished_mac_key(0x31),
                "previous_key": value,
            }));
            let (path, message) = invalid(&section);
            assert_eq!(path, CONTENT_MAC_PREVIOUS_KEY_KEY, "{value}: {message}");
            assert!(message.starts_with(problem), "{value}: {message}");
            assert!(!message.contains("Pasted"), "{message}");
        }
        // No default and no other key.
        for (content_integrity, path, problem) in [
            (
                json!({ "previous_key": "" }),
                CONTENT_INTEGRITY_KEY,
                "missing field `key`",
            ),
            (
                json!({ "key": unpublished_mac_key(0x31) }),
                CONTENT_INTEGRITY_KEY,
                "missing field `previous_key`",
            ),
            (
                json!({ "key": unpublished_mac_key(0x31), "previous_key": "", "key_id": 1 }),
                "settings.content_integrity.key_id",
                "unknown field `key_id`",
            ),
        ] {
            let (found, message) = invalid(&with_content_integrity(content_integrity));
            assert_eq!(found, path, "{message}");
            assert!(message.starts_with(problem), "{message}");
        }
        let mut section = section("x", &metrics());
        section
            .as_object_mut()
            .expect("an object")
            .remove("content_integrity");
        let (path, message) = invalid(&section);
        assert_eq!(path, SETTINGS_KEY, "{message}");
        assert!(
            message.starts_with("missing field `content_integrity`"),
            "{message}"
        );
        assert!(
            SettingsError::Missing
                .to_string()
                .contains("settings.content_integrity (key, previous_key)")
        );
    }

    #[test]
    fn the_previous_content_mac_key_is_never_the_current_one() {
        let key = unpublished_mac_key(0x33);
        let (path, message) = invalid(&with_content_integrity(json!({
            "key": key,
            "previous_key": key,
        })));
        assert_eq!(path, CONTENT_MAC_PREVIOUS_KEY_KEY, "{message}");
        assert!(
            message.starts_with(
                "the previous content MAC key (CONTENT_MAC_PREVIOUS_KEY in production) has the \
                 id of settings.content_integrity.key (CONTENT_MAC_KEY): two keys of the content \
                 MAC key ring have the id "
            ),
            "{message}"
        );
        assert!(!message.contains(&key), "{message}");
    }

    #[test]
    fn production_refuses_the_published_content_mac_key_as_either_key() {
        let totp = STANDARD.encode([0x42_u8; 64]);
        let with_keys = |key: &str, previous: &str| {
            let mut section = with_totp_key(&json!(totp));
            section["content_integrity"] = json!({ "key": key, "previous_key": previous });
            Settings::from_section(Some(&section)).expect("valid")
        };
        let current = with_keys(PUBLISHED_MAC_KEY, "");
        let error = current
            .refuse_published_keys(&Environment::Production, &unpublished_jwt())
            .expect_err("the published key in production");
        assert!(matches!(error, SettingsError::PublishedContentMacKey));
        let message = error.to_string();
        assert!(
            message.starts_with(
                "refusing to start: settings.content_integrity.key (CONTENT_MAC_KEY) is the public \
                 throwaway key of config/development.yaml, config/test.yaml and config/e2e.yaml, \
                 which production refuses; set CONTENT_MAC_KEY to the key from the secret store \
                 (the backend-secrets key backend3-content-mac-key)"
            ),
            "{message}"
        );
        assert!(!message.contains(PUBLISHED_MAC_KEY), "{message}");

        let previous = with_keys(&unpublished_mac_key(0x34), PUBLISHED_MAC_KEY);
        let error = previous
            .refuse_published_keys(&Environment::Production, &unpublished_jwt())
            .expect_err("the published key as the previous one");
        assert!(matches!(
            error,
            SettingsError::PublishedPreviousContentMacKey
        ));
        let message = error.to_string();
        assert!(
            message.contains(CONTENT_MAC_PREVIOUS_KEY_KEY)
                && message.contains(CONTENT_MAC_PREVIOUS_KEY_ENV),
            "{message}"
        );

        // Keys of its own pass; the local environments keep the published
        // one; and the TOTP key and the JWT secret are reported first.
        let own = with_keys(&unpublished_mac_key(0x35), &unpublished_mac_key(0x36));
        assert!(
            own.refuse_published_keys(&Environment::Production, &unpublished_jwt())
                .is_ok()
        );
        for environment in [
            Environment::Development,
            Environment::Test,
            Environment::Any("e2e".to_owned()),
        ] {
            assert!(
                current
                    .refuse_published_keys(&environment, &published_jwt(0))
                    .is_ok(),
                "{environment}"
            );
        }
        assert!(matches!(
            current.refuse_published_keys(&Environment::Production, &published_jwt(0)),
            Err(SettingsError::PublishedJwtSecret { .. })
        ));
    }

    #[test]
    fn debug_never_shows_a_content_mac_key() {
        let section = with_content_integrity(json!({
            "key": PUBLISHED_MAC_KEY,
            "previous_key": unpublished_mac_key(0x37),
        }));
        let printed = format!("{:?}", Settings::from_section(Some(&section)));
        assert!(printed.contains("MacKey(id "), "{printed}");
        assert!(!printed.contains(PUBLISHED_MAC_KEY), "{printed}");
        assert!(!printed.contains(&unpublished_mac_key(0x37)), "{printed}");
    }

    /// The `job_queue` value of the committed configurations.
    fn job_queue() -> Value {
        json!({ "setup_lock_timeout_ms": 2000 })
    }

    /// A complete section whose `job_queue` is `job_queue`.
    fn with_job_queue(job_queue: Value) -> Value {
        let mut section = section("x", &metrics());
        section["job_queue"] = job_queue;
        section
    }

    #[test]
    fn the_queue_set_up_s_lock_wait_is_bounded_in_milliseconds() {
        for millis in [100, 2000, 10_000] {
            let section = with_job_queue(json!({ "setup_lock_timeout_ms": millis }));
            let settings = Settings::from_section(Some(&section)).expect("valid");
            assert_eq!(settings.job_queue.setup_lock_timeout_ms.millis(), millis);
        }
        for (value, problem) in [
            (
                json!(0),
                "is 0; set a whole number of milliseconds from 100 to 10000",
            ),
            (json!(99), "is 99; set a whole number of milliseconds"),
            (
                json!(10_001),
                "is 10001; set a whole number of milliseconds",
            ),
            (json!(-1), "invalid value: integer `-1`"),
            (json!("2s"), "invalid type: string"),
            (json!(null), "invalid type: null"),
        ] {
            let found = invalid(&with_job_queue(json!({ "setup_lock_timeout_ms": value })));
            assert_eq!(found.0, SETUP_LOCK_TIMEOUT_MS_KEY, "{value}: {}", found.1);
            assert!(found.1.starts_with(problem), "{value}: {}", found.1);
        }
        // No default, and no other key.
        for (job_queue, path, problem) in [
            (
                json!({}),
                "settings.job_queue".to_owned(),
                "missing field `setup_lock_timeout_ms`",
            ),
            (
                json!({ "setup_lock_timeout_ms": 2000, "statement_timeout_ms": 1 }),
                "settings.job_queue.statement_timeout_ms".to_owned(),
                "unknown field `statement_timeout_ms`",
            ),
        ] {
            let found = invalid(&with_job_queue(job_queue));
            assert_eq!(found.0, path, "{}", found.1);
            assert!(found.1.starts_with(problem), "{}", found.1);
        }
        let mut section = section("x", &metrics());
        section
            .as_object_mut()
            .expect("an object")
            .remove("job_queue");
        let found = invalid(&section);
        assert_eq!(found.0, SETTINGS_KEY, "{}", found.1);
        assert!(
            found.1.starts_with("missing field `job_queue`"),
            "{}",
            found.1
        );
    }

    /// The `migrations` value of the committed configurations.
    fn migrations() -> Value {
        json!({ "lock_timeout_ms": 2000 })
    }

    /// A complete section whose `migrations` is `migrations`.
    fn with_migrations(migrations: Value) -> Value {
        let mut section = section("x", &metrics());
        section["migrations"] = migrations;
        section
    }

    #[test]
    fn the_migrations_lock_wait_is_bounded_in_milliseconds() {
        for millis in [100, 2000, 10_000] {
            let section = with_migrations(json!({ "lock_timeout_ms": millis }));
            let settings = Settings::from_section(Some(&section)).expect("valid");
            assert_eq!(settings.migrations.lock_timeout_ms.millis(), millis);
            // The two bounds are independent keys.
            assert_eq!(settings.job_queue.setup_lock_timeout_ms.millis(), 2000);
        }
        for (value, problem) in [
            (
                json!(0),
                "is 0; set a whole number of milliseconds from 100 to 10000",
            ),
            (json!(99), "is 99; set a whole number of milliseconds"),
            (
                json!(10_001),
                "is 10001; set a whole number of milliseconds",
            ),
            (json!(-1), "invalid value: integer `-1`"),
            (json!(2000.5), "invalid type: floating point"),
            (json!("2s"), "invalid type: string"),
            (json!(null), "invalid type: null"),
        ] {
            let found = invalid(&with_migrations(json!({ "lock_timeout_ms": value })));
            assert_eq!(
                found.0, MIGRATION_LOCK_TIMEOUT_MS_KEY,
                "{value}: {}",
                found.1
            );
            assert!(found.1.starts_with(problem), "{value}: {}", found.1);
        }
        // No default, and no other key: no statement_timeout either.
        for (migrations, path, problem) in [
            (
                json!({}),
                "settings.migrations".to_owned(),
                "missing field `lock_timeout_ms`",
            ),
            (
                json!({ "lock_timeout_ms": 2000, "statement_timeout_ms": 1 }),
                "settings.migrations.statement_timeout_ms".to_owned(),
                "unknown field `statement_timeout_ms`",
            ),
        ] {
            let found = invalid(&with_migrations(migrations));
            assert_eq!(found.0, path, "{}", found.1);
            assert!(found.1.starts_with(problem), "{}", found.1);
        }
        let mut section = section("x", &metrics());
        section
            .as_object_mut()
            .expect("an object")
            .remove("migrations");
        let found = invalid(&section);
        assert_eq!(found.0, SETTINGS_KEY, "{}", found.1);
        assert!(
            found.1.starts_with("missing field `migrations`"),
            "{}",
            found.1
        );
    }

    /// A complete section whose `login_throttle.<part>.<key>` is `value`, or
    /// has no `<key>` when `value` is `None`.
    fn with_throttle(part: &str, key: &str, value: Option<Value>) -> Value {
        let mut section = section("x", &metrics());
        let part = section["login_throttle"][part]
            .as_object_mut()
            .expect("an object");
        match value {
            Some(value) => part.insert(key.to_owned(), value),
            None => part.remove(key),
        };
        section
    }

    #[test]
    fn bad_throttle_values_name_their_key() {
        let account = |key: &str| format!("{LOGIN_THROTTLE_ACCOUNT_KEY}.{key}");
        let zero = "invalid value: integer `0`, expected a nonzero";
        for (key, value, path, expected) in [
            ("max_failures", json!(0), account("max_failures"), zero),
            ("lock_secs", json!(0), account("lock_secs"), zero),
            ("max_lock_secs", json!(0), account("max_lock_secs"), zero),
            ("decay_secs", json!(0), account("decay_secs"), zero),
            (
                "lock_secs",
                json!(-60),
                account("lock_secs"),
                "invalid value: integer `-60`",
            ),
            (
                "decay_secs",
                json!("24h"),
                account("decay_secs"),
                "invalid type: string",
            ),
            ("extra", json!(1), account("extra"), "unknown field `extra`"),
            // Two durations that contradict each other.
            (
                "max_lock_secs",
                json!(59),
                LOGIN_THROTTLE_ACCOUNT_KEY.to_owned(),
                "max_lock_secs is 59, less than lock_secs (60);",
            ),
            (
                "decay_secs",
                json!(899),
                LOGIN_THROTTLE_ACCOUNT_KEY.to_owned(),
                "decay_secs is 899, less than max_lock_secs (900);",
            ),
        ] {
            let found = invalid(&with_throttle("account", key, Some(value.clone())));
            assert_eq!(found.0, path, "{key} = {value}: {}", found.1);
            assert!(
                found.1.starts_with(expected),
                "{key} = {value}: {}",
                found.1
            );
        }
        // No default: a missing key stops the boot and names it.
        for key in ["max_failures", "lock_secs", "max_lock_secs", "decay_secs"] {
            assert_eq!(
                invalid(&with_throttle("account", key, None)),
                (
                    LOGIN_THROTTLE_ACCOUNT_KEY.to_owned(),
                    format!("missing field `{key}`")
                )
            );
        }
    }

    #[test]
    fn bad_address_throttle_values_name_their_key() {
        for (key, value, expected) in [
            (
                "max_failures",
                json!(0),
                "invalid value: integer `0`, expected a nonzero",
            ),
            (
                "max_failures",
                json!(65_536),
                "invalid value: integer `65536`",
            ),
            (
                "window_secs",
                json!(0),
                "invalid value: integer `0`, expected a nonzero",
            ),
            ("window_secs", json!("15m"), "invalid type: string"),
            ("extra", json!(1), "unknown field `extra`"),
        ] {
            let (path, message) = invalid(&with_throttle("address", key, Some(value.clone())));
            assert_eq!(path, format!("{LOGIN_THROTTLE_ADDRESS_KEY}.{key}"));
            assert!(message.starts_with(expected), "{key} = {value}: {message}");
        }
        // No default: a missing key, or the whole part, stops the boot.
        for key in ["max_failures", "window_secs"] {
            assert_eq!(
                invalid(&with_throttle("address", key, None)),
                (
                    LOGIN_THROTTLE_ADDRESS_KEY.to_owned(),
                    format!("missing field `{key}`")
                )
            );
        }
        let mut section = section("x", &metrics());
        let throttle = section["login_throttle"]
            .as_object_mut()
            .expect("an object");
        throttle.remove("address");
        assert_eq!(
            invalid(&section),
            (
                "settings.login_throttle".to_owned(),
                "missing field `address`".to_owned()
            )
        );
    }

    /// A complete section whose `password_hashing` value is `limits`.
    fn with_password_hashing(limits: Value) -> Value {
        let mut section = section("x", &metrics());
        section["password_hashing"] = limits;
        section
    }

    #[test]
    fn the_hashing_limits_are_auto_or_a_number() {
        for (permits, expected) in [
            (json!("auto"), HashPermits::AUTO),
            (json!(1), HashPermits::fixed(1).expect("in range")),
            (json!(16), HashPermits::fixed(16).expect("in range")),
        ] {
            let section = with_password_hashing(json!({ "permits": permits, "wait_secs": 20 }));
            let settings = Settings::from_section(Some(&section)).expect("valid");
            assert_eq!(
                settings.password_hashing,
                PasswordHashingSettings {
                    permits: expected,
                    wait_secs: HashWait::new(20).expect("in range"),
                }
            );
        }
    }

    #[test]
    fn bad_hashing_limits_name_their_key_and_what_to_set() {
        let key = |key: &str| format!("{PASSWORD_HASHING_KEY}.{key}");
        let permits = "the number of permits (PASSWORD_HASHING_PERMITS in production) is ";
        for (value, problem) in [
            (json!(0), "0; set `auto`"),
            (json!(17), "17; set `auto`"),
            (
                json!(-1),
                "-1, neither `auto` nor a whole number from 1 to 16",
            ),
            (json!(1.5), "1.5, neither"),
            (json!("2"), "\"2\", neither"),
            (json!("AUTO"), "\"AUTO\", neither"),
            // An empty variable.
            (json!(null), "null, neither"),
        ] {
            let found = invalid(&with_password_hashing(
                json!({ "permits": value, "wait_secs": 5 }),
            ));
            assert_eq!(found.0, key("permits"), "{value}: {}", found.1);
            assert!(
                found.1.starts_with(&format!("{permits}{problem}")),
                "{value}: {}",
                found.1
            );
        }
        for (value, problem) in [
            (json!(0), "is 0; set a whole number of seconds from 1 to 20"),
            (json!(21), "is 21; set a whole number of seconds"),
            (json!(-5), "invalid value: integer `-5`"),
            (json!("5s"), "invalid type: string"),
        ] {
            let found = invalid(&with_password_hashing(
                json!({ "permits": "auto", "wait_secs": value }),
            ));
            assert_eq!(found.0, key("wait_secs"), "{value}: {}", found.1);
            assert!(found.1.starts_with(problem), "{value}: {}", found.1);
        }
        // No default, and no other key.
        for (limits, path, problem) in [
            (
                json!({ "wait_secs": 5 }),
                PASSWORD_HASHING_KEY.to_owned(),
                "missing field `permits`",
            ),
            (
                json!({ "permits": "auto" }),
                PASSWORD_HASHING_KEY.to_owned(),
                "missing field `wait_secs`",
            ),
            (
                json!({ "permits": "auto", "wait_secs": 5, "threads": 2 }),
                key("threads"),
                "unknown field `threads`",
            ),
        ] {
            let found = invalid(&with_password_hashing(limits));
            assert_eq!(found.0, path, "{}", found.1);
            assert!(found.1.starts_with(problem), "{}", found.1);
        }
    }

    /// A complete section whose `rich_text` value is [`rich_text`] with the
    /// key `key` set to `value`, or left out for `None`.
    fn with_rich_text(key: &str, value: Option<Value>) -> Value {
        let mut section = section("x", &metrics());
        let rich_text = section["rich_text"].as_object_mut().expect("an object");
        match value {
            Some(value) => rich_text.insert(key.to_owned(), value),
            None => rich_text.remove(key),
        };
        section
    }

    #[test]
    fn the_rich_text_limits_build_content_v1_with_them() {
        let smaller = with_rich_text("max_input_bytes", Some(json!(4096)));
        let settings = Settings::from_section(Some(&smaller)).expect("valid");
        assert_eq!(
            settings.rich_text.policy(),
            SanitizePolicy {
                max_input_bytes: 4096,
                ..SanitizePolicy::content_v1()
            }
        );
        // The committed values are the sanitiser's defaults.
        let committed = section("x", &metrics());
        let settings = Settings::from_section(Some(&committed)).expect("valid");
        assert_eq!(settings.rich_text.policy(), SanitizePolicy::content_v1());
        assert_eq!(settings.rich_text.permits.count().get(), 2);
        assert_eq!(
            settings.rich_text.wait_secs.duration(),
            std::time::Duration::from_secs(5)
        );
    }

    #[test]
    fn bad_rich_text_limits_name_their_key_and_what_to_set() {
        let key = |key: &str| format!("{RICH_TEXT_KEY}.{key}");
        for (name, value, problem) in [
            // The sanitiser's own checks (editor.md §7.2).
            ("max_input_bytes", json!(1023), "must be from 1024 to"),
            ("max_input_bytes", json!(16_777_217), "must be from 1024 to"),
            ("max_nesting_depth", json!(31), "must be from 32 to 1024"),
            ("max_nesting_depth", json!(1025), "must be from 32 to 1024"),
            // Below the input limit, an unchanged body of the largest size
            // would be refused.
            ("max_output_bytes", json!(2_097_151), "must be from"),
            ("max_output_bytes", json!(67_108_865), "must be from"),
            // Serde's.
            ("max_input_bytes", json!(-1), "invalid value: integer `-1`"),
            ("max_nesting_depth", json!("256"), "invalid type: string"),
            // The run limits.
            ("permits", json!(0), "is 0; set a whole number from 1 to 8"),
            ("permits", json!(9), "is 9; set a whole number from 1 to 8"),
            ("permits", json!("auto"), "invalid type: string"),
            ("wait_secs", json!(0), "is 0; set a whole number of seconds"),
            (
                "wait_secs",
                json!(21),
                "is 21; set a whole number of seconds",
            ),
            // No other key.
            ("threads", json!(2), "unknown field `threads`"),
        ] {
            let found = invalid(&with_rich_text(name, Some(value.clone())));
            assert_eq!(found.0, key(name), "{name} = {value}: {}", found.1);
            assert!(
                found.1.starts_with(problem),
                "{name} = {value}: {}",
                found.1
            );
        }
        // No default: every key is written out.
        for name in [
            "max_input_bytes",
            "max_nesting_depth",
            "max_output_bytes",
            "permits",
            "wait_secs",
        ] {
            assert_eq!(
                invalid(&with_rich_text(name, None)),
                (RICH_TEXT_KEY.to_owned(), format!("missing field `{name}`"))
            );
        }
    }

    /// The `public_site_url` of the committed test configuration.
    const SITE_URL: &str = "http://localhost";

    /// The `staging_seed` value of the committed configuration files: off.
    fn staging_seed() -> Value {
        json!({ "enabled": false })
    }

    /// The `image_optimisation` value of the committed configuration files.
    fn image_optimisation() -> Value {
        json!({ "pixel_budget": 50_000_000, "png": png() })
    }

    /// A valid `media` value: three sibling directories, 2 GiB of reserve
    /// and a local base URL.
    fn media() -> Value {
        json!({
            "root": "target/media/test/public",
            "tmp_dir": "target/media/test/tmp",
            "trash_dir": "target/media/test/trash",
            "min_free_bytes": 2_147_483_648_u64,
            "public_base_url": "http://localhost/storage",
            "serve_storage": false,
        })
    }

    /// A complete section whose `media` value is `media`.
    fn with_media(media: &Value) -> Value {
        json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "media": media,
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
            "import": import(),
        })
    }

    /// [`media`] with the key `key` set to `value`.
    fn media_with(key: &str, value: &Value) -> Value {
        let mut media = media();
        media[key] = value.clone();
        media
    }

    /// The PNG effort of the committed configuration files.
    fn png() -> Value {
        json!({ "threshold_pixels": 6_000_000, "large_preset": 0 })
    }

    /// The `import` value of the committed test configuration: no source.
    fn import() -> Value {
        json!({ "source_database_url": "" })
    }

    /// A complete section with the import source replaced by `source`.
    fn with_import_source(source: &Value) -> Value {
        json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "import": { "source_database_url": source },
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
        })
    }

    /// A complete section with the given admin UI directory and metrics
    /// sub-section, the local environments' TOTP key and the committed
    /// image optimisation values.
    fn section(dist_dir: &str, metrics: &Value) -> Value {
        with_png(dist_dir, metrics, &png())
    }

    /// A complete section with the given admin UI directory, metrics
    /// sub-section and PNG effort.
    fn with_png(dist_dir: &str, metrics: &Value, png: &Value) -> Value {
        json!({
            "admin_ui": { "dist_dir": dist_dir },
            "metrics": metrics,
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": { "pixel_budget": 50_000_000, "png": png },
            "import": import(),
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
        })
    }

    /// A complete section whose `admin_ui` value is `admin_ui`.
    fn with_admin_ui(admin_ui: &Value) -> Value {
        json!({
            "admin_ui": admin_ui,
            "metrics": metrics(),
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "import": import(),
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
        })
    }

    /// A complete section with the TOTP key replaced by `key`.
    fn with_totp_key(key: &Value) -> Value {
        json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth_with_key(key),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "import": import(),
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
        })
    }

    /// The `Invalid` error of `section`, as (path, message).
    fn invalid(section: &Value) -> (String, String) {
        match Settings::from_section(Some(section)) {
            Err(SettingsError::Invalid { path, message }) => (path, message),
            other => panic!("{section}: expected Invalid, got {other:?}"),
        }
    }

    /// The settings of a complete section with the TOTP key `key`.
    fn settings_with_totp_key(key: &str) -> Settings {
        Settings::from_section(Some(&with_totp_key(&json!(key)))).expect("valid")
    }

    /// A session secret that this repository does not publish: a fixed
    /// input of the comparison alone. A test that starts the production
    /// configuration uses a secret made when it runs (tests/support
    /// `cli_jwt_secret`, ADR 0034 §3).
    fn unpublished_jwt() -> JwtSecret {
        JwtSecret::from_base64(&STANDARD.encode([0x42_u8; 64])).expect("valid")
    }

    /// The published JWT secret at `index` of [`PUBLISHED_JWT_SECRETS`].
    fn published_jwt(index: usize) -> JwtSecret {
        JwtSecret::from_base64(&STANDARD.encode(PUBLISHED_JWT_SECRETS[index].text)).expect("valid")
    }

    /// The session cookie, then Bearer: the locations of ADR 0006 §1.
    fn session_locations() -> JWTLocationConfig {
        JWTLocationConfig::Multiple(vec![
            JWTLocation::Cookie {
                name: SESSION_COOKIE_NAME.to_owned(),
            },
            JWTLocation::Bearer,
        ])
    }

    /// An `auth` section with the given secret, lifetime and locations.
    fn auth(secret: &str, expiration: u64, location: Option<JWTLocationConfig>) -> Auth {
        Auth {
            jwt: Some(JwtConfig {
                location,
                secret: secret.to_owned(),
                expiration,
            }),
            ..Auth::default()
        }
    }

    /// An `auth` section as the committed configurations write it, with
    /// `secret`.
    fn session_auth(secret: &str) -> Auth {
        auth(secret, SESSION_LIFETIME_SECS, Some(session_locations()))
    }

    #[test]
    fn parses_a_complete_section() {
        let section = section("/app/admin/dist", &metrics());
        assert_eq!(
            Settings::from_section(Some(&section)).expect("valid"),
            Settings {
                admin_ui: AdminUiSettings {
                    dist_dir: PathBuf::from("/app/admin/dist"),
                },
                metrics: MetricsSettings {
                    binding: Ipv4Addr::LOCALHOST.into(),
                    port: 9464,
                },
                admin_auth: AdminAuthSettings {
                    totp_encryption_key: TotpEncryptionKey::from_base64(PUBLISHED_LOCAL_KEY)
                        .expect("valid"),
                    session_absolute_max_secs: AbsoluteLimit::new(43_200).expect("valid"),
                    reset_link_ttl_secs: NonZeroU64::new(86_400).expect("positive"),
                    temp_password_ttl_secs: NonZeroU64::new(259_200).expect("positive"),
                    force_change_short_legacy_password: true,
                    origin: AdminOrigin::parse(ORIGIN).expect("valid"),
                },
                password_hashing: PasswordHashingSettings {
                    permits: HashPermits::AUTO,
                    wait_secs: HashWait::new(5).expect("in range"),
                },
                rich_text: RichTextSettings {
                    max_input_bytes: 2_097_152,
                    max_nesting_depth: 256,
                    max_output_bytes: 8_388_608,
                    permits: RunPermits::new(2).expect("in range"),
                    wait_secs: RunWait::new(5).expect("in range"),
                },
                content_integrity: ContentIntegritySettings {
                    key: MacKey::new(vec![0x24; 32]).expect("32 bytes"),
                    previous_key: None,
                },
                job_queue: JobQueueSettings {
                    setup_lock_timeout_ms: SetupLockTimeout::new(2000).expect("in range"),
                },
                migrations: MigrationsSettings {
                    lock_timeout_ms: MigrationLockTimeout::new(2000).expect("in range"),
                },
                login_throttle: LoginThrottleSettings {
                    account: AccountThrottle::new(
                        NonZeroU16::new(5).expect("positive"),
                        NonZeroU32::new(60).expect("positive"),
                        NonZeroU32::new(900).expect("positive"),
                        NonZeroU32::new(86_400).expect("positive"),
                    )
                    .expect("in order"),
                    address: AddressThrottle::new(
                        NonZeroU16::new(20).expect("positive"),
                        NonZeroU32::new(900).expect("positive"),
                    ),
                },
                image_optimisation: ImageOptimisationSettings {
                    pixel_budget: PixelBudget::DEFAULT,
                    png: PngEffort::DEFAULT,
                },
                import: ImportSettings {
                    source_database_url: SourceDatabaseUrl::new(String::new()),
                },
                media: MediaSettings {
                    root: PathBuf::from("target/media/test/public"),
                    tmp_dir: PathBuf::from("target/media/test/tmp"),
                    trash_dir: PathBuf::from("target/media/test/trash"),
                    min_free_bytes: 2_147_483_648,
                    public_base_url: BaseUrl::parse("http://localhost/storage").expect("valid"),
                    serve_storage: false,
                },
                public_site_url: BaseUrl::parse(SITE_URL).expect("valid"),
                staging_seed: StagingSeedSettings { enabled: false },
                // The section leaves it out, as a file may.
                sitemap: SitemapSettings {
                    allow_without_import: false,
                },
            }
        );
    }

    /// A complete section whose `admin_auth.<key>` is `value`, or has no
    /// `<key>` when `value` is `None`.
    fn with_admin_auth(key: &str, value: Option<Value>) -> Value {
        let mut admin_auth = admin_auth();
        let members = admin_auth.as_object_mut().expect("an object");
        match value {
            Some(value) => members.insert(key.to_owned(), value),
            None => members.remove(key),
        };
        json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth,
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "import": import(),
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
        })
    }

    /// The `admin_auth` settings of a section whose `admin_auth.<key>` is
    /// `value`.
    fn admin_auth_where(key: &str, value: Value) -> AdminAuthSettings {
        Settings::from_section(Some(&with_admin_auth(key, Some(value))))
            .unwrap_or_else(|error| panic!("{key}: {error}"))
            .admin_auth
    }

    #[test]
    fn the_session_limits_and_credential_lifetimes_are_read_as_configured() {
        assert_eq!(
            admin_auth_where("session_absolute_max_secs", json!(7200))
                .session_absolute_max_secs
                .secs(),
            7200
        );
        assert_eq!(
            admin_auth_where("session_absolute_max_secs", json!(u64::MAX))
                .session_absolute_max_secs
                .secs(),
            u64::MAX
        );
        assert_eq!(
            admin_auth_where("reset_link_ttl_secs", json!(1))
                .reset_link_ttl_secs
                .get(),
            1
        );
        assert_eq!(
            admin_auth_where("temp_password_ttl_secs", json!(1))
                .temp_password_ttl_secs
                .get(),
            1
        );
        assert!(
            !admin_auth_where("force_change_short_legacy_password", json!(false))
                .force_change_short_legacy_password
        );
    }

    #[test]
    fn bad_session_limits_and_credential_lifetimes_name_their_key() {
        // ADR 0006 §8: "each duration must be positive, and
        // session_absolute_max_secs must be at least the 7,200 s token
        // lifetime". Each refusal names the full key and says what to set.
        let absolute = "is {} seconds; the absolute session limit must be at least 7200 seconds";
        let lifetime = "is 0 seconds; a lifetime must be at least 1 second";
        let cases = [
            (
                "session_absolute_max_secs",
                json!(0),
                absolute.replace("{}", "0"),
            ),
            (
                "session_absolute_max_secs",
                json!(7199),
                absolute.replace("{}", "7199"),
            ),
            (
                "session_absolute_max_secs",
                json!(-1),
                "invalid value: integer `-1`".to_owned(),
            ),
            (
                "session_absolute_max_secs",
                json!("12h"),
                "invalid type: string".to_owned(),
            ),
            (
                "session_absolute_max_secs",
                json!(43_200.5),
                "invalid type: floating point".to_owned(),
            ),
            ("reset_link_ttl_secs", json!(0), lifetime.to_owned()),
            (
                "reset_link_ttl_secs",
                json!(-86_400),
                "invalid value: integer".to_owned(),
            ),
            ("temp_password_ttl_secs", json!(0), lifetime.to_owned()),
            (
                "temp_password_ttl_secs",
                Value::Null,
                "invalid type: null".to_owned(),
            ),
            (
                "force_change_short_legacy_password",
                json!("yes"),
                "invalid type: string".to_owned(),
            ),
            (
                "force_change_short_legacy_password",
                json!(1),
                "invalid type: integer".to_owned(),
            ),
        ];
        for (key, value, expected) in cases {
            let (path, message) = invalid(&with_admin_auth(key, Some(value.clone())));
            assert_eq!(
                path,
                format!("settings.admin_auth.{key}"),
                "{value}: {message}"
            );
            assert!(message.starts_with(&expected), "{key} = {value}: {message}");
        }
        // The key constants are the paths the errors name.
        for (key, constant) in [
            ("session_absolute_max_secs", SESSION_ABSOLUTE_MAX_SECS_KEY),
            ("reset_link_ttl_secs", RESET_LINK_TTL_SECS_KEY),
            ("temp_password_ttl_secs", TEMP_PASSWORD_TTL_SECS_KEY),
            (
                "force_change_short_legacy_password",
                FORCE_CHANGE_SHORT_LEGACY_PASSWORD_KEY,
            ),
        ] {
            assert_eq!(constant, format!("settings.admin_auth.{key}"));
            // No default: a missing key stops the boot and names it.
            let (path, message) = invalid(&with_admin_auth(key, None));
            assert_eq!(path, "settings.admin_auth", "{key}: {message}");
            assert_eq!(message, format!("missing field `{key}`"), "{key}");
        }
    }

    #[test]
    fn the_import_source_is_kept_as_configured_and_checked_only_by_the_task() {
        // Unset, the placeholder, a URL and even a malformed value all load:
        // a bad source must not stop the server, only the import task.
        for configured in [
            "",
            "disabled",
            "mysql://import:pw@mysql/verseghy",
            "not a url",
        ] {
            let settings = Settings::from_section(Some(&with_import_source(&json!(configured))))
                .unwrap_or_else(|error| panic!("{configured:?}: {error}"));
            assert_eq!(
                settings.import.source_database_url,
                SourceDatabaseUrl::new(configured.to_owned()),
                "{configured:?}"
            );
        }
    }

    #[test]
    fn an_import_source_that_is_not_a_string_is_refused_without_showing_it() {
        for value in [
            json!(4_242_424_242_u64),
            json!(true),
            Value::Null,
            json!(["mysql://import:pw-in-a-list@mysql/verseghy"]),
            json!({ "url": "mysql://import:pw-in-a-map@mysql/verseghy" }),
        ] {
            let (path, message) = invalid(&with_import_source(&value));
            assert_eq!(path, IMPORT_SOURCE_DATABASE_URL_KEY, "{value}: {message}");
            assert!(message.contains("is not a string"), "{value}: {message}");
            assert!(
                message.contains("IMPORT_SOURCE_DATABASE_URL"),
                "{value}: {message}"
            );
            for fragment in ["4242424242", "pw-in-a-", "true"] {
                assert!(!message.contains(fragment), "{value}: {message}");
            }
        }
        // The key itself is required, and unknown keys beside it are refused.
        assert_eq!(
            invalid(&json!({
                "admin_ui": { "dist_dir": "x" },
                "metrics": metrics(),
                "admin_auth": admin_auth(),
                "login_throttle": login_throttle(),
                "password_hashing": password_hashing(),
                "rich_text": rich_text(),
                "content_integrity": content_integrity(),
                "job_queue": job_queue(),
                "migrations": migrations(),
                "image_optimisation": image_optimisation(),
                "import": {},
                "media": media(),
                "public_site_url": SITE_URL,
                "staging_seed": staging_seed(),
            }))
            .0,
            "settings.import"
        );
        assert_eq!(
            invalid(&json!({
                "admin_ui": { "dist_dir": "x" },
                "metrics": metrics(),
                "admin_auth": admin_auth(),
                "login_throttle": login_throttle(),
                "password_hashing": password_hashing(),
                "rich_text": rich_text(),
                "content_integrity": content_integrity(),
                "job_queue": job_queue(),
                "migrations": migrations(),
                "image_optimisation": image_optimisation(),
                "import": { "source_database_url": "", "source_url": "" },
                "media": media(),
                "public_site_url": SITE_URL,
                "staging_seed": staging_seed(),
            }))
            .0,
            "settings.import.source_url"
        );
    }

    #[test]
    fn debug_never_shows_the_import_source() {
        let section = with_import_source(&json!("mysql://import:pw-in-debug@mysql/verseghy"));
        let printed = format!("{:?}", Settings::from_section(Some(&section)));
        assert!(
            printed.contains("SourceDatabaseUrl(<redacted>)") && !printed.contains("pw-in-debug"),
            "{printed}"
        );
    }

    #[test]
    fn a_missing_section_is_an_error() {
        let error = Settings::from_section(None).expect_err("missing");
        assert!(matches!(error, SettingsError::Missing));
        let message = error.to_string();
        for key in [
            ADMIN_UI_DIST_DIR_KEY,
            METRICS_BINDING_KEY,
            METRICS_PORT_KEY,
            TOTP_ENCRYPTION_KEY_KEY,
            SESSION_ABSOLUTE_MAX_SECS_KEY,
            RESET_LINK_TTL_SECS_KEY,
            TEMP_PASSWORD_TTL_SECS_KEY,
            FORCE_CHANGE_SHORT_LEGACY_PASSWORD_KEY,
            LOGIN_THROTTLE_ACCOUNT_KEY,
            LOGIN_THROTTLE_ADDRESS_KEY,
            SETUP_LOCK_TIMEOUT_MS_KEY,
            MIGRATION_LOCK_TIMEOUT_MS_KEY,
            IMAGE_OPTIMISATION_PNG_KEY,
            IMAGE_OPTIMISATION_PIXEL_BUDGET_KEY,
            IMPORT_SOURCE_DATABASE_URL_KEY,
            MEDIA_KEY,
            "public_base_url",
        ] {
            assert!(message.contains(key), "{message}");
        }
    }

    #[test]
    fn media_errors_name_the_full_key_path() {
        let without_media = json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "import": import(),
        });
        let mut unknown = media();
        unknown["serve"] = json!(true);
        let mut missing_url = media();
        missing_url
            .as_object_mut()
            .expect("an object")
            .remove("public_base_url");
        let cases = [
            (without_media, "settings"),
            (with_media(&unknown), "settings.media.serve"),
            (with_media(&missing_url), "settings.media"),
            (
                with_media(&media_with("min_free_bytes", &json!(-1))),
                "settings.media.min_free_bytes",
            ),
            (
                with_media(&media_with("min_free_bytes", &json!("2GiB"))),
                "settings.media.min_free_bytes",
            ),
            (
                with_media(&media_with("serve_storage", &json!("yes"))),
                "settings.media.serve_storage",
            ),
            (
                with_media(&media_with("root", &json!(5))),
                "settings.media.root",
            ),
            (
                with_media(&media_with("public_base_url", &json!(5))),
                MEDIA_PUBLIC_BASE_URL_KEY,
            ),
        ];
        for (section, expected_path) in cases {
            let (path, message) = invalid(&section);
            assert_eq!(path, expected_path, "{section}: {message}");
        }
    }

    #[test]
    fn a_bad_public_base_url_names_the_key_the_variable_and_the_fix() {
        for (url, fix) in [
            ("", "is empty"),
            ("/storage", "is not an absolute URL"),
            ("ftp://example.org/storage", "only http and https"),
            ("https://example.org/storage/", "remove the trailing `/`"),
            (
                "https://example.org/storage?v=1",
                "has a query or a fragment",
            ),
            (
                "https://Example.org/storage",
                "write it as https://example.org/storage",
            ),
        ] {
            let section = with_media(&media_with("public_base_url", &json!(url)));
            let (path, message) = invalid(&section);
            assert_eq!(path, MEDIA_PUBLIC_BASE_URL_KEY, "{url}");
            assert!(
                message.contains(MEDIA_PUBLIC_BASE_URL_ENV),
                "{url}: {message}"
            );
            assert!(
                message.contains("such as https://example.org/storage)"),
                "{url}: {message}"
            );
            assert!(message.contains(fix), "{url}: {message}");
        }
    }

    #[test]
    fn a_missing_or_bad_public_site_url_names_the_key_and_the_fix() {
        let mut section = with_media(&media());
        for (url, fix) in [
            ("", "is empty"),
            ("verseghy-gimnazium.net", "is not an absolute URL"),
            ("https://example.org/", "remove the trailing `/`"),
            ("https://example.org?a=1", "has a query or a fragment"),
            ("https://Example.org", "write it as https://example.org"),
        ] {
            section["public_site_url"] = json!(url);
            let (path, message) = invalid(&section);
            assert_eq!(path, PUBLIC_SITE_URL_KEY, "{url}");
            assert!(message.contains(PUBLIC_SITE_URL_ENV), "{url}: {message}");
            assert!(
                message.contains("such as https://example.org)"),
                "{url}: {message}"
            );
            assert!(message.contains(fix), "{url}: {message}");
        }
        section["public_site_url"] = json!(5);
        assert_eq!(invalid(&section).0, PUBLIC_SITE_URL_KEY);
        // No default: without the key the boot stops and names it.
        section
            .as_object_mut()
            .expect("an object")
            .remove("public_site_url");
        assert_eq!(
            invalid(&section),
            (
                SETTINGS_KEY.to_owned(),
                "missing field `public_site_url`".to_owned()
            )
        );
    }

    #[test]
    fn the_staging_seeds_switch_is_a_boolean_that_every_file_writes_out() {
        let mut section = with_media(&media());
        for enabled in [false, true] {
            section["staging_seed"] = json!({ "enabled": enabled });
            let settings = Settings::from_section(Some(&section)).expect("valid");
            assert_eq!(settings.staging_seed.enabled, enabled);
        }
        // Nothing but a boolean is an answer: not a word that some reader
        // takes for one, not a number and not an empty value.
        for value in [
            json!("true"),
            json!("yes"),
            json!(1),
            json!(null),
            json!(""),
        ] {
            section["staging_seed"] = json!({ "enabled": value });
            assert_eq!(invalid(&section).0, STAGING_SEED_ENABLED_KEY, "{value}");
        }
        section["staging_seed"] = json!({ "enabled": false, "force": true });
        assert_eq!(invalid(&section).0, "settings.staging_seed.force");
        // No default in the code: a file without the switch is refused, so
        // each one says in writing that it is off.
        section["staging_seed"] = json!({});
        assert_eq!(
            invalid(&section),
            (
                "settings.staging_seed".to_owned(),
                "missing field `enabled`".to_owned()
            )
        );
        section
            .as_object_mut()
            .expect("an object")
            .remove("staging_seed");
        assert_eq!(
            invalid(&section),
            (
                SETTINGS_KEY.to_owned(),
                "missing field `staging_seed`".to_owned()
            )
        );
    }

    #[test]
    fn the_sitemap_waits_for_the_import_unless_the_file_says_otherwise() {
        let mut section = with_media(&media());
        // Missing means no: without the section, and without the key in it.
        assert_eq!(section.get("sitemap"), None);
        let settings = Settings::from_section(Some(&section)).expect("valid");
        assert!(!settings.sitemap.allow_without_import);
        section["sitemap"] = json!({});
        let settings = Settings::from_section(Some(&section)).expect("valid");
        assert!(!settings.sitemap.allow_without_import);

        for allowed in [false, true] {
            section["sitemap"] = json!({ "allow_without_import": allowed });
            let settings = Settings::from_section(Some(&section)).expect("valid");
            assert_eq!(settings.sitemap.allow_without_import, allowed);
        }
        // A misspelt value or key is no answer.
        for value in [json!("true"), json!(1), json!(null), json!("")] {
            section["sitemap"] = json!({ "allow_without_import": value });
            assert_eq!(
                invalid(&section).0,
                SITEMAP_ALLOW_WITHOUT_IMPORT_KEY,
                "{value}"
            );
        }
        section["sitemap"] = json!({ "allow_before_import": true });
        assert_eq!(invalid(&section).0, "settings.sitemap.allow_before_import");
    }

    #[test]
    fn only_the_local_environments_allow_a_sitemap_without_the_import() {
        let mut section = with_media(&media());
        let waits = Settings::from_section(Some(&section)).expect("valid");
        section["sitemap"] = json!({ "allow_without_import": true });
        let allows = Settings::from_section(Some(&section)).expect("valid");

        for local in [
            Environment::Development,
            Environment::Test,
            Environment::Any("e2e".to_owned()),
        ] {
            assert!(waits.refuse_sitemap_without_import(&local).is_ok());
            assert!(allows.refuse_sitemap_without_import(&local).is_ok());
        }
        // Staging runs `production`; any other name is no local environment.
        for name in ["production", "staging", "Test"] {
            let environment = if name == "production" {
                Environment::Production
            } else {
                Environment::Any(name.to_owned())
            };
            assert!(waits.refuse_sitemap_without_import(&environment).is_ok());
            let error = allows
                .refuse_sitemap_without_import(&environment)
                .expect_err(name);
            assert!(
                matches!(
                    &error,
                    SettingsError::SitemapWithoutImport { environment } if environment == name
                ),
                "{error:?}"
            );
            let message = error.to_string();
            for part in [
                "refusing to start",
                SITEMAP_ALLOW_WITHOUT_IMPORT_KEY,
                name,
                "set it to false",
            ] {
                assert!(message.contains(part), "{part}: {message}");
            }
        }
    }

    #[test]
    fn nested_or_empty_media_directories_are_refused_at_their_key() {
        for (key, value, expected_path, expected_message) in [
            ("root", "", "settings.media.root", "root is empty"),
            ("tmp_dir", "", "settings.media.tmp_dir", "tmp_dir is empty"),
            (
                "trash_dir",
                "../trash",
                "settings.media.trash_dir",
                "trash_dir has a `..` segment",
            ),
            (
                "tmp_dir",
                "target/media/test/public/tmp",
                "settings.media",
                "tmp_dir lies inside root",
            ),
            (
                "trash_dir",
                "target/media/test/public/.trash",
                "settings.media",
                "trash_dir lies inside root",
            ),
            (
                "trash_dir",
                "target/media/test/tmp",
                "settings.media",
                "trash_dir lies inside tmp_dir",
            ),
        ] {
            let section = with_media(&media_with(key, &json!(value)));
            let (path, message) = invalid(&section);
            assert_eq!(path, expected_path, "{key}={value}: {message}");
            assert!(
                message.starts_with(expected_message),
                "{key}={value}: {message}"
            );
        }
    }

    #[test]
    fn the_pixel_budget_is_checked_at_its_key() {
        let budget = |value: Value| {
            json!({
                "admin_ui": { "dist_dir": "x" },
                "metrics": metrics(),
                "admin_auth": admin_auth(),
                "login_throttle": login_throttle(),
                "password_hashing": password_hashing(),
                "rich_text": rich_text(),
                "content_integrity": content_integrity(),
                "job_queue": job_queue(),
                "migrations": migrations(),
                "image_optimisation": { "pixel_budget": value, "png": png() },
                "media": media(),
                "public_site_url": SITE_URL,
                "staging_seed": staging_seed(),
                "import": import(),
            })
        };
        let (path, message) = invalid(&budget(json!(0)));
        assert_eq!(path, IMAGE_OPTIMISATION_PIXEL_BUDGET_KEY);
        assert!(message.contains("at least 1 pixel"), "{message}");
        let (path, _) = invalid(&budget(json!("50MP")));
        assert_eq!(path, IMAGE_OPTIMISATION_PIXEL_BUDGET_KEY);
        let (path, _) = invalid(&json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": { "png": png() },
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
            "import": import(),
        }));
        assert_eq!(path, "settings.image_optimisation");
        let settings = Settings::from_section(Some(&budget(json!(12_000_000)))).expect("valid");
        assert_eq!(
            settings.image_optimisation.pixel_budget,
            PixelBudget::new(12_000_000).expect("valid")
        );
    }

    #[test]
    fn errors_name_the_full_key_path() {
        // A complete section with one more, misspelt sub-section, and one
        // with an empty `admin_auth`.
        let mut misspelt = section("x", &metrics());
        misspelt["admin_uii"] = json!({});
        let mut empty_admin_auth = section("x", &metrics());
        empty_admin_auth["admin_auth"] = json!({});
        let cases = [
            (json!({}), "settings"),
            (with_admin_ui(&json!({})), "settings.admin_ui"),
            (
                with_admin_ui(&json!({ "dist_dir": 5 })),
                "settings.admin_ui.dist_dir",
            ),
            (
                with_admin_ui(&json!({ "dist_dir": "x", "extra": 1 })),
                "settings.admin_ui.extra",
            ),
            (misspelt, "settings.admin_uii"),
            (json!("text"), "settings"),
            (
                json!({
                    "admin_ui": { "dist_dir": "x" },
                    "admin_auth": admin_auth(),
                    "login_throttle": login_throttle(),
                    "password_hashing": password_hashing(),
                    "job_queue": job_queue(),
                    "migrations": migrations(),
                    "image_optimisation": image_optimisation(),
                    "import": import(),
                    "media": media(),
                    "public_site_url": SITE_URL,
                    "staging_seed": staging_seed(),
                }),
                "settings",
            ),
            (section("x", &json!({ "port": 9464 })), "settings.metrics"),
            // A host name is refused: it can resolve to several addresses.
            (
                section("x", &json!({ "binding": "localhost", "port": 9464 })),
                "settings.metrics.binding",
            ),
            (
                section("x", &json!({ "binding": "127.0.0.1", "port": "9464" })),
                "settings.metrics.port",
            ),
            (
                section("x", &json!({ "binding": "127.0.0.1", "port": 70000 })),
                "settings.metrics.port",
            ),
            (
                section("x", &json!({ "binding": "::1", "port": 1, "path": "/" })),
                "settings.metrics.path",
            ),
            // No admin_auth.
            (
                json!({
                    "admin_ui": { "dist_dir": "x" },
                    "metrics": metrics(),
                    "image_optimisation": image_optimisation(),
                    "import": import(),
                    "media": media(),
                    "public_site_url": SITE_URL,
                    "staging_seed": staging_seed(),
                }),
                "settings",
            ),
            (empty_admin_auth, "settings.admin_auth"),
            (
                with_admin_auth("extra", Some(json!(1))),
                "settings.admin_auth.extra",
            ),
            (with_totp_key(&json!("")), TOTP_ENCRYPTION_KEY_KEY),
        ];
        for (section, expected_path) in cases {
            let (path, message) = invalid(&section);
            assert_eq!(path, expected_path, "{section}: {message}");
        }
    }

    /// A complete section with the admin origin replaced by `origin`.
    fn with_origin(origin: &Value) -> Value {
        with_admin_auth("origin", Some(origin.clone()))
    }

    #[test]
    fn the_admin_origin_is_kept_as_browsers_send_it() {
        for origin in [
            "https://backend3.microshift.verseghy-gimnazium.net",
            "http://localhost",
            "http://localhost:5150",
            "http://[::1]:5150",
        ] {
            let settings = Settings::from_section(Some(&with_origin(&json!(origin))))
                .unwrap_or_else(|error| panic!("{origin}: {error}"));
            assert_eq!(settings.admin_auth.origin.as_str(), origin);
        }
    }

    #[test]
    fn an_admin_origin_that_no_browser_sends_names_the_key_and_what_to_write() {
        for (origin, problem) in [
            (json!(""), "is empty".to_owned()),
            (
                json!("backend3.example.org"),
                "is not an absolute URL".to_owned(),
            ),
            (
                json!("ftp://example.org"),
                "uses the scheme `ftp`".to_owned(),
            ),
            (
                json!("https://backend3.microshift.verseghy-gimnazium.net/"),
                "is not an origin; write only the scheme, the host and the port, as \
                 https://backend3.microshift.verseghy-gimnazium.net"
                    .to_owned(),
            ),
            (
                json!("https://backend3.microshift.verseghy-gimnazium.net/admin"),
                "is not an origin".to_owned(),
            ),
            (
                json!("https://Backend3.example.org:443"),
                "write it as https://backend3.example.org".to_owned(),
            ),
        ] {
            let (path, message) = invalid(&with_origin(&origin));
            assert_eq!(path, ADMIN_ORIGIN_KEY, "{origin}: {message}");
            assert!(message.contains(&problem), "{origin}: {message}");
            assert!(
                message.contains(&format!("({ADMIN_ORIGIN_ENV} in production)")),
                "{origin}: {message}"
            );
        }
        // Not a string at all: serde's own type error, at the key.
        let (path, _) = invalid(&with_origin(&json!(5150)));
        assert_eq!(path, ADMIN_ORIGIN_KEY);
        // No origin at all: every committed configuration writes one.
        let (path, message) = invalid(&with_admin_auth("origin", None));
        assert_eq!(path, "settings.admin_auth", "{message}");
        assert_eq!(message, "missing field `origin`");
    }

    #[test]
    fn image_optimisation_errors_name_the_full_key_path() {
        let cases = [
            // No image_optimisation.
            (
                json!({
                    "admin_ui": { "dist_dir": "x" },
                    "metrics": metrics(),
                    "admin_auth": admin_auth(),
                    "login_throttle": login_throttle(),
                    "password_hashing": password_hashing(),
                    "rich_text": rich_text(),
                    "content_integrity": content_integrity(),
                    "job_queue": job_queue(),
                    "migrations": migrations(),
                    "import": import(),
                    "media": media(),
                    "public_site_url": SITE_URL,
                    "staging_seed": staging_seed(),
                }),
                "settings",
            ),
            (
                with_png("x", &metrics(), &json!({ "threshold_pixels": 1 })),
                "settings.image_optimisation.png",
            ),
            (
                with_png(
                    "x",
                    &metrics(),
                    &json!({ "threshold_pixels": 1, "large_preset": 0, "level": 3 }),
                ),
                "settings.image_optimisation.png.level",
            ),
            (
                with_png(
                    "x",
                    &metrics(),
                    &json!({ "threshold_pixels": -1, "large_preset": 0 }),
                ),
                "settings.image_optimisation.png.threshold_pixels",
            ),
            (
                with_png(
                    "x",
                    &metrics(),
                    &json!({ "threshold_pixels": 1, "large_preset": 300 }),
                ),
                "settings.image_optimisation.png.large_preset",
            ),
            // Preset 2 below the threshold is fixed (ADR 0033 §5), so the
            // key that set it in earlier drafts is unknown.
            (
                with_png(
                    "x",
                    &metrics(),
                    &json!({ "threshold_pixels": 1, "preset": 3, "large_preset": 0 }),
                ),
                "settings.image_optimisation.png.preset",
            ),
        ];
        for (section, expected_path) in cases {
            let (path, message) = invalid(&section);
            assert_eq!(path, expected_path, "{section}: {message}");
        }
    }

    #[test]
    fn bad_totp_keys_name_the_key_and_the_problem_but_not_the_value() {
        let short = STANDARD.encode([0x5a_u8; 40]);
        let cases = [
            (json!(""), "is empty"),
            (Value::Null, "is empty"),
            (
                json!("not base64, but a pasted password"),
                "is not valid base64",
            ),
            (
                json!(format!("{PUBLISHED_LOCAL_KEY}\n")),
                "is not valid base64",
            ),
            (json!(short), "decodes to 40 bytes"),
            (json!(1_234_567_890_123_u64), "is not a string"),
            (json!(true), "is not a string"),
            (json!(["a"]), "is not a string"),
        ];
        for (key, problem) in cases {
            let section = with_totp_key(&key);
            let (path, message) = invalid(&section);
            assert_eq!(path, TOTP_ENCRYPTION_KEY_KEY, "{key}: {message}");
            assert!(message.contains(problem), "{key}: {message}");
            assert!(
                message.contains(TOTP_ENCRYPTION_KEY_ENV),
                "{key}: {message}"
            );
            for fragment in ["pasted password", "1234567890123", short.as_str()] {
                assert!(!message.contains(fragment), "{key}: {message}");
            }
            let shown = SettingsError::Invalid { path, message }.to_string();
            assert!(
                shown.starts_with(&format!(
                    "invalid configuration at `{TOTP_ENCRYPTION_KEY_KEY}`"
                )),
                "{shown}"
            );
        }
    }

    #[test]
    fn debug_never_shows_the_totp_key() {
        let section = with_admin_ui(&json!({ "dist_dir": "x" }));
        let printed = format!("{:?}", Settings::from_section(Some(&section)));
        assert!(
            printed.contains("TotpEncryptionKey(<redacted>)")
                && !printed.contains(PUBLISHED_LOCAL_KEY)
        );
    }

    #[test]
    fn production_refuses_the_published_totp_key() {
        let settings = settings_with_totp_key(PUBLISHED_LOCAL_KEY);
        let error = settings
            .refuse_published_keys(&Environment::Production, &unpublished_jwt())
            .expect_err("the published key in production");
        assert!(matches!(error, SettingsError::PublishedTotpKey));
        let message = error.to_string();
        assert!(
            message.contains(TOTP_ENCRYPTION_KEY_KEY) && message.contains(TOTP_ENCRYPTION_KEY_ENV),
            "{message}"
        );
        assert!(message.contains("public throwaway key"), "{message}");
        // ADR 0034 §3: the message says to set a key from the secret store.
        assert!(
            message.contains("from the secret store (the backend-secrets key backend3-totp-key)"),
            "{message}"
        );
        assert!(!message.contains(PUBLISHED_LOCAL_KEY), "{message}");
    }

    #[test]
    fn the_local_environments_keep_the_published_totp_key() {
        let settings = settings_with_totp_key(PUBLISHED_LOCAL_KEY);
        for environment in [
            Environment::Development,
            Environment::Test,
            Environment::Any("e2e".to_owned()),
        ] {
            assert!(
                settings
                    .refuse_published_keys(&environment, &published_jwt(0))
                    .is_ok(),
                "{environment}"
            );
        }
    }

    #[test]
    fn production_accepts_a_key_of_its_own() {
        // The published text with one byte changed is another key: the
        // refusal compares the whole derived key, not a prefix. These are
        // fixed inputs of the comparison alone; a test that starts the
        // production configuration uses a key made when it runs
        // (tests/support `cli_totp_key`, ADR 0034 §3).
        let mut near = PUBLISHED_LOCAL_KEY_TEXT.to_vec();
        if let Some(last) = near.last_mut() {
            *last ^= 1;
        }
        for key in [
            STANDARD.encode([0x42_u8; 64]),
            STANDARD.encode(&near),
            STANDARD.encode(&PUBLISHED_LOCAL_KEY_TEXT[..64]),
        ] {
            let settings = settings_with_totp_key(&key);
            assert!(
                settings
                    .refuse_published_keys(&Environment::Production, &unpublished_jwt())
                    .is_ok(),
                "{key}"
            );
        }
    }

    #[test]
    fn production_refuses_every_published_jwt_secret() {
        let settings = settings_with_totp_key(&STANDARD.encode([0x42_u8; 64]));
        for (index, published) in PUBLISHED_JWT_SECRETS.iter().enumerate() {
            let error = settings
                .refuse_published_keys(&Environment::Production, &published_jwt(index))
                .expect_err("a published secret in production");
            assert!(
                matches!(error, SettingsError::PublishedJwtSecret { published_in } if published_in == published.source),
                "{error:?}"
            );
            let message = error.to_string();
            assert!(
                message.starts_with(&format!(
                    "refusing to start: auth.jwt.secret (JWT_SECRET) is the public throwaway \
                     secret of {}, which production refuses; set JWT_SECRET to the secret from \
                     the secret store (the backend-secrets key backend3-jwt-secret)",
                    published.source
                )),
                "{message}"
            );
            assert!(
                !message.contains(&STANDARD.encode(published.text)),
                "{message}"
            );
        }
    }

    #[test]
    fn the_local_environments_keep_every_published_key() {
        let settings = settings_with_totp_key(PUBLISHED_LOCAL_KEY);
        for environment in [
            Environment::Development,
            Environment::Test,
            Environment::Any("e2e".to_owned()),
            Environment::Any("staging".to_owned()),
        ] {
            for index in 0..PUBLISHED_JWT_SECRETS.len() {
                assert!(
                    settings
                        .refuse_published_keys(&environment, &published_jwt(index))
                        .is_ok(),
                    "{environment}: {index}"
                );
            }
        }
    }

    #[test]
    fn the_totp_key_is_reported_first_when_both_are_published() {
        let settings = settings_with_totp_key(PUBLISHED_LOCAL_KEY);
        assert!(matches!(
            settings.refuse_published_keys(&Environment::Production, &published_jwt(1)),
            Err(SettingsError::PublishedTotpKey)
        ));
    }

    #[test]
    fn the_committed_session_shape_passes_and_yields_its_secret() {
        let encoded = STANDARD.encode(PUBLISHED_JWT_SECRETS[1].text);
        let secret = check_session_jwt(Some(&session_auth(&encoded))).expect("valid");
        assert_eq!(secret, published_jwt(1));
    }

    #[test]
    fn a_missing_jwt_section_is_refused() {
        for auth in [None, Some(Auth::default())] {
            let error = check_session_jwt(auth.as_ref()).expect_err("missing");
            assert!(
                matches!(error, SettingsError::MissingSessionJwt),
                "{error:?}"
            );
            assert!(
                error.to_string().contains("no `auth.jwt` section"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_bad_session_secret_names_the_key_and_the_problem_but_not_the_value() {
        let short = STANDARD.encode([0x5a_u8; 40]);
        let pasted = "Wrong-Secret-Pasted-Here-0123456789";
        for (secret, problem) in [
            ("", "is empty"),
            (pasted, "is not valid base64"),
            (short.as_str(), "decodes to 40 bytes"),
        ] {
            let error = check_session_jwt(Some(&session_auth(secret))).expect_err("refused");
            assert!(
                matches!(error, SettingsError::SessionSecret(_)),
                "{error:?}"
            );
            let message = error.to_string();
            assert!(
                message.starts_with(
                    "invalid configuration at `auth.jwt.secret`: the session secret (JWT_SECRET \
                     in production) "
                ),
                "{message}"
            );
            assert!(message.contains(problem), "{message}");
            if !secret.is_empty() {
                assert!(!message.contains(secret), "{message}");
            }
        }
    }

    #[test]
    fn a_session_lifetime_other_than_two_hours_is_refused() {
        let encoded = STANDARD.encode([0x42_u8; 64]);
        for expiration in [0, 3600, 604_800] {
            let auth = auth(&encoded, expiration, Some(session_locations()));
            let error = check_session_jwt(Some(&auth)).expect_err("refused");
            assert!(
                matches!(error, SettingsError::SessionExpiration(ExpirationError { found }) if found == expiration),
                "{error:?}"
            );
            assert!(
                error.to_string().starts_with(&format!(
                    "invalid configuration at `auth.jwt.expiration`: is {expiration} seconds"
                )),
                "{error}"
            );
        }
    }

    #[test]
    fn session_locations_other_than_the_cookie_then_bearer_are_refused() {
        let encoded = STANDARD.encode([0x42_u8; 64]);
        let cookie = JWTLocation::Cookie {
            name: SESSION_COOKIE_NAME.to_owned(),
        };
        for (location, found) in [
            (
                None,
                "the Bearer header only, Loco's default when the key is not set",
            ),
            (
                Some(JWTLocationConfig::Single(JWTLocation::Bearer)),
                "the Bearer header",
            ),
            (
                Some(JWTLocationConfig::Single(cookie.clone())),
                "the cookie __Host-admin_session",
            ),
            (
                Some(JWTLocationConfig::Multiple(vec![
                    JWTLocation::Bearer,
                    cookie,
                ])),
                "the Bearer header, then the cookie __Host-admin_session",
            ),
            (
                Some(JWTLocationConfig::Multiple(vec![
                    JWTLocation::Query {
                        name: "token".to_owned(),
                    },
                    JWTLocation::Bearer,
                ])),
                "the query parameter token, then the Bearer header",
            ),
        ] {
            let auth = auth(&encoded, SESSION_LIFETIME_SECS, location);
            let error = check_session_jwt(Some(&auth)).expect_err("refused");
            assert!(
                matches!(error, SettingsError::SessionLocations(_)),
                "{error:?}"
            );
            assert!(
                error.to_string().starts_with(&format!(
                    "invalid configuration at `auth.jwt.location`: reads the token from {found};"
                )),
                "{error}"
            );
        }
    }

    #[test]
    fn the_secret_is_checked_before_the_lifetime_and_the_locations() {
        let all_wrong = auth("not base64", 0, None);
        assert!(matches!(
            check_session_jwt(Some(&all_wrong)),
            Err(SettingsError::SessionSecret(_))
        ));
        let secret_right = auth(&STANDARD.encode([0x42_u8; 64]), 0, None);
        assert!(matches!(
            check_session_jwt(Some(&secret_right)),
            Err(SettingsError::SessionExpiration(_))
        ));
    }

    #[test]
    fn unknown_keys_are_reported_by_name() {
        let section = json!({
            "admin_ui": { "dist_dir": "x" },
            "metrics": metrics(),
            "admin_auth": admin_auth(),
            "login_throttle": login_throttle(),
            "password_hashing": password_hashing(),
            "rich_text": rich_text(),
            "content_integrity": content_integrity(),
            "job_queue": job_queue(),
            "migrations": migrations(),
            "image_optimisation": image_optimisation(),
            "import": import(),
            "media": media(),
            "public_site_url": SITE_URL,
            "staging_seed": staging_seed(),
            "admin_uii": {},
        });
        let message = Settings::from_section(Some(&section))
            .expect_err("unknown key")
            .to_string();
        assert!(message.contains("admin_uii"), "{message}");
    }

    #[test]
    fn an_empty_dist_dir_is_an_error() {
        assert!(matches!(
            Settings::from_section(Some(&section("", &metrics()))),
            Err(SettingsError::EmptyDistDir)
        ));
    }

    #[test]
    fn structure_only_a_missing_directory_is_fine_here() {
        let section = section("/does/not/exist", &metrics());
        assert!(Settings::from_section(Some(&section)).is_ok());
    }

    #[test]
    fn metrics_port_zero_is_an_error() {
        let section = section("x", &json!({ "binding": "127.0.0.1", "port": 0 }));
        let error = Settings::from_section(Some(&section)).expect_err("port 0");
        assert!(matches!(error, SettingsError::MetricsPortZero));
        assert!(error.to_string().contains(METRICS_PORT_KEY), "{error}");
    }

    #[test]
    fn the_png_effort_is_checked_at_its_key() {
        // Each rule of PngEffort::new, reported at the key with its message.
        for (png, message) in [
            (
                json!({ "threshold_pixels": 0, "large_preset": 0 }),
                "threshold_pixels is 0",
            ),
            (
                json!({ "threshold_pixels": 1, "large_preset": 2 }),
                "large_preset is 2",
            ),
        ] {
            let (path, found) = invalid(&with_png("x", &metrics(), &png));
            assert_eq!(path, IMAGE_OPTIMISATION_PNG_KEY, "{png}");
            assert!(found.starts_with(message), "{png}: {found}");
        }
        // A valid value other than the default is taken as it is.
        let png = json!({ "threshold_pixels": 8_000_000, "large_preset": 1 });
        let settings = Settings::from_section(Some(&with_png("x", &metrics(), &png))).unwrap();
        assert_eq!(
            settings.image_optimisation.png,
            PngEffort::new(8_000_000, 1).unwrap()
        );
    }

    #[test]
    fn the_metrics_port_must_differ_from_the_server_port() {
        let settings = Settings::from_section(Some(&section("x", &metrics()))).expect("valid");
        assert!(settings.check_server_port(5150).is_ok());
        let error = settings.check_server_port(9464).expect_err("same port");
        assert!(matches!(
            error,
            SettingsError::MetricsPortIsServerPort { port: 9464 }
        ));
        let message = error.to_string();
        assert!(message.contains(METRICS_PORT_KEY) && message.contains("server.port"));
    }

    proptest! {
        /// Every absolute limit from the lifetime up loads as configured,
        /// and every shorter one is refused at its key.
        #[test]
        fn absolute_limits_load_exactly_from_two_hours_up(secs in any::<u64>()) {
            let section = with_admin_auth("session_absolute_max_secs", Some(json!(secs)));
            match Settings::from_section(Some(&section)) {
                Ok(settings) => {
                    prop_assert!(secs >= 7200);
                    prop_assert_eq!(settings.admin_auth.session_absolute_max_secs.secs(), secs);
                }
                Err(SettingsError::Invalid { path, .. }) => {
                    prop_assert!(secs < 7200);
                    prop_assert_eq!(path, SESSION_ABSOLUTE_MAX_SECS_KEY);
                }
                Err(other) => prop_assert!(false, "{other}"),
            }
        }

        /// Every credential lifetime but zero loads as configured.
        #[test]
        fn credential_lifetimes_load_exactly_when_positive(
            secs in prop_oneof![Just(0_u64), any::<u64>()],
            key in proptest::sample::select(vec!["reset_link_ttl_secs", "temp_password_ttl_secs"]),
        ) {
            let section = with_admin_auth(key, Some(json!(secs)));
            match Settings::from_section(Some(&section)) {
                Ok(settings) => {
                    let loaded = if key == "reset_link_ttl_secs" {
                        settings.admin_auth.reset_link_ttl_secs
                    } else {
                        settings.admin_auth.temp_password_ttl_secs
                    };
                    prop_assert_eq!(loaded.get(), secs);
                }
                Err(SettingsError::Invalid { path, .. }) => {
                    prop_assert_eq!(secs, 0);
                    prop_assert_eq!(path, format!("settings.admin_auth.{key}"));
                }
                Err(other) => prop_assert!(false, "{other}"),
            }
        }

        #[test]
        fn any_ip_address_and_non_zero_port_round_trip(
            binding in any::<IpAddr>(),
            port in 1u16..,
        ) {
            let metrics = json!({ "binding": binding.to_string(), "port": port });
            let settings = Settings::from_section(Some(&section("x", &metrics))).expect("valid");
            prop_assert_eq!(&settings.metrics, &MetricsSettings { binding, port });
            prop_assert!(settings.check_server_port(i32::from(port)).is_err());
            prop_assert!(settings.check_server_port(i32::from(port) + 1).is_ok());
        }

        #[test]
        fn any_non_empty_dist_dir_round_trips(dir in "[^\u{0}]{1,64}") {
            let section = section(&dir, &metrics());
            let settings = Settings::from_section(Some(&section)).expect("valid");
            prop_assert_eq!(settings.admin_ui.dist_dir, PathBuf::from(&dir));
        }

        #[test]
        fn any_key_of_64_bytes_or_more_is_accepted_and_derived(
            bytes in proptest::collection::vec(any::<u8>(), 64..=160),
        ) {
            let section = with_totp_key(&json!(STANDARD.encode(&bytes)));
            let settings = Settings::from_section(Some(&section)).expect("valid");
            prop_assert_eq!(
                &settings.admin_auth.totp_encryption_key,
                &TotpEncryptionKey::derive(&bytes).expect("valid")
            );
            // Any key but the published one starts in production too.
            prop_assume!(bytes != PUBLISHED_LOCAL_KEY_TEXT);
            prop_assert!(
                settings
                    .refuse_published_keys(&Environment::Production, &unpublished_jwt())
                    .is_ok()
            );
        }

        #[test]
        fn the_png_effort_is_taken_exactly_when_png_effort_new_takes_it(
            threshold in any::<u64>(),
            large_preset in any::<u8>(),
        ) {
            let png = json!({ "threshold_pixels": threshold, "large_preset": large_preset });
            let parsed = Settings::from_section(Some(&with_png("x", &metrics(), &png)))
                .map(|settings| settings.image_optimisation.png);
            match PngEffort::new(threshold, large_preset) {
                Ok(effort) => prop_assert_eq!(parsed.ok(), Some(effort)),
                Err(error) => {
                    let message = parsed.expect_err("refused").to_string();
                    prop_assert!(message.contains(IMAGE_OPTIMISATION_PNG_KEY), "{}", message);
                    prop_assert!(message.contains(&error.to_string()), "{}", message);
                }
            }
        }

        #[test]
        fn any_session_secret_of_64_bytes_or_more_passes_and_is_its_own(
            bytes in proptest::collection::vec(any::<u8>(), 64..=160),
        ) {
            let encoded = STANDARD.encode(&bytes);
            let secret = check_session_jwt(Some(&session_auth(&encoded))).expect("valid");
            prop_assert_eq!(&secret, &JwtSecret::from_base64(&encoded).expect("valid"));
            prop_assume!(PUBLISHED_JWT_SECRETS.iter().all(|p| p.text != bytes.as_slice()));
            let settings = settings_with_totp_key(&STANDARD.encode([0x42_u8; 64]));
            prop_assert!(
                settings
                    .refuse_published_keys(&Environment::Production, &secret)
                    .is_ok()
            );
        }

        #[test]
        fn any_reserve_and_switch_round_trip(min_free in any::<u64>(), serve in any::<bool>()) {
            let media = media_with("min_free_bytes", &json!(min_free));
            let media = {
                let mut media = media;
                media["serve_storage"] = json!(serve);
                media
            };
            let settings = Settings::from_section(Some(&with_media(&media))).expect("valid");
            prop_assert_eq!(settings.media.min_free_bytes, min_free);
            prop_assert_eq!(settings.media.serve_storage, serve);
        }

        #[test]
        fn the_base_url_is_taken_exactly_when_base_url_parse_takes_it(url in "\\PC{0,40}") {
            let section = with_media(&media_with("public_base_url", &json!(url)));
            match BaseUrl::parse(&url) {
                Ok(base) => prop_assert_eq!(
                    Settings::from_section(Some(&section)).expect("valid").media.public_base_url,
                    base
                ),
                Err(error) => {
                    let (path, message) = invalid(&section);
                    prop_assert_eq!(path, MEDIA_PUBLIC_BASE_URL_KEY);
                    prop_assert!(message.contains(&error.to_string()), "{}", message);
                }
            }
        }

        #[test]
        fn arbitrary_json_never_panics(key in "[a-z_]{0,10}", value in any::<i64>()) {
            let section = json!({ key: value });
            let _ = Settings::from_section(Some(&section));
        }
    }
}
