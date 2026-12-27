//! The suite's connections over TLS, against a server with rustls' own
//! blocking stream: the adapter of `tasks::smoke_public_api::tls` carries
//! whole answers, and a certificate that nobody vouches for, that is for
//! another host or that has expired ends the request before anything was
//! asked.
//!
//! The certificates and their keys are made when a test runs (ADR 0034 §3:
//! no key is in the repository). A crate that writes certificates would be
//! one crate more for the few lines of DER below.

use std::{
    io::{BufRead as _, BufReader, Write as _},
    net::TcpListener,
    sync::Arc,
    thread::{self, JoinHandle},
};

use backend3::{
    domain::smoke::{
        options::ServerAddress,
        report::Fault,
        route::{Endpoint, Target},
    },
    tasks::smoke_public_api::{client::ApiClient, tls::public_roots},
};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _},
};
use rustls::{
    RootCertStore, ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};

use super::site::limits;

/// Validity that no run of these tests leaves.
const LONG: (&str, &str) = ("20200101000000Z", "20991231235959Z");

/// One DER value: its tag, its length and its content.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let mut value = vec![tag];
    match u8::try_from(length) {
        Ok(short) if short < 0x80 => value.push(short),
        Ok(long) => value.extend([0x81, long]),
        Err(_) => {
            value.push(0x82);
            value.extend(u16::try_from(length).expect("a short value").to_be_bytes());
        }
    }
    value.extend(content);
    value
}

/// A DER sequence of `parts`.
fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

/// A DER bit string of whole bytes.
fn bits(bytes: &[u8]) -> Vec<u8> {
    der(0x03, &[&[0], bytes].concat())
}

/// A certificate for `localhost` that signs itself, and its key.
///
/// - `valid`: from when and until when, as DER generalised times.
fn certificate((from, until): (&str, &str)) -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
    let random = SystemRandom::new();
    let algorithm = &ECDSA_P256_SHA256_ASN1_SIGNING;
    let key = EcdsaKeyPair::generate_pkcs8(algorithm, &random).expect("a key");
    let pair = EcdsaKeyPair::from_pkcs8(algorithm, key.as_ref(), &random).expect("its pair");
    // 1.2.840.10045.4.3.2, ecdsa-with-SHA256.
    let signed_with = sequence(&[&der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 2])]);
    // 1.2.840.10045.2.1 and 1.2.840.10045.3.1.7, a public key on P-256.
    let kind = sequence(&[
        &der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1]),
        &der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7]),
    ]);
    // 2.5.4.3, the common name.
    let common_name = sequence(&[&der(0x06, &[0x55, 4, 3]), &der(0x0c, b"smoke test")]);
    let name = sequence(&[&der(0x31, &common_name)]);
    // 2.5.29.17, the names that the certificate is for: one DNS name.
    let names = der(0x04, &sequence(&[&der(0x82, b"localhost")]));
    let extension = sequence(&[&der(0x06, &[0x55, 0x1d, 0x11]), &names]);
    let body = sequence(&[
        &der(0xa0, &der(0x02, &[2])),
        &der(0x02, &[1]),
        &signed_with,
        &name,
        &sequence(&[&der(0x18, from.as_bytes()), &der(0x18, until.as_bytes())]),
        &name,
        &sequence(&[&kind, &bits(pair.public_key().as_ref())]),
        &der(0xa3, &sequence(&[&extension])),
    ]);
    let signature = pair.sign(&random, &body).expect("a signature");
    let whole = sequence(&[&body, &signed_with, &bits(signature.as_ref())]);
    let key = PrivatePkcs8KeyDer::from(key.as_ref().to_vec());
    (whole.into(), key.into())
}

/// Serves `answers` over TLS on one connection, one per request, and gives
/// the port and the thread, which ends with what the client asked for.
///
/// - `identity`: the server's certificate and key.
/// - `answers`: the whole answers, the head included.
fn serve(
    identity: (CertificateDer<'static>, PrivateKeyDer<'static>),
    answers: Vec<Vec<u8>>,
) -> (u16, JoinHandle<Vec<String>>) {
    #[expect(
        deprecated,
        reason = "the server takes the ring that the client under test uses"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_no_client_auth()
        .with_single_cert(vec![identity.0], identity.1)
        .expect("a certificate that fits its key");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("an address").port();
    let thread = thread::spawn(move || {
        let (socket, _) = listener.accept().expect("a client");
        let session = ServerConnection::new(Arc::new(config)).expect("a session");
        let mut stream = BufReader::new(StreamOwned::new(session, socket));
        let mut asked = Vec::new();
        for answer in answers {
            let mut request = String::new();
            // A client that refuses the certificate asks for nothing.
            while !request.ends_with("\r\n\r\n") {
                match stream.read_line(&mut request) {
                    Ok(read) if read > 0 => {}
                    _ => return asked,
                }
            }
            asked.push(request);
            let stream = stream.get_mut();
            if stream
                .write_all(&answer)
                .and_then(|()| stream.flush())
                .is_err()
            {
                return asked;
            }
        }
        asked
    });
    (port, thread)
}

/// A client for the test's server that trusts `roots`.
fn client(host: &str, port: u16, roots: RootCertStore) -> ApiClient {
    let server = ServerAddress::parse(&format!("https://{host}:{port}")).expect("an address");
    ApiClient::new(server, roots, limits()).expect("a client")
}

/// Roots that vouch for `certificate` alone.
fn trusting(certificate: &CertificateDer<'static>) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.add(certificate.clone()).expect("a root");
    roots
}

/// A `200` with `body`.
fn ok(body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

#[tokio::test]
async fn whole_answers_come_over_one_verified_connection() {
    let identity = certificate(LONG);
    let roots = trusting(&identity.0);
    // Larger than a TLS record, than a socket's buffer and than what rustls
    // holds back, so the adapter must wait and go on.
    let large = vec![b'7'; 5 * 1024 * 1024];
    let answers = vec![ok(b"[1]"), ok(&large), ok(b"[2]")];
    let (port, server) = serve(identity, answers);
    let mut client = client("localhost", port, roots);
    let target = Target::plain(Endpoint::Document);
    for body in [b"[1]".as_slice(), &large, b"[2]"] {
        let answer = client
            .get(&target, Some("W/\"a\""))
            .await
            .expect("an answer");
        assert_eq!(answer.status, 200);
        assert!(answer.body == body, "{} bytes", answer.body.len());
    }
    drop(client);
    let asked = server.join().expect("the server ends");
    assert_eq!(asked.len(), 3);
    for request in asked {
        let request = request.to_lowercase();
        assert!(request.starts_with("get /api/v1/openapi.json http/1.1\r\n"));
        assert!(
            request.contains("\r\nif-none-match: w/\"a\"\r\n"),
            "{request}"
        );
    }
}

#[tokio::test]
async fn an_answer_that_is_cut_off_is_a_lost_connection() {
    let identity = certificate(LONG);
    let roots = trusting(&identity.0);
    let mut cut = ok(&[b' '; 1000]);
    cut.truncate(500);
    let (port, server) = serve(identity, vec![cut]);
    let mut client = client("localhost", port, roots);
    let outcome = client.get(&Target::plain(Endpoint::Document), None).await;
    assert_eq!(outcome.err(), Some(Fault::ConnectionLost));
    server.join().expect("the server ends");
}

#[tokio::test]
async fn a_certificate_that_cannot_be_trusted_ends_the_request_before_it_is_sent() {
    let past = ("20200101000000Z", "20200102000000Z");
    let future = ("20980101000000Z", "20991231235959Z");
    let own: fn(&CertificateDer<'static>) -> RootCertStore = trusting;
    let public: fn(&CertificateDer<'static>) -> RootCertStore = |_| public_roots();
    for (valid, host, roots, fault) in [
        (LONG, "localhost", public, Fault::CertificateIssuer),
        (LONG, "127.0.0.1", own, Fault::CertificateName),
        (past, "localhost", own, Fault::CertificateTime),
        (future, "localhost", own, Fault::CertificateTime),
    ] {
        let identity = certificate(valid);
        let roots = roots(&identity.0);
        let (port, server) = serve(identity, vec![ok(b"[]")]);
        let mut client = client(host, port, roots);
        let outcome = client.get(&Target::plain(Endpoint::Document), None).await;
        assert_eq!(outcome.err(), Some(fault));
        assert_eq!(
            server.join().expect("the server ends"),
            Vec::<String>::new()
        );
    }
}

#[tokio::test]
async fn a_server_that_speaks_no_tls_fails_the_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("an address").port();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("a client");
        // The client may already have hung up.
        let _ = socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
    });
    let mut client = client("localhost", port, public_roots());
    let outcome = client.get(&Target::plain(Endpoint::Document), None).await;
    assert_eq!(outcome.err(), Some(Fault::Tls));
    server.join().expect("the server ends");
}
