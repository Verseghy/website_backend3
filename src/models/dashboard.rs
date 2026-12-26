//! The dashboard's figures through the process's cache (ADR 0019 §6, ADR 0016
//! §2; parity NEW-12): a model module without an entity, because the sections
//! read different tables. The SQL of each section stands with the model of its
//! table (`super::posts`, `super::canteen_days`, `super::public_read_counts`,
//! `super::activity_log`, `super::media_storage`); what is cached, under which
//! key and for how long is `crate::domain::dashboard`.
//!
//! Why a cache: ADR 0019 §6 asks for it. The figures are aggregates over whole
//! tables that every signed-in editor's landing page reads, and nobody needs
//! them to the second.
//!
//! The rules of ADR 0016 §2 for it:
//!
//! - It is an optimisation only. With the `Null` cache, or with one that
//!   fails, every read asks the database and answers the same
//!   (`tests/models/dashboard.rs`).
//! - Every insert has an expiry, `CACHE_TTL`. Nothing removes an entry before
//!   it: a save in this process could not reach the cache of another one, so
//!   the figures are up to that old everywhere, and the page says so.
//! - A cached value belongs to a section, never to an account. The caller asks
//!   which sections the account may see (`Section::is_shown_to`) before it
//!   reads one, on every request, so a cached figure reaches nobody who could
//!   not read it from the database. That holds most of all for the edits per
//!   user, which only the `admin` role sees: their value lies under a key of
//!   its own, no other section's value holds a part of it, and no log line
//!   here says what a value holds, only its key.
//!
//! A later section adds its read here, as one more function over [`cached`].

use std::future::Future;

use loco_rs::{cache::Cache, model::ModelResult};
use sea_orm::DatabaseConnection;
use serde::{Serialize, de::DeserializeOwned};

use super::{
    activity_log, canteen_days, media_storage as storage, pages, posts, public_read_counts,
};
use crate::domain::{
    dashboard::{
        CACHE_TTL, CanteenCoverage, EditsPerUser, MEDIA_STORAGE_KEY, MostRead, PostStatistics,
        StatisticsWindow, WAITING_DRAFTS_KEY, WaitingDrafts,
        days::{CoverageDays, EditPeriods, ReadPeriods},
    },
    media_storage::MediaStorage,
    read_count::Resource,
};

/// The value of `key`: the cached one, or what `read` answers, which is then
/// cached for `CACHE_TTL`.
///
/// - `cache`: the application's cache, `ctx.cache`.
/// - `key`: the key, which names everything that the value depends on beside
///   the time.
/// - `read`: the read from the database; it runs only when the cache has no
///   value.
///
/// A cache that cannot be read is logged as a warning and taken as a miss. A
/// failed insert is logged at `debug` only, because the `Null` cache refuses
/// every insert. Two requests that miss at the same moment both read: the
/// answers are the same, and a lock would let one slow read hold up the other.
///
/// Not Loco's `get_or_insert_with_expiry`, which returns an error of the cache
/// to its caller: ADR 0016 §2 lets none reach the client.
///
/// # Errors
///
/// The error of `read`, which is never cached.
async fn cached<T, F>(cache: &Cache, key: &str, read: F) -> ModelResult<T>
where
    T: Serialize + DeserializeOwned + Send + Sync,
    F: Future<Output = ModelResult<T>> + Send,
{
    match cache.get::<T>(key).await {
        Ok(Some(value)) => return Ok(value),
        Ok(None) => {}
        Err(error) => tracing::warn!(
            error = %error,
            key,
            "the cache could not read a dashboard section; the database is read instead"
        ),
    }
    let value = read.await?;
    if let Err(error) = cache.insert_with_expiry(key, &value, CACHE_TTL).await {
        tracing::debug!(
            error = %error,
            key,
            "the cache did not keep a dashboard section; the next read asks the database"
        );
    }
    Ok(value)
}

/// The post statistics of `window` ([`posts::Model::dashboard_statistics`]).
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `window`: the months to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn post_statistics(
    db: &DatabaseConnection,
    cache: &Cache,
    window: &StatisticsWindow,
) -> ModelResult<PostStatistics> {
    cached(
        cache,
        &window.cache_key(),
        posts::Model::dashboard_statistics(db, window),
    )
    .await
}

/// The drafts that wait for a publisher ([`posts::Model::waiting_drafts`]).
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
///
/// # Errors
///
/// A database error.
pub async fn waiting_drafts(db: &DatabaseConnection, cache: &Cache) -> ModelResult<WaitingDrafts> {
    cached(cache, WAITING_DRAFTS_KEY, posts::Model::waiting_drafts(db)).await
}

/// The next weekdays that have no canteen day
/// ([`canteen_days::Model::live_dates_between`]).
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `days`: the days to look at, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn canteen_coverage(
    db: &DatabaseConnection,
    cache: &Cache,
    days: CoverageDays,
) -> ModelResult<CanteenCoverage> {
    cached(cache, &days.cache_key(), async {
        let covered =
            canteen_days::Model::live_dates_between(db, days.first(), days.last()).await?;
        Ok(days.without(&covered))
    })
    .await
}

/// The visible posts that the public API is asked for most
/// ([`public_read_counts::most_read`]).
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `periods`: the days to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn most_read_posts(
    db: &DatabaseConnection,
    cache: &Cache,
    periods: ReadPeriods,
) -> ModelResult<MostRead> {
    cached(
        cache,
        &periods.cache_key(Resource::Post),
        public_read_counts::most_read(
            db,
            Resource::Post,
            posts::Model::find_live_visible(),
            posts::Column::Id,
            posts::Column::Title,
            periods,
        ),
    )
    .await
}

/// The visible pages that the public API is asked for most
/// ([`public_read_counts::most_read`]).
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `periods`: the days to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn most_read_pages(
    db: &DatabaseConnection,
    cache: &Cache,
    periods: ReadPeriods,
) -> ModelResult<MostRead> {
    cached(
        cache,
        &periods.cache_key(Resource::Page),
        public_read_counts::most_read(
            db,
            Resource::Page,
            pages::Model::find_live_visible(),
            pages::Column::Id,
            pages::Column::Title,
            periods,
        ),
    )
    .await
}

/// How often each person changed the site's content
/// ([`activity_log::edits_per_user`]): for the `admin` role alone.
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `periods`: the days to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn edits_per_user(
    db: &DatabaseConnection,
    cache: &Cache,
    periods: EditPeriods,
) -> ModelResult<EditsPerUser> {
    cached(
        cache,
        &periods.cache_key(),
        activity_log::edits_per_user(db, periods),
    )
    .await
}

/// What the last scans of the uploads volume have left ([`storage::read_media_storage`]).
/// The scan itself is a daily job; a new one shows once the cached figures
/// expire.
///
/// - `db`: the pool.
/// - `cache`: the application's cache, `ctx.cache`.
///
/// # Errors
///
/// A database error.
pub async fn media_storage(db: &DatabaseConnection, cache: &Cache) -> ModelResult<MediaStorage> {
    cached(cache, MEDIA_STORAGE_KEY, storage::read_media_storage(db)).await
}
