//! The one way in which a test takes the log lines of the code it runs:
//! [`capture`], which `requests::request_log::Log` and every subscriber
//! written for one test go through. The library's own unit tests use this
//! file too (`#[path]` in `src/lib.rs`).
//!
//! A subscriber that a test only sets for its own thread, with `tracing`'s
//! `set_default`, `with_default` or `with_subscriber`, loses lines without a
//! sign. A test that expects a line then fails, and a test that expects none
//! passes although the line was written, which is worse. There are two ways
//! to lose one, and [`capture`] closes both:
//!
//! - **After another thread.** `tracing` remembers for each place in the code
//!   that logs whether anybody wants its lines, and asks when that place logs
//!   for the first time. While only one subscriber exists in the process,
//!   tracing-core 0.1.36 asks only the thread that is there first
//!   (`Rebuilder::JustOne`). When that thread has no subscriber, the answer is
//!   "nobody", for every thread, the test's own included, until the next
//!   subscriber is made. In `cargo test`, which runs the tests of a program in
//!   one process, that thread may be another test's. In `cargo nextest`, and so
//!   in CI, each test has a process of its own, but a blocking thread of the
//!   same test (the next point) can still be there first. So [`capture`] gives
//!   the process a subscriber that stays ([`OtherThreads`]). With it, a capture
//!   is never the only one, and each question goes to all of them.
//! - **On another thread of the same test.** backend3 does its file-system
//!   work, its hashing and its sanitising on tokio's blocking threads
//!   (`tokio::task::spawn_blocking`), where the subscriber of the test's thread
//!   does not count. [`OtherThreads`] is the subscriber of every thread that
//!   has none of its own, and hands a line on to the capture of the runtime
//!   that the thread works for. Each `#[tokio::test]` has a runtime of its own,
//!   so no test gets the lines of another.
//!
//! What a capture still does not hold: the lines of a thread that works for no
//! runtime (`std::thread::spawn`) or for another one than the test's, and the
//! spans that such a line of a blocking thread was written in, unless the work
//! took the span along from the test's thread. A line that a thread logs for
//! the very first time in the instant in which the first capture of the whole
//! process starts can also be lost still; nothing outside tracing-core can
//! close that gap of a few instructions.
//!
//! `clippy.toml` refuses the functions of `tracing` and `tracing-subscriber`
//! that set a subscriber, so that no test goes back to them.

use std::{
    collections::HashMap,
    sync::{LazyLock, Once, PoisonError, RwLock},
};

use tokio::runtime::{Handle, Id as RuntimeId};
use tracing::{
    Dispatch, Event, Metadata, Subscriber,
    dispatcher::{self, DefaultGuard},
    level_filters::LevelFilter,
    span::{Attributes, Id, Record},
    subscriber::Interest,
};

/// The open captures, each under the runtime of its test.
static OPEN: LazyLock<RwLock<HashMap<RuntimeId, Dispatch>>> = LazyLock::new(RwLock::default);

/// The subscriber of every thread that has none of its own (the module
/// documentation says what it is for). It lives as long as the process.
struct OtherThreads;

impl OtherThreads {
    /// The capture of the runtime that this thread works for, if one is open.
    fn capture() -> Option<Dispatch> {
        let runtime = Handle::try_current().ok()?.id();
        let open = OPEN.read().unwrap_or_else(PoisonError::into_inner);
        open.get(&runtime).cloned()
    }
}

impl Subscriber for OtherThreads {
    /// Wants nothing itself: what a capture wants, it says when `tracing`
    /// asks it. One "yes" beside this "no" makes `tracing` ask
    /// [`Self::enabled`] about each line.
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::never()
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::OFF)
    }

    /// Never a span: its id would be one of the capture's, which may have
    /// ended when the span does.
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event() && Self::capture().is_some_and(|capture| capture.enabled(metadata))
    }

    fn event(&self, event: &Event<'_>) {
        if let Some(capture) = Self::capture() {
            capture.event(event);
        }
    }

    /// Never asked, since no span is enabled.
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// An open capture, which ends when this value drops. The capture that was
/// open before it on the same thread, if any, then goes on.
#[must_use = "the capture ends when this drops"]
#[derive(Debug)]
pub struct Capture {
    /// The runtime of the test, and its capture before this one. `None` in a
    /// test without a runtime, which has no blocking threads.
    runtime: Option<(RuntimeId, Option<Dispatch>)>,
    /// Makes the subscriber the one of the test's own thread.
    _thread: DefaultGuard,
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some((runtime, before)) = self.runtime.take() {
            let mut open = OPEN.write().unwrap_or_else(PoisonError::into_inner);
            match before {
                Some(before) => open.insert(runtime, before),
                None => open.remove(&runtime),
            };
        }
    }
}

/// Gives `subscriber` every line that the code under test logs, on this thread
/// and on the blocking threads of this test's runtime, until the returned value
/// drops. Tests that run beside this one neither take a line away nor add one.
///
/// - `subscriber`: what keeps the lines, such as Loco's JSON layer over a
///   buffer, or a subscriber of the test's own. It decides by its own filter
///   which lines it wants.
///
/// # Panics
///
/// When the program has set another subscriber for all of its threads, which
/// only `App::init_logger` does: a test runs the program itself for that.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place that sets the subscriber of a test"
)]
pub fn capture(subscriber: impl Subscriber + Send + Sync) -> Capture {
    static STAYS: Once = Once::new();
    STAYS.call_once(|| {
        dispatcher::set_global_default(Dispatch::new(OtherThreads))
            .expect("no other subscriber for the whole test program");
    });
    let capture = Dispatch::new(subscriber);
    let runtime = Handle::try_current().ok().map(|runtime| {
        let id = runtime.id();
        let mut open = OPEN.write().unwrap_or_else(PoisonError::into_inner);
        (id, open.insert(id, capture.clone()))
    });
    Capture {
        runtime,
        _thread: dispatcher::set_default(&capture),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fmt::{self, Write as _},
        sync::{Arc, Mutex},
        thread,
    };

    use tokio::task::spawn_blocking;
    use tracing::field::{Field, Visit};
    use tracing_subscriber::{
        Layer,
        layer::{Context, SubscriberExt as _},
        registry,
        registry::LookupSpan,
    };

    use super::*;

    /// The lines of a capture: the names of the spans that each was written
    /// in, then its message.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<String>>>);

    impl Lines {
        /// A capture into a new list, from `INFO` on.
        fn capture() -> (Self, Capture) {
            let lines = Self::default();
            let subscriber = registry().with(lines.clone()).with(LevelFilter::INFO);
            (lines, capture(subscriber))
        }

        /// Takes the lines written so far.
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().expect("the lines"))
        }
    }

    impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for Lines {
        fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
            let mut line = String::new();
            for span in context.event_scope(event).into_iter().flatten() {
                line = format!("{}: {line}", span.name());
            }
            event.record(&mut Message(&mut line));
            self.0.lock().expect("the lines").push(line);
        }
    }

    /// Adds the message of an event to a line.
    struct Message<'a>(&'a mut String);

    impl Visit for Message<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
            if field.name() == "message" {
                write!(self.0, "{value:?}").expect("a string takes every text");
            }
        }
    }

    /// Runs `other` to its end on a thread that belongs to no runtime and has
    /// no subscriber, as the thread of a test that captures nothing.
    fn on_another_tests_thread(other: impl FnOnce() + Send) {
        thread::scope(|scope| {
            scope.spawn(other).join().expect("the other test");
        });
    }

    #[tokio::test]
    async fn a_line_that_another_test_logs_first_is_not_lost() {
        // A place of its own, so that this test decides who logs there first.
        let log = || tracing::info!("logged by both");
        let (lines, _capture) = Lines::capture();
        on_another_tests_thread(log);
        assert_eq!(lines.take(), [""; 0], "the other test's own line");
        log();
        assert_eq!(lines.take(), ["logged by both"]);
    }

    /// The same without a runtime, as in a plain `#[test]`.
    #[test]
    fn a_line_that_another_test_logs_first_is_not_lost_without_a_runtime() {
        let log = || tracing::info!("logged by both");
        let (lines, _capture) = Lines::capture();
        on_another_tests_thread(log);
        log();
        assert_eq!(lines.take(), ["logged by both"]);
    }

    /// This needs no other test, so it can happen in a process that runs this
    /// one alone too.
    #[tokio::test]
    async fn a_line_that_a_blocking_thread_of_the_test_logs_first_is_not_lost() {
        let log = || tracing::info!("logged by both");
        let (lines, _capture) = Lines::capture();
        spawn_blocking(log).await.expect("the work");
        assert_eq!(lines.take(), ["logged by both"], "the blocking thread's");
        log();
        assert_eq!(lines.take(), ["logged by both"], "the test's own");
    }

    #[tokio::test]
    async fn a_line_of_a_blocking_thread_is_kept_with_the_span_it_took_along() {
        let (lines, capture) = Lines::capture();
        let span = tracing::info_span!("request");
        let work = move || {
            tracing::info!("alone");
            tracing::debug!("below the level of the capture");
            tracing::info_span!("opened there").in_scope(|| tracing::info!("in a new span"));
            span.in_scope(|| tracing::info!("in the test's"));
        };
        spawn_blocking(work).await.expect("the work");
        assert_eq!(
            lines.take(),
            ["alone", "in a new span", "request: in the test's"]
        );

        drop(capture);
        let work = || tracing::info!("after the capture");
        spawn_blocking(work).await.expect("the work");
        assert_eq!(lines.take(), [""; 0]);
    }

    #[tokio::test]
    async fn a_capture_gets_no_line_of_another_runtimes_threads() {
        let log = || tracing::info!("from a blocking thread");
        let (lines, _capture) = Lines::capture();
        on_another_tests_thread(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a runtime");
            runtime.block_on(async {
                // Once while that test captures nothing, and once while it does.
                spawn_blocking(log).await.expect("the work");
                let (theirs, _capture) = Lines::capture();
                spawn_blocking(log).await.expect("the work");
                assert_eq!(theirs.take(), ["from a blocking thread"]);
            });
        });
        assert_eq!(lines.take(), [""; 0]);
        spawn_blocking(log).await.expect("the work");
        assert_eq!(lines.take(), ["from a blocking thread"]);
    }

    #[tokio::test]
    async fn the_capture_before_goes_on_when_an_inner_one_ends() {
        let log = |line| async move {
            tracing::info!("{line} here");
            let work = move || tracing::info!("{line} there");
            spawn_blocking(work).await.expect("the work");
        };
        let (outer, _capture) = Lines::capture();
        let (inner, capture) = Lines::capture();
        log("first").await;
        drop(capture);
        log("second").await;
        assert_eq!(inner.take(), ["first here", "first there"]);
        assert_eq!(outer.take(), ["second here", "second there"]);
    }
}
