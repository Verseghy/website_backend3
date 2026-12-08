//! The job queue's connection pool waits for the database as long as the main
//! pool does, end to end through the built `backend3-cli` (research:
//! DECISIONS R41 (D178)).
//!
//! loco-rs 1.2.0 opens two pools at every start: the main one
//! (`db::connect`) and then the queue's (`bgworker::pg::connect`). Each gives
//! its `connect_timeout` to sqlx as the acquire timeout, which bounds the
//! first connection too. The test starts config/production.yaml with a
//! database that takes longer to answer a new connection than Loco's own
//! default for the queue, 500 ms, and cancels a queued job, which goes through
//! the queue's pool. That succeeds only when `DB_CONNECT_TIMEOUT` reaches both
//! pools. `config_files.rs` pins how every committed file writes the two
//! timeouts.

use std::{
    io,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use backend3::models::job_queue::{JobsByStatus, jobs_by_status};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, child_database_url, cli_jwt_secret,
    cli_totp_key, create_queue_table, enqueue_job, run_cli, wait_for_children_to_disconnect,
    with_app,
};

const TIMEOUT: Duration = Duration::from_secs(120);

/// How long [`slow_database`] holds a new connection: twice Loco's default
/// `queue.connect_timeout` of 500 ms, so a pool that still has the default
/// never gets one.
const CONNECTION_DELAY: Duration = Duration::from_secs(1);

/// Starts a database server that is slow to answer new connections, on a free
/// port of 127.0.0.1, and returns its address: a TCP proxy that holds each
/// connection for [`CONNECTION_DELAY`] before it connects it to the real
/// server.
///
/// It runs on threads, not on the test's runtime, which [`run_cli`] blocks
/// while the child process connects. They end with the test process.
///
/// - `server`: the host and port of the real server.
fn slow_database(server: (String, u16)) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the proxy");
    let address = listener.local_addr().expect("the proxy's address");
    thread::spawn(move || {
        for client in listener.incoming() {
            let client = client.expect("accept a connection");
            let server = server.clone();
            thread::spawn(move || {
                thread::sleep(CONNECTION_DELAY);
                let server = TcpStream::connect(server).expect("connect to PostgreSQL");
                relay(client, server);
            });
        }
    });
    address
}

/// Copies both directions until each side has closed. The end of one
/// direction is passed on, so PostgreSQL ends the session when the child
/// process exits.
///
/// - `client`: the child process's connection.
/// - `server`: the proxy's connection to PostgreSQL.
fn relay(client: TcpStream, server: TcpStream) {
    let mut from_server = server.try_clone().expect("clone the server's socket");
    let mut to_client = client.try_clone().expect("clone the client's socket");
    let answers = thread::spawn(move || {
        // A child that exits without closing its session resets the
        // connection; either way this direction is over.
        let _ = io::copy(&mut from_server, &mut to_client);
        let _ = to_client.shutdown(Shutdown::Write);
    });
    let (mut from_client, mut to_server) = (client, server);
    let _ = io::copy(&mut from_client, &mut to_server);
    let _ = to_server.shutdown(Shutdown::Write);
    let _ = answers.join();
}

#[tokio::test]
async fn production_starts_with_a_database_slower_than_loco_s_queue_default() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        // Due in an hour: the summary below then has no age to compare.
        enqueue_job(&ctx, 3600).await;

        let mut url = url::Url::parse(&child_database_url(&ctx)).expect("the database URL");
        let database = slow_database((
            url.host_str().expect("a host").to_owned(),
            url.port().unwrap_or(5432),
        ));
        url.set_host(Some(&database.ip().to_string()))
            .expect("the proxy's host");
        url.set_port(Some(database.port()))
            .expect("the proxy's port");

        let jwt_secret = cli_jwt_secret();
        let totp_key = cli_totp_key();
        // Like every command, `jobs` opens both pools before it runs. It then
        // uses the queue's, and exits with an error when there is no queue.
        let run = run_cli(
            &[
                ("LOCO_ENV", "production"),
                ("DATABASE_URL", url.as_str()),
                ("HOST", "http://localhost"),
                ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
                ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
                ("JWT_SECRET", jwt_secret.as_str()),
                ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
                // Longer than the 5000 ms default, which a debug build on a
                // loaded machine can exceed on top of the delay; TIMEOUT
                // still bounds the run.
                ("DB_CONNECT_TIMEOUT", "30000"),
            ],
            &["jobs", "cancel", "--name", "TestWorker"],
            TIMEOUT,
        );
        wait_for_children_to_disconnect(&ctx).await;

        assert!(run.status.success(), "{}\n{}", run.stdout, run.stderr);
        // The child knows this database only by the proxy's address, so the
        // queue's pool got its connection through the proxy.
        assert_eq!(
            jobs_by_status(&ctx.db, TIMEOUT).await.expect("the queue"),
            [JobsByStatus {
                status: "cancelled".to_owned(),
                jobs: 1,
                oldest_due_age_seconds: None,
            }]
        );
    })
    .await;
}
