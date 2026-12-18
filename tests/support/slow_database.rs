//! A database server that is slow to answer: a TCP proxy in front of the
//! real one.
//!
//! It runs on threads, not on the test's runtime, which a test may block
//! while a child process connects. They end with the test process.

use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    thread,
    time::Duration,
};

/// What the proxy of [`slow_database`] delays.
#[derive(Debug, Clone, Copy, Default)]
pub struct Delays {
    /// How long it holds a new connection before it connects it to the real
    /// server.
    pub connection: Duration,
    /// How long it holds each answer of the server. The answers of one
    /// connection wait one after the other, and those of different
    /// connections side by side.
    pub answer: Duration,
}

/// Starts the proxy on a free port of 127.0.0.1 and returns `uri` with that
/// host and port.
///
/// - `uri`: the URI of the real database.
/// - `delays`: what is slow.
pub fn slow_database(uri: &str, delays: Delays) -> String {
    let mut uri = url::Url::parse(uri).expect("the database URI");
    let server = (
        uri.host_str().expect("a host").to_owned(),
        uri.port().unwrap_or(5432),
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the proxy");
    let address = listener.local_addr().expect("the proxy's address");
    uri.set_host(Some(&address.ip().to_string()))
        .expect("the proxy's host");
    uri.set_port(Some(address.port()))
        .expect("the proxy's port");
    thread::spawn(move || {
        for client in listener.incoming() {
            let client = client.expect("accept a connection");
            let server = server.clone();
            thread::spawn(move || {
                thread::sleep(delays.connection);
                let server = TcpStream::connect(server).expect("connect to PostgreSQL");
                relay(client, server, delays.answer);
            });
        }
    });
    uri.into()
}

/// Copies both directions until each side has closed. The end of one
/// direction is passed on, so PostgreSQL ends the session when the client is
/// gone.
///
/// - `client`: the client's connection.
/// - `server`: the proxy's connection to PostgreSQL.
/// - `delay`: how long each answer of the server is held.
fn relay(client: TcpStream, server: TcpStream, delay: Duration) {
    let from_server = server.try_clone().expect("clone the server's socket");
    let to_client = client.try_clone().expect("clone the client's socket");
    let answers = thread::spawn(move || {
        // A client that exits without closing its session resets the
        // connection; either way this direction is over.
        let _ = copy_slowly(&from_server, &to_client, delay);
        let _ = to_client.shutdown(Shutdown::Write);
    });
    let (mut from_client, mut to_server) = (client, server);
    let _ = io::copy(&mut from_client, &mut to_server);
    let _ = to_server.shutdown(Shutdown::Write);
    let _ = answers.join();
}

/// Copies `from` to `to` until it ends, and holds whatever arrives together
/// for `delay`.
fn copy_slowly(mut from: &TcpStream, mut to: &TcpStream, delay: Duration) -> io::Result<()> {
    let mut answer = [0; 8 * 1024];
    loop {
        let length = from.read(&mut answer)?;
        if length == 0 {
            return Ok(());
        }
        thread::sleep(delay);
        to.write_all(&answer[..length])?;
    }
}
