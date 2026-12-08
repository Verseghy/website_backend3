//! How much of the application's database pool the sign-ins use at once. A
//! model module without an entity (ADR 0008 rule 5), because every check of a
//! password behind the sign-in throttle shares it.
//!
//! A sign-in uses the database twice: it reads the throttle and the account,
//! and after the password check it records the outcome on one transaction.
//! The outcomes of one client address, and of one account, are recorded one
//! after the other, because each locks the throttle's rows. All of it shares
//! one small pool with every other request, so both steps go through
//! [`SignInConnections::step`]:
//!
//! - A step starts only with a place. There are fewer places than half of the
//!   pool's connections ([`crate::domain::connection_share`]), so `/_readiness`
//!   and the other requests find one, however many sign-ins arrive and however
//!   slowly the database answers.
//! - Places are handed out in the order of the requests. A step that gets no
//!   place in time, or then no connection from the pool, is refused with
//!   [`NoConnection`]: the admin API answers `503 server_busy`, as for a
//!   password that could not be hashed in time (ADR 0057 §2).
//! - "In time" is the pool's own timeout, once for the place and once more for
//!   each connection that the step takes. No step takes more than two, one
//!   after the other, so the waits before a refusal add up to three timeouts
//!   at most.
//! - Only these waits have a limit. A step that runs ends when the database
//!   has answered it, and keeps its place until then, also while it waits for
//!   a lock. Once every place is taken that way, further sign-ins are refused:
//!   the sign-ins wait for a slow database so that the rest of the application
//!   does not have to.
//! - The place belongs to the work, not to the request. A client that
//!   disconnects while it waits leaves the queue. One that disconnects later
//!   does not stop the work, which ends as if the client were there, its
//!   commit included: the sign-in or the new password is recorded, or the
//!   failure counted. Dropping the work instead would free the place at once,
//!   while its connection stays in use until the database has answered the
//!   statement and the rollback, so the number of places would bound nothing.
//!   ADR 0057 §1 accepts this for the sign-ins and the own password change
//!   only. Any other check of a password uses
//!   [`SignInConnections::attended_step`], which a disconnect stops.
//!
//! Three rules for callers:
//!
//! - **Hash no password in the work.** A place is for the database only; the
//!   hashing has permits of its own ([`super::password_hashing`]).
//!   `tests/architecture/password_hashing.rs` accepts a hash only in a
//!   `.run(...)`, so this module's method has another name.
//! - **One step for everything that one answer records.** A second one waits
//!   a second time, and on a busy server that wait would show which path the
//!   request took, for example that its password was right.
//! - **Commit last.** A refusal says that nothing was written, so the work
//!   takes no further connection from the pool once it has committed.

use std::{num::NonZeroUsize, sync::Arc, time::Duration};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ConnAcquireErr, DbErr};
use tokio::{
    runtime::Handle,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};
use tracing::instrument::{Instrument as _, WithSubscriber as _};

use crate::domain::hashing_limits::retry_after_secs;

/// The places under which the sign-ins of this process use the database.
///
/// `App::after_context` creates one per process and puts it into the shared
/// store; the controllers take it from there
/// (`controllers::admin::sign_in_connections`). Clones share the places.
#[derive(Debug, Clone)]
pub struct SignInConnections {
    /// The places; one is taken for each piece of work that runs.
    free: Arc<Semaphore>,
    /// How many there are in all.
    places: NonZeroUsize,
    /// How long [`SignInConnections::step`] waits for one.
    wait: Duration,
}

/// The sign-in got no database connection in time, so this step of it did
/// not run and wrote nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoConnection {
    /// The seconds a client should wait before it tries again, for the
    /// `Retry-After` header.
    pub retry_after_secs: u64,
}

impl SignInConnections {
    /// A new set of places, all of them free.
    ///
    /// - `places`: how many sign-ins may use the database at once
    ///   ([`crate::domain::connection_share::sign_in_places`]).
    /// - `wait`: how long a step of a sign-in waits for a place.
    #[must_use]
    pub fn new(places: NonZeroUsize, wait: Duration) -> Self {
        Self {
            free: Arc::new(Semaphore::new(places.get())),
            places,
            wait,
        }
    }

    /// How many sign-ins may use the database at once.
    #[must_use]
    pub fn places(&self) -> NonZeroUsize {
        self.places
    }

    /// How long a step of a sign-in waits for a place.
    #[must_use]
    pub fn wait(&self) -> Duration {
        self.wait
    }

    /// A place for one step of a sign-in, or `None` when none became free in
    /// time.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the semaphore is closed, which nothing does.
    async fn place(&self) -> ModelResult<Option<OwnedSemaphorePermit>> {
        let acquire = Arc::clone(&self.free).acquire_owned();
        timeout(self.wait, acquire)
            .await
            .ok()
            .transpose()
            .map_err(ModelError::wrap)
    }

    /// The refusal of a step that got no connection in time.
    fn refused(&self) -> NoConnection {
        NoConnection {
            retry_after_secs: retry_after_secs(self.wait),
        }
    }

    /// The result of a step that ran: the pool's timeout becomes the refusal.
    ///
    /// - `done`: what the work returned.
    fn outcome<T>(&self, done: ModelResult<T>) -> ModelResult<Result<T, NoConnection>> {
        match done {
            Err(ModelError::DbErr(error @ DbErr::ConnectionAcquire(ConnAcquireErr::Timeout))) => {
                // Other requests hold the pool, or the database accepts no
                // connection. A warning, because the `503` logs no error.
                tracing::warn!(%error, "a sign-in found no free database connection");
                Ok(Err(self.refused()))
            }
            done => done.map(Ok),
        }
    }

    /// Runs `work`, one step of a sign-in or an own password change in the
    /// database, under a place, and returns its result, or [`NoConnection`]
    /// when no place became free in time or the pool had no connection for it.
    ///
    /// - `work`: the step. It owns what it needs, a clone of the pool
    ///   included, and uses one connection at a time (the module documentation
    ///   has the other rules).
    ///
    /// The work runs on a thread of tokio's blocking pool, which waits for it
    /// there, so that a dropped request cannot drop it. There are never more
    /// such threads than places.
    ///
    /// The request normally awaits the work. After a disconnect it runs on and
    /// nobody awaits it: the one exception to ADR 0016 §3, accepted in ADR 0057
    /// §1. No job is handed over that has to be done later: the client was
    /// promised nothing, and work that the end of the process cuts short is
    /// rolled back and needs no retry.
    ///
    /// # Errors
    ///
    /// The error of `work`, other than the pool's timeout, and
    /// [`ModelError::Any`] when `work` panicked. Its place is free again.
    pub async fn step<T, F>(&self, work: F) -> ModelResult<Result<T, NoConnection>>
    where
        F: Future<Output = ModelResult<T>> + Send + 'static,
        T: Send + 'static,
    {
        let Some(place) = self.place().await? else {
            return Ok(Err(self.refused()));
        };
        let runtime = Handle::current();
        // The other thread has neither the request's span nor, in a test, its
        // subscriber.
        let work = work.in_current_span().with_current_subscriber();
        let done = tokio::task::spawn_blocking(move || {
            // Moved in here, so that it is released when the work ends, also
            // by a panic, and not when the request is dropped.
            let _place = place;
            runtime.block_on(work)
        });
        self.outcome(done.await.map_err(ModelError::wrap)?)
    }

    /// [`SignInConnections::step`] for a password check that ADR 0057 §1 does
    /// not name, such as the own e-mail address change: the request itself
    /// runs `work`, so that ADR 0016 §3 holds and a disconnect stops it.
    ///
    /// - `work`: the step, under the rules of [`SignInConnections::step`].
    ///
    /// A transaction that a disconnect stops is rolled back. The place is
    /// free at once then, perhaps a moment before its connection is.
    ///
    /// # Errors
    ///
    /// The error of `work`, other than the pool's timeout.
    pub async fn attended_step<T>(
        &self,
        work: impl Future<Output = ModelResult<T>>,
    ) -> ModelResult<Result<T, NoConnection>> {
        let Some(_place) = self.place().await? else {
            return Ok(Err(self.refused()));
        };
        self.outcome(work.await)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use futures_util::future::{join_all, poll_immediate};
    use tokio::sync::oneshot;

    use super::*;

    /// Ends a test that would hang; no passing test waits this long.
    const HANG: Duration = Duration::from_secs(60);

    fn connections(places: usize, wait: Duration) -> SignInConnections {
        SignInConnections::new(NonZeroUsize::new(places).expect("positive"), wait)
    }

    /// A stub for a transaction that the database answers only when the test
    /// says so: the work for [`SignInConnections::step`], the signal that it
    /// has started, and the sender that ends it with a value.
    fn held_work() -> (
        impl Future<Output = ModelResult<u8>> + Send + 'static,
        oneshot::Receiver<()>,
        oneshot::Sender<u8>,
    ) {
        let (started, has_started) = oneshot::channel();
        let (answer, answered) = oneshot::channel();
        let work = async move {
            // The test may have dropped the receiver; it needs no answer.
            let _ = started.send(());
            timeout(HANG, answered)
                .await
                .map_err(ModelError::wrap)?
                .map_err(ModelError::wrap)
        };
        (work, has_started, answer)
    }

    // `#[tokio::test]` runs everything below on one thread, the only one the
    // runtime has for async code.

    #[tokio::test]
    async fn without_a_free_place_the_work_is_refused_and_never_runs() {
        let connections = connections(1, Duration::from_millis(20));
        let (work, has_started, answer) = held_work();
        let (done, ()) = tokio::join!(connections.step(work), async {
            has_started.await.expect("the work started");
            let refused = connections
                .step(async { panic!("ran without a place") })
                .await;
            assert_eq!(
                refused.expect("no panic"),
                Err::<(), _>(NoConnection {
                    retry_after_secs: 1
                })
            );
            answer.send(7).expect("the work still runs");
        });
        assert_eq!(done.expect("no error"), Ok(7));
        let next = connections.step(async { Ok(8) }).await;
        assert_eq!(next.expect("no error"), Ok(8));
    }

    #[tokio::test]
    async fn no_more_work_runs_at_once_than_there_are_places() {
        let connections = connections(2, HANG);
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let jobs = (0..20).map(|job| {
            let (running, most) = (Arc::clone(&running), Arc::clone(&most));
            connections.step(async move {
                most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(3)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(job)
            })
        });
        for (job, done) in join_all(jobs).await.into_iter().enumerate() {
            assert_eq!(done.expect("no error"), Ok(job));
        }
        assert_eq!(most.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_request_dropped_while_it_waits_takes_no_place() {
        let connections = connections(1, HANG);
        let (work, has_started, answer) = held_work();
        let (done, ()) = tokio::join!(connections.step(work), async {
            has_started.await.expect("the work started");
            {
                let never = async { panic!("its request is gone") };
                let waiting = std::pin::pin!(connections.step::<(), _>(never));
                assert!(poll_immediate(waiting).await.is_none(), "it waits");
            }
            answer.send(7).expect("the work still runs");
        });
        assert_eq!(done.expect("no error"), Ok(7));
        assert_eq!(connections.free.available_permits(), 1);
    }

    #[tokio::test]
    async fn the_work_of_a_dropped_request_ends_and_keeps_its_place_until_then() {
        let connections = connections(1, HANG);
        let (work, has_started, answer) = held_work();
        let (ended, has_ended) = oneshot::channel();
        {
            let mut request = std::pin::pin!(connections.step(async move {
                // The test may have failed and dropped the receiver.
                let _ = ended.send(work.await?);
                Ok(())
            }));
            assert!(poll_immediate(request.as_mut()).await.is_none());
            has_started.await.expect("the work started");
        }
        // The request is gone and its work still runs.
        assert_eq!(connections.free.available_permits(), 0);
        answer.send(7).expect("the work still runs");
        assert_eq!(has_ended.await, Ok(7));
        let next = connections.step(async { Ok(8) }).await;
        assert_eq!(next.expect("no error"), Ok(8));
    }

    #[tokio::test]
    async fn an_attended_step_takes_a_place_and_ends_with_its_request() {
        let connections = connections(1, Duration::from_millis(20));
        let (work, has_started, answer) = held_work();
        {
            let mut request = std::pin::pin!(connections.attended_step(work));
            assert!(poll_immediate(request.as_mut()).await.is_none());
            has_started.await.expect("the work started");
            assert_eq!(connections.free.available_permits(), 0);
            let never = async { panic!("ran without a place") };
            let refused = connections.attended_step::<()>(never).await;
            let retry_after_secs = 1;
            assert_eq!(
                refused.expect("no panic"),
                Err(NoConnection { retry_after_secs })
            );
        }
        // The request is gone, and its work with it.
        assert_eq!(answer.send(7), Err(7));
        let next = connections.attended_step(async { Ok(8) }).await;
        assert_eq!(next.expect("no error"), Ok(8));
        let timeout = DbErr::ConnectionAcquire(ConnAcquireErr::Timeout);
        let timed_out = async { Err::<(), _>(ModelError::from(timeout)) };
        let timed_out = connections.attended_step(timed_out).await;
        assert!(timed_out.expect("a refusal").is_err());
    }

    #[tokio::test]
    async fn only_the_pool_s_timeout_is_a_refusal() {
        let connections = connections(1, Duration::from_millis(1_500));
        let fail = |error: DbErr| connections.step(async { Err::<(), _>(ModelError::from(error)) });
        let timed_out = fail(DbErr::ConnectionAcquire(ConnAcquireErr::Timeout)).await;
        assert_eq!(
            timed_out.expect("a refusal"),
            Err(NoConnection {
                retry_after_secs: 2
            })
        );
        for error in [
            DbErr::ConnectionAcquire(ConnAcquireErr::ConnectionClosed),
            DbErr::Custom("the disk is full".to_owned()),
        ] {
            let failed = fail(error.clone()).await.expect_err("an error");
            assert!(
                matches!(&failed, ModelError::DbErr(found) if *found == error),
                "{failed}"
            );
        }
    }

    #[tokio::test]
    async fn a_panic_is_an_error_and_frees_the_place() {
        let connections = connections(1, HANG);
        let error = connections
            .step::<(), _>(async { panic!("a defect in the work") })
            .await
            .expect_err("the work panicked");
        assert!(matches!(error, ModelError::Any(_)), "{error}");
        let next = connections.step(async { Ok(8) }).await;
        assert_eq!(next.expect("no error"), Ok(8));
    }

    #[test]
    fn clones_share_the_places() {
        let connections = connections(2, Duration::from_secs(5));
        let clone = connections.clone();
        let _place = connections.free.try_acquire().expect("a place");
        assert_eq!(clone.free.available_permits(), 1);
        assert_eq!(clone.places().get(), 2);
        assert_eq!(clone.wait(), Duration::from_secs(5));
    }
}
