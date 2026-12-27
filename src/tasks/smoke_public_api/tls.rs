//! The connections of the smoke suite: TCP for an `http` address, TLS over
//! TCP for an `https` one.
//!
//! **Why the TLS stream is written here.** The graph already holds what an
//! HTTPS client needs: rustls with ring and the Mozilla roots (webpki-roots),
//! through sqlx, and hyper-util's client, through axum. What joins rustls to
//! a tokio socket is the one part that is missing. The ways to get it:
//!
//! | Way | Cost |
//! |---|---|
//! | reqwest | some twenty crates, and its rustls feature brings aws-lc-rs, a second cryptographic library with a C build |
//! | hyper-rustls, or tokio-rustls | one or two crates more, for an adapter of this size |
//! | [`TlsStream`] over rustls' own state machine (chosen) | this module; no crate is added to the graph |
//!
//! [`TlsStream`] does no cryptography and decides nothing. rustls does all of
//! TLS between two byte buffers (`read_tls`, `write_tls`, `reader`,
//! `writer`), and the adapter moves the bytes and says when to wait. An error
//! in it stops a connection. It cannot make a bad certificate good.
//!
//! **The certificate checks cannot be switched off.** [`Connector::new`] is
//! the only way to a connection, and it takes nothing but the roots to trust;
//! rustls' `dangerous()` interface is not used. The task passes the public
//! roots ([`public_roots`]), and the tests pass the certificate that they
//! made.

use std::{
    fmt,
    future::Future,
    io::{self, Read as _, Write as _},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};

use axum::http::Uri;
use hyper_util::{
    client::legacy::connect::{Connected, Connection, HttpConnector},
    rt::TokioIo,
};
use loco_rs::{Error, Result};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, RootCertStore, crypto::ring,
    pki_types::ServerName,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tower::Service;

use crate::domain::smoke::report::Fault;

/// The public certificate authorities that a browser trusts, as Mozilla
/// lists them.
#[must_use]
pub fn public_roots() -> RootCertStore {
    RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

/// A connection that could not be made, with what the output says about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectFault(pub Fault);

impl fmt::Display for ConnectFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.text())
    }
}

impl std::error::Error for ConnectFault {}

/// Opens the connections of the suite's HTTP client.
#[derive(Clone)]
pub struct Connector {
    tcp: HttpConnector,
    tls: Arc<ClientConfig>,
}

impl fmt::Debug for Connector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Connector").finish_non_exhaustive()
    }
}

impl Connector {
    /// A connector that accepts a server's certificate when one of `roots`
    /// vouches for it, its time is right and it names the host.
    ///
    /// - `roots`: the trusted authorities, [`public_roots`] in the task.
    ///
    /// # Errors
    ///
    /// [`Error::Message`] when ring offers no TLS version that rustls takes,
    /// a defect of the build.
    pub fn new(roots: RootCertStore) -> Result<Self> {
        #[expect(
            deprecated,
            reason = "rustls discourages ring, which has no post-quantum key exchange; \
                      aws-lc-rs would be a second cryptographic library beside sqlx's ring"
        )]
        let provider = Arc::new(ring::default_provider());
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|error| Error::Message(format!("no TLS version is available: {error}")))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        // The client speaks HTTP/1.1 only, so it offers nothing else.
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let mut tcp = HttpConnector::new();
        // It would refuse an `https` address otherwise.
        tcp.enforce_http(false);
        tcp.set_nodelay(true);
        Ok(Self {
            tcp,
            tls: Arc::new(tls),
        })
    }
}

impl Service<Uri> for Connector {
    type Response = TokioIo<Socket>;
    type Error = ConnectFault;
    type Future =
        Pin<Box<dyn Future<Output = std::result::Result<Self::Response, ConnectFault>> + Send>>;

    fn poll_ready(
        &mut self,
        context: &mut Context<'_>,
    ) -> Poll<std::result::Result<(), Self::Error>> {
        self.tcp
            .poll_ready(context)
            .map_err(|_| ConnectFault(Fault::NoConnection))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let secure = uri.scheme_str() == Some("https");
        // An IPv6 address stands in brackets in a URL, not in a certificate.
        let host = uri
            .host()
            .unwrap_or_default()
            .trim_matches(['[', ']'])
            .to_owned();
        let tcp = self.tcp.call(uri);
        let tls = Arc::clone(&self.tls);
        Box::pin(async move {
            let socket = tcp
                .await
                .map_err(|_| ConnectFault(Fault::NoConnection))?
                .into_inner();
            if !secure {
                return Ok(TokioIo::new(Socket::Plain(socket)));
            }
            let name = ServerName::try_from(host).map_err(|_| ConnectFault(Fault::Tls))?;
            let session = ClientConnection::new(tls, name).map_err(|_| ConnectFault(Fault::Tls))?;
            let stream = TlsStream::connect(socket, session)
                .await
                .map_err(|error| ConnectFault(tls_fault(&error)))?;
            Ok(TokioIo::new(Socket::Tls(Box::new(stream))))
        })
    }
}

/// What a failed handshake says about the server.
fn tls_fault(error: &io::Error) -> Fault {
    let certificate = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match certificate {
        Some(rustls::Error::InvalidCertificate(reason)) => match reason {
            CertificateError::Expired
            | CertificateError::ExpiredContext { .. }
            | CertificateError::NotValidYet
            | CertificateError::NotValidYetContext { .. } => Fault::CertificateTime,
            CertificateError::UnknownIssuer => Fault::CertificateIssuer,
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                Fault::CertificateName
            }
            _ => Fault::Certificate,
        },
        _ => Fault::Tls,
    }
}

/// One connection to the server.
pub enum Socket {
    /// Plain TCP.
    Plain(TcpStream),
    /// TLS over TCP, after its handshake.
    Tls(Box<TlsStream<TcpStream>>),
}

impl Connection for Socket {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl AsyncRead for Socket {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(context, buffer),
            Self::Tls(stream) => Pin::new(stream).poll_read(context, buffer),
        }
    }
}

impl AsyncWrite for Socket {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(context, bytes),
            Self::Tls(stream) => Pin::new(stream).poll_write(context, bytes),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(context),
            Self::Tls(stream) => Pin::new(stream).poll_flush(context),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(context),
            Self::Tls(stream) => Pin::new(stream).poll_shutdown(context),
        }
    }
}

/// A client's TLS session over the byte stream `S` (the module
/// documentation).
pub struct TlsStream<S> {
    stream: S,
    session: ClientConnection,
    /// Whether the closing alert is on its way.
    closing: bool,
}

/// A stream as the blocking `Read` and `Write` that rustls asks for: what
/// would block is said with [`io::ErrorKind::WouldBlock`], and the task is
/// woken when it no longer does.
struct Turn<'a, 'b, S> {
    stream: &'a mut S,
    context: &'a mut Context<'b>,
}

impl<S: AsyncRead + Unpin> io::Read for Turn<'_, '_, S> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let mut buffer = ReadBuf::new(bytes);
        match Pin::new(&mut *self.stream).poll_read(self.context, &mut buffer) {
            Poll::Ready(outcome) => outcome.map(|()| buffer.filled().len()),
            Poll::Pending => Err(io::ErrorKind::WouldBlock.into()),
        }
    }
}

impl<S: AsyncWrite + Unpin> io::Write for Turn<'_, '_, S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match Pin::new(&mut *self.stream).poll_write(self.context, bytes) {
            Poll::Ready(outcome) => outcome,
            Poll::Pending => Err(io::ErrorKind::WouldBlock.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        // `TlsStream::poll_flush` flushes the stream itself.
        Ok(())
    }
}

/// The outcome of a blocking call as a poll.
fn poll_of<T>(outcome: io::Result<T>) -> Poll<io::Result<T>> {
    match outcome {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Poll::Pending,
        outcome => Poll::Ready(outcome),
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> TlsStream<S> {
    /// Runs the handshake of `session` over `stream`.
    ///
    /// # Errors
    ///
    /// The stream's error, or a [`rustls::Error`] inside an [`io::Error`],
    /// for example for a certificate that is refused.
    async fn connect(stream: S, session: ClientConnection) -> io::Result<Self> {
        let mut tls = Self {
            stream,
            session,
            closing: false,
        };
        std::future::poll_fn(|context| tls.poll_handshake(context)).await?;
        Ok(tls)
    }

    /// Sends and takes the handshake's messages until it is complete.
    fn poll_handshake(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        loop {
            ready!(self.poll_send(context))?;
            if !self.session.is_handshaking() {
                return Poll::Ready(Ok(()));
            }
            if ready!(self.poll_receive(context))? == 0 {
                return Poll::Ready(Err(io::ErrorKind::UnexpectedEof.into()));
            }
        }
    }

    /// Sends everything that rustls has ready.
    fn poll_send(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.session.wants_write() {
            let mut turn = Turn {
                stream: &mut self.stream,
                context,
            };
            if ready!(poll_of(self.session.write_tls(&mut turn)))? == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
        }
        Pin::new(&mut self.stream).poll_flush(context)
    }

    /// Takes bytes from the stream and lets rustls work on them. Gives how
    /// many there were, 0 at the end of the stream.
    fn poll_receive(&mut self, context: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let mut turn = Turn {
            stream: &mut self.stream,
            context,
        };
        let taken = ready!(poll_of(self.session.read_tls(&mut turn)))?;
        if let Err(error) = self.session.process_new_packets() {
            // rustls has the alert that tells the server why ready. Sending
            // it is a courtesy: the error is what counts.
            let _ = self.poll_send(context);
            return Poll::Ready(Err(io::Error::new(io::ErrorKind::InvalidData, error)));
        }
        Poll::Ready(Ok(taken))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for TlsStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            // `Ok(0)` is the end after the server's closing alert, and
            // `UnexpectedEof` one without it: an answer that was cut off.
            match this.session.reader().read(buffer.initialize_unfilled()) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                outcome => {
                    buffer.advance(outcome?);
                    return Poll::Ready(Ok(()));
                }
            }
            ready!(this.poll_receive(context))?;
            // An answer to a message of the TLS layer, such as a new key.
            if this.session.wants_write() {
                ready!(this.poll_send(context))?;
            }
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for TlsStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        loop {
            let taken = this.session.writer().write(bytes)?;
            let sent = this.poll_send(context)?;
            // rustls holds a bounded amount. What it took is written, also
            // while the stream is full: a later call or the flush sends it.
            // When it took nothing, there was no room, so this waits for the
            // stream and tries again.
            if taken > 0 || bytes.is_empty() {
                return Poll::Ready(Ok(taken));
            }
            ready!(sent);
        }
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().poll_send(context)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.closing {
            this.closing = true;
            this.session.send_close_notify();
        }
        ready!(this.poll_send(context))?;
        Pin::new(&mut this.stream).poll_shutdown(context)
    }
}
