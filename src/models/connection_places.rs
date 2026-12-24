//! The places under which one kind of expensive request uses the
//! application's database pool: the mechanism that the sign-ins
//! ([`super::sign_in_connections`]) and the public searches
//! ([`super::search_connections`]) share, each with places of its own. A model
//! module without an entity (ADR 0008 rule 5).
//!
//! Every request takes its connections from one small pool. Both of these can
//! keep a connection for long, so each gets a share of it, and the readiness
//! probe and everything else find a connection however many sign-ins and
//! searches arrive (ADR 0057, ADR 0130). [`ConnectionPlaces::step`] holds the rules:
//!
//! - **Work starts only with a place.** The places are handed out in the order
//!   of the requests, and a request that leaves while it waits gives up its
//!   turn. How many there are is [`crate::domain::connection_share`]'s.
//! - **The place belongs to the work, not to the request.** When a request is
//!   dropped, its statement goes on in the database: sqlx 0.9.1 sends no
//!   cancel request. The connection stays out of the pool until the statement
//!   has ended, because the pool first pings a connection that comes back, and
//!   the ping waits for the answers that are still due (`sqlx-core`
//!   `src/pool/connection.rs`, `sqlx-postgres` `src/connection/mod.rs`). A
//!   place that was free as soon as its request is gone would therefore bound
//!   nothing: a client could leave and ask again until every connection is in
//!   use. So the work runs to its end without its request.
//! - **Only the wait for a place has a limit here.** The pool has its own for
//!   each connection. Work that runs keeps its place for as long as the
//!   database needs.
//!
//! Work that may run on with nobody awaiting it is an exception to ADR 0016
//! §3, so each kind of request that uses this names the ADR that allows it.

use std::{num::NonZeroUsize, sync::Arc, time::Duration};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ConnAcquireErr, DbErr};
use tokio::{runtime::Handle, sync::Semaphore, time::timeout};
use tracing::instrument::WithSubscriber as _;

use crate::domain::hashing_limits::retry_after_secs;

/// The places of one kind of request. Clones share them.
#[derive(Debug, Clone)]
pub(super) struct ConnectionPlaces {
    /// The places; one is taken for each piece of work that runs.
    free: Arc<Semaphore>,
    /// How many there are in all.
    places: NonZeroUsize,
    /// How long [`ConnectionPlaces::step`] waits for one.
    wait: Duration,
}

/// The request got no database connection in time, so this step of it did not
/// run and wrote nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoConnection {
    /// The seconds a client should wait before it tries again, for the
    /// `Retry-After` header.
    pub retry_after_secs: u64,
}

/// Why [`ConnectionPlaces::step`] did not do the work.
#[derive(Debug)]
pub(super) enum Refusal {
    /// No place became free in time: the work never started.
    NoPlace,
    /// The work had a place, but the pool had no connection for it in time:
    /// other requests hold the pool, or the database accepts no connection.
    /// The error is the pool's timeout ([`is_pool_timeout`]), for the log.
    NoConnection(ModelError),
}

/// Whether `error` is the pool's timeout: it had no connection for the work in
/// time. The one rule of what [`ConnectionPlaces::step`] refuses and what a
/// caller logs as a refusal.
///
/// - `error`: what a piece of work failed with.
pub(super) fn is_pool_timeout(error: &ModelError) -> bool {
    matches!(
        error,
        ModelError::DbErr(DbErr::ConnectionAcquire(ConnAcquireErr::Timeout))
    )
}

impl ConnectionPlaces {
    /// A new set of places, all of them free.
    ///
    /// - `places`: how many pieces of work may use the database at once
    ///   ([`crate::domain::connection_share`]).
    /// - `wait`: how long a piece of work waits for a place.
    pub(super) fn new(places: NonZeroUsize, wait: Duration) -> Self {
        Self {
            free: Arc::new(Semaphore::new(places.get())),
            places,
            wait,
        }
    }

    /// How many pieces of work may use the database at once.
    pub(super) fn places(&self) -> NonZeroUsize {
        self.places
    }

    /// How long a piece of work waits for a place.
    pub(super) fn wait(&self) -> Duration {
        self.wait
    }

    /// How many places are free now.
    #[cfg(test)]
    pub(super) fn free(&self) -> usize {
        self.free.available_permits()
    }

    /// What a request is told that [`ConnectionPlaces::step`] refused,
    /// whatever the reason: to come back after the time that a place is waited
    /// for.
    pub(super) fn no_connection(&self) -> NoConnection {
        NoConnection {
            retry_after_secs: retry_after_secs(self.wait),
        }
    }

    /// Runs `work` under a place and returns its result, or the [`Refusal`]
    /// when no place became free in time or the pool had no connection for it.
    ///
    /// - `work`: what to do in the database. It owns what it needs, a clone of
    ///   the pool included, and uses one connection at a time.
    ///
    /// The work runs on a thread of tokio's blocking pool, which waits for it
    /// there, so that a dropped request cannot drop it. There are never more
    /// such threads than places. That thread has not the request's span: the
    /// caller decides whether what the work logs belongs to it.
    ///
    /// # Errors
    ///
    /// The error of `work`, other than the pool's timeout, and
    /// [`ModelError::Any`] when `work` panicked. Its place is free again.
    pub(super) async fn step<T, F>(&self, work: F) -> ModelResult<Result<T, Refusal>>
    where
        F: Future<Output = ModelResult<T>> + Send + 'static,
        T: Send + 'static,
    {
        let acquire = Arc::clone(&self.free).acquire_owned();
        let Ok(place) = timeout(self.wait, acquire).await else {
            return Ok(Err(Refusal::NoPlace));
        };
        // Only a closed semaphore fails, and nothing closes this one.
        let place = place.map_err(ModelError::wrap)?;
        let runtime = Handle::current();
        // In a test the other thread has not the request's subscriber either.
        let work = work.with_current_subscriber();
        let done = tokio::task::spawn_blocking(move || {
            // Moved in here, so that it is released when the work ends, also
            // by a panic, and not when the request is dropped.
            let _place = place;
            runtime.block_on(work)
        });
        match done.await.map_err(ModelError::wrap)? {
            Err(error) if is_pool_timeout(&error) => Ok(Err(Refusal::NoConnection(error))),
            done => done.map(Ok),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use futures_util::future::{join_all, poll_immediate};
    use tokio::sync::oneshot;

    use super::*;

    // What else the places promise is tested through
    // `crate::models::sign_in_connections`.

    #[tokio::test]
    async fn the_places_are_handed_out_in_the_order_of_the_requests() {
        let places = ConnectionPlaces::new(NonZeroUsize::MIN, Duration::from_secs(60));
        let (release, released) = oneshot::channel::<()>();
        let mut first = Box::pin(places.step(async { released.await.map_err(ModelError::wrap) }));
        assert!(poll_immediate(&mut first).await.is_none(), "it is held");
        let ran = Arc::new(Mutex::new(Vec::new()));
        let mut waiting: Vec<_> = (0..5)
            .map(|request| {
                let ran = Arc::clone(&ran);
                Box::pin(places.step(async move {
                    ran.lock().expect("not poisoned").push(request);
                    Ok(())
                }))
            })
            .collect();
        for request in &mut waiting {
            assert!(poll_immediate(request).await.is_none(), "it waits");
        }
        // The third leaves, so its turn is the fourth's.
        drop(waiting.remove(2));
        release.send(()).expect("the first still runs");
        assert!(matches!(first.await, Ok(Ok(()))));
        // Polled in the opposite order, which decides nothing.
        for done in join_all(waiting.into_iter().rev()).await {
            assert!(matches!(done, Ok(Ok(()))));
        }
        assert_eq!(*ran.lock().expect("not poisoned"), [0, 1, 3, 4]);
        assert_eq!(places.free(), 1);
    }
}
