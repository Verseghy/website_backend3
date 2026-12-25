//! Where passwords are hashed: off the request threads, a few at a time. A
//! model module without an entity (ADR 0008 rule 5), because every check and
//! every change of a password shares it.
//!
//! An Argon2id or bcrypt computation keeps a CPU busy for tens of
//! milliseconds. On an async worker thread it would hold up every request,
//! health probe and database answer that the thread serves, so all of them go
//! through [`PasswordHashing::run`]:
//!
//! - The work runs on a thread of tokio's blocking pool.
//! - It starts only with a permit. There are as many as
//!   `settings.password_hashing.permits` says, by default one fewer than the
//!   CPUs the process may use ([`crate::domain::hashing_limits`]), which also
//!   bounds the memory: 19 MiB per permit, given back after each hash when
//!   the allocator is set up as in the image (the same module says how).
//! - Permits are handed out in the order of the requests. A request that gets
//!   none within `settings.password_hashing.wait_secs` is [`Busy`], and its
//!   work never runs: the admin API answers `503 server_busy`.
//! - The permit belongs to the work, not to the request. A client that
//!   disconnects while it waits leaves the queue. One that disconnects later
//!   cannot stop the computation, which keeps its permit until it ends, so
//!   dropped requests never add up to more work than there are permits.
//!
//! Two rules for callers:
//!
//! - **Hold no database connection or transaction** across
//!   [`PasswordHashing::run`]: it can take seconds, and the pool is small.
//! - **One `run` for everything that one answer hashes.** A second one waits
//!   a second time, and on a busy server that wait would show which path the
//!   request took, for example that its password was right.
//!
//! The hashes themselves are the three computations of a [`PasswordHasher`],
//! and [`Argon2idAndBcrypt`], which makes them with the libraries, is the one
//! of the application. The permits hold it, and [`PasswordHashing::run_with`]
//! gives it to the work. The functions that decide what is hashed
//! (`crate::models::users::check_stored_password_with` and the others) are
//! plain blocking functions that take it as an argument, so that a test
//! counts the hashes of a path (`tests/support/hashing_cost.rs`).
//! `tests/architecture/password_hashing.rs` fails where async code hashes
//! outside `run_with`, or where anything hashes with another hasher than the
//! one that it was given.

use std::{fmt, num::NonZeroUsize, sync::Arc, time::Duration};

use loco_rs::{
    hash,
    model::{ModelError, ModelResult},
};
use tokio::{sync::Semaphore, time::timeout};

use crate::domain::hashing_limits::retry_after_secs;

/// The computations that make and check the hash of a password, or of a
/// recovery code. Each call computes one whole hash, which blocks its thread
/// for tens of milliseconds.
///
/// It is a trait, and an argument of the functions that hash, because every
/// failed check of a password costs the same hashes, whatever made it fail
/// (ADR 0006 §4, "Same answer for every failure"). A test proves that by
/// giving a path a hasher that also counts, and a count is the same on an
/// idle and on a busy machine, which the time that hashes take is not.
/// `src/` has one hasher, [`Argon2idAndBcrypt`].
pub trait PasswordHasher: fmt::Debug + Send + Sync {
    /// A new Argon2id hash of `password`, a PHC string with the argon2
    /// crate's default parameters and a fresh random salt (ADR 0006 §4).
    ///
    /// - `password`: the plain text to hash.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hasher fails, which with the default
    /// parameters only happens if the system random number generator fails.
    fn hash_argon2id(&self, password: &str) -> ModelResult<String>;

    /// Whether `password` matches the Argon2id hash `hash`, computed with the
    /// parameters that `hash` carries. A value that is no PHC string matches
    /// nothing, and nothing is computed for it.
    ///
    /// - `password`: the plain text to check.
    /// - `hash`: the PHC string.
    fn verify_argon2id(&self, password: &str, hash: &str) -> bool;

    /// Whether `password` matches the bcrypt hash `hash`, computed with the
    /// cost that `hash` carries, or `None` for a value that cannot be read as
    /// a bcrypt hash, for which nothing is computed.
    ///
    /// - `password`: the plain text to check. bcrypt reads at most its first
    ///   72 bytes.
    /// - `hash`: the bcrypt hash (`$2y$`, `$2a$` or `$2b$`).
    fn verify_bcrypt(&self, password: &str, hash: &str) -> Option<bool>;
}

/// The hasher of the application: Argon2id through `loco_rs::hash`, and the
/// legacy bcrypt hashes through the `bcrypt` crate, because loco-rs has no
/// verifier for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2idAndBcrypt;

impl PasswordHasher for Argon2idAndBcrypt {
    fn hash_argon2id(&self, password: &str) -> ModelResult<String> {
        hash::hash_password(password).map_err(ModelError::wrap)
    }

    fn verify_argon2id(&self, password: &str, hash: &str) -> bool {
        hash::verify_password(password, hash)
    }

    fn verify_bcrypt(&self, password: &str, hash: &str) -> Option<bool> {
        // The crate reads the value before it computes anything, so an error
        // is a value that it cannot read.
        bcrypt::verify(password, hash).ok()
    }
}

/// The permits under which this process hashes passwords, and the hasher
/// that it hashes them with.
///
/// `App::after_context` creates one per process and puts it into the shared
/// store; the controllers take it from there
/// (`controllers::admin::password_hashing`) and pass it down. Clones share
/// the permits.
#[derive(Debug, Clone)]
pub struct PasswordHashing {
    /// The permits; one is taken for each running computation.
    free: Arc<Semaphore>,
    /// How many there are in all.
    permits: NonZeroUsize,
    /// How long [`PasswordHashing::run`] waits for one.
    wait: Duration,
    /// What [`PasswordHashing::run_with`] hashes with.
    hasher: Arc<dyn PasswordHasher>,
}

/// No permit became free in time, so nothing was hashed and nothing is known
/// about the password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the server is hashing as many passwords as it may (settings.password_hashing); try again in \
     {retry_after_secs} s"
)]
pub struct Busy {
    /// The seconds a client should wait before it tries again, for the
    /// `Retry-After` header.
    pub retry_after_secs: u64,
}

impl PasswordHashing {
    /// A new set of permits, all of them free, that hash with
    /// [`Argon2idAndBcrypt`].
    ///
    /// - `permits`: how many computations may run at once
    ///   ([`crate::domain::hashing_limits::HashPermits::count`]).
    /// - `wait`: how long a request waits for a permit.
    #[must_use]
    pub fn new(permits: NonZeroUsize, wait: Duration) -> Self {
        Self {
            free: Arc::new(Semaphore::new(permits.get())),
            permits,
            wait,
            hasher: Arc::new(Argon2idAndBcrypt),
        }
    }

    /// The same permits with another hasher, for the tests that count the
    /// hashes of a path (`tests/support/hashing_cost.rs`). Nothing in `src/`
    /// calls it, which `tests/architecture/password_hashing.rs` checks.
    ///
    /// - `hasher`: what [`PasswordHashing::run_with`] gives the work from now
    ///   on.
    #[must_use]
    pub fn with_hasher(self, hasher: Arc<dyn PasswordHasher>) -> Self {
        Self { hasher, ..self }
    }

    /// How many computations may run at once.
    #[must_use]
    pub fn permits(&self) -> NonZeroUsize {
        self.permits
    }

    /// How long a request waits for a permit.
    #[must_use]
    pub fn wait(&self) -> Duration {
        self.wait
    }

    /// Runs `work` on a blocking thread, under a permit, and returns its
    /// result, or [`Busy`] when no permit became free in time.
    ///
    /// - `work`: everything that the caller's answer hashes (the module
    ///   documentation says why it is one call). It owns what it needs, the
    ///   password included.
    ///
    /// `spawn_blocking` is the runtime's own pool for blocking work, not the
    /// `tokio::spawn` that ADR 0016 keeps background work away from: the
    /// request awaits it.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when `work` panicked. Its permit is free again.
    pub async fn run<T, F>(&self, work: F) -> ModelResult<Result<T, Busy>>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let acquire = Arc::clone(&self.free).acquire_owned();
        let Ok(permit) = timeout(self.wait, acquire).await else {
            return Ok(Err(Busy {
                retry_after_secs: retry_after_secs(self.wait),
            }));
        };
        // Only a closed semaphore fails, and nothing closes this one.
        let permit = permit.map_err(ModelError::wrap)?;
        let hashed = tokio::task::spawn_blocking(move || {
            // Moved in here, so that it is released when the work ends, also
            // by a panic, and not when the request is dropped.
            let _permit = permit;
            work()
        });
        hashed.await.map(Ok).map_err(ModelError::wrap)
    }

    /// Runs `work` as [`PasswordHashing::run`] does, with the hasher of these
    /// permits. Everything that hashes runs through it.
    ///
    /// - `work`: everything that the caller's answer hashes, with the hasher
    ///   that it is given and no other.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when `work` panicked. Its permit is free again.
    pub async fn run_with<T, F>(&self, work: F) -> ModelResult<Result<T, Busy>>
    where
        F: FnOnce(&dyn PasswordHasher) -> T + Send + 'static,
        T: Send + 'static,
    {
        let hasher = Arc::clone(&self.hasher);
        self.run(move || work(&*hasher)).await
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        thread,
    };

    use futures_util::future::{join_all, poll_immediate};
    use tokio::sync::oneshot;

    use super::*;

    /// Ends a test that would hang; no passing test waits this long.
    const HANG: Duration = Duration::from_secs(60);

    fn hashing(permits: usize, wait: Duration) -> PasswordHashing {
        PasswordHashing::new(NonZeroUsize::new(permits).expect("positive"), wait)
    }

    /// A stub for a hash that takes until the test releases it: the work for
    /// [`PasswordHashing::run`], the signal that it has started, and the
    /// sender that ends it. The work returns whether the test released it.
    fn held_hash() -> (
        impl FnOnce() -> bool + Send + 'static,
        oneshot::Receiver<()>,
        mpsc::Sender<()>,
    ) {
        let (started, has_started) = oneshot::channel();
        let (release, released) = mpsc::channel();
        let work = move || {
            // The test may have dropped the receiver; it needs no answer.
            let _ = started.send(());
            released.recv_timeout(HANG).is_ok()
        };
        (work, has_started, release)
    }

    // `#[tokio::test]` runs everything below on one thread, the only one the
    // runtime has for async code.

    #[tokio::test]
    async fn the_runtime_keeps_answering_while_a_hash_runs() {
        let hashing = hashing(1, HANG);
        let (work, has_started, release) = held_hash();
        let (released, ()) = tokio::join!(hashing.run(work), async {
            // On the runtime's thread, the held hash would keep this from
            // running, and nothing would ever release it.
            has_started.await.expect("the hash started");
            tokio::time::sleep(Duration::from_millis(5)).await;
            release.send(()).expect("the hash still runs");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
    }

    #[tokio::test]
    async fn without_a_free_permit_the_work_is_refused_and_never_runs() {
        let hashing = hashing(1, Duration::from_millis(20));
        let (work, has_started, release) = held_hash();
        let (released, ()) = tokio::join!(hashing.run(work), async {
            has_started.await.expect("the hash started");
            let refused = hashing.run(|| panic!("ran without a permit")).await;
            assert_eq!(
                refused.expect("no panic"),
                Err::<(), _>(Busy {
                    retry_after_secs: 1
                })
            );
            release.send(()).expect("the hash still runs");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        assert_eq!(hashing.run(|| 7).await.expect("no panic"), Ok(7));
    }

    #[tokio::test]
    async fn no_more_hashes_run_at_once_than_there_are_permits() {
        let hashing = hashing(3, HANG);
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let jobs = (0..24).map(|job| {
            let (running, most) = (Arc::clone(&running), Arc::clone(&most));
            hashing.run(move || {
                most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(3));
                running.fetch_sub(1, Ordering::SeqCst);
                job
            })
        });
        for (job, done) in join_all(jobs).await.into_iter().enumerate() {
            assert_eq!(done.expect("no panic"), Ok(job));
        }
        assert!(most.load(Ordering::SeqCst) <= 3, "{most:?} ran at once");
    }

    #[tokio::test]
    async fn a_request_dropped_while_it_waits_takes_no_permit() {
        let hashing = hashing(1, HANG);
        let (work, has_started, release) = held_hash();
        let (released, ()) = tokio::join!(hashing.run(work), async {
            has_started.await.expect("the hash started");
            {
                let waiting = std::pin::pin!(hashing.run(|| panic!("its request is gone")));
                assert!(poll_immediate(waiting).await.is_none(), "it waits");
            }
            release.send(()).expect("the hash still runs");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        assert_eq!(hashing.run(|| 7).await.expect("no panic"), Ok(7));
        assert_eq!(hashing.free.available_permits(), 1);
    }

    #[tokio::test]
    async fn a_hash_whose_request_is_dropped_keeps_its_permit_until_it_ends() {
        let hashing = hashing(1, HANG);
        let (work, has_started, release) = held_hash();
        {
            let mut request = std::pin::pin!(hashing.run(work));
            assert!(poll_immediate(request.as_mut()).await.is_none());
            has_started.await.expect("the hash started");
        }
        // The request is gone and its hash still runs.
        assert_eq!(hashing.free.available_permits(), 0);
        release.send(()).expect("the hash still runs");
        assert_eq!(hashing.run(|| 7).await.expect("no panic"), Ok(7));
        assert_eq!(hashing.free.available_permits(), 1);
    }

    #[tokio::test]
    async fn a_panic_is_an_error_and_frees_the_permit() {
        let hashing = hashing(1, HANG);
        let error = hashing
            .run(|| -> () { panic!("a defect in the hasher") })
            .await
            .expect_err("the work panicked");
        assert!(matches!(error, ModelError::Any(_)), "{error}");
        assert_eq!(hashing.run(|| 7).await.expect("no panic"), Ok(7));
    }

    #[test]
    fn clones_share_the_permits() {
        let hashing = hashing(2, Duration::from_secs(5));
        let clone = hashing.clone();
        let _permit = hashing.free.try_acquire().expect("a permit");
        assert_eq!(clone.free.available_permits(), 1);
        assert_eq!(clone.permits().get(), 2);
        assert_eq!(clone.wait(), Duration::from_secs(5));
    }
}
