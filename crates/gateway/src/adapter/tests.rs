//! The adapter listener over a loopback port, with the checked-in test
//! certificates of `tests/fixtures/adapter` (made by its `make.sh`) and an
//! in-process rustls client. No network beyond loopback, no account.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, HandshakeKind, SignatureScheme, version};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;

use super::*;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/adapter")
        .join(name)
}

/// A client's pin as openssl computed it (`make.sh`).
fn pin_of(client: &str) -> [u8; 32] {
    let hex = std::fs::read_to_string(fixture(&format!("client-{client}.spki"))).unwrap();
    let hex = hex.trim();
    assert_eq!(hex.len(), 64, "{client}.spki");
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
    }
    out
}

fn acme() -> Bound {
    Bound {
        factory: "acme-web".into(),
        repo: "acme/web".into(),
    }
}

/// A running listener: factory acme-web holds the pins of a and b, its
/// current and next; c is no factory's.
struct Running {
    addr: SocketAddr,
    records: PathBuf,
    _dir: testing::TestDir,
}

async fn start() -> Running {
    start_with(&[("a", "acme-web"), ("b", "acme-web")]).await
}

/// A running listener from a binding of clients: the pin of each client
/// letter maps to the named factory, whose repository is its name with
/// `web`.
async fn start_with(bind: &[(&str, &str)]) -> Running {
    let dir = testing::TestDir::new("gateway-adapter");
    let mut pins = Pins::new();
    for (letter, factory) in bind {
        pins.insert(
            pin_of(letter),
            Bound {
                factory: (*factory).into(),
                repo: format!("{factory}/web"),
            },
        );
    }
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins,
    };
    let ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    let records = ready.records.clone();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    Running {
        addr,
        records,
        _dir: dir,
    }
}

/// Takes the test server's certificate as it is: the tests are about the
/// server's checks of the client, not the other way.
#[derive(Debug)]
struct AnyServer(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for AnyServer {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

/// A client config: TLS `versions`, client certificate `client` (None for
/// none), offering `alpn`.
fn client(
    versions: &[&'static rustls::SupportedProtocolVersion],
    client: Option<&str>,
    alpn: &[u8],
) -> ClientConfig {
    let provider = Arc::new(ring::default_provider());
    let algorithms = provider.signature_verification_algorithms;
    let builder = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyServer(algorithms)));
    let mut config = match client {
        Some(c) => {
            let chain =
                vec![CertificateDer::from_pem_file(fixture(&format!("client-{c}.pem"))).unwrap()];
            let key = PrivateKeyDer::from_pem_file(fixture(&format!("client-{c}.key"))).unwrap();
            builder.with_client_auth_cert(chain, key).unwrap()
        }
        None => builder.with_no_client_auth(),
    };
    config.alpn_protocols = vec![alpn.to_vec()];
    config
}

const GOOD: &str = "GET /v1/adapter/api.example.com/items/acme/web/issues?state=open HTTP/1.1\r\n\
Host: localhost\r\nTehas-Request-Id: req-7\r\nTehas-Deadline: 2999-01-01T00:00:00Z\r\n\
Tehas-Port-Method: issues.list\r\nTehas-Permissions: issues:read\r\nConnection: close\r\n\r\n";

/// Send `request` over TLS with `config`, and read what comes back until
/// the server closes. An error is a refused handshake or a reset.
async fn send(addr: SocketAddr, config: ClientConfig, request: &str) -> std::io::Result<String> {
    let tcp = TcpStream::connect(addr).await?;
    let name = ServerName::try_from("localhost").unwrap();
    let mut tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await?;
    tls.write_all(request.as_bytes()).await?;
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), tls.read_to_end(&mut out))
        .await
        .map_err(|_| std::io::Error::other("timed out"))??;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// A record line as read back: every field it may have, and no other.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    time: String,
    factory: String,
    class: Option<String>,
    host: Option<String>,
    path: Option<String>,
    request_id: Option<String>,
    status: u16,
}

/// The adapter records once they hold `n` lines, each with its text.
async fn lines(path: &Path, n: usize) -> Vec<(Seen, String)> {
    for _ in 0..200 {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.lines().count() >= n {
            return text
                .lines()
                .map(|l| (serde_json::from_str(l).unwrap(), l.to_owned()))
                .collect();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{} never held {n} lines", path.display());
}

/// Refused in the handshake itself, by the server's alert: not a
/// connection the listener closed afterwards.
#[track_caller]
fn refused_in_handshake(got: &std::io::Result<String>) {
    match got {
        Ok(text) => panic!("the handshake was taken: {text:?}"),
        Err(e) => assert!(e.to_string().contains("alert"), "{e}"),
    }
}

#[test]
fn the_spki_read_is_openssls() {
    for c in ["a", "b", "c"] {
        let cert = CertificateDer::from_pem_file(fixture(&format!("client-{c}.pem"))).unwrap();
        assert_eq!(tls::spki_sha256(&cert), Some(pin_of(c)), "client {c}");
    }
    assert_eq!(
        tls::spki_sha256(&CertificateDer::from(vec![0x30, 0x00])),
        None
    );
}

#[tokio::test]
async fn both_pins_of_a_rotation_reach_the_not_served_503() {
    let run = start().await;
    for c in ["a", "b"] {
        let got = send(run.addr, client(&[&version::TLS13], Some(c), ALPN_H1), GOOD)
            .await
            .unwrap();
        assert!(got.starts_with("HTTP/1.1 503 "), "client {c}: {got}");
        assert!(
            got.to_ascii_lowercase()
                .contains("tehas-upstream-error: not-served"),
            "client {c}: {got}"
        );
    }
    let lines = lines(&run.records, 2).await;
    for (l, text) in &lines {
        assert_eq!(l.factory, "acme-web");
        assert_eq!(l.class.as_deref(), Some("adapter"));
        assert_eq!(l.host.as_deref(), Some("api.example.com"));
        assert_eq!(
            l.path.as_deref(),
            Some("/items/acme/web/issues"),
            "no query"
        );
        assert_eq!(l.request_id.as_deref(), Some("req-7"));
        assert_eq!(l.status, 503);
        assert!(l.time.ends_with('Z'), "{}", l.time);
        for value in ["issues:read", "issues.list", "2999", "state=open"] {
            assert!(!text.contains(value), "{value} recorded: {text}");
        }
    }
}

#[tokio::test]
async fn a_refusal_answers_its_status_and_is_recorded() {
    let run = start().await;
    let request = GOOD.replace("/v1/adapter/", "/v1/github-read/");
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("a"), ALPN_H1),
        &request,
    )
    .await
    .unwrap();
    assert!(got.starts_with("HTTP/1.1 400 "), "{got}");
    assert!(!got.to_ascii_lowercase().contains("tehas-upstream-error"));
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.status, 400);
    assert_eq!(l.request_id.as_deref(), Some("req-7"));
    assert_eq!(
        (&l.class, &l.host, &l.path),
        (&None, &None, &None),
        "{text}"
    );
}

#[tokio::test]
async fn tls_1_2_with_an_aead_suite_is_taken() {
    let run = start().await;
    let got = send(
        run.addr,
        client(&[&version::TLS12], Some("b"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
}

#[tokio::test]
async fn no_client_certificate_is_refused() {
    let run = start().await;
    for v in [&version::TLS13, &version::TLS12] {
        refused_in_handshake(&send(run.addr, client(&[v], None, ALPN_H1), GOOD).await);
    }
}

#[tokio::test]
async fn an_unknown_pin_is_refused() {
    let run = start().await;
    for v in [&version::TLS13, &version::TLS12] {
        refused_in_handshake(&send(run.addr, client(&[v], Some("c"), ALPN_H1), GOOD).await);
    }
    // Nothing was answered, so nothing was recorded.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let text = std::fs::read_to_string(&run.records).unwrap_or_default();
    assert_eq!(text, "");
}

#[tokio::test]
async fn an_alpn_other_than_http_1_1_is_refused() {
    let run = start().await;
    refused_in_handshake(&send(run.addr, client(&[&version::TLS13], Some("a"), b"h2"), GOOD).await);
}

const ALPN_H1: &[u8] = b"http/1.1";

/// A TLS 1.2 ClientHello that offers only suites that are not AEAD (CBC
/// and 3DES), which rustls could not even send.
fn hello_without_aead() -> Vec<u8> {
    let mut body = vec![0x03, 0x03];
    body.extend([7u8; 32]);
    body.push(0); // no session id
    let suites: [u16; 5] = [0xc013, 0xc009, 0x002f, 0x0035, 0x000a];
    body.extend(u16::try_from(suites.len() * 2).unwrap().to_be_bytes());
    for s in suites {
        body.extend(s.to_be_bytes());
    }
    body.extend([1, 0]); // compression: null
    let extensions: &[u8] = &[
        0x00, 0x0a, 0x00, 0x06, 0x00, 0x04, 0x00, 0x1d, 0x00, 0x17, // groups
        0x00, 0x0b, 0x00, 0x02, 0x01, 0x00, // point formats
        0x00, 0x0d, 0x00, 0x08, 0x00, 0x06, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, // sigalgs
    ];
    body.extend(u16::try_from(extensions.len()).unwrap().to_be_bytes());
    body.extend(extensions);
    let len = u32::try_from(body.len()).unwrap().to_be_bytes();
    let mut handshake = vec![0x01, len[1], len[2], len[3]];
    handshake.extend(body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend(u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend(handshake);
    record
}

#[tokio::test]
async fn a_tls_1_2_offer_without_an_aead_suite_is_refused() {
    let run = start().await;
    let mut tcp = TcpStream::connect(run.addr).await.unwrap();
    tcp.write_all(&hello_without_aead()).await.unwrap();
    // A fatal alert record (type 0x15, level 2), never a ServerHello
    // (0x16): `15 03 03 00 02 02 <description>`.
    let mut alert = [0u8; 7];
    tokio::time::timeout(Duration::from_secs(10), tcp.read_exact(&mut alert))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((alert[0], alert[5]), (0x15, 2), "{alert:02x?}");
}

#[tokio::test]
async fn early_data_is_never_taken() {
    let run = start().await;
    let dir = testing::TestDir::new("gateway-adapter-early");
    let ready = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins: Pins::new(),
    }
    .ready(&dir.path().join("records.jsonl"))
    .unwrap();
    assert_eq!(ready.tls.max_early_data_size, 0);
    assert_eq!(ready.tls.send_tls13_tickets, 0, "no ticket, so no 0-RTT");
    // A client that would send early data: one connection to be given a
    // ticket, then a second that would resume with early data.
    let mut config = client(&[&version::TLS13], Some("a"), ALPN_H1);
    config.enable_early_data = true;
    let config = Arc::new(config);
    for round in 0..2 {
        let tcp = TcpStream::connect(run.addr).await.unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let mut offered = true;
        let mut tls = TlsConnector::from(Arc::clone(&config))
            .connect_with(name, tcp, |conn| offered = conn.early_data().is_some())
            .await
            .unwrap();
        assert!(
            !offered,
            "round {round}: the client had a way to send early data"
        );
        tls.write_all(GOOD.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        tls.read_to_end(&mut out).await.unwrap();
        let conn = tls.get_ref().1;
        assert!(!conn.is_early_data_accepted(), "round {round}");
        assert_eq!(
            conn.handshake_kind(),
            Some(HandshakeKind::Full),
            "round {round}: no resumption"
        );
        assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 503 "));
    }
}

#[test]
fn ready_names_the_setting_that_cannot_be_read() {
    let dir = testing::TestDir::new("gateway-adapter-ready");
    let setup = |cert: &str, key: &str| Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture(cert),
        key: fixture(key),
        pins: Pins::new(),
    };
    let records = dir.path().join("records.jsonl");
    let e = setup("nothing.pem", "server.key")
        .ready(&records)
        .err()
        .unwrap();
    assert!(e.starts_with("adapter_cert "), "{e}");
    let e = setup("server.pem", "server.pem")
        .ready(&records)
        .err()
        .unwrap();
    assert!(e.starts_with("adapter_cert_key "), "{e}");
    // A key that is not the certificate's.
    let e = setup("server.pem", "client-a.key")
        .ready(&records)
        .err()
        .unwrap();
    assert!(e.starts_with("adapter_cert and adapter_cert_key"), "{e}");
    let e = setup("server.pem", "server.key")
        .ready(&dir.path().join("adapter.jsonl"))
        .err()
        .unwrap();
    assert!(e.contains("adapter.jsonl"), "{e}");
}

#[test]
fn an_answer_and_its_line_hold_no_header_value_but_the_request_id() {
    let req = Request::builder()
        .uri("/v1/none/api.example.com/x?secret=1")
        .header("tehas-request-id", "r-1")
        .header("tehas-deadline", "2999-01-01T00:00:00Z")
        .header("tehas-port-method", "m.n")
        .body(())
        .unwrap();
    let now: DateTime<Utc> = "2026-12-08T12:00:00Z".parse().unwrap();
    let (resp, line) = answer(&acme(), &req, false, now);
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "not-served");
    assert_eq!(
        line,
        Line {
            time: "2026-12-08T12:00:00.000Z".into(),
            factory: "acme-web".into(),
            class: Some("none"),
            host: Some("api.example.com".into()),
            path: Some("/x".into()),
            request_id: Some("r-1".into()),
            status: 503,
        }
    );
    let core = Request::builder()
        .method("POST")
        .uri("/v1/mint/cycle")
        .header("tehas-request-id", "r-2")
        .header("tehas-deadline", "2999-01-01T00:00:00Z")
        .header("tehas-permissions", "contents:write")
        .body(())
        .unwrap();
    let (resp, line) = answer(&acme(), &core, false, now);
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "not-served");
    assert_eq!(line.class, Some("mint"));
    assert_eq!((line.host, line.path), (None, None));
}

/// A connection of client a over TLS 1.3, ready for raw bytes.
async fn connect(addr: SocketAddr) -> tokio_rustls::client::TlsStream<TcpStream> {
    connect_with(addr, "a").await
}

/// A connection of client `letter` over TLS 1.3, ready for raw bytes.
async fn connect_with(
    addr: SocketAddr,
    letter: &str,
) -> tokio_rustls::client::TlsStream<TcpStream> {
    let tcp = TcpStream::connect(addr).await.unwrap();
    let name = ServerName::try_from("localhost").unwrap();
    TlsConnector::from(Arc::new(client(&[&version::TLS13], Some(letter), ALPN_H1)))
        .connect(name, tcp)
        .await
        .unwrap()
}

/// Whether the TLS handshake of client `letter` completes: a connection
/// the listener closes at the door never finishes one.
async fn handshake_ok(addr: SocketAddr, letter: &str) -> bool {
    let tcp = TcpStream::connect(addr).await.unwrap();
    let name = ServerName::try_from("localhost").unwrap();
    TlsConnector::from(Arc::new(client(&[&version::TLS13], Some(letter), ALPN_H1)))
        .connect(name, tcp)
        .await
        .is_ok()
}

/// What comes back on `tls` within `limit`, and whether the server closed
/// it in that time.
async fn read_for(
    tls: &mut tokio_rustls::client::TlsStream<TcpStream>,
    limit: Duration,
) -> (String, bool) {
    let mut out = Vec::new();
    let closed = tokio::time::timeout(limit, async {
        let mut chunk = [0u8; 4096];
        loop {
            match tls.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => out.extend_from_slice(&chunk[..n]),
            }
        }
    })
    .await
    .is_ok();
    (String::from_utf8_lossy(&out).into_owned(), closed)
}

#[tokio::test]
async fn a_raw_hash_in_the_target_is_refused_and_recorded_up_to_the_hash() {
    let run = start().await;
    // The target as sent, and the path its record holds: the path up to
    // the `#`, never past it. A `#` in the host leaves no path at all.
    let cases = [
        ("/v1/adapter/api.example.com/a#frag", Some("/a")),
        ("/v1/adapter/api.example.com/a/#/../b", Some("/a/")),
        ("/v1/adapter/api.example.com/a?x#y", Some("/a")),
        ("/v1/adapter/api.exa#mple.com/x", None),
    ];
    for (n, (target, path)) in cases.iter().enumerate() {
        let request = GOOD.replace(
            "/v1/adapter/api.example.com/items/acme/web/issues?state=open",
            target,
        );
        // Empty lines before the request line, which the parser skips, do
        // not hide it.
        let request = if n == 1 {
            format!("\r\n\n{request}")
        } else {
            request
        };
        let got = send(
            run.addr,
            client(&[&version::TLS13], Some("a"), ALPN_H1),
            &request,
        )
        .await
        .unwrap();
        assert!(got.starts_with("HTTP/1.1 400 "), "{target}: {got}");
        let lines = lines(&run.records, n + 1).await;
        let (l, text) = &lines[n];
        assert_eq!(l.status, 400, "{target}: {text}");
        assert_eq!(l.factory, "acme-web", "{target}: {text}");
        assert_eq!(l.request_id.as_deref(), Some("req-7"), "{target}: {text}");
        assert_eq!(l.path.as_deref(), *path, "{target}: {text}");
        if path.is_some() {
            assert_eq!(l.class.as_deref(), Some("adapter"), "{target}: {text}");
            assert_eq!(l.host.as_deref(), Some("api.example.com"), "{target}");
        }
        for past in ["frag", "../b", "#"] {
            assert!(!text.contains(past), "{target}: {past} recorded: {text}");
        }
    }
}

/// The longest first line the listener reads: hyper's own limit on a
/// request's head, which the listener keeps.
const FIRST_LINE_MAX: usize = 8192 + 4096 * 100;

#[tokio::test]
async fn an_over_long_first_line_is_refused_and_recorded() {
    let run = start().await;
    let mut tls = connect(run.addr).await;
    // One byte past the limit and no line end: all of it is read before
    // the refusal, so the close carries no unread byte.
    let mut line = b"GET /v1/adapter/api.example.com/".to_vec();
    line.resize(FIRST_LINE_MAX + 1, b'a');
    tls.write_all(&line).await.unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(10)).await;
    assert!(got.starts_with("HTTP/1.1 400 "), "{got:.200}");
    assert!(closed, "the connection stayed open");
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!((l.factory.as_str(), l.status), ("acme-web", 400), "{text}");
    assert_eq!((&l.class, &l.path), (&None, &None), "{text}");
}

#[tokio::test]
async fn a_first_line_not_complete_in_time_is_refused_and_recorded() {
    let run = start().await;
    let mut tls = connect(run.addr).await;
    tls.write_all(b"GET /v1/adapter/api.example.com/a")
        .await
        .unwrap();
    let began = std::time::Instant::now();
    // The limit is 5 s; the head's own limit is 10 s.
    let (got, closed) = read_for(&mut tls, Duration::from_secs(8)).await;
    assert!(got.starts_with("HTTP/1.1 400 "), "{got}");
    assert!(closed, "the connection stayed open");
    assert!(
        began.elapsed() >= Duration::from_secs(4),
        "{:?}",
        began.elapsed()
    );
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!((l.factory.as_str(), l.status), ("acme-web", 400), "{text}");
    assert_eq!((&l.class, &l.path), (&None, &None), "{text}");
}

#[tokio::test]
async fn one_request_per_connection() {
    let run = start().await;
    let mut tls = connect(run.addr).await;
    // Two requests that ask the connection to stay open, sent at once:
    // the first is answered, and the connection closes without the second.
    let keep = GOOD.replace("Connection: close\r\n", "");
    tls.write_all(format!("{keep}{keep}").as_bytes())
        .await
        .unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(5)).await;
    assert_eq!(got.matches("HTTP/1.1 ").count(), 1, "{got}");
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
    assert!(
        got.to_ascii_lowercase()
            .contains("tehas-upstream-error: not-served"),
        "{got}"
    );
    assert!(closed, "the connection stayed open");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let text = std::fs::read_to_string(&run.records).unwrap_or_default();
    assert_eq!(text.lines().count(), 1, "{text}");
}

// The caps and the bounded record queue (#2487).

/// A record line for the queue's own tests.
fn queue_line(i: usize) -> Line {
    Line {
        time: format!("2026-12-08T12:00:{i:02}.000Z"),
        factory: "acme-web".into(),
        class: Some("adapter"),
        host: Some("api.example.com".into()),
        path: Some("/x".into()),
        request_id: Some(format!("req-{i}")),
        status: 503,
    }
}

#[test]
fn the_record_queue_holds_its_bound_and_no_more() {
    let (queue, mut rx) = Queue::channel();
    for i in 0..RECORDS_QUEUE {
        assert!(queue.admit(queue_line(i)), "line {i} found no room");
    }
    assert!(
        !queue.admit(queue_line(0)),
        "a line past the bound was taken"
    );
    let first = rx.try_recv().unwrap();
    assert_eq!(
        first.request_id.as_deref(),
        Some("req-0"),
        "the writer reads first in"
    );
    assert!(
        queue.admit(queue_line(0)),
        "room after a drain was not given"
    );
}

#[tokio::test]
async fn the_refusal_of_a_full_queue_names_itself_and_holds_no_value() {
    let response = queue_full();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[UPSTREAM_ERROR], BUSY);
    let body = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(body.as_ref(), b"the record queue is full\n");
    for value in ["req-", "acme", "api.example.com"] {
        assert!(
            !body
                .as_ref()
                .windows(value.len())
                .any(|w| w == value.as_bytes()),
            "{value} in the refusal body"
        );
    }
}

#[test]
fn the_whole_cap_admits_its_number_and_no_more() {
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..CONNECTIONS_MAX {
        let permit = limits.acquire_all();
        assert!(permit.is_some(), "a permit was refused at {i}");
        held.push(permit.unwrap());
    }
    assert!(
        limits.acquire_all().is_none(),
        "the listener admitted past its whole cap"
    );
    drop(held);
    assert!(
        limits.acquire_all().is_some(),
        "closed connections freed nothing"
    );
}

#[test]
fn the_factory_cap_binds_one_factory_alone() {
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..CONNECTIONS_PER_FACTORY_MAX {
        let permit = limits.acquire_factory("acme-web");
        assert!(permit.is_some(), "a permit was refused at {i}");
        held.push(permit.unwrap());
    }
    assert!(
        limits.acquire_factory("acme-web").is_none(),
        "a factory past its cap was admitted"
    );
    assert!(
        limits.acquire_factory("globex-web").is_some(),
        "a factory pays for another's cap"
    );
    drop(held);
    assert!(
        limits.acquire_factory("acme-web").is_some(),
        "closed connections freed nothing"
    );
}

/// Nothing was answered: the connection came back closed, or with no
/// status line.
#[track_caller]
fn refused_without_answer(got: &std::io::Result<String>) {
    if let Ok(text) = got {
        assert!(!text.contains("HTTP/"), "an answer came: {text:.200}");
    }
}

#[tokio::test]
async fn a_factory_past_its_cap_is_closed_without_an_answer() {
    let run = start().await;
    // Held connections: the handshake is done and the first line never
    // comes, so each holds its permit until the listener's own limit ends
    // it. The factory's cap fills, the whole cap has room left.
    let mut held = Vec::new();
    for _ in 0..CONNECTIONS_PER_FACTORY_MAX {
        held.push(connect(run.addr).await);
    }
    for _ in 0..2 {
        let got = send(
            run.addr,
            client(&[&version::TLS13], Some("a"), ALPN_H1),
            GOOD,
        )
        .await;
        refused_without_answer(&got);
    }
    let text = std::fs::read_to_string(&run.records).unwrap_or_default();
    assert_eq!(text.lines().count(), 0, "{text}");
    // Two held connections close, and the room they free is given again.
    for stream in held.drain(..2) {
        drop(stream);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("a"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got:.200}");
    let lines = lines(&run.records, 1).await;
    assert_eq!(lines.len(), 1);
    drop(held);
}

#[tokio::test]
async fn the_whole_cap_closes_at_the_door_under_load() {
    let run = start_with(&[("a", "one-web"), ("b", "two-web"), ("c", "three-web")]).await;
    // One short of the whole: each factory below its own cap, so every
    // permit in sight is the listener's own.
    let mut held = Vec::new();
    for letter in ["a", "b", "c"] {
        for _ in 0..CONNECTIONS_PER_FACTORY_MAX - 1 {
            held.push(connect_with(run.addr, letter).await);
        }
    }
    assert_eq!(held.len(), CONNECTIONS_MAX - 3);
    // The last three rooms: their handshakes complete, because the whole
    // cap is looked at at the door and still had room. A probe that closes
    // its connection would race the listener freeing that room, so each
    // room is taken once, and taking it is the proof the handshake ends.
    for letter in ["a", "b", "c"] {
        held.push(connect_with(run.addr, letter).await);
    }
    assert_eq!(held.len(), CONNECTIONS_MAX);
    // The whole is full: a fresh connection is closed at the door, its
    // handshake never completing. That is the whole cap alone: a
    // factory's own cap closes only after the handshake.
    assert!(
        !handshake_ok(run.addr, "a").await,
        "a connection past the whole cap was let in"
    );
    let text = std::fs::read_to_string(&run.records).unwrap_or_default();
    assert_eq!(text.lines().count(), 0, "{text}");
    // Closing one frees its room: the next request is answered.
    drop(held.into_iter().next().unwrap());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("a"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got:.200}");
    let lines = lines(&run.records, 1).await;
    assert_eq!(lines.len(), 1);
}

#[tokio::test]
async fn a_full_record_queue_refuses_new_requests_rather_than_lose_a_line() {
    let dir = testing::TestDir::new("gateway-adapter-queue");
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), acme());
    let ready = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins,
    }
    .ready(&dir.path().join("records.jsonl"))
    .unwrap();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    // A queue the writer never reads: once its four places are taken, the
    // listener refuses rather than answer and lose a line.
    let (tx, mut rx) = mpsc::channel(4);
    tokio::spawn(serve_with(ready, listener, Queue { tx }, None));
    for i in 0..4 {
        let got = send(addr, client(&[&version::TLS13], Some("a"), ALPN_H1), GOOD)
            .await
            .unwrap();
        assert!(
            got.to_ascii_lowercase()
                .contains("tehas-upstream-error: not-served"),
            "request {i}: {got:.200}"
        );
    }
    for i in 0..2 {
        let got = send(addr, client(&[&version::TLS13], Some("a"), ALPN_H1), GOOD)
            .await
            .unwrap();
        assert!(
            got.to_ascii_lowercase()
                .contains("tehas-upstream-error: busy"),
            "refusal {i}: {got:.200}"
        );
        assert!(got.starts_with("HTTP/1.1 503 "), "refusal {i}: {got:.200}");
    }
    // The four lines taken first wait in the queue, none lost and no
    // fifth admitted.
    for i in 0..4 {
        let line = rx
            .recv()
            .await
            .unwrap_or_else(|| panic!("line {i} was lost"));
        assert_eq!(line.request_id.as_deref(), Some("req-7"));
    }
    assert!(rx.try_recv().is_err(), "a fifth line was taken");
    // Room again: the next request is served and its line waits.
    let got = send(addr, client(&[&version::TLS13], Some("a"), ALPN_H1), GOOD)
        .await
        .unwrap();
    assert!(
        got.to_ascii_lowercase()
            .contains("tehas-upstream-error: not-served"),
        "{got:.200}"
    );
    assert!(rx.try_recv().is_ok(), "the served request lost its line");
}

#[tokio::test]
async fn a_burst_under_the_caps_is_answered_whole_and_recorded() {
    // Two factories at their caps together: each client is its own
    // factory, so the burst sits under the per-factory and the whole cap
    // at once.
    let run = start_with(&[("a", "one-web"), ("b", "two-web")]).await;
    let mut jobs = Vec::new();
    for letter in ["a", "b"] {
        for _ in 0..CONNECTIONS_PER_FACTORY_MAX {
            let addr = run.addr;
            let config = client(&[&version::TLS13], Some(letter), ALPN_H1);
            jobs.push(tokio::spawn(async move { send(addr, config, GOOD).await }));
        }
    }
    let n = jobs.len();
    for job in jobs {
        let got = job.await.unwrap().unwrap();
        assert!(got.starts_with("HTTP/1.1 503 "), "{got:.200}");
    }
    // Every answered request left its line: the bounded queue lost none
    // of the burst.
    let lines = lines(&run.records, n).await;
    assert_eq!(lines.len(), n);
    for (l, _) in &lines {
        assert_eq!(l.status, 503);
        assert_eq!(l.request_id.as_deref(), Some("req-7"));
    }
}
