//! The dashboard's figures through the process's cache (ADR 0019 §6, ADR 0016
//! §2; parity NEW-12): a model module without an entity, because the sections
//! read different tables. The SQL of each section stands with the model of its
//! table (`super::posts`, `super::media_storage`); what is cached, under which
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
//!   not read it from the database.
//!
//! A later section adds its read here, as one more function over [`cached`].

use std::future::Future;

use loco_rs::{cache::Cache, model::ModelResult};
use sea_orm::DatabaseConnection;
use serde::{Serialize, de::DeserializeOwned};

use super::{media_storage as storage, posts};
use crate::domain::{
    dashboard::{
        CACHE_TTL, MEDIA_STORAGE_KEY, PostStatistics, StatisticsWindow, WAITING_DRAFTS_KEY,
        WaitingDrafts,
    },
    media_storage::MediaStorage,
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
