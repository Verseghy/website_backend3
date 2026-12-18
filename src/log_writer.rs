//! Where the log lines go (ADR 0023 §9): straight to stdout, and through a
//! queue in memory while the server answers requests, so that a request
//! never waits for whoever reads stdout.
//!
//! `App::init_logger` gives a [`LogWriter`] to Loco's own log layer, in the
//! place of `std::io::stdout`. `App::serve` calls [`LogWriter::queue`] before
//! the first request, and drops the [`LogQueue`] after the last.
//!
//! - **Without a queue** a line is written by the thread that logs it, as
//!   Loco's logger does. So a task, a `db` command and a start that fails
//!   lose no line, also where Loco calls `std::process::exit`.
//! - **With a queue** a line is copied into memory, and one thread writes
//!   everything that has arrived since its last write. The lines take at most
//!   twice [`QUEUE_BYTES`]: those that wait and those being written.
//! - **When the queue is full** the new lines are dropped, until the thread
//!   takes the waiting ones. The log then has one gap, with a warning in it
//!   that says how many `lines` are missing. `backend3_log_lines_dropped_total`
//!   counts them at once. The lines of a failed write are counted and
//!   reported in the same way.
//! - **At the end** of the [`LogQueue`], which a panic's unwinding drops too,
//!   the waiting lines are written before anything else happens. They are
//!   lost only if the output takes too long then, or if the process is killed
//!   or aborts.
//!
//! The thread is not background work in the sense of ADR 0016 §3 and
//! ADR 0057: it holds no connection and no work of a request. `App::serve`
//! waits up to 5 seconds for its end, and after that only log lines can be
//! lost. tracing-appender, which Loco links, has such a thread as well, but it
//! limits the number of lines and not their size, and it prints to stdout when
//! it cannot stop in time.

use std::{
    cell::Cell,
    io::{self, Write},
    mem,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Duration,
};

use prometheus_client::{metrics::counter::Counter, registry::Registry};

/// How many bytes of lines wait at most: 2 MiB, or about 7,000 lines of the
/// request log.
pub const QUEUE_BYTES: usize = 2 * 1024 * 1024;

thread_local! {
    /// Whether this thread writes a queue. Its own lines skip the queue
    /// ([`State::warning`]): the warning about missing lines belongs in their
    /// place, and must not be dropped itself.
    static WRITES_A_QUEUE: Cell<bool> = const { Cell::new(false) };
}

/// The metric `backend3_log_lines_dropped_total`. Clones share the count.
#[derive(Debug, Clone, Default)]
pub struct DroppedLines(Counter);

impl DroppedLines {
    /// Registers the metric on `registry` and returns its handle.
    ///
    /// - `registry`: the application's registry, still being built in
    ///   `App::after_context`.
    #[must_use]
    pub fn register(registry: &mut Registry) -> Self {
        let dropped = Self::default();
        registry.register(
            "backend3_log_lines_dropped",
            "Log lines that were not written, because too many were waiting or the write failed",
            dropped.0.clone(),
        );
        dropped
    }
}

/// The writer of the log lines (the module documentation). Each `write` takes
/// one whole line, as tracing-subscriber's `fmt` layer sends it. Clones share
/// the output and the queue.
#[derive(Clone)]
pub struct LogWriter(Arc<Shared>);

/// What the clones of a [`LogWriter`], its queue and the queue's thread share.
struct Shared {
    /// Never locked during a write to `output`.
    state: Mutex<State>,
    /// Wakes the queue's thread.
    changed: Condvar,
    output: Mutex<Box<dyn Write + Send>>,
}

/// The mode and the lines that wait.
struct State {
    mode: Mode,
    waiting: Lines,
    dropped: DroppedLines,
    /// The warning that the queue's thread has just logged, as the log layer
    /// formats it, until [`Shared::write_gap`] writes it.
    warning: Vec<u8>,
}

/// What happens to a new line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The thread that logs it writes it.
    Direct,
    /// It goes into the queue.
    Queued,
    /// The same, and the queue's thread ends once nothing waits.
    Closing,
}

/// Lines in their order, and how many were dropped after them.
#[derive(Default)]
struct Lines {
    bytes: Vec<u8>,
    count: u64,
    dropped: u64,
}

impl Lines {
    /// No lines, with the memory for [`QUEUE_BYTES`], so that logging never
    /// allocates it.
    fn with_room() -> Self {
        Self {
            bytes: Vec::with_capacity(QUEUE_BYTES),
            ..Self::default()
        }
    }

    fn is_empty(&self) -> bool {
        self.count == 0 && self.dropped == 0
    }

    /// Adds `line`, or drops it and returns `false`. After a dropped line
    /// even one that would fit is dropped, so that there is one gap.
    fn push(&mut self, line: &[u8]) -> bool {
        let fits = self.dropped == 0 && line.len() <= QUEUE_BYTES - self.bytes.len();
        if fits {
            self.bytes.extend_from_slice(line);
            self.count += 1;
        } else {
            self.dropped += 1;
        }
        fits
    }

    /// Forgets the lines and keeps the memory.
    fn clear(&mut self) {
        self.bytes.clear();
        self.count = 0;
        self.dropped = 0;
    }
}

/// Locks `mutex`. A panic elsewhere never stops the log.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LogWriter {
    /// A writer without a queue.
    ///
    /// - `output`: where the lines go; stdout in a running backend3.
    pub fn new(output: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(State {
                mode: Mode::Direct,
                waiting: Lines::default(),
                dropped: DroppedLines::default(),
                warning: Vec::new(),
            }),
            changed: Condvar::new(),
            output: Mutex::new(Box::new(output)),
        }))
    }

    /// Queues the lines from now on, until the returned [`LogQueue`] is
    /// dropped. A writer has one queue at a time.
    ///
    /// - `dropped`: counts the lines that are not written.
    /// - `patience`: how long the drop of the [`LogQueue`] waits, at most,
    ///   until the waiting lines are written.
    ///
    /// # Errors
    ///
    /// The operating system's error when it starts no thread; the lines are
    /// then written as before.
    pub fn queue(&self, dropped: DroppedLines, patience: Duration) -> io::Result<LogQueue> {
        self.queue_with(dropped, patience, |lines| {
            tracing::warn!(
                lines,
                "log lines are missing here: they could not be written in time"
            );
        })
    }

    /// [`Self::queue`], where `warn` logs the warning that a number of lines
    /// is missing. The tests have no subscriber, and log it to this writer
    /// themselves.
    fn queue_with(
        &self,
        dropped: DroppedLines,
        patience: Duration,
        warn: impl Fn(u64) + Send + 'static,
    ) -> io::Result<LogQueue> {
        let shared = Arc::clone(&self.0);
        let (running, ended) = mpsc::channel();
        thread::Builder::new()
            .name("log-writer".to_owned())
            .spawn(move || {
                // Dropped with the thread, which `ended` notices.
                let _running = running;
                write_queue(&shared, warn);
            })?;
        *lock(&self.0.state) = State {
            mode: Mode::Queued,
            waiting: Lines::with_room(),
            dropped,
            warning: Vec::new(),
        };
        Ok(LogQueue {
            shared: Arc::clone(&self.0),
            ended,
            patience,
        })
    }
}

impl Write for LogWriter {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let mut state = lock(&self.0.state);
        if WRITES_A_QUEUE.get() {
            state.warning.extend_from_slice(line);
        } else if state.mode == Mode::Direct {
            drop(state);
            self.0.write_out(line)?;
        } else {
            // The thread sleeps only while nothing waits.
            let wake = state.waiting.is_empty();
            if !state.waiting.push(line) {
                state.dropped.0.inc();
            }
            drop(state);
            if wake {
                self.0.changed.notify_one();
            }
        }
        Ok(line.len())
    }

    /// Does nothing: every line is flushed when it is written.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Shared {
    /// Writes `bytes` to the output, however long that takes.
    fn write_out(&self, bytes: &[u8]) -> io::Result<()> {
        let mut output = lock(&self.output);
        output.write_all(bytes)?;
        output.flush()
    }

    /// Writes the warning that `missing` lines are not in the log, if there
    /// are any, and then sets `missing` to 0. If the write fails, `missing`
    /// stays for the next warning.
    fn write_gap(&self, missing: &mut u64, warn: &impl Fn(u64)) {
        if *missing == 0 {
            return;
        }
        warn(*missing);
        // Empty when the log's filter leaves warnings out.
        let warning = mem::take(&mut lock(&self.state).warning);
        if self.write_out(&warning).is_ok() {
            *missing = 0;
        }
    }
}

/// The queue of a [`LogWriter`]. Its drop waits until the waiting lines are
/// written, and the lines after that are written directly again. If that
/// takes longer than its patience, the drop returns, and lines stay queued
/// until the output has caught up, so that no thread waits to log one.
#[must_use = "the lines are queued only until this is dropped"]
pub struct LogQueue {
    shared: Arc<Shared>,
    /// Disconnected when the thread has ended. Nothing is sent.
    ended: mpsc::Receiver<()>,
    patience: Duration,
}

impl Drop for LogQueue {
    fn drop(&mut self) {
        lock(&self.shared.state).mode = Mode::Closing;
        self.shared.changed.notify_one();
        let _ = self.ended.recv_timeout(self.patience);
    }
}

/// The queue's thread: writes the waiting lines, all at once, until the queue
/// is closing and empty. A failed write counts all of its lines as dropped.
/// `warn` logs the warning that a number of lines is missing.
fn write_queue(shared: &Shared, warn: impl Fn(u64)) {
    WRITES_A_QUEUE.set(true);
    let mut batch = Lines::with_room();
    // The lines that the log misses and no warning has told of yet.
    let mut missing = 0;
    loop {
        let mut state = shared
            .changed
            .wait_while(lock(&shared.state), |state| {
                state.waiting.is_empty() && state.mode != Mode::Closing
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.waiting.is_empty() {
            state.mode = Mode::Direct;
            return;
        }
        mem::swap(&mut state.waiting, &mut batch);
        let dropped = state.dropped.clone();
        drop(state);

        // Lines of an earlier failed write are missing before these lines,
        // and those that a full queue dropped, after them.
        shared.write_gap(&mut missing, &warn);
        if shared.write_out(&batch.bytes).is_err() {
            dropped.0.inc_by(batch.count);
            missing += batch.count;
        }
        missing += batch.dropped;
        shared.write_gap(&mut missing, &warn);
        batch.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    /// Longer than any of these tests takes.
    const LONG: Duration = Duration::from_secs(60);

    /// For [`Output::set`]: the output takes every write.
    const ALL: usize = usize::MAX;

    /// An output that takes nothing until the test lets it.
    #[derive(Clone, Default)]
    struct Output(Arc<(Mutex<Gate>, Condvar)>);

    #[derive(Default)]
    struct Gate {
        /// How many more writes it takes before the next one waits.
        takes: usize,
        /// Whether the writes that it takes fail.
        broken: bool,
        /// Whether a write has reached the output.
        reached: bool,
        text: String,
    }

    impl Output {
        fn set(&self, takes: usize, broken: bool) {
            let mut gate = lock(&self.0.0);
            (gate.takes, gate.broken) = (takes, broken);
            self.0.1.notify_all();
        }

        /// Waits until `ready`, and returns the text written so far.
        fn wait(&self, ready: impl Fn(&Gate) -> bool) -> String {
            let gate = self.0.1.wait_while(lock(&self.0.0), |gate| !ready(gate));
            gate.expect("the gate").text.clone()
        }

        fn text(&self) -> String {
            self.wait(|_| true)
        }
    }

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            lock(&self.0.0).reached = true;
            self.0.1.notify_all();
            // Only one thread writes at a time (`Shared::output`).
            self.wait(|gate| gate.takes > 0);
            let mut gate = lock(&self.0.0);
            gate.takes -= 1;
            if gate.broken {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            gate.text += str::from_utf8(bytes).expect("UTF-8");
            self.0.1.notify_all();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A writer with a queue of `patience`, its output and its count of
    /// dropped lines. Its warning is the line `missing <number>`.
    fn queued(patience: Duration) -> (LogWriter, LogQueue, Output, DroppedLines) {
        let (output, dropped) = (Output::default(), DroppedLines::default());
        let log = LogWriter::new(output.clone());
        let own = log.clone();
        let warn = move |lines| write(&own, &format!("missing {lines}\n"));
        let queue = log.queue_with(dropped.clone(), patience, warn);
        (log, queue.expect("a thread"), output, dropped)
    }

    fn write(log: &LogWriter, line: &str) {
        log.clone().write_all(line.as_bytes()).expect("written");
    }

    /// Waits until the queue's thread has taken every waiting line.
    fn wait_until_taken(log: &LogWriter) {
        while !lock(&log.0.state).waiting.is_empty() {
            thread::yield_now();
        }
    }

    #[test]
    fn the_order_holds_from_direct_to_queued_and_back() {
        let output = Output::default();
        output.set(ALL, false);
        let log = LogWriter::new(output.clone());
        write(&log, "1\n");
        assert_eq!(output.text(), "1\n", "written at once");
        for (queued, direct) in [("2\n3\n", "4\n"), ("5\n6\n", "7\n")] {
            let queue = log.queue(DroppedLines::default(), LONG).expect("a thread");
            for line in queued.split_inclusive('\n') {
                write(&log, line);
            }
            drop(queue);
            assert!(output.text().ends_with(queued), "{}", output.text());
            write(&log, direct);
            assert!(output.text().ends_with(direct), "{}", output.text());
        }
        assert_eq!(output.text(), "1\n2\n3\n4\n5\n6\n7\n");
    }

    #[test]
    fn the_lines_of_several_threads_all_arrive_whole() {
        let (log, queue, output, dropped) = queued(LONG);
        output.set(ALL, false);
        thread::scope(|scope| {
            for name in ["a", "b", "c", "d"] {
                let log = &log;
                scope.spawn(move || {
                    for number in 0..1000 {
                        write(log, &format!("{name} {number}\n"));
                    }
                });
            }
        });
        drop(queue);
        let text = output.text();
        for name in ["a ", "b ", "c ", "d "] {
            let numbers = text.lines().filter_map(|line| line.strip_prefix(name));
            let expected: Vec<String> = (0..1000).map(|number| number.to_string()).collect();
            assert_eq!(numbers.collect::<Vec<_>>(), expected, "{name}");
        }
        assert_eq!(text.lines().count(), 4000);
        assert_eq!(dropped.0.get(), 0);
    }

    #[test]
    fn a_full_queue_drops_the_new_lines_and_says_how_many_in_their_place() {
        let (log, queue, output, dropped) = queued(LONG);
        write(&log, "being written\n");
        output.wait(|gate| gate.reached);
        // One byte is left, and then a line that does not fit.
        let filler = format!("{}\n", "x".repeat(QUEUE_BYTES - 2));
        write(&log, &filler);
        assert_eq!(dropped.0.get(), 0);
        write(&log, "dropped\n");
        assert_eq!(dropped.0.get(), 1);
        // It would fit, but the gap has begun.
        write(&log, "\n");
        assert_eq!(dropped.0.get(), 2);

        // The queue is full again before the warning about the first gap.
        output.set(1, false);
        wait_until_taken(&log);
        write(&log, &filler);
        write(&log, "dropped\n");
        output.set(ALL, false);
        wait_until_taken(&log);
        write(&log, "after\n");
        drop(queue);
        let expected = format!("being written\n{filler}missing 2\n{filler}missing 1\nafter\n");
        // Without the texts in the message: they are 4 MiB long.
        assert!(output.text() == expected, "{} bytes", output.text().len());
        assert_eq!(dropped.0.get(), 3);
    }

    #[test]
    fn a_line_longer_than_the_queue_is_the_only_one_dropped() {
        let (log, queue, output, dropped) = queued(LONG);
        output.set(ALL, false);
        write(&log, &"x".repeat(QUEUE_BYTES + 1));
        wait_until_taken(&log);
        write(&log, "next\n");
        drop(queue);
        assert_eq!(output.text(), "missing 1\nnext\n");
        assert_eq!(dropped.0.get(), 1);
    }

    #[test]
    fn the_lines_of_failed_writes_are_counted_and_reported_before_the_next_line() {
        let (log, queue, output, dropped) = queued(LONG);
        write(&log, "lost\n");
        output.wait(|gate| gate.reached);
        write(&log, "lost too\n");
        output.set(ALL, true);
        while dropped.0.get() < 2 {
            thread::yield_now();
        }
        output.set(ALL, false);
        write(&log, "written\n");
        drop(queue);
        assert_eq!(output.text(), "missing 2\nwritten\n");
        assert_eq!(dropped.0.get(), 2);
    }

    #[test]
    fn a_panic_writes_the_waiting_lines_first() {
        let (log, queue, output, _dropped) = queued(LONG);
        thread::scope(|scope| {
            scope.spawn(|| {
                output.wait(|gate| gate.reached);
                output.set(ALL, false);
            });
            let panic = catch_unwind(AssertUnwindSafe(|| {
                let _queue = queue;
                write(&log, "before ");
                write(&log, "the panic\n");
                panic!("on purpose");
            }));
            assert!(panic.is_err());
            assert_eq!(output.text(), "before the panic\n");
        });
    }

    #[test]
    fn an_end_out_of_patience_goes_on_and_no_line_waits_for_the_output() {
        let (log, queue, output, dropped) = queued(Duration::from_millis(10));
        write(&log, "1\n");
        drop(queue);
        // Both return although the output takes nothing.
        write(&log, "2\n");
        assert_eq!(output.text(), "");
        output.set(ALL, false);
        assert_eq!(output.wait(|gate| gate.text.len() == 4), "1\n2\n");
        assert_eq!(dropped.0.get(), 0);
    }
}
