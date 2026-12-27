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
//! **One read at a time** ([`DashboardReads`]). When nothing is cached, after a
//! start and each time the figures expire, everybody who opens the page asks
//! for the same figures at once, and they are the most expensive reads of the
//! admin. Were each request to read for itself, a few of them would hold every
//! connection of the application's pool, and the public site and the readiness
//! probe would wait for one. So the requests take turns:
//!
//! - **The turn.** Whoever finds a section missing in the cache waits for the
//!   turn, in the order of the requests, and then looks into the cache again.
//!   The first one reads and stores the section, and the others find it. A
//!   request that waits holds no connection. One that finds everything in the
//!   cache, or sees no section, never waits.
//! - **For one section, not for the whole page.** A section is in the cache for
//!   everybody as soon as it is read, so the requests that wait go through the
//!   sections together, and nobody waits for a section of others that is not
//!   being read at that moment. The handler reads the most expensive section
//!   last, when the others are in the cache already.
//! - **One connection, of their own.** The reads use a second pool, of one
//!   connection. The turn alone would bound nothing once people leave: sqlx
//!   0.9.1 sends the database no cancel request, so the statement of a request
//!   that is given up goes on, and its connection stays in use until it has
//!   ended (`super::connection_places`). Somebody who reloads a slow page a few
//!   times would take one connection after the other. This pool gives its one
//!   connection out again only after the statement has ended, without any work
//!   of ours that outlives its request, which would need an ADR of its own (ADR
//!   0057 §3). And the application's pool keeps the shares of ADR 0130, which
//!   have no room for a third kind of request in a small pool. The price is one
//!   more connection to PostgreSQL for each process, opened by the first read
//!   and closed again when it is idle for as long as the pool allows
//!   (`database.idle_timeout`).
//! - **A request that is given up** hands its turn on, whether it waited or
//!   read. The next one waits until the database has ended the statement that
//!   was left behind, at most as long as the application's pool would wait for a
//!   connection, and fails like any request without a connection after that.
//! - **A failed read** is an error for the one request that made it, and is not
//!   cached. The next one reads for itself, so with a database that gives no
//!   connection each request fails in its turn, one after the other.
//! - **Without a cache**, with the `Null` one or one that fails, whoever waited
//!   finds nothing and reads for itself, so the answers are the same but come
//!   one after the other: the last of ten people waits for ten reads. The
//!   database still works on one of them at a time, and nobody else waits.
//!
//! The wait for the turn has no limit of its own, because it costs nobody
//! anything: each read before it ends with the database's answer, and a browser
//! that does not want to wait any longer leaves the queue.
//!
//! A later section adds its read here, as one more function over [`cached`].

use std::{future::Future, sync::Arc};

use loco_rs::{
    cache::Cache,
    model::{ModelError, ModelResult},
};
use sea_orm::{DatabaseConnection, DatabaseConnectionType, SqlxPostgresConnector};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::Mutex;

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

/// The turn of the dashboard's reads and the one connection that they use (the
/// module's documentation, "One read at a time").
///
/// `App::after_context` creates one per process and puts it into the shared
/// store; the handler takes it from there. Clones share the turn and the
/// connection.
#[derive(Debug, Clone)]
pub struct DashboardReads {
    /// A pool of one connection.
    db: DatabaseConnection,
    /// Held from the second look into the cache until the value is stored. A
    /// tokio mutex, because its guard is held across the read's `.await`, and
    /// because it hands the turn on in the order of the requests.
    turn: Arc<Mutex<()>>,
}

impl DashboardReads {
    /// The reads beside the application's pool: on the same server and database,
    /// with the pool's own timeouts and logging, but with one connection, which
    /// is not one of the pool's. It opens none yet.
    ///
    /// - `db`: the application's pool, `ctx.db`.
    ///
    /// # Errors
    ///
    /// [`ModelError::Message`] when `db` is not a pool of PostgreSQL
    /// connections.
    pub fn beside(db: &DatabaseConnection) -> ModelResult<Self> {
        // `get_postgres_connection_pool` panics on any other kind.
        if !matches!(
            db.inner,
            DatabaseConnectionType::SqlxPostgresPoolConnection(_)
        ) {
            return Err(ModelError::Message(
                "the dashboard's figures need a pool of PostgreSQL connections, and the \
                 application's database connection is none"
                    .to_owned(),
            ));
        }
        let pool = db.get_postgres_connection_pool();
        let one = pool
            .options()
            .clone()
            .min_connections(0)
            .max_connections(1)
            .connect_lazy_with(Arc::unwrap_or_clone(pool.connect_options()));
        Ok(Self {
            db: SqlxPostgresConnector::from_sqlx_postgres_pool(one),
            turn: Arc::default(),
        })
    }

    /// Closes the connection, once a statement that still runs on it has ended;
    /// no figure can be read afterwards. A process that ends needs no call. A
    /// test does, because PostgreSQL drops no database that has a session.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn close(&self) -> ModelResult<()> {
        Ok(self.db.close_by_ref().await?)
    }
}

/// The value of `key` in `cache`, or `None` when it has none.
///
/// - `cache`: the application's cache, `ctx.cache`.
/// - `key`: the key.
///
/// A cache that cannot be read is logged as a warning and taken as a miss.
async fn look<T>(cache: &Cache, key: &str) -> Option<T>
where
    T: Serialize + DeserializeOwned + Send + Sync,
{
    cache.get(key).await.unwrap_or_else(|error| {
        tracing::warn!(
            error = %error,
            key,
            "the cache could not read a dashboard section; the database is read instead"
        );
        None
    })
}

/// The value of `key`: the cached one, or what `read` answers, which is then
/// cached for `CACHE_TTL`.
///
/// - `reads`: the turn, which the request takes when the cache has no value.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `key`: the key, which names everything that the value depends on beside
///   the time.
/// - `read`: the read from the database, on the connection of `reads`; it runs
///   only when the cache has no value, also not once the turn has come.
///
/// A failed insert is logged at `debug` only, because the `Null` cache refuses
/// every insert.
///
/// Not Loco's `get_or_insert_with_expiry`, which returns an error of the cache
/// to its caller: ADR 0016 §2 lets none reach the client.
///
/// # Errors
///
/// The error of `read`, which is never cached.
async fn cached<T, F>(reads: &DashboardReads, cache: &Cache, key: &str, read: F) -> ModelResult<T>
where
    T: Serialize + DeserializeOwned + Send + Sync,
    F: Future<Output = ModelResult<T>> + Send,
{
    if let Some(value) = look(cache, key).await {
        return Ok(value);
    }
    // Until the end of the function, so that the next one finds the value.
    let _turn = reads.turn.lock().await;
    // Also when the turn was free: another request may have stored the value
    // since the first look.
    if let Some(value) = look(cache, key).await {
        return Ok(value);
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
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `window`: the months to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn post_statistics(
    reads: &DashboardReads,
    cache: &Cache,
    window: &StatisticsWindow,
) -> ModelResult<PostStatistics> {
    cached(
        reads,
        cache,
        &window.cache_key(),
        posts::Model::dashboard_statistics(&reads.db, window),
    )
    .await
}

/// The drafts that wait for a publisher ([`posts::Model::waiting_drafts`]).
///
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
///
/// # Errors
///
/// A database error.
pub async fn waiting_drafts(reads: &DashboardReads, cache: &Cache) -> ModelResult<WaitingDrafts> {
    cached(
        reads,
        cache,
        WAITING_DRAFTS_KEY,
        posts::Model::waiting_drafts(&reads.db),
    )
    .await
}

/// The next weekdays that have no canteen day
/// ([`canteen_days::Model::live_dates_between`]).
///
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `days`: the days to look at, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn canteen_coverage(
    reads: &DashboardReads,
    cache: &Cache,
    days: CoverageDays,
) -> ModelResult<CanteenCoverage> {
    cached(reads, cache, &days.cache_key(), async {
        let covered =
            canteen_days::Model::live_dates_between(&reads.db, days.first(), days.last()).await?;
        Ok(days.without(&covered))
    })
    .await
}

/// The visible posts that the public API is asked for most
/// ([`public_read_counts::most_read`]).
///
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `periods`: the days to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn most_read_posts(
    reads: &DashboardReads,
    cache: &Cache,
    periods: ReadPeriods,
) -> ModelResult<MostRead> {
    cached(
        reads,
        cache,
        &periods.cache_key(Resource::Post),
        public_read_counts::most_read(
            &reads.db,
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
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `periods`: the days to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn most_read_pages(
    reads: &DashboardReads,
    cache: &Cache,
    periods: ReadPeriods,
) -> ModelResult<MostRead> {
    cached(
        reads,
        cache,
        &periods.cache_key(Resource::Page),
        public_read_counts::most_read(
            &reads.db,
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
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
/// - `periods`: the days to count, from the app clock's "now".
///
/// # Errors
///
/// A database error.
pub async fn edits_per_user(
    reads: &DashboardReads,
    cache: &Cache,
    periods: EditPeriods,
) -> ModelResult<EditsPerUser> {
    cached(
        reads,
        cache,
        &periods.cache_key(),
        activity_log::edits_per_user(&reads.db, periods),
    )
    .await
}

/// What the last scans of the uploads volume have left ([`storage::read_media_storage`]).
/// The scan itself is a daily job; a new one shows once the cached figures
/// expire.
///
/// - `reads`: the turn and the connection of the dashboard's reads.
/// - `cache`: the application's cache, `ctx.cache`.
///
/// # Errors
///
/// A database error.
pub async fn media_storage(reads: &DashboardReads, cache: &Cache) -> ModelResult<MediaStorage> {
    cached(
        reads,
        cache,
        MEDIA_STORAGE_KEY,
        storage::read_media_storage(&reads.db),
    )
    .await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sea_orm::{ConnectOptions, Database};

    use super::*;

    #[test]
    fn a_connection_that_is_no_pool_is_refused() {
        let refused = DashboardReads::beside(&DatabaseConnection::default()).expect_err("no pool");
        assert_eq!(
            refused.to_string(),
            "the dashboard's figures need a pool of PostgreSQL connections, and the \
             application's database connection is none"
        );
    }

    /// A pool that connects only when it is used, so no database is needed.
    #[tokio::test]
    async fn the_reads_have_one_connection_and_the_timeouts_of_the_pool() {
        let mut options = ConnectOptions::new("postgres://nobody@127.0.0.1:1/nothing");
        options
            .connect_lazy(true)
            .min_connections(2)
            .max_connections(5)
            .acquire_timeout(Duration::from_millis(5_250))
            .idle_timeout(Duration::from_secs(620));
        let pool = Database::connect(options).await.expect("a pool");
        let reads = DashboardReads::beside(&pool).expect("the reads");
        let options = reads.db.get_postgres_connection_pool().options();
        assert_eq!(options.get_max_connections(), 1);
        assert_eq!(options.get_min_connections(), 0);
        assert_eq!(options.get_acquire_timeout(), Duration::from_millis(5_250));
        assert_eq!(options.get_idle_timeout(), Some(Duration::from_secs(620)));
    }
}
