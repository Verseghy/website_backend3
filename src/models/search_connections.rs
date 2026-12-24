//! How much of the application's database pool the public searches use at
//! once (ADR 0130). A model module without an entity (ADR 0008 rule 5).
//!
//! A search that finds few posts or none folds the text of every visible post
//! (ADR 0020 §3, "No index"), so it keeps a connection and the database's
//! processor busy for longer than any other public read. All requests share
//! one small pool. So every search reads its page through
//! [`SearchConnections::read`], under one of a few places of the searches'
//! own, as the sign-ins do under theirs ([`super::sign_in_connections`]; the
//! rules that both share are [`super::connection_places`]'):
//!
//! - However many searches arrive, `/_readiness`, the admin and the other
//!   public routes find a connection
//!   ([`crate::domain::connection_share::search_places`]).
//! - A search that gets no place within the wait, or then no connection from
//!   the pool, is refused with [`NoConnection`]: the public API answers
//!   `503 server_busy` with `Retry-After` (public-api.md §7.2, §8). The wait
//!   for a place is shorter than the pool's own
//!   ([`crate::domain::connection_share::search_wait`]), because a visitor
//!   waits for the answer.
//! - A search that has started runs to its end after its client has left, and
//!   keeps its place until then. It only reads, so nobody notices its end.
//!   This is an exception to ADR 0016 §3, which ADR 0130 §3 proposes (Q2,
//!   awaiting the maintainer).
//!
//! **The warning here holds no term.** Loco's request span holds the address
//! with its query, the visitor's term included, and stands beside every line
//! that is logged inside it: `crate::controllers::logger` keeps only preview
//! tokens from it. The read therefore runs outside that span, and the warning
//! about a pool without a free connection is logged there. That is true of
//! this warning only: the framework logs every `5xx` answer, the `503` of a
//! refused search included, at `ERROR` inside its span ("response failed"),
//! so the term is in that line (ADR 0130 §5).

use std::{num::NonZeroUsize, time::Duration};

use loco_rs::model::ModelResult;

pub use super::connection_places::NoConnection;
use super::connection_places::{ConnectionPlaces, is_pool_timeout};

/// The places under which the public searches of this process use the
/// database.
///
/// `App::after_context` creates one per process and puts it into the shared
/// store; the handler takes it from there
/// (`controllers::v1::search_connections`). Clones share the places.
#[derive(Debug, Clone)]
pub struct SearchConnections(ConnectionPlaces);

impl SearchConnections {
    /// A new set of places, all of them free.
    ///
    /// - `places`: how many searches may use the database at once
    ///   ([`crate::domain::connection_share::search_places`]).
    /// - `wait`: how long a search waits for a place
    ///   ([`crate::domain::connection_share::search_wait`]).
    #[must_use]
    pub fn new(places: NonZeroUsize, wait: Duration) -> Self {
        Self(ConnectionPlaces::new(places, wait))
    }

    /// How many searches may use the database at once.
    #[must_use]
    pub fn places(&self) -> NonZeroUsize {
        self.0.places()
    }

    /// How long a search waits for a place.
    #[must_use]
    pub fn wait(&self) -> Duration {
        self.0.wait()
    }

    /// Runs `read`, everything that one search reads from the database, under
    /// a place, and returns its result, or [`NoConnection`] when no place
    /// became free in time or the pool had no connection for it.
    ///
    /// - `read`: the reads. It owns what it needs, a clone of the pool
    ///   included, uses one connection at a time and only reads, because it
    ///   may run on when the client has left.
    ///
    /// # Errors
    ///
    /// The error of `read`, other than the pool's timeout, and
    /// [`ModelError::Any`](loco_rs::model::ModelError::Any) when `read`
    /// panicked. Its place is free again.
    pub async fn read<T, F>(&self, read: F) -> ModelResult<Result<T, NoConnection>>
    where
        F: Future<Output = ModelResult<T>> + Send + 'static,
        T: Send + 'static,
    {
        let read = async move {
            read.await.inspect_err(|error| {
                if is_pool_timeout(error) {
                    // Here and not where the refusal is answered: this thread
                    // is outside the request's span, which holds the term.
                    tracing::warn!(%error, "a search found no free database connection");
                }
            })
        };
        let done = self.0.step(read).await?;
        Ok(done.map_err(|_| self.0.no_connection()))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use loco_rs::{
        logger::{Format, init_layer},
        model::ModelError,
    };
    use sea_orm::{ConnAcquireErr, DbErr};
    use tokio::sync::oneshot;
    use tracing::{Instrument as _, instrument::WithSubscriber as _};
    use tracing_subscriber::{layer::SubscriberExt as _, registry};

    use super::*;

    // The rules of the places themselves are tested through
    // `crate::models::sign_in_connections`, which shares them.

    /// What the subscriber of a test writes.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("not poisoned").write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// What `answer` logs through Loco's JSON layer, which adds the current
    /// span to every line, when it runs in a request's span that holds an
    /// address; with the answer.
    async fn logged<T>(answer: impl Future<Output = T>) -> (T, String) {
        let lines = Lines::default();
        let writer = lines.clone();
        let layer = init_layer(move || writer.clone(), &Format::Json, false);
        let subscriber = registry().with(layer);
        let answer = async {
            let span = tracing::info_span!("http-request", uri = "/search?q=titkos");
            answer.instrument(span).await
        };
        let answer = answer.with_subscriber(subscriber).await;
        let bytes = lines.0.lock().expect("not poisoned").clone();
        (answer, String::from_utf8(bytes).expect("UTF-8"))
    }

    #[tokio::test]
    async fn a_read_without_a_place_is_refused_and_logs_nothing() {
        let connections = SearchConnections::new(NonZeroUsize::MIN, Duration::from_millis(20));
        let (started, has_started) = oneshot::channel();
        let (release, released) = oneshot::channel::<()>();
        let held = connections.read(async move {
            started.send(()).expect("the test waits");
            released.await.map_err(ModelError::wrap)
        });
        let (held, ()) = tokio::join!(held, async {
            has_started.await.expect("the first read started");
            let second = connections.read(async { panic!("ran without a place") });
            let (refused, lines) = logged(second).await;
            let expected = NoConnection {
                retry_after_secs: 1,
            };
            assert_eq!(refused.expect("no panic"), Err::<(), _>(expected));
            assert_eq!(lines, "");
            release.send(()).expect("the first read still runs");
        });
        assert_eq!(held.expect("no error"), Ok(()));
        let next = connections.read(async { Ok(8) }).await;
        assert_eq!(next.expect("no error"), Ok(8));
    }

    #[tokio::test]
    async fn a_pool_without_a_connection_is_a_refusal_and_a_warning_without_the_address() {
        let connections = SearchConnections::new(NonZeroUsize::MIN, Duration::from_millis(1_500));
        let fail = |error: DbErr| connections.read(async { Err::<(), _>(ModelError::from(error)) });
        let timed_out = DbErr::ConnectionAcquire(ConnAcquireErr::Timeout);
        let (refused, lines) = logged(fail(timed_out)).await;
        let expected = NoConnection {
            retry_after_secs: 2,
        };
        assert_eq!(refused.expect("a refusal"), Err(expected));
        assert_eq!(lines.lines().count(), 1, "{lines}");
        assert!(lines.contains("WARN"), "{lines}");
        assert!(
            lines.contains("a search found no free database connection"),
            "{lines}"
        );
        assert!(!lines.contains("titkos"), "{lines}");

        // Any other error is the caller's to answer and to log.
        let closed = DbErr::ConnectionAcquire(ConnAcquireErr::ConnectionClosed);
        let (failed, lines) = logged(fail(closed.clone())).await;
        let failed = failed.expect_err("an error");
        assert!(
            matches!(&failed, ModelError::DbErr(found) if *found == closed),
            "{failed}"
        );
        assert_eq!(lines, "");
    }

    #[test]
    fn the_places_and_the_wait_are_the_ones_given() {
        let places = NonZeroUsize::new(2).expect("positive");
        let connections = SearchConnections::new(places, Duration::from_secs(2));
        assert_eq!(connections.places(), places);
        assert_eq!(connections.wait(), Duration::from_secs(2));
    }
}
