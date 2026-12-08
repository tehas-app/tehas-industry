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
    let dir = testing::TestDir::new("gateway-adapter");
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), acme());
    pins.insert(pin_of("b"), acme());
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
    let (resp, line) = answer(&acme(), &req, now);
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
    let (resp, line) = answer(&acme(), &core, now);
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "not-served");
    assert_eq!(line.class, Some("mint"));
    assert_eq!((line.host, line.path), (None, None));
}
