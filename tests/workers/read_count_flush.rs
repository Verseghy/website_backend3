//! The loop that writes the public read counts beside the two servers of
//! `App::serve` (`workers::read_count_flush`; ADR 0019 §6, public-api.md §15,
//! parity NEW-13). Through `serve_until` itself, over real connections:
//!
//! - every interval it writes what was read since;
//! - its last flush has the reads of the requests that were open when the
//!   server was told to stop;
//! - a client that closes its connection before the answer has read nothing;
//! - a database that is read-only, without the table or without a free
//!   connection fails no request and not the server, keeps the counts for the
//!   flush that succeeds, and logs its cause once;
//! - a flush that hangs leaves the requests and the readiness probe their
//!   connection;
//! - a server whose last flush hangs ends once PostgreSQL has ended that flush,
//!   while the table is still held.
//!
//! And the loop alone, without the servers: told to stop while its flushes
//! hang, it ends after the one that runs and the last one.
//!
//! No test measures how long something takes, which says more about the
//! machine than about the loop: they wait for events and count the flushes
//! that failed, and their limits in seconds only end a run that hangs.
//!
//! These tests give the loop an interval and a metric of their own. That the
//! loop of `App::serve` has the application's own (`app::read_count_flush`) is
//! tested here too, and in `tests/cli/read_counts.rs` through the built server.
//!
//! No test waits for the real interval of 60 seconds: the loop takes its
//! interval as an argument. `tests/boot/read_only_database.rs` runs the same
//! loop in an application that was started on a read-only database, with the
//! helpers of this module. The statement itself is tested in
//! `tests/models/public_read_counts.rs`, and what counts in
//! `tests/requests/public_read_counts.rs`.

use std::{
    future::ready,
    net::SocketAddr,
    time::{Duration, Instant},
};

use backend3::{
    app::{bind_metrics_listener, read_count_flush, serve_until},
    controllers::v1::{posts::ROUTE, read_count::read_counts},
    domain::read_count::Resource,
    models::public_read_counts::{FlushLimits, ReadCounts},
    workers::read_count_flush::{FlushFailures, ReadCountFlush},
};
use loco_rs::app::AppContext;
use prometheus_client::registry::Registry;
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::timeout,
};

use crate::{
    requests::{
        metrics::{http_get, loopback, shared_metrics},
        request_log::Log,
    },
    support::{
        LockRequest,
        fixtures::{self, posts::GALLERY},
        read_counts::{another_pool, count_rows, generous, stored_reads},
        time_limit, wait_for_lock_request, with_app, with_server,
    },
};

/// An interval that no test reaches, so that only the last flush writes.
const NEVER: Duration = Duration::from_secs(3_600);

/// An interval that a test waits for many times.
pub(crate) const SOON: Duration = Duration::from_millis(10);

/// How long a test waits for something that is due at once.
const HANG: Duration = Duration::from_secs(30);

/// The lock that a flush asks for, and waits for while [`hold_the_counts`]
/// holds the table.
const FLUSH_WAITS: LockRequest = LockRequest::Table {
    table: "public_read_counts",
    mode: "RowExclusiveLock",
};

/// A running server: its address, and the sender whose message stops it.
pub(crate) struct Running {
    address: SocketAddr,
    stop: oneshot::Sender<()>,
}

impl Running {
    /// The status of `GET path`.
    pub(crate) async fn status(&self, path: &str) -> u16 {
        http_get(self.address, path).await.0
    }

    /// Reads the fixtures' published post.
    pub(crate) async fn read(&self) {
        assert_eq!(self.status(&post()).await, 200);
    }

    /// Tells the server to stop.
    pub(crate) fn stop(self) {
        self.stop.send(()).expect("the server still runs");
    }
}

/// The path of the fixtures' published post.
fn post() -> String {
    ROUTE.replace("{id}", &GALLERY.to_string())
}

/// Runs the application of `ctx` with `serve_until`, as `App::serve` does,
/// beside `client`, and returns how many flushes failed.
///
/// - `router`, `ctx`: the application.
/// - `db`: the pool of the flushes: the application's own, or one with an
///   obstacle.
/// - `interval`, `limits`: those of the loop.
/// - `client`: what the test does; it stops the server.
pub(crate) async fn serve<Fut: Future<Output = ()>>(
    router: axum::Router,
    ctx: &AppContext,
    db: &DatabaseConnection,
    (interval, limits): (Duration, FlushLimits),
    client: impl FnOnce(Running) -> Fut,
) -> u64 {
    let http = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let metrics = bind_metrics_listener(&loopback(0))
        .await
        .expect("bind a free port");
    let address = http.local_addr().expect("address");
    let (stop, stopped) = oneshot::channel::<()>();
    let mut registry = Registry::default();
    let failures = FlushFailures::register(&mut registry);
    let server = serve_until(
        http,
        router,
        metrics,
        shared_metrics(ctx),
        ReadCountFlush::new(
            db.clone(),
            read_counts(ctx).expect("App::after_context stores the counts"),
            failures,
            interval,
            limits,
        ),
        async move {
            let _ = stopped.await;
        },
        ready(()),
    );
    let (outcome, ()) = timeout(time_limit(4 * HANG), async {
        tokio::join!(server, client(Running { address, stop }))
    })
    .await
    .expect("the server stops in time");
    outcome.expect("a flush never fails the server");
    failed_flushes(&registry)
}

/// How many flushes have failed, as the metric that `registry` has from
/// [`FlushFailures::register`] says.
fn failed_flushes(registry: &Registry) -> u64 {
    let mut exposition = String::new();
    prometheus_client::encoding::text::encode(&mut exposition, registry).expect("encode");
    exposition
        .lines()
        .find_map(|line| line.strip_prefix("backend3_read_count_flush_failures_total "))
        .expect("the metric")
        .parse()
        .expect("a count")
}

/// Limits with which PostgreSQL ends a flush that hangs after a second, long
/// before the flush gives up, as in production: so no flush leaves a
/// connection behind that is still in use. The flush's own limit is far away,
/// because its timer can be over before the process has read PostgreSQL's
/// answer.
fn ended_by_postgresql() -> FlushLimits {
    FlushLimits {
        statement: Duration::from_secs(1),
        ..generous()
    }
}

/// Holds the table of the counts in a transaction of `other`, a pool of its
/// own, so that every flush waits for it until the transaction ends.
async fn hold_the_counts(other: &DatabaseConnection) -> DatabaseTransaction {
    let holder = other.begin().await.expect("begin");
    holder
        .execute_unprepared("LOCK TABLE public_read_counts IN ACCESS EXCLUSIVE MODE")
        .await
        .expect("hold the table");
    holder
}

/// Waits until `condition` holds.
pub(crate) async fn until<Fut: Future<Output = bool>>(
    what: &str,
    mut condition: impl FnMut() -> Fut,
) {
    let deadline = Instant::now() + time_limit(HANG);
    while !condition().await {
        assert!(Instant::now() < deadline, "not in time: {what}");
        tokio::time::sleep(SOON).await;
    }
}

/// The lines about the read counts that `log` holds: level, cause, SQLSTATE,
/// and how many reads or failures they name.
pub(crate) fn lines(log: &Log) -> Vec<Value> {
    log.take()
        .into_iter()
        .map(|(_, line)| line)
        .filter(|line| line["target"] == "backend3::workers::read_count_flush")
        .map(|line| {
            let fields = &line["fields"];
            json!([
                line["level"],
                fields["error.kind"],
                fields["error.sqlstate"],
                fields["reads"],
            ])
        })
        .collect()
}

#[tokio::test]
async fn the_loop_writes_every_interval_and_the_reads_since_then_at_the_end() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let (log, _guard) = Log::capture();
        let db = &ctx.db;
        let failed = serve(router, &ctx, db, (SOON, generous()), |server| async move {
            server.read().await;
            server.read().await;
            until("two reads are stored", || async {
                stored_reads(db).await == 2
            })
            .await;
            server.read().await;
            server.stop();
        })
        .await;
        assert_eq!((stored_reads(db).await, failed), (3, 0));
        assert_eq!(lines(&log), Vec::<Value>::new(), "nothing to say");
    })
    .await;
}

#[tokio::test]
async fn the_last_flush_has_the_requests_that_were_open_at_the_signal() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let other = another_pool(&ctx, "-c application_name=another").await;
        let failed = serve(router, &ctx, &ctx.db, (NEVER, generous()), |server| {
            let other = &other;
            async move {
                server.read().await;
                // A request that waits in its query when the signal comes.
                let holder = other.begin().await.expect("begin");
                holder
                    .execute_unprepared("LOCK TABLE posts IN ACCESS EXCLUSIVE MODE")
                    .await
                    .expect("hold the table");
                let address = server.address;
                let (status, ()) =
                    tokio::join!(async { http_get(address, &post()).await.0 }, async {
                        let request = LockRequest::Table {
                            table: "posts",
                            mode: "AccessShareLock",
                        };
                        wait_for_lock_request(other, request).await;
                        server.stop();
                        // The server has stopped listening, and still waits
                        // for the request.
                        until("the server takes no connection", || async {
                            TcpStream::connect(address).await.is_err()
                        })
                        .await;
                        assert_eq!(count_rows(other).await, Vec::<String>::new());
                        holder.rollback().await.expect("release the table");
                    });
                assert_eq!(status, 200);
            }
        })
        .await;
        assert_eq!((stored_reads(&ctx.db).await, failed), (2, 0));
        other.close().await.expect("close the other pool");
    })
    .await;
}

#[tokio::test]
async fn a_client_that_closes_its_connection_before_the_answer_has_read_nothing() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let other = another_pool(&ctx, "-c application_name=another").await;
        let metrics = shared_metrics(&ctx);
        let failed = serve(router, &ctx, &ctx.db, (NEVER, generous()), |server| {
            let (other, metrics) = (&other, &metrics);
            async move {
                // The handler has found the post, and noted it, when it waits
                // for the author.
                let holder = other.begin().await.expect("begin");
                holder
                    .execute_unprepared("LOCK TABLE authors IN ACCESS EXCLUSIVE MODE")
                    .await
                    .expect("hold the table");
                let mut client = TcpStream::connect(server.address).await.expect("connect");
                let request = format!("GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", post());
                client
                    .write_all(request.as_bytes())
                    .await
                    .expect("send the request");
                let query = LockRequest::Table {
                    table: "authors",
                    mode: "AccessShareLock",
                };
                wait_for_lock_request(other, query).await;
                drop(client);
                // 499: the request ended without an answer (ADR 0023 §9).
                until("the server has noticed", || async {
                    let scrape = metrics.render().expect("render the registry");
                    scrape.contains(r#"status="499""#)
                })
                .await;
                holder.rollback().await.expect("release the table");
                server.read().await;
                server.stop();
            }
        })
        .await;
        assert_eq!((stored_reads(&ctx.db).await, failed), (1, 0));
        other.close().await.expect("close the other pool");
    })
    .await;
}

#[tokio::test]
async fn a_missing_table_fails_no_request_and_its_counts_arrive_once_it_is_back() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let (log, _guard) = Log::capture();
        let counts = read_counts(&ctx).expect("the counts");
        let db = &ctx.db;
        db.execute_unprepared("ALTER TABLE public_read_counts RENAME TO elsewhere")
            .await
            .expect("move the table away");
        let failed = serve(router, &ctx, db, (SOON, generous()), |server| {
            let (log, counts) = (&log, &counts);
            async move {
                server.read().await;
                let mut said = Vec::new();
                until("the failure is logged", || {
                    said.extend(lines(log));
                    let logged = !said.is_empty();
                    async move { logged }
                })
                .await;
                assert_eq!(said, [json!(["WARN", "server_error", "42P01", 1])]);
                // The loop goes on failing, without another line, and the
                // server answers.
                server.read().await;
                assert_eq!(server.status("/_readiness").await, 200);
                // Many short waits, so that a test process that stands still
                // for a while loses one of them and not all.
                for _ in 0..20 {
                    tokio::time::sleep(SOON).await;
                }
                assert_eq!(lines(log), Vec::<Value>::new());

                db.execute_unprepared("ALTER TABLE elsewhere RENAME TO public_read_counts")
                    .await
                    .expect("bring the table back");
                until("both reads are stored", || async {
                    stored_reads(db).await == 2
                })
                .await;
                assert_eq!(counts.flush(db, generous()).await.map(|it| it.reads), Ok(0));
                server.stop();
            }
        })
        .await;
        assert_eq!(stored_reads(db).await, 2);
        assert!(failed >= 2, "{failed}");
        assert_eq!(lines(&log), [json!(["INFO", null, null, 2])]);
    })
    .await;
}

#[tokio::test]
async fn a_read_only_database_neither_fails_nor_delays_the_end_of_the_server() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let (log, _guard) = Log::capture();
        // As every session is in the reverse move of the cut-over (ADR 0003).
        let read_only = another_pool(&ctx, "-c default_transaction_read_only=on").await;
        let failed = serve(
            router,
            &ctx,
            &read_only,
            (NEVER, generous()),
            |server| async move {
                server.read().await;
                server.stop();
            },
        )
        .await;
        assert_eq!(failed, 1, "one flush, the last");
        // Refused by the server at once, not by a limit of the flush.
        assert_eq!(lines(&log), [json!(["WARN", "server_error", "25006", 1])]);
        read_only.close().await.expect("close the read-only pool");
        assert_eq!(count_rows(&ctx.db).await, Vec::<String>::new());
        // The counts are still in memory, though the process would end now.
        let counts = read_counts(&ctx).expect("the counts");
        assert_eq!(
            counts.flush(&ctx.db, generous()).await.map(|it| it.reads),
            Ok(1)
        );
    })
    .await;
}

#[tokio::test]
async fn a_flush_that_hangs_leaves_the_requests_a_connection() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let (log, _guard) = Log::capture();
        let other = another_pool(&ctx, "-c application_name=another").await;
        let failed = serve(router, &ctx, &ctx.db, (SOON, generous()), |server| {
            let other = &other;
            async move {
                let holder = hold_the_counts(other).await;
                server.read().await;
                wait_for_lock_request(other, FLUSH_WAITS).await;
                // The flush holds one of the pool's two connections until the
                // table is released, however long the requests take.
                server.read().await;
                assert_eq!(server.status("/_readiness").await, 200);
                server.stop();
                holder.rollback().await.expect("release the table");
            }
        })
        .await;
        // No flush had ended before the requests were answered: it would have
        // failed.
        assert_eq!((stored_reads(&ctx.db).await, failed), (2, 0));
        assert_eq!(lines(&log), Vec::<Value>::new(), "nothing to say");
        other.close().await.expect("close the other pool");
    })
    .await;
}

#[tokio::test]
async fn a_server_whose_last_flush_hangs_ends_while_the_table_is_still_held() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let (log, _guard) = Log::capture();
        let other = another_pool(&ctx, "-c application_name=another").await;
        let holder = hold_the_counts(&other).await;
        // Only the last flush runs, so how many fail does not depend on the
        // machine.
        let limits = (NEVER, ended_by_postgresql());
        let failed = serve(router, &ctx, &ctx.db, limits, |server| async move {
            server.read().await;
            server.stop();
        })
        .await;
        // The server has ended, and nobody has released the table yet.
        assert_eq!(failed, 1, "one flush, the last");
        assert_eq!(lines(&log), [json!(["WARN", "server_error", "57014", 1])]);
        holder.rollback().await.expect("release the table");
        other.close().await.expect("close the other pool");
    })
    .await;
}

#[tokio::test]
async fn a_loop_told_to_stop_ends_after_the_hanging_flush_and_the_last_one() {
    // The loop itself, without the servers: `serve_until` tells it to stop
    // only once both servers have ended, and how many flushes begin until then
    // depends on the machine.
    with_app(|_router, ctx| async move {
        let (log, _guard) = Log::capture();
        let other = another_pool(&ctx, "-c application_name=another").await;
        let holder = hold_the_counts(&other).await;
        let counts = read_counts(&ctx).expect("the counts");
        let read = || {
            let now = "2027-01-15T12:00:00Z".parse().expect("an instant");
            counts.count_read(now, Resource::Post, GALLERY);
        };
        let limits = ended_by_postgresql();
        let mut registry = Registry::default();
        let failures = FlushFailures::register(&mut registry);
        let (stop, stopped) = oneshot::channel::<()>();
        read();
        let flushes = ReadCountFlush::new(ctx.db.clone(), counts.clone(), failures, SOON, limits)
            .run_until(async {
                let _ = stopped.await;
            });
        let signal = async {
            wait_for_lock_request(&other, FLUSH_WAITS).await;
            // No await from here to the end, so the loop gets no turn between
            // the signal and the count.
            read();
            stop.send(()).expect("the loop still runs");
            failed_flushes(&registry)
        };
        let ((), before) = timeout(time_limit(4 * HANG), async {
            tokio::join!(flushes, signal)
        })
        .await
        .expect("the loop ends");
        // The end is bounded by a number of flushes, each of which has its
        // limits: at most the one that ran at the signal, and the last one.
        let after = failed_flushes(&registry) - before;
        assert!((1..=2).contains(&after), "{after}");
        // The first flush had the first read, and the last one says what is
        // lost, although its cause is the same.
        assert_eq!(
            lines(&log),
            [
                json!(["WARN", "server_error", "57014", 1]),
                json!(["WARN", "server_error", "57014", 2]),
            ]
        );
        holder.rollback().await.expect("release the table");
        other.close().await.expect("close the other pool");
    })
    .await;
}

#[tokio::test]
async fn without_a_free_connection_the_counts_wait() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let (log, _guard) = Log::capture();
        // A pool of the flushes' own with one connection, which is taken, as
        // the application's are in a rush.
        let mut options = sea_orm::ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1);
        let full = sea_orm::Database::connect(options)
            .await
            .expect("open a pool");
        let taken = full.begin().await.expect("its one connection");
        let limits = FlushLimits {
            connection: Duration::from_millis(20),
            ..generous()
        };
        let db = &ctx.db;
        let failed = serve(router, &ctx, &full, (SOON, limits), |server| {
            let log = &log;
            async move {
                server.read().await;
                let mut said = Vec::new();
                until("the failure is logged", || {
                    said.extend(lines(log));
                    let logged = !said.is_empty();
                    async move { logged }
                })
                .await;
                assert_eq!(said, [json!(["WARN", "no_connection", null, 1])]);
                taken.rollback().await.expect("give the connection back");
                until("the read is stored", || async {
                    stored_reads(db).await == 1
                })
                .await;
                server.stop();
            }
        })
        .await;
        assert!(failed >= 1, "{failed}");
        assert_eq!(lines(&log), [json!(["INFO", null, null, 1])]);
        full.close().await.expect("close the pool");
    })
    .await;
}

#[tokio::test]
async fn the_loop_of_the_application_has_its_counts_its_metric_and_its_interval() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let flush = || read_count_flush(&ctx).expect("App::after_context stores its parts");
        // ADR 0019 §6 and public-api.md §15 give the numbers. They are read
        // here, because no test waits for a minute.
        let parts = format!("{:?}", flush());
        for part in [
            "interval: 60s",
            "connection: 1s",
            "statement: 2s",
            "whole: 4s",
        ] {
            assert!(parts.contains(part), "{part}: {parts}");
        }

        // One read, and a last flush that cannot write it: `/metrics` says so.
        server.get(&post()).await.assert_status_ok();
        let metrics = shared_metrics(&ctx);
        let failures = || {
            let scrape = metrics.render().expect("render the registry");
            scrape
                .lines()
                .find_map(|line| line.strip_prefix("backend3_read_count_flush_failures_total "))
                .expect("the metric")
                .to_owned()
        };
        assert_eq!(failures(), "0");
        ctx.db
            .execute_unprepared("ALTER TABLE public_read_counts RENAME TO elsewhere")
            .await
            .expect("move the table away");
        flush().run_until(ready(())).await;
        assert_eq!(failures(), "1");
        ctx.db
            .execute_unprepared("ALTER TABLE elsewhere RENAME TO public_read_counts")
            .await
            .expect("bring the table back");

        // The read that the request counted is the one that the loop writes.
        // More than one flush only when a slow machine exceeds the limits.
        until("the read is stored", || async {
            flush().run_until(ready(())).await;
            stored_reads(&ctx.db).await == 1
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_context_without_the_counts_or_the_metric_starts_no_loop() {
    with_app(|_router, ctx| async move {
        let refusal = || {
            read_count_flush(&ctx)
                .expect_err("a part is missing")
                .to_string()
        };
        let metric = ctx.shared_store.remove::<FlushFailures>();
        let error = refusal();
        assert!(error.contains("read count flushes"), "{error}");
        assert!(error.contains("App::after_context"), "{error}");
        ctx.shared_store.insert(metric.expect("registered"));
        assert!(ctx.shared_store.remove::<ReadCounts>().is_some());
        let error = refusal();
        assert!(error.contains("public read counts"), "{error}");
        assert!(error.contains("App::after_context"), "{error}");
    })
    .await;
}
