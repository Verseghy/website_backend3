//! The log of the built `backend3-cli` (`backend3::log_writer`; ADR 0023 §9):
//! a running server answers while nobody reads its stdout, and the lines
//! logged before a process ends come out, whichever way it ends.
//!
//! The stdout of each server here is a pipe, as in the cluster, where the
//! container runtime reads the other end. The test reads it until the server
//! answers, and then not again before it stops the server. A pipe holds
//! 64 KiB on Linux, but only 8 KiB for a user whose other pipes hold a lot,
//! and the start of a server can fill those.

use std::{
    io::{self, Read},
    net::{Ipv4Addr, SocketAddr, TcpListener},
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use futures_util::future::join_all;
use loco_rs::app::AppContext;
use rustix::process::{Pid, Signal, kill_process};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};

use crate::support::{
    child_database_url, repository_root, run_cli, time_limit, wait_for_children_to_disconnect,
    with_app,
};

/// How long one answer, the start or the end of a server may take.
const PATIENCE: Duration = Duration::from_secs(30);

/// Two ports of 127.0.0.1 that were free a moment ago.
fn free_ports() -> [u16; 2] {
    // Both are held at once, so they differ.
    [(); 2]
        .map(|()| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind"))
        .map(|listener| listener.local_addr().expect("address").port())
}

/// The response to one `GET`, over a connection that the server closes.
pub(super) async fn get(port: u16, path: &str) -> io::Result<String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    timeout(time_limit(PATIENCE), async {
        let mut stream = TcpStream::connect(address).await?;
        stream.write_all(request.as_bytes()).await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        Ok(response)
    })
    .await?
}

/// `text` without the colours of Loco's compact format.
fn plain(text: &str) -> String {
    let mut parts = text.split("\x1b[");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |text, part| {
        text + part.split_once('m').map_or("", |(_, rest)| rest)
    })
}

/// The number that follows `name` in `text`.
fn number_after(text: &str, name: &str) -> u64 {
    let (_, rest) = text.split_once(name).expect(name);
    let end = rest.find(|next: char| !next.is_ascii_digit());
    rest[..end.unwrap_or(rest.len())].parse().expect("a number")
}

/// The reader of a server's log, on a thread of its own.
struct Reader {
    /// Once set, the thread stops after the read that it has begun.
    paused: Arc<AtomicBool>,
    /// A stopped thread goes on when this is dropped. Nothing is sent.
    resume: mpsc::Sender<()>,
    /// The whole log, without colours, once the server has ended.
    log: JoinHandle<String>,
}

impl Reader {
    fn start(mut stdout: ChildStdout) -> Self {
        let paused = Arc::new(AtomicBool::new(false));
        let (resume, resumed) = mpsc::channel();
        let stop = Arc::clone(&paused);
        let log = thread::spawn(move || {
            let (mut log, mut chunk) = (Vec::new(), [0; 4096]);
            loop {
                let read = stdout.read(&mut chunk).expect("read the log");
                if read == 0 {
                    return plain(&String::from_utf8_lossy(&log));
                }
                log.extend_from_slice(&chunk[..read]);
                if stop.load(Ordering::SeqCst) {
                    let _ = resumed.recv();
                }
            }
        });
        Self {
            paused,
            resume,
            log,
        }
    }
}

/// A server started as the image starts it; killed when dropped.
pub(super) struct Server {
    child: Child,
    /// Taken when the server stops.
    reader: Option<Reader>,
    /// The port of the application.
    pub(super) http: u16,
    metrics: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    /// Starts a server on the test's own database, waits until it answers,
    /// and stops reading its log. Another process can take a free port first;
    /// the server then refuses to start, and this tries other ports.
    pub(super) async fn start(ctx: &AppContext, log_level: &str) -> Self {
        for _ in 0..5 {
            let [http, metrics] = free_ports();
            let mut child = Command::new(env!("CARGO_BIN_EXE_backend3-cli"))
                .env_clear()
                .envs([
                    ("LOCO_ENV", "development"),
                    ("DATABASE_URL", &child_database_url(ctx)),
                    ("LOG_LEVEL", log_level),
                    ("BINDING", "127.0.0.1"),
                    ("PORT", &http.to_string()),
                    ("METRICS_PORT", &metrics.to_string()),
                ])
                .args(["start", "--server-and-worker"])
                .current_dir(repository_root())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .expect("spawn backend3-cli");
            let reader = Reader::start(child.stdout.take().expect("piped stdout"));
            let paused = Arc::clone(&reader.paused);
            let mut server = Self {
                child,
                reader: Some(reader),
                http,
                metrics,
            };
            let started = timeout(time_limit(PATIENCE), async {
                while server.child.try_wait().expect("wait").is_none() {
                    if get(metrics, "/metrics").await.is_ok() && get(http, "/_ping").await.is_ok() {
                        return true;
                    }
                    sleep(Duration::from_millis(50)).await;
                }
                false
            });
            if started.await.expect("the server starts in time") {
                paused.store(true, Ordering::SeqCst);
                return server;
            }
        }
        panic!("the server did not start; its stderr is above");
    }

    /// Asks the server to stop as the kubelet does, reads its log again, and
    /// returns the exit status and the whole log, without colours.
    pub(super) async fn stop(mut self) -> (ExitStatus, String) {
        kill_process(Pid::from_child(&self.child), Signal::TERM).expect("SIGTERM");
        let Reader { resume, log, .. } = self.reader.take().expect("a reader");
        drop(resume);
        let status = timeout(time_limit(PATIENCE), async {
            loop {
                if let Some(status) = self.child.try_wait().expect("wait") {
                    return status;
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the server stops in time");
        (status, log.join().expect("read the log"))
    }
}

#[tokio::test]
async fn requests_are_answered_while_nobody_reads_and_a_stop_writes_every_line() {
    /// Their lines need more than twice what the pipe holds.
    const BATCHES: usize = 12;
    const BATCH: usize = 50;
    with_app(|_router, ctx| async move {
        let server = Server::start(&ctx, "info").await;
        for batch in 1..=BATCHES {
            let answers = join_all((0..BATCH).map(|_| get(server.http, "/nincs"))).await;
            // First the probe of the kubelet, which logs nothing itself.
            let ping = get(server.http, "/_ping").await;
            let ping = ping.unwrap_or_else(|error| panic!("/_ping, batch {batch}: {error}"));
            assert!(ping.starts_with("HTTP/1.1 200 "), "{ping}");
            for answer in answers {
                let answer = answer.unwrap_or_else(|error| panic!("batch {batch}: {error}"));
                assert!(answer.starts_with("HTTP/1.1 404 "), "{answer}");
            }
        }
        let (status, log) = server.stop().await;
        assert!(status.success(), "{status}");
        assert_eq!(
            log.matches("request answered").count(),
            BATCHES * BATCH,
            "{log}"
        );
        assert!(log.contains("shutting down..."), "{log}");
        // The one test that reads the log of a whole start also sees that the
        // start names the shares of the pool (ADR 0130).
        assert!(log.contains("sharing the database pool"), "{log}");
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn a_full_queue_drops_lines_and_says_how_many() {
    with_app(|_router, ctx| async move {
        // At `debug`, the lines of a request hold its whole URI.
        let server = Server::start(&ctx, "debug").await;
        let path = format!("/_ping?{}", "x".repeat(60_000));
        for request in 1..=60 {
            let answer = get(server.http, &path).await;
            let answer = answer.unwrap_or_else(|error| panic!("request {request}: {error}"));
            assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        }
        // Counted while nobody reads yet.
        let metrics = get(server.metrics, "/metrics").await.expect("a scrape");
        let dropped = number_after(&metrics, "\nbackend3_log_lines_dropped_total ");
        assert!(dropped > 0, "{metrics}");

        let (status, log) = server.stop().await;
        assert!(status.success(), "{status}");
        let warnings: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("log lines are missing here"))
            .collect();
        let [warning] = warnings[..] else {
            panic!("one warning expected: {warnings:?}");
        };
        assert!(warning.contains("WARN"), "{warning}");
        // A few lines of the job queue can be dropped after the scrape.
        let missing = number_after(warning, " lines=");
        assert!(
            (dropped..2 * dropped).contains(&missing),
            "{dropped}: {warning}"
        );
        // The server's last line comes after the gap.
        let (_, after) = log.split_once(warning).expect("the warning");
        assert!(after.contains("press ctrl-c again"), "{after}");
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}

#[tokio::test]
async fn commands_and_a_failed_start_lose_no_line() {
    with_app(|_router, ctx| async move {
        let database = child_database_url(&ctx);
        let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let taken = taken.local_addr().expect("address").port().to_string();
        for (args, success, line, error) in [
            (&["db", "migrate"][..], true, "No pending migrations", ""),
            (
                &["task", "purge_login_throttle"],
                true,
                "removed the expired rows",
                "",
            ),
            (
                &["start"],
                false,
                "No pending migrations",
                "Error: Refusing to start: cannot listen for /metrics on 127.0.0.1:",
            ),
        ] {
            let env = [
                ("LOCO_ENV", "development"),
                ("DATABASE_URL", &database),
                ("LOG_LEVEL", "info"),
                ("BINDING", "127.0.0.1"),
                ("PORT", "0"),
                ("METRICS_PORT", &taken),
            ];
            let run = run_cli(&env, args, Duration::from_secs(60));
            let log = plain(&run.stdout);
            assert_eq!(run.status.success(), success, "{args:?}: {}", run.stderr);
            assert!(log.contains(line), "{args:?}: {log}");
            assert!(run.stderr.contains(error), "{args:?}: {}", run.stderr);
        }
        wait_for_children_to_disconnect(&ctx).await;
    })
    .await;
}
